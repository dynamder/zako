//! Child processes: streaming handles with viewer-scoped lifecycle events and
//! finite-output process tasks.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::Mutex;
use zako_core::ClientId;
use zako_core::error::missing_id;

use crate::runtime::Runtime;
use crate::task::{Task, TaskResult, TaskStatus};

pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_PROCESSES: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(5);

pub struct ProcessSpec {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessStatus {
    Running,
    Exited { code: Option<i32> },
}

pub struct ProcessRow {
    pub id: u64,
    pub command: String,
    pub status: ProcessStatus,
}

struct ProcessEntry {
    owner: Option<ClientId>,
    command: String,
    handle: Arc<ProcessHandle>,
}

#[derive(Default)]
struct RegistryInner {
    entries: HashMap<u64, ProcessEntry>,
}

pub struct ProcessRegistry {
    inner: Mutex<RegistryInner>,
    next_id: AtomicU64,
}

impl Default for ProcessRegistry {
    fn default() -> Self {
        Self {
            inner: Mutex::new(RegistryInner::default()),
            next_id: AtomicU64::new(0),
        }
    }
}

struct ProcessHandle {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    status: Mutex<ProcessStatus>,
}

impl ProcessHandle {
    fn status(&self) -> ProcessStatus {
        *self.status.lock()
    }

    fn try_exit(&self) -> Option<Option<i32>> {
        let waited = {
            let mut child = self.child.lock();
            child.try_wait()
        };
        match waited {
            Ok(None) => None,
            Ok(Some(status)) => {
                self.stdin.lock().take();
                let code = status.code();
                *self.status.lock() = ProcessStatus::Exited { code };
                Some(code)
            }
            Err(_) => {
                self.stdin.lock().take();
                *self.status.lock() = ProcessStatus::Exited { code: None };
                Some(None)
            }
        }
    }

    fn wait_for_exit(&self) -> Option<i32> {
        loop {
            if let Some(code) = self.try_exit() {
                return code;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    fn write(&self, text: &str) -> Result<(), String> {
        let mut guard = self.stdin.lock();
        let Some(stdin) = guard.as_mut() else {
            return Err("process stdin is closed".to_string());
        };
        if let Err(error) = stdin
            .write_all(text.as_bytes())
            .and_then(|()| stdin.flush())
        {
            *guard = None;
            return Err(format!("process write failed: {error}"));
        }
        Ok(())
    }

    fn kill(&self) -> Result<(), String> {
        if !matches!(self.status(), ProcessStatus::Running) {
            return Ok(());
        }
        let mut child = self.child.lock();
        if !matches!(*self.status.lock(), ProcessStatus::Running) {
            return Ok(());
        }
        match zako_platform::process::kill_tree(&mut child) {
            Ok(()) => Ok(()),
            Err(_) if matches!(child.try_wait(), Ok(Some(_))) => Ok(()),
            Err(error) => Err(format!("cannot kill process: {error}")),
        }
    }
}

impl ProcessRegistry {
    pub fn start(
        &self,
        weak: Weak<Runtime>,
        owner: Option<ClientId>,
        spec: ProcessSpec,
    ) -> Result<u64, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let mut child = spawn_child(&spec, Stdio::piped())?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("process {} has no stdio pipes", spec.command));
        };
        let handle = Arc::new(ProcessHandle {
            child: Mutex::new(child),
            stdin: Mutex::new(Some(stdin)),
            status: Mutex::new(ProcessStatus::Running),
        });

        let stdout_thread =
            match spawn_stream_reader(weak.clone(), owner, id, "zako-process/stdout", stdout) {
                Ok(thread) => thread,
                Err(error) => {
                    let _ = handle.kill();
                    return Err(format!("cannot spawn process reader: {error}"));
                }
            };
        let stderr_thread =
            match spawn_stream_reader(weak.clone(), owner, id, "zako-process/stderr", stderr) {
                Ok(thread) => thread,
                Err(error) => {
                    let _ = handle.kill();
                    return Err(format!("cannot spawn process reader: {error}"));
                }
            };

        let waiter_handle = handle.clone();
        let waiter_weak = weak.clone();
        let waiter = std::thread::Builder::new()
            .name(format!("zako-process-{id}"))
            .spawn(move || {
                let code = waiter_handle.wait_for_exit();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                if let Some(rt) = waiter_weak.upgrade() {
                    let code = code.map(i64::from).unwrap_or(-1);
                    rt.post_owned(owner, "zako-process/exit", format!("{id}\t{code}"));
                }
            });
        if let Err(error) = waiter {
            let _ = handle.kill();
            return Err(format!("cannot spawn process waiter: {error}"));
        }

        let mut inner = self.inner.lock();
        if inner.entries.len() >= MAX_PROCESSES {
            let mut finished: Vec<u64> = inner
                .entries
                .iter()
                .filter(|(_, entry)| !matches!(entry.handle.status(), ProcessStatus::Running))
                .map(|(id, _)| *id)
                .collect();
            finished.sort_unstable();
            let excess = inner.entries.len() - MAX_PROCESSES + 1;
            for finished_id in finished.into_iter().take(excess) {
                inner.entries.remove(&finished_id);
            }
        }
        inner.entries.insert(
            id,
            ProcessEntry {
                owner,
                command: spec.command,
                handle,
            },
        );
        Ok(id)
    }

