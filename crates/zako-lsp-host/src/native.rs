//! Language-server primitives. Scheme owns the commands; these natives own the
//! session registry, document sync and the JSON conversion. Nothing here blocks
//! for longer than one request.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;
use zako_core::pos::{CharPos, CharRange};
use zako_core::{BufferId, BufferVisibility};
use zako_lang::fold::FoldRange;
use zako_lang::profile::ServerSpec;
use zako_lang::symbol::Symbol;
use zako_lisp::Runtime;
use zako_lisp::native::{buffer_id, core_err, err, i, n, prim, s, vector};
use zako_lisp::task::{DefinitionTarget, TaskResult, TaskValue};

use crate::extension::{LspState, SessionKey};
use crate::facts::{self, Fact};
use crate::session::{
    Session, canonical_path, find_buffer_for_file, path_to_uri, resolve_in_workspace, uri_to_path,
};
use crate::workspace_edit;

fn fact_steel(fact: Fact) -> SteelVal {
    match fact {
        Fact::Text(text) => s(text),
        Fact::Int(value) => i(value),
    }
}

fn fact_row(row: Vec<Fact>) -> SteelVal {
    vector(row.into_iter().map(fact_steel).collect())
}

fn facts_value(rows: Vec<Vec<Fact>>) -> SteelVal {
    vector(rows.into_iter().map(fact_row).collect())
}

fn facts_task(rows: Vec<Vec<Fact>>) -> TaskResult {
    TaskResult::Rows(
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|fact| match fact {
                        Fact::Text(text) => TaskValue::Text(text),
                        Fact::Int(value) => TaskValue::Int(value as i64),
                    })
                    .collect()
            })
            .collect(),
    )
}

fn completion_facts(
    rt: &Runtime,
    session: &Session,
    buffer: BufferId,
    position: usize,
    result: &Value,
) -> Result<Vec<Vec<Fact>>, String> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(buffer).map_err(|error| error.to_string())?;
    facts::completion(
        result,
        buffer,
        session.capabilities.encoding,
        CharPos::new(position),
    )
}

fn formatting_facts(
    rt: &Runtime,
    session: &Session,
    buffer: BufferId,
    method: &str,
    result: &Value,
) -> Result<Vec<Vec<Fact>>, String> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(buffer).map_err(|error| error.to_string())?;
    facts::formatting_edits(result, method, buffer, session.capabilities.encoding)
}

fn reference_facts(
    rt: &Runtime,
    session: &Session,
    result: &Value,
) -> Result<Vec<Vec<Fact>>, String> {
    let locations = facts::reference_locations(result, "textDocument/references")?;
    let editor = rt.editor.lock();
    let mut disk: HashMap<PathBuf, zako_core::Buffer> = HashMap::new();
    let mut rows = Vec::new();
    for location in locations {
        let Some(path) = workspace_target(session, &location.uri) else {
            continue;
        };
        let range = if let Some(id) = find_buffer_for_file(&editor, &path) {
            let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
            facts::display_range_for_positions(
                buffer,
                session.capabilities.encoding,
                location.start,
                location.end,
            )
        } else {
            if !disk.contains_key(&path) {
                let Ok(file) = zako_core::encoding::read_file(&path) else {
                    continue;
                };
                disk.insert(
                    path.clone(),
                    zako_core::Buffer::from_text("reference-target", &file.text),
                );
            }
            facts::display_range_for_positions(
                &disk[&path],
                session.capabilities.encoding,
                location.start,
                location.end,
            )
        };
        let Some(range) = range else {
            continue;
        };
        rows.push(vec![
            Fact::Text(path.to_string_lossy().into_owned()),
            Fact::Int(range.start.get() as isize),
            Fact::Int(range.end.get() as isize),
        ]);
    }
    Ok(rows)
}

fn formatting_params(
    rt: &Runtime,
    session: &Session,
    buffer: BufferId,
    range: Option<(usize, usize)>,
) -> Result<Value, SteelErr> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(buffer).map_err(core_err)?;
    let path = buffer
        .file
        .as_deref()
        .ok_or_else(|| err("buffer has no file"))?;
    let mut params = json!({
        "textDocument": { "uri": path_to_uri(path) },
        "options": {
            "tabSize": editor.options.tab_width,
            "insertSpaces": editor.options.insert_spaces,
        },
    });
    if let Some((start, end)) = range {
        if start > end {
            return Err(err(format!(
                "format range starts after it ends: {start}..{end}"
            )));
        }
        let start = buffer
            .source_of_display(CharPos::new(start))
            .ok_or_else(|| err("range is not in real text"))?;
        let end = buffer
            .source_of_display(CharPos::new(end))
            .ok_or_else(|| err("range is not in real text"))?;
        params["range"] = json!({
            "start": session.position_of(buffer, start),
            "end": session.position_of(buffer, end),
        });
    }
    Ok(params)
}

