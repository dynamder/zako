//! Child process + stdio transport + request correlation.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};

use crate::id::ServerRequestId;
use crate::jsonrpc::{ReadError, encode_message, read_message};

/// Everything needed to launch a language server.
#[derive(Clone, Debug)]
pub struct SpawnOptions {
    pub command: String,
    pub args: Vec<String>,
    /// Working directory: most servers take the workspace root from cwd.
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

impl SpawnOptions {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Notification {
        method: String,
        params: Value,
    },
    /// A server -> client request that the host must answer with
    /// [`Client::respond`] or [`Client::respond_error`].
    Request {
        id: ServerRequestId,
        method: String,
        params: Value,
    },
    /// A line from the server's stderr. Servers log heavily, and leaving the
    /// pipe unread eventually blocks them.
    Log(String),
    Exited(String),
}

struct Inner {
    writer_tx: Sender<Vec<u8>>,
    child: Mutex<Option<Child>>,
    next_id: AtomicI64,
    /// Requests we sent and their answers, behind one lock so a response is
    /// matched against a live request atomically.
    correlation: Mutex<Correlation>,
    response_cv: Condvar,
    exited: AtomicBool,
    events_tx: Sender<Event>,
    events_rx: Receiver<Event>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    /// Answer source for `workspace/configuration`.
    settings: Mutex<Value>,
}

#[derive(Default)]
struct Correlation {
    /// Ids of our own requests that have been sent but not answered. A response
    /// is only accepted while its id is in here.
    pending: HashSet<i64>,
    responses: HashMap<i64, Result<Value, Value>>,
}

impl Inner {
    fn send(&self, message: &Value) -> std::io::Result<()> {
        let framed = encode_message(message)?;
        self.writer_tx.send(framed).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "the language server is no longer accepting messages",
            )
        })
    }
}

