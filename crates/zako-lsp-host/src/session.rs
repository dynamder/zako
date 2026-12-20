//! Language server session: spawn, handshake, document sync and queries.
//!
//! The owner thread never parses JSON-RPC itself; a transport thread in
//! `zako-lsp` does, and this module turns its events into buffer state.
//!
//! A session is keyed by `(server name, workspace root)` in `LspState`. It
//! negotiates position encoding and document sync from the server's
//! `InitializeResult` instead of assuming UTF-8 full sync.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossbeam_channel::{Sender, unbounded};
use parking_lot::Mutex;
use ropey::Rope;
use serde_json::{Value, json};
use zako_core::ids::BufferId;
use zako_core::pos::SourcePos;
use zako_core::{Buffer, BufferVisibility, Diagnostic, Editor};
use zako_lang::profile::ServerSpec;
use zako_lsp::{Client, Event, ServerRequestId, SpawnOptions};

/// How the client encodes `character` offsets on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionEncoding {
    Utf8,
    Utf16,
    Utf32,
}

impl PositionEncoding {
    pub fn from_server(value: Option<&str>) -> Self {
        match value {
            Some("utf-8") => Self::Utf8,
            Some("utf-32") => Self::Utf32,
            // LSP defaults to UTF-16 when the server does not negotiate.
            _ => Self::Utf16,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16 => "utf-16",
            Self::Utf32 => "utf-32",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncKind {
    None,
    Full,
    Incremental,
}

#[derive(Clone, Debug)]
pub struct Capabilities {
    pub encoding: PositionEncoding,
    pub save: bool,
    pub hover: bool,
    pub definition: bool,
    pub document_symbols: bool,
    pub references: bool,
    pub folding_ranges: bool,
    pub completion: bool,
    pub rename: bool,
    pub rename_prepare: bool,
    pub formatting: bool,
    pub range_formatting: bool,
    pub code_actions: bool,
    pub signature_help: bool,
    pub inlay_hints: bool,
    pub semantic_tokens: bool,
    pub workspace_symbols: bool,
    pub document_links: bool,
}

impl Capabilities {
    /// Common methods are checked against the cached InitializeResult;
    /// unknown methods return true so `%lsp-request` stays an escape hatch.
    pub fn supports(&self, method: &str) -> bool {
        match method {
            "textDocument/hover" => self.hover,
            "textDocument/definition"
            | "textDocument/declaration"
            | "textDocument/typeDefinition"
            | "textDocument/implementation" => self.definition,
            "textDocument/documentSymbol" => self.document_symbols,
            "textDocument/references" => self.references,
            "textDocument/foldingRange" => self.folding_ranges,
            "textDocument/completion" => self.completion,
            "textDocument/rename" => self.rename,
            "textDocument/prepareRename" => self.rename_prepare,
            "textDocument/formatting" => self.formatting,
            "textDocument/rangeFormatting" => self.range_formatting,
            "textDocument/codeAction" => self.code_actions,
            "textDocument/signatureHelp" => self.signature_help,
            "textDocument/inlayHint" => self.inlay_hints,
            "textDocument/semanticTokens/full" | "textDocument/semanticTokens/range" => {
                self.semantic_tokens
            }
            "workspace/symbol" => self.workspace_symbols,
            "textDocument/documentLink" => self.document_links,
            _ => true,
        }
    }
}

enum SyncMessage {
    Update {
        uri: String,
        language: String,
        text: String,
        version: u64,
    },
    Close {
        uri: String,
    },
    Save {
        uri: String,
        text: String,
    },
}

pub struct Session {
    pub name: String,
    pub root: PathBuf,
    pub capabilities: Capabilities,
    client: Client,
    sync: SyncKind,
    timeout: Duration,
    settings: Value,
    sync_tx: Sender<SyncMessage>,
    /// `(version, language)` already queued, so redisplay does not resend them.
    queued: Mutex<HashMap<String, (u64, String)>>,
    open_uris: Mutex<HashSet<String>>,
    saved: Mutex<HashMap<String, u64>>,
    logs: Mutex<VecDeque<String>>,
}

impl Session {
    pub fn start(spec: &ServerSpec, root: &Path, globals: &[String]) -> Result<Session, String> {
        let steel = spec.command.contains("steel");
        let mut env = spec.env.clone();
        if steel {
            // Overridable so tests (and portable installs) can keep the
            // generated globals inside the workspace.
            let lsp_home = std::env::var_os("ZAKO_LSP_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| zako_platform::config_dir().join("steel-lsp"));
            std::fs::create_dir_all(&lsp_home)
                .map_err(|error| format!("cannot create {}: {error}", lsp_home.display()))?;
            write_globals(&lsp_home, globals)?;
            env.push((
                "STEEL_LSP_HOME".to_string(),
                lsp_home.to_string_lossy().into_owned(),
            ));
        }

        let options = SpawnOptions {
            command: spec.command.clone(),
            args: spec.args.clone(),
            cwd: Some(root.to_path_buf()),
            env,
        };
        let client = Client::spawn(options)
            .map_err(|error| format!("cannot start {}: {error}", spec.command))?;
        client.set_settings(spec.settings.clone());

        let initialize = client
            .request("initialize", initialize_params(spec, root))
            .map_err(|error| format!("initialize: {error}"))?;
        let initialize_timeout = Duration::from_millis(spec.timeout_ms.max(1));
        let response = match client.wait_response(initialize, initialize_timeout) {
            Some(Ok(value)) => value,
            Some(Err(error)) => {
                client.kill();
                return Err(format!("initialize rejected: {error}"));
            }
            None => {
                client.kill();
                return Err("language server did not answer initialize".to_string());
            }
        };
        let capabilities = capabilities_from(&response);
        client
            .notify("initialized", json!({}))
            .map_err(|error| format!("initialized: {error}"))?;

        let sync = sync_kind_from(&response);
        let (sync_tx, sync_rx) = unbounded();
        let worker = client.clone();
        let save = capabilities.save;
        std::thread::Builder::new()
            .name("zako-lsp-sync".to_string())
            .spawn(move || sync_worker(worker, sync_rx, sync, save, SYNC_IDLE_DEBOUNCE))
            .map_err(|error| format!("sync thread: {error}"))?;

        Ok(Session {
            name: spec.name.clone(),
            root: root.to_path_buf(),
            capabilities,
            client,
            sync,
            timeout: Duration::from_millis(spec.timeout_ms.max(1)),
            settings: spec.settings.clone(),
            sync_tx,
            queued: Mutex::new(HashMap::new()),
            open_uris: Mutex::new(HashSet::new()),
            saved: Mutex::new(HashMap::new()),
            logs: Mutex::new(VecDeque::new()),
        })
    }

    /// Queue a full-text sync unless this version/language is already queued.
    /// `text` is only built when the update is actually sent.
    pub fn queue_update(
        &self,
        uri: &str,
        language: &str,
        version: u64,
        text: impl FnOnce() -> String,
    ) -> bool {
        if self.sync == SyncKind::None {
            return false;
        }
        {
            let mut queued = self.queued.lock();
            let current = (version, language.to_string());
            if queued.get(uri) == Some(&current) {
                return false;
            }
            queued.insert(uri.to_string(), current);
        }
        if std::env::var_os("ZAKO_LSP_DEBUG").is_some() {
            eprintln!("lsp[{}]: queue {} v{}", self.name, uri, version);
        }
        self.open_uris.lock().insert(uri.to_string());
        let _ = self.sync_tx.send(SyncMessage::Update {
            uri: uri.to_string(),
            language: language.to_string(),
            text: text(),
            version,
        });
        true
    }

    pub fn queue_close(&self, uri: &str) {
        self.queued.lock().remove(uri);
        self.open_uris.lock().remove(uri);
        let _ = self.sync_tx.send(SyncMessage::Close {
            uri: uri.to_string(),
        });
    }

    /// Send `didSave` once per version when the server advertises save support.
    pub fn queue_save(&self, uri: &str, version: u64, text: impl FnOnce() -> String) {
        if !self.capabilities.save || self.sync == SyncKind::None {
            return;
        }
        if self.saved.lock().insert(uri.to_string(), version) == Some(version) {
            return;
        }
        let _ = self.sync_tx.send(SyncMessage::Save {
            uri: uri.to_string(),
            text: text(),
        });
    }

    pub fn open_uris(&self) -> Vec<String> {
        self.open_uris.lock().iter().cloned().collect()
    }

    /// Notify every open document before the process is stopped. Writes are
    /// synchronous, so this is safe even when the session is dropped next.
    pub fn close_documents(&self) {
        let uris: Vec<String> = self.open_uris.lock().drain().collect();
        for uri in uris {
            let _ = self.client.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            );
        }
    }

    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self
            .client
            .request(method, params)
            .map_err(|error| format!("{method}: {error}"))?;
        match self.client.wait_response(id, self.timeout) {
            Some(Ok(value)) => Ok(value),
            Some(Err(error)) => Err(format!("{method} failed: {error}")),
            None => Err(format!("{method} timed out")),
        }
    }

    /// Drain transport events, returning notifications and log lines.
    pub fn drain(&self) -> (Vec<Event>, Vec<String>, Option<String>) {
        let mut events = Vec::new();
        let mut logs = Vec::new();
        let mut exited = None;
        for event in self.client.drain_events() {
            match event {
                Event::Log(line) => {
                    self.push_log(line.clone());
                    logs.push(line);
                }
                Event::Exited(reason) => exited = Some(reason),
                other => events.push(other),
            }
        }
        (events, logs, exited)
    }

    fn push_log(&self, line: String) {
        const KEEP: usize = 20;
        let mut logs = self.logs.lock();
        if logs.len() == KEEP {
            logs.pop_front();
        }
        logs.push_back(line);
    }

    /// Recent stderr lines, oldest first.
    pub fn recent_logs(&self) -> Vec<String> {
        self.logs.lock().iter().cloned().collect()
    }

    pub fn position_of(&self, buffer: &Buffer, position: SourcePos) -> Value {
        position_of(buffer, position, self.capabilities.encoding)
    }

    pub fn char_at(&self, buffer: &Buffer, line: u64, character: u64) -> SourcePos {
        char_at(buffer, line, character, self.capabilities.encoding)
    }

    pub fn respond(&self, id: &ServerRequestId, result: Value) -> std::io::Result<()> {
        self.client.respond(id, result)
    }

    pub fn respond_error(
        &self,
        id: &ServerRequestId,
        code: i64,
        message: &str,
    ) -> std::io::Result<()> {
        self.client.respond_error(id, code, message)
    }

    pub fn configuration(&self, section: &str) -> Value {
        zako_lsp::client::settings_for(&self.settings, section)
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

fn initialize_params(spec: &ServerSpec, root: &Path) -> Value {
    let root_uri = path_to_uri(root);
    let mut params = json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "zako", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": root_uri,
        "capabilities": {
            "general": { "positionEncodings": ["utf-8", "utf-16", "utf-32"] },
            "textDocument": {
                "synchronization": { "dynamicRegistration": false },
                "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
                "hover": { "contentFormat": ["plaintext", "markdown"] },
                "declaration": { "linkSupport": true },
                "definition": { "linkSupport": true },
                "typeDefinition": { "linkSupport": true },
                "implementation": { "linkSupport": true },
                "completion": {
                    "completionItem": {
                        "snippetSupport": false,
                        "documentationFormat": ["plaintext", "markdown"]
                    }
                },
                "signatureHelp": {
                    "signatureInformation": {
                        "documentationFormat": ["plaintext", "markdown"]
                    }
                },
                "rename": { "prepareSupport": true },
                "documentFormatting": { "dynamicRegistration": false },
                "documentRangeFormatting": { "dynamicRegistration": false },
                "codeAction": {
                    "codeActionLiteralSupport": {
                        "codeActionKind": {
                            "valueSet": [
                                "quickfix",
                                "refactor",
                                "refactor.extract",
                                "refactor.inline",
                                "refactor.rewrite",
                                "source",
                                "source.organizeImports"
                            ]
                        }
                    }
                },
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "references": {},
                "documentLink": {},
                "foldingRange": { "lineFoldingOnly": false },
                "semanticTokens": {
                    "requests": { "range": true, "full": { "delta": false } },
                    "tokenTypes": [
                        "namespace", "type", "class", "enum", "interface", "struct",
                        "typeParameter", "parameter", "variable", "property", "enumMember",
                        "event", "function", "method", "macro", "keyword", "modifier",
                        "comment", "string", "number", "regexp", "operator", "decorator"
                    ],
                    "tokenModifiers": [
                        "declaration", "definition", "readonly", "static", "deprecated",
                        "abstract", "async", "modification", "documentation",
                        "defaultLibrary"
                    ],
                    "formats": ["relative"],
                    "overlappingTokenSupport": false,
                    "multilineTokenSupport": false,
                    "serverCancelSupport": false
                },
                "inlayHint": {}
            },
            "workspace": {
                "workspaceFolders": true,
                "configuration": true,
                "workspaceEdit": { "documentChanges": true },
                "symbol": {}
            }
        },
        "workspaceFolders": [ { "uri": root_uri, "name": "workspace" } ]
    });
    if !spec.initialization_options.is_null() {
        params["initializationOptions"] = spec.initialization_options.clone();
    }
    params
}

fn capabilities_from(response: &Value) -> Capabilities {
    let capabilities = response.get("capabilities").unwrap_or(&Value::Null);
    let encoding =
        PositionEncoding::from_server(capabilities.get("positionEncoding").and_then(Value::as_str));
    let save = capabilities
        .get("textDocumentSync")
        .and_then(|sync| sync.get("save"))
        .map(|save| save.as_bool().unwrap_or(true))
        .unwrap_or(false);
    let provider = |name: &str| {
        capabilities
            .get(name)
            .is_some_and(|value| !value.is_null() && value != &Value::Bool(false))
    };
    let rename_provider = capabilities.get("renameProvider");
    let rename_prepare = rename_provider
        .and_then(Value::as_object)
        .and_then(|object| object.get("prepareProvider"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Capabilities {
        encoding,
        save,
        hover: provider("hoverProvider"),
        definition: provider("definitionProvider"),
        document_symbols: provider("documentSymbolProvider"),
        references: provider("referencesProvider"),
        folding_ranges: provider("foldingRangeProvider"),
        completion: provider("completionProvider"),
        rename: provider("renameProvider"),
        rename_prepare,
        formatting: provider("documentFormattingProvider"),
        range_formatting: provider("documentRangeFormattingProvider"),
        code_actions: provider("codeActionProvider"),
        signature_help: provider("signatureHelpProvider"),
        inlay_hints: provider("inlayHintProvider"),
        semantic_tokens: provider("semanticTokensProvider"),
        workspace_symbols: provider("workspaceSymbolProvider"),
        document_links: provider("documentLinkProvider"),
    }
}

fn sync_kind_from(response: &Value) -> SyncKind {
    let Some(sync) = response
        .get("capabilities")
        .and_then(|capabilities| capabilities.get("textDocumentSync"))
    else {
        return SyncKind::None;
    };
    let change = match sync {
        Value::Number(number) => number.as_u64().unwrap_or(0),
        Value::Object(object) => object.get("change").and_then(Value::as_u64).unwrap_or(0),
        _ => 0,
    };
    match change {
        1 => SyncKind::Full,
        2 => SyncKind::Incremental,
        _ => SyncKind::None,
    }
}

pub(crate) const SYNC_IDLE_DEBOUNCE: Duration = Duration::from_millis(250);

fn apply_update(
    opened: &mut HashMap<String, (String, u64)>,
    client: &Client,
    sync: SyncKind,
    uri: String,
    language: String,
    text: String,
    version: u64,
) {
    if sync == SyncKind::None {
        return;
    }
    match opened.get(&uri) {
        None => {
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
            opened.insert(uri, (language, version));
        }
        Some((current, _)) if current != &language => {
            let _ = client.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            );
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
            opened.insert(uri, (language, version));
        }
        Some((_, current_version)) if *current_version >= version => {}
        Some(_) => {
            let _ = client.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": [ { "text": text } ]
                }),
            );
            opened.insert(uri, (language, version));
        }
    }
}