fn visible_buffer(rt: &Runtime, value: i64) -> Result<BufferId, SteelErr> {
    let buffer = buffer_id(value).map_err(|_| err("no such buffer"))?;
    let shared = rt
        .editor
        .lock()
        .buffer(buffer)
        .map(|buffer| buffer.visibility == BufferVisibility::Shared)
        .unwrap_or(false);
    if !shared || !rt.buffer_visible_to_current(buffer) {
        return Err(err("no such buffer"));
    }
    Ok(buffer)
}

/// Params shared by position-based requests.
fn document_params(
    rt: &Runtime,
    session: &Session,
    buffer: BufferId,
    position: CharPos,
) -> Result<Value, SteelErr> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(buffer).map_err(core_err)?;
    let path = buffer
        .file
        .as_deref()
        .ok_or_else(|| err("buffer has no file"))?;
    let position = buffer
        .source_of_display(position)
        .ok_or_else(|| err("point is not in real text"))?;
    Ok(json!({
        "textDocument": { "uri": path_to_uri(path) },
        "position": session.position_of(buffer, position),
    }))
}

/// Params for requests that only need the document URI.
fn document_uri_params(rt: &Runtime, buffer: BufferId) -> Result<Value, SteelErr> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(buffer).map_err(core_err)?;
    let path = buffer
        .file
        .as_deref()
        .ok_or_else(|| err("buffer has no file"))?;
    Ok(json!({ "textDocument": { "uri": path_to_uri(path) } }))
}

fn folding_ranges(result: &Value, line_count: usize) -> Result<Vec<FoldRange>, SteelErr> {
    let items = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err(err("textDocument/foldingRange result is not an array")),
    };
    let line_count = line_count.max(1) as u64;
    Ok(items
        .iter()
        .filter_map(|item| {
            let start_line = item.get("startLine")?.as_u64()?;
            if start_line >= line_count {
                return None;
            }
            let end_line = item.get("endLine")?.as_u64()?.min(line_count - 1);
            (end_line > start_line).then(|| FoldRange {
                start_line: start_line as usize,
                end_line: end_line as usize,
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("region")
                    .to_string(),
            })
        })
        .collect())
}

fn lsp_range(value: &Value, session: &Session, buffer: &zako_core::Buffer) -> Option<CharRange> {
    let start = value.get("start")?;
    let end = value.get("end")?;
    let start = session.char_at(
        buffer,
        start.get("line")?.as_u64()?,
        start.get("character")?.as_u64()?,
    );
    let end = session.char_at(
        buffer,
        end.get("line")?.as_u64()?,
        end.get("character")?.as_u64()?,
    );
    let start = buffer.display_of_source_clamped(start);
    let end = buffer.display_of_source_clamped(end);
    (start <= end).then_some(CharRange::new(start, end))
}

fn symbol_kind(kind: Option<u64>) -> String {
    let name = match kind {
        Some(1) => "file",
        Some(2) => "module",
        Some(3) => "namespace",
        Some(4) => "package",
        Some(5) => "class",
        Some(6) => "method",
        Some(7) => "property",
        Some(8) => "field",
        Some(9) => "constructor",
        Some(10) => "enum",
        Some(11) => "interface",
        Some(12) => "function",
        Some(13) => "variable",
        Some(14) => "constant",
        Some(15) => "string",
        Some(16) => "number",
        Some(17) => "boolean",
        Some(18) => "array",
        Some(19) => "object",
        Some(20) => "key",
        Some(21) => "null",
        Some(22) => "enumMember",
        Some(23) => "struct",
        Some(24) => "event",
        Some(25) => "operator",
        Some(26) => "typeParameter",
        _ => "symbol",
    };
    name.to_string()
}