/// A running language server.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl Client {
    /// Start a server process and wire its stdio to the transport.
    pub fn spawn(options: SpawnOptions) -> std::io::Result<Self> {
        let mut command = Command::new(&options.command);
        command
            .args(&options.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = &options.cwd {
            command.current_dir(cwd);
        }
        for (key, value) in &options.env {
            command.env(key, value);
        }
        let mut child = command.spawn()?;

        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let client = Self::from_io(Box::new(stdout), Box::new(stdin));
        {
            let mut slot = client.inner.child.lock().unwrap();
            *slot = Some(child);
        }
        client.start_stderr(stderr);
        Ok(client)
    }

    /// Build a client over arbitrary streams. Used by the loop-back tests.
    pub fn from_io(reader: Box<dyn Read + Send>, writer: Box<dyn Write + Send>) -> Self {
        let (events_tx, events_rx) = unbounded();
        let (writer_tx, writer_rx) = unbounded();
        let inner = Arc::new(Inner {
            writer_tx,
            child: Mutex::new(None),
            next_id: AtomicI64::new(1),
            correlation: Mutex::new(Correlation::default()),
            response_cv: Condvar::new(),
            exited: AtomicBool::new(false),
            events_tx,
            events_rx,
            threads: Mutex::new(Vec::new()),
            settings: Mutex::new(Value::Null),
        });

        let reader_inner = inner.clone();
        let handle = std::thread::Builder::new()
            .name("zako-lsp-reader".to_string())
            .spawn(move || read_loop(reader_inner, reader))
            .expect("spawn lsp reader");
        inner.threads.lock().unwrap().push(handle);

        let writer_inner = Arc::downgrade(&inner);
        let handle = std::thread::Builder::new()
            .name("zako-lsp-writer".to_string())
            .spawn(move || write_loop(writer_inner, writer, writer_rx))
            .expect("spawn lsp writer");
        inner.threads.lock().unwrap().push(handle);

        Self { inner }
    }

    fn start_stderr(&self, stderr: std::process::ChildStderr) {
        let inner = self.inner.clone();
        let handle = std::thread::Builder::new()
            .name("zako-lsp-stderr".to_string())
            .spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    match line {
                        Ok(line) => {
                            let _ = inner.events_tx.send(Event::Log(line));
                        }
                        Err(error) => {
                            let _ = inner.events_tx.send(Event::Log(format!("stderr: {error}")));
                            break;
                        }
                    }
                }
            })
            .expect("spawn lsp stderr reader");
        self.inner.threads.lock().unwrap().push(handle);
    }

    /// Send a request; returns its id for [`Client::wait_response`].
    pub fn request(&self, method: &str, params: Value) -> std::io::Result<i64> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.inner.correlation.lock().unwrap().pending.insert(id);
        if let Err(error) = self.inner.send(&message) {
            self.inner.correlation.lock().unwrap().pending.remove(&id);
            return Err(error);
        }
        Ok(id)
    }

    pub fn notify(&self, method: &str, params: Value) -> std::io::Result<()> {
        let message = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.send(&message)
    }

    pub fn respond(&self, id: &ServerRequestId, result: Value) -> std::io::Result<()> {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id.to_json(),
            "result": result,
        }))
    }

    pub fn respond_error(
        &self,
        id: &ServerRequestId,
        code: i64,
        message: &str,
    ) -> std::io::Result<()> {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id.to_json(),
            "error": { "code": code, "message": message },
        }))
    }

    fn send(&self, message: &Value) -> std::io::Result<()> {
        self.inner.send(message)
    }

    /// Wait for the response to `id`, buffering nothing else: notifications
    /// stay in the event channel and other responses in the map. On timeout the
    /// id stops being pending, so a late response can never be mistaken for a
    /// future request.
    pub fn wait_response(&self, id: i64, timeout: Duration) -> Option<Result<Value, Value>> {
        let deadline = Instant::now() + timeout;
        let mut correlation = self.inner.correlation.lock().unwrap();
        loop {
            if let Some(response) = correlation.responses.remove(&id) {
                return Some(response);
            }
            if self.inner.exited.load(Ordering::SeqCst) {
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (guard, _) = self
                .inner
                .response_cv
                .wait_timeout(correlation, deadline - now)
                .unwrap();
            correlation = guard;
        }
        correlation.pending.remove(&id);
        None
    }

    /// Non-blocking: everything the transport has produced since the last call.
    pub fn drain_events(&self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(event) = self.inner.events_rx.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn wait_event(&self, timeout: Duration) -> Option<Event> {
        self.inner.events_rx.recv_timeout(timeout).ok()
    }

    pub fn is_exited(&self) -> bool {
        self.inner.exited.load(Ordering::SeqCst)
    }

    /// Replace the answer source for `workspace/configuration`.
    pub fn set_settings(&self, settings: Value) {
        *self.inner.settings.lock().unwrap() = settings;
    }

    /// Terminate the server process (best effort).
    pub fn kill(&self) {
        let mut slot = self.inner.child.lock().unwrap();
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.inner.exited.store(true, Ordering::SeqCst);
        self.inner.correlation.lock().unwrap().pending.clear();
        self.inner.response_cv.notify_all();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.kill();
        }
    }
}

fn read_loop(inner: Arc<Inner>, reader: Box<dyn Read + Send>) {
    let mut reader = BufReader::new(reader);
    loop {
        match read_message(&mut reader) {
            Ok(Some(message)) => dispatch(&inner, message),
            Ok(None) => {
                finish(&inner, "server closed stdout".to_string());
                return;
            }
            Err(ReadError::Malformed(error)) => {
                let _ = inner
                    .events_tx
                    .send(Event::Log(format!("ignoring malformed message: {error}")));
            }
            Err(ReadError::Io(error)) => {
                finish(&inner, format!("transport error: {error}"));
                return;
            }
        }
    }
}

/// The only thread that touches the server's stdin, so a server that stops
/// reading blocks this thread instead of every caller holding the write path.
fn write_loop(inner: Weak<Inner>, mut writer: Box<dyn Write + Send>, rx: Receiver<Vec<u8>>) {
    while let Ok(framed) = rx.recv() {
        if let Err(error) = writer.write_all(&framed).and_then(|()| writer.flush()) {
            if let Some(inner) = inner.upgrade() {
                finish(&inner, format!("transport error: {error}"));
            }
            return;
        }
    }
}

