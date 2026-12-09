//! Language server session: spawn, handshake, document sync and queries.
//!
//! The owner thread never parses JSON-RPC itself; a transport thread in
//! `zako-lsp` does, and this module turns its events into buffer state.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossbeam_channel::{Sender, unbounded};
use parking_lot::Mutex;
use serde_json::{Value, json};
use zako_core::pos::CharPos;
use zako_core::{Buffer, Diagnostic, Editor};
use zako_lsp::{Client, Event, SpawnOptions};

/// How long to wait for a one-shot request (definition, hover).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

enum SyncMessage {
    Update {
        uri: String,
        language: String,
        text: String,
        version: u64,
    },
}

pub struct Session {
    pub client: Client,
    sync_tx: Sender<SyncMessage>,
    /// Document versions already queued, so redisplay does not resend them.
    queued: Mutex<HashMap<String, u64>>,
}

impl Session {
    pub fn start(
        root: &Path,
        globals: &[String],
        command: &str,
        args: &[String],
    ) -> Result<Session, String> {
        // Overridable so tests (and portable installs) can keep the generated
        // globals inside the workspace.
        let lsp_home = std::env::var_os("ZAKO_LSP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| zako_platform::config_dir().join("steel-lsp"));
        std::fs::create_dir_all(&lsp_home)
            .map_err(|error| format!("cannot create {}: {error}", lsp_home.display()))?;
        write_globals(&lsp_home, globals)?;

        let options = SpawnOptions {
            command: command.to_string(),
            args: args.to_vec(),
            cwd: Some(root.to_path_buf()),
            env: vec![(
                "STEEL_LSP_HOME".to_string(),
                lsp_home.to_string_lossy().into_owned(),
            )],
        };
        let client =
            Client::spawn(options).map_err(|error| format!("cannot start {command}: {error}"))?;

        let initialize = client
            .request("initialize", initialize_params(root))
            .map_err(|error| format!("initialize: {error}"))?;
        match client.wait_response(initialize, Duration::from_secs(15)) {
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                client.kill();
                return Err(format!("initialize rejected: {error}"));
            }
            None => {
                client.kill();
                return Err("language server did not answer initialize".to_string());
            }
        }
        client
            .notify("initialized", json!({}))
            .map_err(|error| format!("initialized: {error}"))?;

        let (sync_tx, sync_rx) = unbounded();
        let worker = client.clone();
        std::thread::Builder::new()
            .name("zako-lsp-sync".to_string())
            .spawn(move || sync_worker(worker, sync_rx))
            .map_err(|error| format!("sync thread: {error}"))?;

        Ok(Session {
            client,
            sync_tx,
            queued: Mutex::new(HashMap::new()),
        })
    }

    /// Queue a full-text sync unless this version is already queued. `text`
    /// is only built when the update is actually sent.
    pub fn queue_update(
        &self,
        uri: &str,
        language: &str,
        version: u64,
        text: impl FnOnce() -> String,
    ) -> bool {
        {
            let mut queued = self.queued.lock();
            if queued.get(uri) == Some(&version) {
                return false;
            }
            queued.insert(uri.to_string(), version);
        }
        if std::env::var_os("ZAKO_LSP_DEBUG").is_some() {
            eprintln!("lsp: queue {} v{}", uri, version);
        }
        let _ = self.sync_tx.send(SyncMessage::Update {
            uri: uri.to_string(),
            language: language.to_string(),
            text: text(),
            version,
        });
        true
    }

    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self
            .client
            .request(method, params)
            .map_err(|error| format!("{method}: {error}"))?;
        match self.client.wait_response(id, REQUEST_TIMEOUT) {
            Some(Ok(value)) => Ok(value),
            Some(Err(error)) => Err(format!("{method} failed: {error}")),
            None => Err(format!("{method} timed out")),
        }
    }

    /// Drain transport events, returning diagnostics notifications and log
    /// lines. `Exited` turns the session into an error state for the caller.
    pub fn drain(&self) -> (Vec<(String, Value)>, Vec<String>, Option<String>) {
        let mut notifications = Vec::new();
        let mut logs = Vec::new();
        let mut exited = None;
        for event in self.client.drain_events() {
            match event {
                Event::Notification { method, params } => {
                    notifications.push((method, params));
                }
                Event::Log(line) => logs.push(line),
                Event::Exited(reason) => exited = Some(reason),
            }
        }
        (notifications, logs, exited)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.client.kill();
    }
}