fn collect_symbol(
    item: &Value,
    session: &Session,
    buffer: &zako_core::Buffer,
    symbols: &mut Vec<Symbol>,
) {
    let Some(name) = item.get("name").and_then(Value::as_str) else {
        return;
    };
    let range_value = item.get("range").or_else(|| {
        item.get("location")
            .and_then(|location| location.get("range"))
    });
    let Some(range) = range_value.and_then(|value| lsp_range(value, session, buffer)) else {
        return;
    };
    let selection = item
        .get("selectionRange")
        .and_then(|value| lsp_range(value, session, buffer));
    symbols.push(Symbol {
        name: name.to_string(),
        kind: symbol_kind(item.get("kind").and_then(Value::as_u64)),
        range,
        selection,
    });
    if let Some(children) = item.get("children").and_then(Value::as_array) {
        for child in children {
            collect_symbol(child, session, buffer, symbols);
        }
    }
}

fn lsp_symbols(
    result: &Value,
    session: &Session,
    buffer: &zako_core::Buffer,
) -> Result<Vec<Symbol>, SteelErr> {
    let items = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err(err("textDocument/documentSymbol result is not an array")),
    };
    let mut symbols = Vec::new();
    for item in items {
        collect_symbol(item, session, buffer, &mut symbols);
    }
    Ok(symbols)
}

fn symbol_row(symbol: &Symbol) -> SteelVal {
    let (selection_start, selection_end) = match symbol.selection {
        Some(range) => (n(range.start.get()), n(range.end.get())),
        None => (i(-1), i(-1)),
    };
    vector(vec![
        s(symbol.name.clone()),
        s(symbol.kind.clone()),
        n(symbol.range.start.get()),
        n(symbol.range.end.get()),
        selection_start,
        selection_end,
    ])
}

/// The editor's workspace is the directory zako was started in. Inside a git
/// checkout it is the nearest ancestor containing `.git`, which may be a file
/// for worktrees and submodules.
pub(crate) fn workspace_root(cwd: &Path) -> PathBuf {
    let mut dir = cwd;
    loop {
        if dir.join(".git").exists() {
            return dir.to_path_buf();
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => return cwd.to_path_buf(),
        }
    }
}