fn dispatch(inner: &Arc<Inner>, message: Value) {
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let id = message.get("id").cloned();

    match (method, id) {
        (Some(method), Some(id)) => {
            if method == "workspace/applyEdit" {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                let Some(id) = ServerRequestId::from_json(&id) else {
                    write_reply(
                        inner,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32600, "message": "invalid request id" },
                        }),
                    );
                    return;
                };
                if inner
                    .events_tx
                    .send(Event::Request {
                        id: id.clone(),
                        method,
                        params,
                    })
                    .is_err()
                {
                    write_reply(
                        inner,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id.to_json(),
                            "result": { "applied": false, "failureReason": "no editor host" },
                        }),
                    );
                }
                return;
            }
            let result = reply_for(inner, &method, message.get("params"));
            write_reply(
                inner,
                &json!({"jsonrpc": "2.0", "id": id, "result": result}),
            );
        }
        (Some(method), None) => {
            let params = message.get("params").cloned().unwrap_or(Value::Null);
            let _ = inner.events_tx.send(Event::Notification { method, params });
        }
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else {
                return;
            };
            let mut correlation = inner.correlation.lock().unwrap();
            if !correlation.pending.remove(&id) {
                return;
            }
            let entry = match message.get("error") {
                Some(error) => Err(error.clone()),
                None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
            };
            correlation.responses.insert(id, entry);
            drop(correlation);
            inner.response_cv.notify_all();
        }
        (None, None) => {}
    }
}

fn write_reply(inner: &Arc<Inner>, reply: &Value) {
    let _ = inner.send(reply);
}