    pub fn write(&self, viewer: Option<ClientId>, id: u64, text: &str) -> Result<(), String> {
        self.handle_for(viewer, id)?.write(text)
    }

    pub fn kill(&self, viewer: Option<ClientId>, id: u64) -> Result<(), String> {
        self.handle_for(viewer, id)?.kill()
    }

    pub fn list(&self, viewer: Option<ClientId>) -> Vec<ProcessRow> {
        let inner = self.inner.lock();
        let mut rows: Vec<ProcessRow> = inner
            .entries
            .iter()
            .filter(|(_, entry)| entry.owner == viewer)
            .map(|(id, entry)| ProcessRow {
                id: *id,
                command: entry.command.clone(),
                status: entry.handle.status(),
            })
            .collect();
        rows.sort_by_key(|row| row.id);
        rows
    }

    fn handle_for(&self, viewer: Option<ClientId>, id: u64) -> Result<Arc<ProcessHandle>, String> {
        let inner = self.inner.lock();
        inner
            .entries
            .get(&id)
            .filter(|entry| entry.owner == viewer)
            .map(|entry| entry.handle.clone())
            .ok_or_else(|| missing_id("process", id))
    }
}

impl Drop for ProcessRegistry {
    fn drop(&mut self) {
        let handles: Vec<Arc<ProcessHandle>> = self
            .inner
            .get_mut()
            .entries
            .values()
            .map(|entry| entry.handle.clone())
            .collect();
        for handle in handles {
            let _ = handle.kill();
        }
    }
}

fn spawn_child(spec: &ProcessSpec, stdin: Stdio) -> Result<Child, String> {
    if spec.command.is_empty() {
        return Err("process command must not be empty".to_string());
    }
    if !spec.cwd.is_dir() {
        return Err(format!(
            "process cwd is not a directory: {}",
            spec.cwd.display()
        ));
    }
    let mut command = Command::new(&spec.command);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    zako_platform::process::configure(&mut command);
    command
        .spawn()
        .map_err(|error| format!("cannot start process {}: {error}", spec.command))
}

fn spawn_stream_reader(
    weak: Weak<Runtime>,
    owner: Option<ClientId>,
    id: u64,
    topic: &'static str,
    mut reader: impl Read + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let name = if topic.ends_with("stdout") {
        "zako-process-stdout"
    } else {
        "zako-process-stderr"
    };
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let mut decoder = Utf8Chunks::default();
            let mut emitted = 0usize;
            let mut buf = [0u8; 8192];
            loop {
                let count = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(_) => break,
                };
                let text = decoder.push(&buf[..count]);
                emit_chunk(&weak, owner, id, topic, &text, &mut emitted);
            }
            let tail = decoder.finish();
            emit_chunk(&weak, owner, id, topic, &tail, &mut emitted);
        })
}

fn emit_chunk(
    weak: &Weak<Runtime>,
    owner: Option<ClientId>,
    id: u64,
    topic: &'static str,
    text: &str,
    emitted: &mut usize,
) {
    if text.is_empty() || *emitted >= MAX_OUTPUT_BYTES {
        return;
    }
    let Some(rt) = weak.upgrade() else {
        return;
    };
    let room = MAX_OUTPUT_BYTES - *emitted;
    let (chunk, truncated) = if text.len() <= room {
        (text, false)
    } else {
        (truncate_utf8(text, room), true)
    };
    if !chunk.is_empty() {
        rt.post_owned(owner, topic, format!("{id}\t{chunk}"));
        *emitted += chunk.len();
    }
    if truncated {
        *emitted = MAX_OUTPUT_BYTES;
    }
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Default)]
struct Utf8Chunks {
    carry: Vec<u8>,
}

impl Utf8Chunks {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.carry.extend_from_slice(bytes);
        let mut out = String::new();
        let mut start = 0;
        loop {
            match std::str::from_utf8(&self.carry[start..]) {
                Ok(text) => {
                    out.push_str(text);
                    start = self.carry.len();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid > 0 {
                        if let Ok(text) = std::str::from_utf8(&self.carry[start..start + valid]) {
                            out.push_str(text);
                        }
                        start += valid;
                    }
                    match error.error_len() {
                        Some(len) => {
                            out.push('\u{FFFD}');
                            start += len;
                        }
                        None => break,
                    }
                }
            }
        }
        if start > 0 {
            self.carry.drain(..start);
        }
        out
    }

    fn finish(&mut self) -> String {
        if self.carry.is_empty() {
            return String::new();
        }
        let text = String::from_utf8_lossy(&self.carry).into_owned();
        self.carry.clear();
        text
    }
}