fn apply_message(
    opened: &mut HashMap<String, (String, u64)>,
    client: &Client,
    sync: SyncKind,
    save: bool,
    message: SyncMessage,
) {
    match message {
        SyncMessage::Update {
            uri,
            language,
            text,
            version,
        } => apply_update(opened, client, sync, uri, language, text, version),
        SyncMessage::Close { uri } => {
            if opened.remove(&uri).is_some() {
                let _ = client.notify(
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": uri } }),
                );
            }
        }
        SyncMessage::Save { uri, text } => {
            if save {
                let _ = client.notify(
                    "textDocument/didSave",
                    json!({
                        "textDocument": { "uri": uri },
                        "text": text
                    }),
                );
            }
        }
    }
}

fn process_batch(
    opened: &mut HashMap<String, (String, u64)>,
    client: &Client,
    sync: SyncKind,
    save: bool,
    batch: Vec<SyncMessage>,
) {
    let mut pending: HashMap<String, SyncMessage> = HashMap::new();
    for message in batch {
        match message {
            SyncMessage::Update { ref uri, .. } => {
                pending.insert(uri.clone(), message);
            }
            SyncMessage::Close { ref uri } | SyncMessage::Save { ref uri, .. } => {
                if let Some(update) = pending.remove(uri) {
                    apply_message(opened, client, sync, save, update);
                }
                apply_message(opened, client, sync, save, message);
            }
        }
    }
    for (_, update) in pending {
        apply_message(opened, client, sync, save, update);
    }
}