fn reply_for(inner: &Arc<Inner>, method: &str, params: Option<&Value>) -> Value {
    match method {
        "workspace/configuration" => {
            let settings = inner.settings.lock().unwrap();
            let items = params
                .and_then(|params| params.get("items"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            Value::Array(
                items
                    .iter()
                    .map(|item| {
                        item.get("section")
                            .and_then(Value::as_str)
                            .map(|section| settings_for(&settings, section))
                            .unwrap_or(Value::Null)
                    })
                    .collect(),
            )
        }
        "workspace/workspaceFolders" => json!([]),
        _ => Value::Null,
    }
}

/// Resolve a configuration section, supporting both a flat key and a dotted
/// path (`steel.diagnostics`). Missing sections answer `null`, as the spec
/// allows.
pub fn settings_for(settings: &Value, section: &str) -> Value {
    if section.is_empty() {
        return settings.clone();
    }
    if let Some(value) = settings.get(section) {
        return value.clone();
    }
    let mut current = settings;
    for part in section.split('.') {
        let Some(next) = current.get(part) else {
            return Value::Null;
        };
        current = next;
    }
    current.clone()
}

fn finish(inner: &Arc<Inner>, reason: String) {
    inner.exited.store(true, Ordering::SeqCst);
    let _ = inner.events_tx.send(Event::Exited(reason));
    inner.response_cv.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonrpc::{read_message, write_message};
    use std::io::pipe;
    use std::time::Duration;

    /// Two pipes make a bidirectional transport between client and fake server.
    fn pair() -> (
        Box<dyn Read + Send>,
        Box<dyn Write + Send>,
        BufReader<std::io::PipeReader>,
        std::io::PipeWriter,
    ) {
        let (client_read, server_write) = pipe().expect("pipe");
        let (server_read, client_write) = pipe().expect("pipe");
        (
            Box::new(client_read),
            Box::new(client_write),
            BufReader::new(server_read),
            server_write,
        )
    }

    #[test]
    fn correlates_responses_and_surfaces_notifications() {
        let (reader, writer, mut server_read, mut server_write) = pair();
        let client = Client::from_io(reader, writer);

        let server = std::thread::spawn(move || {
            let request = read_message(&mut server_read).unwrap().unwrap();
            assert_eq!(request["method"], "initialize");
            let id = request["id"].clone();
            write_message(
                &mut server_write,
                &json!({"jsonrpc": "2.0", "id": id, "result": {"capabilities": {}}}),
            )
            .unwrap();

            write_message(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "textDocument/publishDiagnostics",
                    "params": {"uri": "file:///a.scm", "diagnostics": []}
                }),
            )
            .unwrap();

            write_message(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 99,
                    "method": "workspace/configuration",
                    "params": {"items": [{"section": "steel"}, {"section": "other"}]}
                }),
            )
            .unwrap();
            let reply = read_message(&mut server_read).unwrap().unwrap();
            assert_eq!(reply["id"], 99);
            assert_eq!(reply["result"], json!([null, null]));
        });

        let id = client.request("initialize", json!({})).unwrap();
        let response = client
            .wait_response(id, Duration::from_secs(5))
            .expect("response");
        assert!(response.is_ok());

        let event = client.wait_event(Duration::from_secs(5)).expect("event");
        match event {
            Event::Notification { method, params } => {
                assert_eq!(method, "textDocument/publishDiagnostics");
                assert_eq!(params["uri"], "file:///a.scm");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        server.join().unwrap();
    }

    #[test]
    fn wait_response_times_out_instead_of_hanging() {
        let (reader, writer, _server_read, _server_write) = pair();
        let client = Client::from_io(reader, writer);
        let started = Instant::now();
        assert!(
            client
                .wait_response(4242, Duration::from_millis(50))
                .is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn closing_the_stream_marks_the_client_exited() {
        let (reader, writer, server_read, server_write) = pair();
        drop(server_read);
        drop(server_write);
        let client = Client::from_io(reader, writer);

        let deadline = Instant::now() + Duration::from_secs(2);
        while !client.is_exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(client.is_exited(), "client should notice EOF");
        assert!(client.wait_response(1, Duration::from_millis(10)).is_none());
    }

    #[test]
    fn keeps_reading_after_a_malformed_body() {
        let (reader, writer, _server_read, mut server_write) = pair();
        let client = Client::from_io(reader, writer);

        let body = b"not json";
        write!(server_write, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        server_write.write_all(body).unwrap();
        write_message(
            &mut server_write,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": {"uri": "file:///a.scm", "diagnostics": []}
            }),
        )
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match client.wait_event(remaining) {
                Some(Event::Notification { method, .. }) => {
                    assert_eq!(method, "textDocument/publishDiagnostics");
                    break;
                }
                Some(Event::Log(_)) => continue,
                Some(other) => panic!("unexpected event: {other:?}"),
                None => panic!("notification was not delivered"),
            }
        }
        assert!(!client.is_exited());
    }

    #[test]
    fn answers_configuration_from_configured_settings() {
        let (reader, writer, mut server_read, mut server_write) = pair();
        let client = Client::from_io(reader, writer);
        client.set_settings(json!({ "steel": { "diagnostics": true } }));

        let server = std::thread::spawn(move || {
            write_message(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": "config-1",
                    "method": "workspace/configuration",
                    "params": { "items": [ { "section": "steel" }, { "section": "missing" } ] }
                }),
            )
            .unwrap();
            let reply = read_message(&mut server_read).unwrap().unwrap();
            assert_eq!(reply["id"], "config-1");
            assert_eq!(reply["result"][0]["diagnostics"], true);
            assert_eq!(reply["result"][1], Value::Null);
        });

        server.join().unwrap();
    }

    #[test]
    fn apply_edit_is_surfaced_as_a_request_and_answered_by_the_host() {
        let (reader, writer, mut server_read, mut server_write) = pair();
        let client = Client::from_io(reader, writer);

        let server = std::thread::spawn(move || {
            write_message(
                &mut server_write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": "edit-1",
                    "method": "workspace/applyEdit",
                    "params": { "edit": { "changes": {} } }
                }),
            )
            .unwrap();
            let reply = read_message(&mut server_read).unwrap().unwrap();
            assert_eq!(reply["id"], "edit-1");
            assert_eq!(reply["result"]["applied"], true);
        });

        let event = client.wait_event(Duration::from_secs(5)).expect("event");
        let Event::Request { id, method, .. } = event else {
            panic!("unexpected event: {event:?}");
        };
        assert_eq!(method, "workspace/applyEdit");
        assert_eq!(id, ServerRequestId::text("edit-1"));
        client
            .respond(&id, json!({ "applied": true }))
            .expect("respond");
        server.join().unwrap();
    }
}