fn write_globals(home: &Path, globals: &[String]) -> Result<(), String> {
    let mut text = String::from(
        ";;; Generated by zako: globals provided by the host application.\n\
         ;; Only `%`-prefixed names are listed; the Scheme core is on disk and the\n\
         ;; server indexes it directly, so registering it would mask real typos.\n",
    );
    for name in globals {
        if name.starts_with('%') || name.starts_with("#%") {
            text.push_str(&format!("(#%register-global \"{name}\")\n"));
        }
    }
    text.push_str("(#%ignore-unused-identifier \"_\")\n");
    let path = home.join("globals.scm");
    std::fs::write(&path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn initialize_params(root: &Path) -> Value {
    let root_uri = path_to_uri(root);
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "zako", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": root_uri,
        "capabilities": {
            "general": { "positionEncodings": ["utf-8"] },
            "textDocument": {
                "synchronization": { "dynamicRegistration": false },
                "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
                "hover": { "contentFormat": ["plaintext"] },
                "definition": { "linkSupport": false }
            },
            "workspace": { "workspaceFolders": false, "configuration": false }
        },
        "workspaceFolders": [ { "uri": root_uri, "name": "workspace" } ]
    })
}

/// Document version tracking for one update.
fn sync_worker(client: Client, rx: crossbeam_channel::Receiver<SyncMessage>) {
    let mut opened: HashMap<String, u64> = HashMap::new();
    loop {
        let Ok(first) = rx.recv() else { return };
        // Coalesce for a short window: typing produces one message per key.
        let mut latest: HashMap<String, (String, String, u64)> = HashMap::new();
        let mut absorb = |message: SyncMessage| {
            let SyncMessage::Update {
                uri,
                language,
                text,
                version,
            } = message;
            latest.insert(uri, (language, text, version));
        };
        absorb(first);
        let deadline = std::time::Instant::now() + Duration::from_millis(250);
        loop {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            match rx.recv_timeout(deadline - now) {
                Ok(message) => absorb(message),
                Err(_) => break,
            }
        }

        for (uri, (language, text, version)) in latest {
            if std::env::var_os("ZAKO_LSP_DEBUG").is_some() {
                eprintln!("lsp: sending {} v{} ({} bytes)", uri, version, text.len());
            }
            if opened.insert(uri.clone(), version).is_none() {
                let _ = client.notify(
                    "textDocument/didOpen",
                    json!({
                        "textDocument": {
                            "uri": uri,
                            "languageId": language,
                            "version": version,
                            "text": text
                        }
                    }),
                );
            } else {
                // Full sync: the server only advertises TextDocumentSyncKind::Full.
                let _ = client.notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": { "uri": uri, "version": version },
                        "contentChanges": [ { "text": text } ]
                    }),
                );
            }
        }
    }
}

/// Apply one `textDocument/publishDiagnostics` notification.
pub fn apply_diagnostics(editor: &mut Editor, params: &Value) {
    let Some(path) = params
        .get("uri")
        .and_then(Value::as_str)
        .and_then(uri_to_path)
    else {
        return;
    };
    let Some((_, buffer)) = editor
        .buffers_mut()
        .find(|(_, buffer)| buffer.file.as_deref() == Some(path.as_path()))
    else {
        return;
    };
    if let Some(version) = params.get("version").and_then(Value::as_u64)
        && version < buffer.version
    {
        return;
    }

    let mut diagnostics = Vec::new();
    let items = params
        .get("diagnostics")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in items {
        let range = &item["range"];
        let Some((start_line, start_column)) = position_pair(range, "start") else {
            continue;
        };
        let Some((end_line, end_column)) = position_pair(range, "end") else {
            continue;
        };
        diagnostics.push(Diagnostic {
            start: char_at(buffer, start_line, start_column),
            end: char_at(buffer, end_line, end_column),
            severity: item["severity"].as_u64().unwrap_or(1).clamp(1, 4) as u8,
            message: item["message"].as_str().unwrap_or_default().to_string(),
        });
    }
    buffer.diagnostics = diagnostics;
}

fn position_pair(range: &Value, key: &str) -> Option<(u64, u64)> {
    let position = range.get(key)?;
    Some((
        position.get("line")?.as_u64()?,
        position.get("character")?.as_u64()?,
    ))
}

pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    // Windows "D:/x" needs `file:///D:/x`; a POSIX "/home/x" needs `file:///home/x`.
    let mut uri = if text.starts_with('/') {
        String::from("file://")
    } else {
        String::from("file:///")
    };
    for ch in text.chars() {
        match ch {
            ' ' => uri.push_str("%20"),
            '#' => uri.push_str("%23"),
            '?' => uri.push_str("%3F"),
            '%' => uri.push_str("%25"),
            _ => uri.push(ch),
        }
    }
    uri
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = rest
        .replace("%25", "%")
        .replace("%20", " ")
        .replace("%23", "#")
        .replace("%3F", "?");
    // `/D:/...` (from `file:///D:/...`) drops the leading slash; `/home/...` keeps it.
    let decoded =
        if decoded.len() > 2 && decoded.as_bytes()[0] == b'/' && decoded.as_bytes()[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        };
    Some(PathBuf::from(
        decoded.replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

/// LSP position for a char index. Columns are bytes because we negotiate
/// `utf-8` as the position encoding.
pub fn position_of(buffer: &Buffer, pos: CharPos) -> Value {
    let pos = buffer.clamp_pos(pos);
    let rope = buffer.rope();
    let line = rope.char_to_line(pos.get());
    let line_start = rope.line_to_char(line);
    let character = rope.char_to_byte(pos.get()) - rope.char_to_byte(line_start);
    json!({ "line": line, "character": character })
}

/// Char index for an LSP position.
pub fn char_at(buffer: &Buffer, line: u64, character: u64) -> CharPos {
    let rope = buffer.rope();
    let line = (line as usize).min(rope.len_lines().saturating_sub(1));
    let line_start_char = rope.line_to_char(line);
    let line_start_byte = rope.char_to_byte(line_start_char);
    let byte = line_start_byte + character as usize;
    let byte = byte.min(rope.len_bytes());
    CharPos::new(rope.byte_to_char(byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_land_on_the_matching_buffer() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/x.scm");
        let id = editor.create_buffer("x.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\ndef\n");
            buffer.file = Some(path.clone());
        }

        apply_diagnostics(
            &mut editor,
            &json!({
                "uri": path_to_uri(&path),
                "diagnostics": [{
                    "range": {
                        "start": { "line": 1, "character": 1 },
                        "end": { "line": 1, "character": 2 }
                    },
                    "severity": 1,
                    "message": "boom"
                }]
            }),
        );

        let diagnostics = &editor.buffer(id).unwrap().diagnostics;
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            (diagnostics[0].start, diagnostics[0].end),
            (CharPos::new(5), CharPos::new(6))
        );
        assert_eq!(diagnostics[0].severity, 1);
        assert_eq!(diagnostics[0].message, "boom");
    }

    #[test]
    fn stale_diagnostics_are_dropped() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/y.scm");
        let id = editor.create_buffer("y.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\n");
            buffer.file = Some(path.clone());
            buffer.version = 3;
        }

        let notification = |version: u64, message: &str| {
            json!({
                "uri": path_to_uri(&path),
                "version": version,
                "diagnostics": [{
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 1 }
                    },
                    "message": message
                }]
            })
        };

        apply_diagnostics(&mut editor, &notification(2, "stale"));
        assert!(editor.buffer(id).unwrap().diagnostics.is_empty());

        apply_diagnostics(&mut editor, &notification(3, "fresh"));
        assert_eq!(editor.buffer(id).unwrap().diagnostics.len(), 1);
        assert_eq!(editor.buffer(id).unwrap().diagnostics[0].message, "fresh");
    }

    #[test]
    fn uri_round_trips_windows_paths() {
        let path = PathBuf::from("D:/project dir/lisp/core/scm.scm");
        let uri = path_to_uri(&path);
        assert_eq!(uri, "file:///D:/project%20dir/lisp/core/scm.scm");
        let back = uri_to_path(&uri).expect("path");
        assert_eq!(back, path);
    }

    #[test]
    fn positions_use_byte_columns() {
        let buffer = Buffer::from_text("t", "你好👍x\nsecond\n");
        // `x` is at char 3; its byte column is 3 + 3 + 4 = 10 bytes.
        let position = position_of(&buffer, CharPos::new(3));
        assert_eq!(position["line"], 0);
        assert_eq!(position["character"], 10);
        assert_eq!(char_at(&buffer, 0, 10), CharPos::new(3));
        assert_eq!(char_at(&buffer, 1, 0), CharPos::new(5));
    }
}