/// Document lifecycle for one server. Updates are full-text even when the
/// server advertises incremental sync: the spec permits a change without a
/// range, so correctness does not depend on computing edit ranges twice.
///
/// Opening a document is sent immediately; changes wait until no further
/// changes arrive for `idle`, then coalesce to the latest version per URI.
fn sync_worker(
    client: Client,
    rx: crossbeam_channel::Receiver<SyncMessage>,
    sync: SyncKind,
    save: bool,
    idle: Duration,
) {
    let mut opened: HashMap<String, (String, u64)> = HashMap::new();
    loop {
        let Ok(first) = rx.recv() else { return };
        let wait_for_idle = match &first {
            SyncMessage::Update { uri, .. } => opened.contains_key(uri),
            SyncMessage::Close { .. } | SyncMessage::Save { .. } => false,
        };
        if !wait_for_idle {
            apply_message(&mut opened, &client, sync, save, first);
            continue;
        }
        let mut batch = vec![first];
        let mut deadline = std::time::Instant::now() + idle;
        loop {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            match rx.recv_timeout(deadline - now) {
                Ok(message) => {
                    let flush = matches!(
                        message,
                        SyncMessage::Save { .. } | SyncMessage::Close { .. }
                    );
                    batch.push(message);
                    if flush {
                        break;
                    }
                    deadline = std::time::Instant::now() + idle;
                }
                Err(_) => break,
            }
        }
        process_batch(&mut opened, &client, sync, save, batch);
    }
}