pub(crate) fn fallback_server(lsp_language_id: &str) -> ServerSpec {
    let command =
        std::env::var("ZAKO_LSP_COMMAND").unwrap_or_else(|_| "steel-language-server".to_string());
    let args: Vec<String> = std::env::var("ZAKO_LSP_ARGS")
        .map(|args| args.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    let mut spec = ServerSpec::new("default", command);
    spec.args = args;
    spec.language_id = Some(lsp_language_id.to_string());
    spec
}

pub(crate) fn register(engine: &mut Engine, rt: Arc<Runtime>, state: Arc<LspState>) {
    let start_state = state.clone();
    prim(engine, &rt, "%lsp-start", move |rt| {
        let state = start_state.clone();
        move |buffer: i64| -> Result<String, SteelErr> {
            let id = visible_buffer(&rt, buffer)?;
            let (profile, globals) = {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id).map_err(core_err)?;
                if buffer.file.is_none() {
                    return Err(err("buffer has no file"));
                }
                let profile = rt
                    .profile_for_buffer(buffer)
                    .ok_or_else(|| err("no language profile for this buffer"))?;
                (profile, rt.globals())
            };
            let root = workspace_root(&rt.cwd);

            let mut specs = profile.servers.clone();
            if specs.is_empty() {
                specs.push(fallback_server(&profile.lsp_language_id));
            }

            let mut started = Vec::new();
            let mut failures = Vec::new();
            for mut spec in specs {
                if spec.language_id.is_none() {
                    spec.language_id = Some(profile.lsp_language_id.clone());
                }
                let key: SessionKey = (spec.name.clone(), root.clone());
                state.mark_attempted(&key);
                state.wait_until_started(
                    &key,
                    std::time::Duration::from_millis(spec.timeout_ms.saturating_add(5000)),
                );
                if let Some(session) = state.session(&key) {
                    state.register(
                        id,
                        profile.id.clone(),
                        spec.language_id.clone().unwrap_or_default(),
                        session,
                    );
                    started.push(spec.name);
                    continue;
                }
                match Session::start(&spec, &root, &globals) {
                    Ok(session) => {
                        state.register(
                            id,
                            profile.id.clone(),
                            spec.language_id.clone().unwrap_or_default(),
                            Arc::new(session),
                        );
                        started.push(spec.name);
                    }
                    Err(error) => failures.push(format!("{}: {error}", spec.name)),
                }
            }

            let status = if failures.is_empty() && started.len() <= 1 {
                "running".to_string()
            } else if failures.is_empty() {
                format!("running: {}", started.join(", "))
            } else if started.is_empty() {
                format!("error: {}", failures.join("; "))
            } else {
                format!(
                    "running: {}; failed: {}",
                    started.join(", "),
                    failures.join("; ")
                )
            };
            state.set_status(status.clone());
            if started.is_empty() {
                Err(err(status))
            } else {
                Ok(status)
            }
        }
    });

    let stop_state = state.clone();
    prim(engine, &rt, "%lsp-stop", move |rt| {
        let state = stop_state.clone();
        move || -> String {
            state.stop_all();
            let mut editor = rt.editor.lock();
            for (_, buffer) in editor.buffers_mut() {
                if buffer.visibility == zako_core::BufferVisibility::Shared {
                    buffer.diagnostics.clear();
                }
            }
            "off".to_string()
        }
    });
    let status_state = state.clone();
    prim(engine, &rt, "%lsp-status", move |_rt| {
        let state = status_state.clone();
        move || -> String { state.status_text() }
    });
    let set_auto_start_state = state.clone();
    prim(engine, &rt, "%lsp-set-auto-start!", move |_rt| {
        let state = set_auto_start_state.clone();
        move |enabled: bool| -> bool {
            state.set_auto_start(enabled);
            state.auto_start_enabled()
        }
    });

    let hover_state = state.clone();
    prim(engine, &rt, "%lsp-hover", move |rt| {
        let state = hover_state.clone();
        move |buffer: i64, position: usize| -> Result<String, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let result = session.request("textDocument/hover", params).map_err(err)?;
            Ok(hover_text(&result).unwrap_or_default())
        }
    });

    let definition_state = state.clone();
    prim(engine, &rt, "%lsp-definition", move |rt| {
        let state = definition_state.clone();
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let result = session
                .request("textDocument/definition", params)
                .map_err(err)?;
            let Some(location) = first_location(&result) else {
                return Ok(vector(vec![]));
            };
            let Some(path) = workspace_target(&session, &location.0) else {
                return Ok(vector(vec![]));
            };
            let (start_line, start_column) = location.1;
            let (end_line, end_column) = location.2;

            let mut editor = rt.editor.lock();
            let buffer_id = match find_buffer_for_file(&editor, &path) {
                Some(id) => {
                    editor.focus_buffer(id).map_err(core_err)?;
                    id
                }
                None => editor.open_file(&path).map_err(core_err)?,
            };
            let buffer = editor.buffer(buffer_id).map_err(core_err)?;
            let start = session.char_at(buffer, start_line, start_column);
            let end = session.char_at(buffer, end_line, end_column);
            let start = buffer.display_of_source_clamped(start);
            let end = buffer.display_of_source_clamped(end);
            Ok(vector(vec![
                n(key_to_u64(buffer_id) as usize),
                n(start.get()),
                n(end.get()),
            ]))
        }
    });

    let completion_state = state.clone();
    prim(engine, &rt, "%lsp-completion", move |rt| {
        let state = completion_state.clone();
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.completion {
                return Err(err("server does not support textDocument/completion"));
            }
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let result = session
                .request("textDocument/completion", params)
                .map_err(err)?;
            let rows = completion_facts(&rt, &session, buffer, position, &result).map_err(err)?;
            Ok(facts_value(rows))
        }
    });

    let references_state = state.clone();
    prim(engine, &rt, "%lsp-references", move |rt| {
        let state = references_state.clone();
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.references {
                return Err(err("server does not support textDocument/references"));
            }
            let mut params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            params["context"] = json!({ "includeDeclaration": true });
            let result = session
                .request("textDocument/references", params)
                .map_err(err)?;
            let rows = reference_facts(&rt, &session, &result).map_err(err)?;
            Ok(facts_value(rows))
        }
    });

    let prepare_rename_state = state.clone();
    prim(engine, &rt, "%lsp-prepare-rename", move |rt| {
        let state = prepare_rename_state.clone();
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let buffer_id = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer_id)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.rename {
                return Ok(vector(vec![]));
            }
            let params = document_params(&rt, &session, buffer_id, CharPos::new(position))?;
            let Ok(result) = session.request("textDocument/prepareRename", params) else {
                return Ok(vector(vec![]));
            };
            let editor = rt.editor.lock();
            let buffer = editor.buffer(buffer_id).map_err(core_err)?;
            match facts::prepare_rename(&result, buffer, session.capabilities.encoding) {
                Some(row) => Ok(fact_row(row)),
                None => Ok(vector(vec![])),
            }
        }
    });

    let rename_state = state.clone();
    prim(engine, &rt, "%lsp-rename", move |rt| {
        let state = rename_state.clone();
        move |buffer: i64, position: usize, new_name: String| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.rename {
                return Err(err("server does not support textDocument/rename"));
            }
            let mut params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            params["newName"] = json!(new_name);
            let result = session
                .request("textDocument/rename", params)
                .map_err(err)?;
            if result.is_null() {
                return Ok(vector(vec![n(0), n(0)]));
            }
            let mut editor = rt.editor.lock();
            let summary = workspace_edit::apply_edit(
                &mut editor,
                session.capabilities.encoding,
                &session.root,
                &result,
            )
            .map_err(err)?;
            Ok(vector(vec![n(summary.files), n(summary.edits)]))
        }
    });

    let format_state = state.clone();
    prim(engine, &rt, "%lsp-format", move |rt| {
        let state = format_state.clone();
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.formatting {
                return Err(err("server does not support textDocument/formatting"));
            }
            let params = formatting_params(&rt, &session, buffer, None)?;
            let result = session
                .request("textDocument/formatting", params)
                .map_err(err)?;
            let rows = formatting_facts(&rt, &session, buffer, "textDocument/formatting", &result)
                .map_err(err)?;
            Ok(facts_value(rows))
        }
    });

    let format_range_state = state.clone();
    prim(engine, &rt, "%lsp-format-range", move |rt| {
        let state = format_range_state.clone();
        move |buffer: i64, start: usize, end: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.range_formatting {
                return Err(err("server does not support textDocument/rangeFormatting"));
            }
            let params = formatting_params(&rt, &session, buffer, Some((start, end)))?;
            let result = session
                .request("textDocument/rangeFormatting", params)
                .map_err(err)?;
            let rows = formatting_facts(
                &rt,
                &session,
                buffer,
                "textDocument/rangeFormatting",
                &result,
            )
            .map_err(err)?;
            Ok(facts_value(rows))
        }
    });

    let capabilities_state = state.clone();
    prim(engine, &rt, "%lsp-capabilities", move |rt| {
        let state = capabilities_state.clone();
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            let capabilities = &session.capabilities;
            Ok(vector(vec![
                s(capabilities.encoding.as_str()),
                zako_lisp::native::b(capabilities.save),
                zako_lisp::native::b(capabilities.hover),
                zako_lisp::native::b(capabilities.definition),
                zako_lisp::native::b(capabilities.document_symbols),
                zako_lisp::native::b(capabilities.references),
                zako_lisp::native::b(capabilities.folding_ranges),
                zako_lisp::native::b(capabilities.completion),
                zako_lisp::native::b(capabilities.rename),
                zako_lisp::native::b(capabilities.formatting),
                zako_lisp::native::b(capabilities.range_formatting),
                zako_lisp::native::b(capabilities.code_actions),
                zako_lisp::native::b(capabilities.signature_help),
                zako_lisp::native::b(capabilities.inlay_hints),
                zako_lisp::native::b(capabilities.semantic_tokens),
                zako_lisp::native::b(capabilities.workspace_symbols),
                zako_lisp::native::b(capabilities.document_links),
            ]))
        }
    });

    let configuration_state = state.clone();
    prim(engine, &rt, "%lsp-configuration", move |rt| {
        let state = configuration_state.clone();
        move |buffer: i64, section: String| -> Result<String, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            Ok(session.configuration(&section).to_string())
        }
    });

    let supports_state = state.clone();
    prim(engine, &rt, "%lsp-supports?", move |rt| {
        let state = supports_state.clone();
        move |buffer: i64, method: String| -> Result<bool, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            Ok(session.capabilities.supports(&method))
        }
    });

    let folds_state = state.clone();
    prim(engine, &rt, "%lsp-folds", move |rt| {
        let state = folds_state.clone();
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.folding_ranges {
                return Err(err("server does not support textDocument/foldingRange"));
            }
            let params = document_uri_params(&rt, buffer)?;
            let line_count = {
                let editor = rt.editor.lock();
                let source = editor.buffer(buffer).map_err(core_err)?.source_text();
                source.matches('\n').count() + 1
            };
            let result = session
                .request("textDocument/foldingRange", params)
                .map_err(err)?;
            let folds = folding_ranges(&result, line_count)?;
            Ok(vector(
                folds
                    .into_iter()
                    .map(|fold| vector(vec![n(fold.start_line), n(fold.end_line), s(fold.kind)]))
                    .collect(),
            ))
        }
    });

    let symbols_state = state.clone();
    prim(engine, &rt, "%lsp-symbols", move |rt| {
        let state = symbols_state.clone();
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.document_symbols {
                return Err(err("server does not support textDocument/documentSymbol"));
            }
            let params = document_uri_params(&rt, buffer)?;
            let result = session
                .request("textDocument/documentSymbol", params)
                .map_err(err)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(buffer).map_err(core_err)?;
            let symbols = lsp_symbols(&result, &session, handle)?;
            Ok(vector(symbols.iter().map(symbol_row).collect()))
        }
    });

    let symbol_at_state = state.clone();
    prim(engine, &rt, "%lsp-symbol-at", move |rt| {
        let state = symbol_at_state.clone();
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            if !session.capabilities.document_symbols {
                return Err(err("server does not support textDocument/documentSymbol"));
            }
            let params = document_uri_params(&rt, buffer)?;
            let result = session
                .request("textDocument/documentSymbol", params)
                .map_err(err)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(buffer).map_err(core_err)?;
            let symbols = lsp_symbols(&result, &session, handle)?;
            let position = CharPos::new(position);
            let found = symbols
                .iter()
                .filter(|symbol| symbol.range.start <= position && position <= symbol.range.end)
                .min_by_key(|symbol| symbol.range.end.get() - symbol.range.start.get());
            Ok(match found {
                Some(symbol) => vector(vec![
                    s(symbol.name.clone()),
                    s(symbol.kind.clone()),
                    n(symbol.range.start.get()),
                    n(symbol.range.end.get()),
                ]),
                None => vector(vec![]),
            })
        }
    });

    let request_state = state.clone();
    prim(engine, &rt, "%lsp-request", move |rt| {
        let state = request_state.clone();
        move |buffer: i64, method: String, params: String| -> Result<usize, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            let params: Value = serde_json::from_str(&params)
                .map_err(|error| err(format!("invalid params JSON: {error}")))?;
            if !session.capabilities.supports(&method) {
                return Err(err(format!("server does not support {method}")));
            }
            let (id, _task) = rt.start_task(format!("lsp:{method}"));
            let runtime = rt.clone();
            let spawned = std::thread::Builder::new()
                .name("zako-lsp-request".to_string())
                .spawn(move || {
                    let result = match session.request(&method, params) {
                        Ok(value) => TaskResult::Text(value.to_string()),
                        Err(error) => TaskResult::Error(error),
                    };
                    runtime.finish_task(id, result);
                });
            if spawned.is_err() {
                rt.cancel_task(id);
                return Err(err("cannot spawn LSP request"));
            }
            Ok(id as usize)
        }
    });

    let task_state = state.clone();
    prim(engine, &rt, "%task-spawn-lsp", move |rt| {
        let state = task_state.clone();
        move |kind: String, buffer: i64, position: usize| -> Result<usize, SteelErr> {
            let buffer = visible_buffer(&rt, buffer)?;
            let session = state
                .session_for_buffer(buffer)
                .ok_or_else(|| err("no language server"))?;
            let method = match kind.as_str() {
                "hover" => "textDocument/hover",
                "definition" => "textDocument/definition",
                "completion" => "textDocument/completion",
                "references" => "textDocument/references",
                other => return Err(err(format!("unknown LSP task: {other}"))),
            };
            let mut params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            if kind == "references" {
                params["context"] = json!({ "includeDeclaration": true });
            }
            let (id, _task) = rt.start_task(kind.clone());
            let runtime = rt.clone();
            let spawned = std::thread::Builder::new()
                .name("zako-lsp-task".to_string())
                .spawn(move || {
                    let result = match session.request(method, params) {
                        Ok(value) => match kind.as_str() {
                            "hover" => TaskResult::Text(hover_text(&value).unwrap_or_default()),
                            "definition" => TaskResult::Definition(
                                first_location(&value).and_then(|(uri, start, end)| {
                                    resolve_target(&runtime, &session, &uri, start, end)
                                }),
                            ),
                            "completion" => {
                                match completion_facts(&runtime, &session, buffer, position, &value)
                                {
                                    Ok(rows) => facts_task(rows),
                                    Err(message) => TaskResult::Error(message),
                                }
                            }
                            "references" => match reference_facts(&runtime, &session, &value) {
                                Ok(rows) => facts_task(rows),
                                Err(message) => TaskResult::Error(message),
                            },
                            _ => unreachable!(),
                        },
                        Err(error) => TaskResult::Error(error),
                    };
                    runtime.finish_task(id, result);
                });
            if spawned.is_err() {
                rt.cancel_task(id);
                return Err(err("cannot spawn LSP task"));
            }
            Ok(id as usize)
        }
    });
}