pub fn spawn_task_process(rt: &Arc<Runtime>, spec: ProcessSpec) -> Result<u64, String> {
    let mut child = spawn_child(&spec, Stdio::null())?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("process {} has no output pipes", spec.command));
    };
    let handle = Arc::new(ProcessHandle {
        child: Mutex::new(child),
        stdin: Mutex::new(None),
        status: Mutex::new(ProcessStatus::Running),
    });
    let stdout_thread = match spawn_capture("zako-process-task-stdout", stdout) {
        Ok(thread) => thread,
        Err(error) => {
            let _ = handle.kill();
            return Err(format!("cannot spawn process reader: {error}"));
        }
    };
    let stderr_thread = match spawn_capture("zako-process-task-stderr", stderr) {
        Ok(thread) => thread,
        Err(error) => {
            let _ = handle.kill();
            return Err(format!("cannot spawn process reader: {error}"));
        }
    };

    let (id, task) = rt.start_task("process");
    let weak = Arc::downgrade(rt);
    let worker_handle = handle.clone();
    let worker_task = task.clone();
    let spawned = std::thread::Builder::new()
        .name("zako-process-task".to_string())
        .spawn(move || {
            let exit_code = wait_task_process(&worker_handle, &worker_task, &weak);
            let stdout = stdout_thread.join().unwrap_or_default();
            let stderr = stderr_thread.join().unwrap_or_default();
            if let Some(rt) = weak.upgrade() {
                rt.finish_task(
                    id,
                    TaskResult::Process {
                        exit_code,
                        stdout,
                        stderr,
                    },
                );
            }
        });
    if spawned.is_err() {
        let _ = handle.kill();
        rt.cancel_task(id);
        return Err("cannot spawn process task".to_string());
    }
    Ok(id)
}

fn wait_task_process(handle: &ProcessHandle, task: &Task, weak: &Weak<Runtime>) -> i64 {
    loop {
        let cancelled = task.status() == TaskStatus::Cancelled;
        let unavailable = match weak.upgrade() {
            Some(rt) => rt.is_quit(),
            None => true,
        };
        if cancelled || unavailable {
            let _ = handle.kill();
        }
        if let Some(code) = handle.try_exit() {
            return code.map(i64::from).unwrap_or(-1);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn spawn_capture(
    name: &'static str,
    mut reader: impl Read + Send + 'static,
) -> io::Result<JoinHandle<String>> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || read_capture(&mut reader, MAX_OUTPUT_BYTES))
}

fn read_capture(reader: &mut impl Read, limit: usize) -> String {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let count = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => count,
            Err(_) => break,
        };
        if bytes.len() < limit {
            let room = limit - bytes.len();
            bytes.extend_from_slice(&buf[..count.min(room)]);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use zako_core::{Editor, InputEvent};
    use zako_protocol::ReplyRoutes;
    use zako_render::RenderSlot;

    fn test_runtime() -> Arc<Runtime> {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _rx) = crossbeam_channel::unbounded();
        Runtime::new(
            editor,
            mailbox,
            replies,
            ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Path::new(".").to_path_buf(),
            Default::default(),
        )
    }

    #[test]
    fn utf8_chunks_keep_split_characters_together() {
        let mut chunks = Utf8Chunks::default();
        let text = "héllo 世界";
        let bytes = text.as_bytes();
        let mut out = String::new();
        for piece in bytes.chunks(2) {
            out.push_str(&chunks.push(piece));
        }
        out.push_str(&chunks.finish());
        assert_eq!(out, text);
    }

    #[test]
    fn utf8_chunks_recover_from_invalid_bytes() {
        let mut chunks = Utf8Chunks::default();
        let mut out = chunks.push(b"a\xFFb\xE4\xB8");
        out.push_str(&chunks.push(b"\x96c"));
        out.push_str(&chunks.finish());
        assert_eq!(out, "a\u{FFFD}b世c");
    }

    #[test]
    fn capture_stops_storing_but_keeps_draining() {
        let mut input = vec![b'a'; 40];
        input.extend_from_slice(b"\xFFtail");
        let mut cursor = std::io::Cursor::new(input);
        let text = read_capture(&mut cursor, 8);
        assert_eq!(text, "aaaaaaaa");
        assert_eq!(cursor.position(), 45);
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        assert_eq!(truncate_utf8("世界", 4), "世");
        assert_eq!(truncate_utf8("abc", 2), "ab");
        assert_eq!(truncate_utf8("世界", 0), "");
    }

    #[test]
    fn streamed_output_respects_the_cap() {
        let rt = test_runtime();
        let weak = Arc::downgrade(&rt);
        let mut emitted = MAX_OUTPUT_BYTES - 3;
        emit_chunk(
            &weak,
            None,
            7,
            "zako-process/stdout",
            "世界abcd",
            &mut emitted,
        );
        let event = rt.async_rx.try_recv().expect("output event");
        match event.event {
            InputEvent::Async { topic, payload } => {
                assert_eq!(topic, "zako-process/stdout");
                assert_eq!(payload, "7\t世");
            }
            other => panic!("unexpected event: {other:?}"),
        }
        assert_eq!(emitted, MAX_OUTPUT_BYTES);
        emit_chunk(&weak, None, 7, "zako-process/stdout", "more", &mut emitted);
        assert!(rt.async_rx.try_recv().is_err());
    }
}