/// Parse one `textDocument/publishDiagnostics` notification into zako facts.
pub fn parse_diagnostics(
    params: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
    source: &str,
) -> Vec<Diagnostic> {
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
            start: char_at(buffer, start_line, start_column, encoding),
            end: char_at(buffer, end_line, end_column, encoding),
            severity: item["severity"].as_u64().unwrap_or(1).clamp(1, 4) as u8,
            message: item["message"].as_str().unwrap_or_default().to_string(),
            source: Some(source.to_string()),
            code: item.get("code").and_then(|code| match code {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            }),
        });
    }
    diagnostics
}

/// Apply one notification to the editor. Diagnostics from the same source are
/// replaced; other sources are preserved so several servers can coexist.
pub fn apply_diagnostics(
    editor: &mut Editor,
    params: &Value,
    encoding: PositionEncoding,
    source: &str,
) {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return;
    };
    let Some(path) = uri_to_path(uri) else {
        editor.chrome.echo = Some(format!("LSP: ignored diagnostics for unreadable URI {uri}"));
        return;
    };
    let Some(id) = find_buffer_for_file(editor, &path) else {
        let ignored = params
            .get("diagnostics")
            .and_then(Value::as_array)
            .map(|diagnostics| diagnostics.len())
            .unwrap_or(0);
        if ignored > 0 {
            editor.chrome.echo = Some(format!(
                "LSP: ignored {ignored} diagnostic(s) for {} (no buffer)",
                path.display()
            ));
        }
        return;
    };
    let Some(buffer) = editor.buffer(id).ok() else {
        return;
    };
    if let Some(version) = params.get("version").and_then(Value::as_u64)
        && version < buffer.source_version
    {
        return;
    }
    let incoming = parse_diagnostics(params, buffer, encoding, source);
    let buffer = match editor.buffer_mut(id) {
        Ok(buffer) => buffer,
        Err(_) => return,
    };
    buffer
        .diagnostics
        .retain(|diagnostic| diagnostic.source.as_deref() != Some(source));
    buffer.diagnostics.extend(incoming);
    buffer
        .diagnostics
        .sort_by_key(|diagnostic| diagnostic.start);
}

fn position_pair(range: &Value, key: &str) -> Option<(u64, u64)> {
    let position = range.get(key)?;
    Some((
        position.get("line")?.as_u64()?,
        position.get("character")?.as_u64()?,
    ))
}