/// Turn an LSP location into a buffer path and char offsets. Open buffers win
/// over the file on disk so unsaved edits are not mispositioned. Targets
/// outside the workspace are refused rather than opened and synced back.
fn resolve_target(
    rt: &Runtime,
    session: &Session,
    uri: &str,
    start: Position,
    end: Position,
) -> Option<DefinitionTarget> {
    let path = workspace_target(session, uri)?;
    let (start, end) = match positions_in_editor(rt, session, &path, start, end) {
        Some(positions) => positions,
        None => {
            let text = zako_core::encoding::read_file(&path).ok()?.text;
            let buffer = zako_core::Buffer::from_text("definition-target", &text);
            (
                session.char_at(&buffer, start.0, start.1).get(),
                session.char_at(&buffer, end.0, end.1).get(),
            )
        }
    };
    Some(DefinitionTarget { path, start, end })
}

fn workspace_target(session: &Session, uri: &str) -> Option<PathBuf> {
    let root = canonical_path(&session.root).ok()?;
    let path = uri_to_path(uri)?;
    let path = resolve_in_workspace(&root, &path).ok()?;
    path.is_file().then_some(path)
}

fn positions_in_editor(
    rt: &Runtime,
    session: &Session,
    path: &Path,
    start: Position,
    end: Position,
) -> Option<(usize, usize)> {
    let editor = rt.editor.lock();
    let id = find_buffer_for_file(&editor, path)?;
    let buffer = editor.buffer(id).ok()?;
    let start = session.char_at(buffer, start.0, start.1);
    let end = session.char_at(buffer, end.0, end.1);
    Some((
        buffer.display_of_source_clamped(start).get(),
        buffer.display_of_source_clamped(end).get(),
    ))
}

