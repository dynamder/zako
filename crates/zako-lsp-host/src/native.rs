//! Language-server primitives. Scheme owns the commands; these natives own the
//! session registry, document sync and the JSON conversion. Nothing here blocks
//! for longer than one request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::BufferId;
use zako_core::ids::{buffer_from_u64, key_to_u64};
use zako_core::pos::CharPos;
use zako_lang::profile::ServerSpec;
use zako_lisp::Runtime;
use zako_lisp::native::{core_err, err, n, prim, s, vector};
use zako_lisp::task::{DefinitionTarget, TaskResult};

use crate::extension::{LspState, SessionKey};
use crate::session::{Session, path_to_uri, uri_to_path};

fn id_of(value: usize) -> BufferId {
    buffer_from_u64(value as u64)
}

/// Params shared by position-based requests.
fn document_params(
    rt: &Runtime,
    session: &Session,
    buffer: usize,
    position: CharPos,
) -> Result<Value, SteelErr> {
    let editor = rt.editor.lock();
    let buffer = editor.buffer(id_of(buffer)).map_err(core_err)?;
    let path = buffer
        .file
        .as_deref()
        .ok_or_else(|| err("buffer has no file"))?;
    Ok(json!({
        "textDocument": { "uri": path_to_uri(path) },
        "position": session.position_of(buffer, position),
    }))
}

/// Nearest ancestor carrying one of the spec's root markers, with all required
/// entries present. Falls back to the file's directory.
fn project_root(file: &Path, spec: &ServerSpec) -> Option<PathBuf> {
    let parent = file.parent()?;
    let mut dir = parent;
    loop {
        let marker = spec.root_markers.is_empty()
            || spec
                .root_markers
                .iter()
                .any(|marker| dir.join(marker).exists());
        let required = spec
            .required_root_patterns
            .iter()
            .all(|pattern| dir.join(pattern).exists());
        if marker && required {
            return Some(dir.to_path_buf());
        }
        match dir.parent() {
            Some(next) => dir = next,
            None => return Some(parent.to_path_buf()),
        }
    }
}

fn fallback_server(lsp_language_id: &str) -> ServerSpec {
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
        move |buffer: usize| -> Result<String, SteelErr> {
            let id = id_of(buffer);
            let (profile, path, globals) = {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id).map_err(core_err)?;
                let profile = rt
                    .profile_for_buffer(buffer)
                    .ok_or_else(|| err("no language profile for this buffer"))?;
                let path = buffer
                    .file
                    .clone()
                    .ok_or_else(|| err("buffer has no file"))?;
                (profile, path, rt.globals())
            };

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
                let Some(root) = project_root(&path, &spec) else {
                    failures.push(format!("{}: no workspace root", spec.name));
                    continue;
                };
                let key: SessionKey = (spec.name.clone(), root.clone());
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
                buffer.diagnostics.clear();
            }
            "off".to_string()
        }
    });
    let status_state = state.clone();
    prim(engine, &rt, "%lsp-status", move |_rt| {
        let state = status_state.clone();
        move || -> String { state.status_text() }
    });

    let hover_state = state.clone();
    prim(engine, &rt, "%lsp-hover", move |rt| {
        let state = hover_state.clone();
        move |buffer: usize, position: usize| -> Result<String, SteelErr> {
            let session = state
                .session_for_buffer(id_of(buffer))
                .ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let result = session.request("textDocument/hover", params).map_err(err)?;
            Ok(hover_text(&result).unwrap_or_default())
        }
    });

    let definition_state = state.clone();
    prim(engine, &rt, "%lsp-definition", move |rt| {
        let state = definition_state.clone();
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let session = state
                .session_for_buffer(id_of(buffer))
                .ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let result = session
                .request("textDocument/definition", params)
                .map_err(err)?;
            let Some(location) = first_location(&result) else {
                return Ok(vector(vec![]));
            };

            let path = uri_to_path(&location.0)
                .ok_or_else(|| err(format!("unsupported URI: {}", location.0)))?;
            let (start_line, start_column) = location.1;
            let (end_line, end_column) = location.2;

            let mut editor = rt.editor.lock();
            let buffer_id = editor.open_file(&path).map_err(core_err)?;
            let buffer = editor.buffer(buffer_id).map_err(core_err)?;
            let start = session.char_at(buffer, start_line, start_column);
            let end = session.char_at(buffer, end_line, end_column);
            Ok(vector(vec![
                n(key_to_u64(buffer_id) as usize),
                n(start.get()),
                n(end.get()),
            ]))
        }
    });

    let capabilities_state = state.clone();
    prim(engine, &rt, "%lsp-capabilities", move |_rt| {
        let state = capabilities_state.clone();
        move |buffer: usize| -> Result<SteelVal, SteelErr> {
            let session = state
                .session_for_buffer(id_of(buffer))
                .ok_or_else(|| err("no language server"))?;
            let capabilities = &session.capabilities;
            Ok(vector(vec![
                s(capabilities.encoding.as_str()),
                zako_lisp::native::b(capabilities.save),
                zako_lisp::native::b(capabilities.hover),
                zako_lisp::native::b(capabilities.definition),
                zako_lisp::native::b(capabilities.document_symbols),
                zako_lisp::native::b(capabilities.references),
            ]))
        }
    });

    let request_state = state.clone();
    prim(engine, &rt, "%lsp-request", move |rt| {
        let state = request_state.clone();
        move |buffer: usize, method: String, params: String| -> Result<usize, SteelErr> {
            let session = state
                .session_for_buffer(id_of(buffer))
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
        move |kind: String, buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let session = state
                .session_for_buffer(id_of(buffer))
                .ok_or_else(|| err("no language server"))?;
            let method = match kind.as_str() {
                "hover" => "textDocument/hover",
                "definition" => "textDocument/definition",
                other => return Err(err(format!("unknown LSP task: {other}"))),
            };
            let params = document_params(&rt, &session, buffer, CharPos::new(position))?;
            let (id, _task) = rt.start_task(kind.clone());
            let runtime = rt.clone();
            let spawned = std::thread::Builder::new()
                .name("zako-lsp-task".to_string())
                .spawn(move || {
                    let result = match session.request(method, params) {
                        Ok(value) if kind == "hover" => {
                            TaskResult::Text(hover_text(&value).unwrap_or_default())
                        }
                        Ok(value) => TaskResult::Definition(first_location(&value).and_then(
                            |(uri, start, end)| {
                                resolve_target(&runtime, &session, &uri, start, end)
                            },
                        )),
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
/// over the file on disk so unsaved edits are not mispositioned.
fn resolve_target(
    rt: &Runtime,
    session: &Session,
    uri: &str,
    start: Position,
    end: Position,
) -> Option<DefinitionTarget> {
    let path = uri_to_path(uri)?;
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

fn positions_in_editor(
    rt: &Runtime,
    session: &Session,
    path: &Path,
    start: Position,
    end: Position,
) -> Option<(usize, usize)> {
    let editor = rt.editor.lock();
    let (_, buffer) = editor
        .buffers()
        .find(|(_, buffer)| buffer.file.as_deref() == Some(path))?;
    Some((
        session.char_at(buffer, start.0, start.1).get(),
        session.char_at(buffer, end.0, end.1).get(),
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