pub fn path_to_uri(path: &Path) -> String {
    let path = strip_verbatim(path.to_path_buf());
    let text = path.to_string_lossy().replace('\\', "/");
    // Windows "D:/x" needs `file:///D:/x`; a POSIX "/home/x" needs `file:///home/x`.
    let mut uri = if text.starts_with('/') {
        String::from("file://")
    } else {
        String::from("file:///")
    };
    for &byte in text.as_bytes() {
        if uri_path_byte(byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Bytes allowed verbatim in the path of a `file:` URI (RFC 3986 unreserved
/// plus the path/trailing punctuation that keeps drive letters and paths
/// readable).
fn uri_path_byte(byte: u8) -> bool {
    matches!(
        byte,
        b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'/'
            | b':'
            | b'@'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
    )
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // Skip an authority component (`file://host/path`) so the leading slash of
    // the path is the one we strip below.
    let rest = match rest.find('/') {
        Some(0) => rest,
        Some(index) => &rest[index..],
        None => return None,
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let mut iter = rest.bytes();
    while let Some(byte) = iter.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let high = iter.next().and_then(hex_value);
        let low = iter.next().and_then(hex_value);
        match (high, low) {
            (Some(high), Some(low)) => bytes.push(high << 4 | low),
            _ => return None,
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.is_empty() || decoded.contains('\0') {
        return None;
    }
    // `/D:/...` (from `file:///D:/...`) drops the leading slash; `/home/...` keeps it.
    let decoded = if decoded.len() > 2
        && decoded.as_bytes()[0] == b'/'
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        decoded[1..].to_string()
    } else {
        decoded
    };
    Some(PathBuf::from(
        decoded.replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

/// Resolve `path` against an already canonical `root`, normalizing it and
/// requiring the result to stay inside the workspace. A missing file resolves
/// through its canonical parent so callers can address paths that do not exist
/// yet. Invalid, relative and non-normal input is rejected instead of being
/// turned into a bogus buffer.
pub(crate) fn resolve_in_workspace(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') || !path.is_absolute() {
        return Err(format!("invalid path: {}", path.display()));
    }
    let resolved = match canonical_path(path) {
        Ok(path) => path,
        Err(_) => {
            let parent = path
                .parent()
                .ok_or_else(|| format!("invalid path: {}", path.display()))?;
            let name = path
                .file_name()
                .ok_or_else(|| format!("invalid path: {}", path.display()))?;
            canonical_path(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?
                .join(name)
        }
    };
    if !resolved.starts_with(root) {
        return Err(format!("path is outside the workspace: {}", path.display()));
    }
    Ok(resolved)
}

pub(crate) fn canonical_path(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(strip_verbatim)
}

pub(crate) fn find_buffer_for_file(editor: &Editor, path: &Path) -> Option<BufferId> {
    editor
        .buffers()
        .find(|(_, buffer)| {
            buffer.visibility == BufferVisibility::Shared
                && buffer
                    .file
                    .as_deref()
                    .is_some_and(|file| same_file(file, path))
        })
        .map(|(id, _)| id)
}

pub(crate) fn same_file(first: &Path, second: &Path) -> bool {
    first == second
        || canonical_path(first)
            .ok()
            .is_some_and(|first| first == second)
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
        }
    }
    path
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// LSP position for a char index, using the negotiated encoding.
pub fn position_of(buffer: &Buffer, pos: SourcePos, encoding: PositionEncoding) -> Value {
    let rope = Rope::from_str(&buffer.source_text());
    let pos = pos.min(SourcePos::new(rope.len_chars()));
    let line = rope.char_to_line(pos.get());
    let line_start = rope.line_to_char(line);
    let offset = pos.get() - line_start;
    let line_text = rope.line(line);
    let character = match encoding {
        PositionEncoding::Utf8 => rope.char_to_byte(pos.get()) - rope.char_to_byte(line_start),
        PositionEncoding::Utf16 => line_text.chars().take(offset).map(char::len_utf16).sum(),
        PositionEncoding::Utf32 => offset,
    };
    json!({ "line": line, "character": character })
}

/// Char index for an LSP position, rejecting positions that are outside the
/// line or split a UTF-8/UTF-16 code point.
pub fn char_at_checked(
    buffer: &Buffer,
    line: u64,
    character: u64,
    encoding: PositionEncoding,
) -> Option<SourcePos> {
    let rope = Rope::from_str(&buffer.source_text());
    let line = line as usize;
    if line >= rope.len_lines() {
        return None;
    }
    let line_start = rope.line_to_char(line);
    let text = rope.line(line).to_string();
    let target = character as usize;
    let mut units = 0;
    let mut chars = 0;
    for character in text.chars() {
        if units >= target {
            break;
        }
        let width = match encoding {
            PositionEncoding::Utf8 => character.len_utf8(),
            PositionEncoding::Utf16 => character.len_utf16(),
            PositionEncoding::Utf32 => 1,
        };
        if units + width > target {
            return None;
        }
        units += width;
        chars += 1;
    }
    (units == target).then_some(SourcePos::new((line_start + chars).min(rope.len_chars())))
}

/// Char index for an LSP position, using the negotiated encoding.
pub fn char_at(
    buffer: &Buffer,
    line: u64,
    character: u64,
    encoding: PositionEncoding,
) -> SourcePos {
    let rope = Rope::from_str(&buffer.source_text());
    let line = (line as usize).min(rope.len_lines().saturating_sub(1));
    let line_start = rope.line_to_char(line);
    let text = rope.line(line).to_string();
    let target = character as usize;
    let mut units = 0;
    let mut chars = 0;
    for character in text.chars() {
        if units >= target {
            break;
        }
        let width = match encoding {
            PositionEncoding::Utf8 => character.len_utf8(),
            PositionEncoding::Utf16 => character.len_utf16(),
            PositionEncoding::Utf32 => 1,
        };
        if units + width > target {
            break;
        }
        units += width;
        chars += 1;
    }
    SourcePos::new((line_start + chars).min(rope.len_chars()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> Buffer {
        Buffer::from_text("t", text)
    }

    #[test]
    fn diagnoses_land_on_the_matching_buffer() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/x.scm");
        let id = editor.create_buffer("x.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\ndef\n").unwrap();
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
                    "message": "boom",
                    "source": "fake"
                }]
            }),
            PositionEncoding::Utf8,
            "fake",
        );

        let diagnostics = &editor.buffer(id).unwrap().diagnostics;
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            (diagnostics[0].start, diagnostics[0].end),
            (SourcePos::new(5), SourcePos::new(6))
        );
        assert_eq!(diagnostics[0].severity, 1);
        assert_eq!(diagnostics[0].message, "boom");
        assert_eq!(diagnostics[0].source.as_deref(), Some("fake"));
    }

    #[test]
    fn private_buffers_are_not_diagnostic_targets() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/private-diagnostics.scm");
        let private = editor.create_client_buffer(zako_core::ClientId(1), " *client-1*");
        {
            let buffer = editor.buffer_mut(private).unwrap();
            buffer.set_text("secret\n").unwrap();
            buffer.file = Some(path.clone());
        }
        let shared = editor.create_buffer("private-diagnostics.scm");
        {
            let buffer = editor.buffer_mut(shared).unwrap();
            buffer.set_text("shared\n").unwrap();
            buffer.file = Some(path.clone());
        }

        apply_diagnostics(
            &mut editor,
            &json!({
                "uri": path_to_uri(&path),
                "diagnostics": [{
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 1 }
                    },
                    "message": "shared error"
                }]
            }),
            PositionEncoding::Utf8,
            "fake",
        );

        assert_eq!(editor.buffer(shared).unwrap().diagnostics.len(), 1);
        assert!(editor.buffer(private).unwrap().diagnostics.is_empty());
    }

    #[test]
    fn diagnostics_for_unknown_files_report_the_drop() {
        let mut editor = Editor::new((80, 24));
        apply_diagnostics(
            &mut editor,
            &json!({
                "uri": "file:///D:/tmp/closed.scm",
                "diagnostics": [{
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 1 }
                    },
                    "message": "x"
                }]
            }),
            PositionEncoding::Utf8,
            "fake",
        );
        let echo = editor.chrome.echo.clone().expect("echo");
        assert!(echo.contains("closed.scm"), "{echo}");
        assert!(echo.contains("no buffer"), "{echo}");
    }

    #[test]
    fn diagnostics_from_two_sources_are_merged() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/merge.scm");
        let id = editor.create_buffer("merge.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\n").unwrap();
            buffer.file = Some(path.clone());
        }
        let notification = |message: &str| {
            json!({
                "uri": path_to_uri(&path),
                "diagnostics": [{
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 1 }
                    },
                    "message": message
                }]
            })
        };
        apply_diagnostics(&mut editor, &notification("a"), PositionEncoding::Utf8, "a");
        apply_diagnostics(&mut editor, &notification("b"), PositionEncoding::Utf8, "b");
        assert_eq!(editor.buffer(id).unwrap().diagnostics.len(), 2);

        apply_diagnostics(
            &mut editor,
            &notification("b2"),
            PositionEncoding::Utf8,
            "b",
        );
        let diagnostics = &editor.buffer(id).unwrap().diagnostics;
        assert_eq!(diagnostics.len(), 2);
        assert!(diagnostics.iter().any(|d| d.message == "b2"));
    }

    #[test]
    fn stale_diagnostics_are_dropped() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/y.scm");
        let id = editor.create_buffer("y.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\n").unwrap();
            buffer.file = Some(path.clone());
            buffer.version = 3;
            buffer.source_version = 3;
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

        apply_diagnostics(
            &mut editor,
            &notification(2, "stale"),
            PositionEncoding::Utf8,
            "x",
        );
        assert!(editor.buffer(id).unwrap().diagnostics.is_empty());

        apply_diagnostics(
            &mut editor,
            &notification(3, "fresh"),
            PositionEncoding::Utf8,
            "x",
        );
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

    #[cfg(windows)]
    #[test]
    fn uri_strips_windows_verbatim_prefix() {
        let path = PathBuf::from(r"\\?\D:\project dir\scm.scm");
        assert_eq!(path_to_uri(&path), "file:///D:/project%20dir/scm.scm");
    }

    #[test]
    fn uri_round_trips_cjk_and_reserved_characters() {
        let path = PathBuf::from("D:/项目/你 的 file#1.scm");
        let uri = path_to_uri(&path);
        assert_eq!(
            uri,
            "file:///D:/%E9%A1%B9%E7%9B%AE/%E4%BD%A0%20%E7%9A%84%20file%231.scm"
        );
        assert_eq!(uri_to_path(&uri).expect("path"), path);
        assert_eq!(
            uri_to_path("file:///D:/%E9%A1%B9%E7%9B%AE/%E4%BD%A0.scm").expect("path"),
            PathBuf::from("D:/项目/你.scm")
        );
    }

    #[test]
    fn uri_decodes_percent_escapes_exactly_once() {
        assert_eq!(
            uri_to_path("file:///tmp/%2520").expect("path"),
            PathBuf::from("/tmp/%20")
        );
        assert_eq!(
            uri_to_path("file:///tmp/%e4%bd%a0").expect("path"),
            PathBuf::from("/tmp/你")
        );
        assert_eq!(
            uri_to_path("file://host/home/你/x").expect("path"),
            PathBuf::from("/home/你/x")
        );
    }

    #[test]
    fn posix_paths_keep_the_root() {
        let path = PathBuf::from("/home/你/x");
        let uri = path_to_uri(&path);
        assert_eq!(uri, "file:///home/%E4%BD%A0/x");
        assert_eq!(uri_to_path(&uri).expect("path"), path);
    }

    #[test]
    fn uri_with_an_encoded_nul_is_rejected() {
        assert!(uri_to_path("file:///tmp/nul%00name.txt").is_none());
        assert_eq!(
            uri_to_path("file:///tmp/plain.txt").expect("path"),
            PathBuf::from("/tmp/plain.txt")
        );
    }

    #[test]
    fn workspace_paths_must_be_absolute_and_inside_the_root() {
        let base = std::env::temp_dir().join(format!("zako-ws-{}", std::process::id()));
        let root = base.join("root");
        std::fs::create_dir_all(&root).expect("workspace root");
        let root = canonical_path(&root).expect("canonical root");

        assert!(resolve_in_workspace(&root, Path::new("relative.txt")).is_err());
        assert!(resolve_in_workspace(&root, &root.join("new.txt")).is_ok());
        assert!(resolve_in_workspace(&root, &root.join("../escape.txt")).is_err());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn positions_follow_the_negotiated_encoding() {
        let buffer = buffer("你好👍x\nsecond\n");
        // `x` is at char 3.
        let utf8 = position_of(&buffer, SourcePos::new(3), PositionEncoding::Utf8);
        assert_eq!(utf8["character"], 10);
        let utf16 = position_of(&buffer, SourcePos::new(3), PositionEncoding::Utf16);
        assert_eq!(utf16["character"], 4);
        let utf32 = position_of(&buffer, SourcePos::new(3), PositionEncoding::Utf32);
        assert_eq!(utf32["character"], 3);

        assert_eq!(
            char_at(&buffer, 0, 10, PositionEncoding::Utf8),
            SourcePos::new(3)
        );
        assert_eq!(
            char_at(&buffer, 0, 4, PositionEncoding::Utf16),
            SourcePos::new(3)
        );
        assert_eq!(
            char_at(&buffer, 0, 3, PositionEncoding::Utf32),
            SourcePos::new(3)
        );
        assert_eq!(
            char_at(&buffer, 1, 0, PositionEncoding::Utf16),
            SourcePos::new(5)
        );
        assert_eq!(
            char_at_checked(&buffer, 0, 4, PositionEncoding::Utf16),
            Some(SourcePos::new(3))
        );
        assert_eq!(
            char_at_checked(&buffer, 0, 3, PositionEncoding::Utf16),
            None
        );
        assert_eq!(
            char_at_checked(&buffer, 9, 0, PositionEncoding::Utf16),
            None
        );
    }

    #[test]
    fn capabilities_are_read_from_initialize_result() {
        let response = json!({
            "capabilities": {
                "positionEncoding": "utf-8",
                "textDocumentSync": { "change": 2, "save": { "includeText": true } },
                "hoverProvider": true,
                "definitionProvider": { "workDoneProgress": true },
                "documentSymbolProvider": true,
                "foldingRangeProvider": { "workDoneProgress": true },
                "completionProvider": { "triggerCharacters": ["("] },
                "renameProvider": { "prepareProvider": false },
                "documentFormattingProvider": true,
                "documentRangeFormattingProvider": true,
                "codeActionProvider": { "codeActionKinds": ["quickfix"] },
                "signatureHelpProvider": { "triggerCharacters": ["("] },
                "inlayHintProvider": true,
                "semanticTokensProvider": { "legend": { "tokenTypes": [], "tokenModifiers": [] }, "full": true },
                "workspaceSymbolProvider": true,
                "documentLinkProvider": {}
            }
        });
        let capabilities = capabilities_from(&response);
        assert_eq!(capabilities.encoding, PositionEncoding::Utf8);
        assert!(capabilities.save);
        assert!(capabilities.hover);
        assert!(capabilities.definition);
        assert!(!capabilities.references);
        assert!(capabilities.document_symbols);
        assert!(capabilities.folding_ranges);
        assert!(capabilities.completion);
        assert!(capabilities.rename);
        assert!(!capabilities.rename_prepare);
        assert!(capabilities.formatting);
        assert!(capabilities.range_formatting);
        assert!(capabilities.code_actions);
        assert!(capabilities.signature_help);
        assert!(capabilities.inlay_hints);
        assert!(capabilities.semantic_tokens);
        assert!(capabilities.workspace_symbols);
        assert!(capabilities.document_links);
        assert_eq!(sync_kind_from(&response), SyncKind::Incremental);
    }

    #[test]
    fn common_methods_report_unsupported_and_unknown_methods_escape() {
        let capabilities = capabilities_from(&json!({ "capabilities": {} }));
        for method in [
            "textDocument/completion",
            "textDocument/rename",
            "textDocument/prepareRename",
            "textDocument/formatting",
            "textDocument/rangeFormatting",
            "textDocument/codeAction",
            "textDocument/signatureHelp",
            "textDocument/inlayHint",
            "textDocument/semanticTokens/full",
            "textDocument/semanticTokens/range",
            "workspace/symbol",
            "textDocument/documentLink",
        ] {
            assert!(!capabilities.supports(method), "{method}");
        }
        assert!(capabilities.supports("custom/method"));
    }

    #[test]
    fn initialize_params_declare_client_capabilities() {
        let spec = ServerSpec::new("test", "server");
        let root = std::env::temp_dir();
        let params = initialize_params(&spec, &root);
        let caps = &params["capabilities"];
        let text = &caps["textDocument"];
        for name in [
            "hover",
            "declaration",
            "definition",
            "typeDefinition",
            "implementation",
            "completion",
            "signatureHelp",
            "rename",
            "documentFormatting",
            "documentRangeFormatting",
            "codeAction",
            "documentSymbol",
            "references",
            "documentLink",
            "foldingRange",
            "semanticTokens",
            "inlayHint",
        ] {
            assert!(text.get(name).is_some(), "missing textDocument.{name}");
        }
        assert_eq!(
            text["completion"]["completionItem"]["snippetSupport"],
            json!(false)
        );
        assert_eq!(
            text["semanticTokens"]["requests"]["full"]["delta"],
            json!(false)
        );
        assert_eq!(
            caps["workspace"]["workspaceEdit"]["documentChanges"],
            json!(true)
        );
        assert!(caps["workspace"]["symbol"].is_object());
    }

    #[test]
    fn sync_worker_sends_open_change_save_and_close() {
        use crate::session::SyncMessage;
        use std::io::pipe;
        use zako_lsp::Client;
        use zako_lsp::jsonrpc::read_message;

        let (client_read, _server_write) = pipe().expect("pipe");
        let (server_read, client_write) = pipe().expect("pipe");
        let client = Client::from_io(Box::new(client_read), Box::new(client_write));
        let (tx, rx) = unbounded();
        let worker_client = client.clone();
        std::thread::spawn(move || {
            sync_worker(
                worker_client,
                rx,
                SyncKind::Full,
                true,
                Duration::from_millis(30),
            )
        });

        tx.send(SyncMessage::Update {
            uri: "file:///a.scm".to_string(),
            language: "scheme".to_string(),
            text: "(a)".to_string(),
            version: 1,
        })
        .unwrap();
        tx.send(SyncMessage::Update {
            uri: "file:///a.scm".to_string(),
            language: "scheme".to_string(),
            text: "(b)".to_string(),
            version: 2,
        })
        .unwrap();
        tx.send(SyncMessage::Save {
            uri: "file:///a.scm".to_string(),
            text: "(b)".to_string(),
        })
        .unwrap();
        tx.send(SyncMessage::Close {
            uri: "file:///a.scm".to_string(),
        })
        .unwrap();

        let mut server_read = std::io::BufReader::new(server_read);
        let messages: Vec<Value> = (0..4)
            .map(|_| read_message(&mut server_read).unwrap().unwrap())
            .collect();
        let methods: Vec<&str> = messages
            .iter()
            .map(|message| message["method"].as_str().unwrap())
            .collect();
        assert_eq!(
            methods,
            [
                "textDocument/didOpen",
                "textDocument/didChange",
                "textDocument/didSave",
                "textDocument/didClose"
            ]
        );
        assert_eq!(
            messages[0]["params"]["textDocument"]["languageId"],
            "scheme"
        );
        assert_eq!(
            messages[3]["params"]["textDocument"]["uri"],
            "file:///a.scm"
        );

        drop(tx);
        drop(client);
    }

    #[test]
    fn sync_worker_debounces_changes_and_coalesces_to_latest_version() {
        use crate::session::SyncMessage;
        use std::io::pipe;
        use std::time::Instant;
        use zako_lsp::Client;
        use zako_lsp::jsonrpc::read_message;

        let (client_read, _server_write) = pipe().expect("pipe");
        let (server_read, client_write) = pipe().expect("pipe");
        let client = Client::from_io(Box::new(client_read), Box::new(client_write));
        let (tx, rx) = unbounded();
        let worker_client = client.clone();
        std::thread::spawn(move || {
            sync_worker(
                worker_client,
                rx,
                SyncKind::Full,
                false,
                Duration::from_millis(40),
            )
        });

        tx.send(SyncMessage::Update {
            uri: "file:///a.scm".to_string(),
            language: "scheme".to_string(),
            text: "(a)".to_string(),
            version: 1,
        })
        .unwrap();
        let mut server_read = std::io::BufReader::new(server_read);
        let opened = read_message(&mut server_read).unwrap().unwrap();
        assert_eq!(opened["method"], "textDocument/didOpen");

        let sent = Instant::now();
        tx.send(SyncMessage::Update {
            uri: "file:///a.scm".to_string(),
            language: "scheme".to_string(),
            text: "(b)".to_string(),
            version: 2,
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(10));
        tx.send(SyncMessage::Update {
            uri: "file:///a.scm".to_string(),
            language: "scheme".to_string(),
            text: "(c)".to_string(),
            version: 3,
        })
        .unwrap();

        let changed = read_message(&mut server_read).unwrap().unwrap();
        assert!(
            sent.elapsed() >= Duration::from_millis(35),
            "didChange arrived before the idle window: {:?}",
            sent.elapsed()
        );
        assert_eq!(changed["method"], "textDocument/didChange");
        assert_eq!(changed["params"]["textDocument"]["version"], 3);
        assert_eq!(changed["params"]["contentChanges"][0]["text"], "(c)");

        drop(tx);
        drop(client);
    }

    #[test]
    fn diagnostics_survive_a_display_only_version_bump() {
        let mut editor = Editor::new((80, 24));
        let path = PathBuf::from("D:/tmp/vdiag.scm");
        let id = editor.create_buffer("vdiag.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("abc\n").unwrap();
            buffer.file = Some(path.clone());
            buffer.version = 9;
            buffer.source_version = 2;
        }

        apply_diagnostics(
            &mut editor,
            &json!({
                "uri": path_to_uri(&path),
                "version": 2,
                "diagnostics": [{
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 1 }
                    },
                    "message": "after a hint refresh"
                }]
            }),
            PositionEncoding::Utf8,
            "x",
        );

        assert_eq!(
            editor.buffer(id).unwrap().diagnostics.len(),
            1,
            "a diagnostics version matching source_version must not be dropped"
        );
    }
}