fn hover_text(result: &Value) -> Option<String> {
    let contents = result.get("contents")?;
    match contents {
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => object
            .get("value")
            .and_then(Value::as_str)
            .map(str::to_string),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(hover_text).collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

type Position = (u64, u64);
type Location = (String, Position, Position);

/// `(uri, start, end)` from a `Location`, `Location[]` or `LocationLink[]`.
fn first_location(result: &Value) -> Option<Location> {
    let location = match result {
        Value::Array(items) => items.first()?,
        Value::Object(_) => result,
        _ => return None,
    };
    let uri = location
        .get("uri")
        .or_else(|| location.get("targetUri"))?
        .as_str()?
        .to_string();
    let range = location
        .get("range")
        .or_else(|| location.get("targetRange"))?;
    let start = range.get("start")?;
    let end = range.get("end")?;
    Some((
        uri,
        (
            start.get("line")?.as_u64()?,
            start.get("character")?.as_u64()?,
        ),
        (end.get("line")?.as_u64()?, end.get("character")?.as_u64()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_root_uses_the_git_ancestor() {
        let base = std::env::temp_dir().join(format!("zako-workspace-{}", std::process::id()));
        let repo = base.join("repo");
        let sub = repo.join("src/nested");
        std::fs::create_dir_all(&sub).expect("create tree");
        std::fs::write(repo.join(".git"), "gitdir: elsewhere").expect("write .git file");

        assert_eq!(workspace_root(&sub), repo);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn folding_ranges_stay_inside_the_buffer_lines() {
        let result = json!([
            { "startLine": 0, "endLine": u64::MAX },
            { "startLine": 5, "endLine": 2 }
        ]);
        let folds = folding_ranges(&result, 2).expect("folds");
        assert_eq!(
            folds,
            vec![FoldRange {
                start_line: 0,
                end_line: 1,
                kind: "region".to_string(),
            }]
        );
    }
}
