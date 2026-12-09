//! Language-server primitives. Scheme owns the commands; these natives own the
//! session, document sync and the JSON conversion. Nothing here blocks for
//! longer than one request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::BufferId;
use zako_core::ids::{buffer_from_u64, key_to_u64};
use zako_core::pos::CharPos;
use zako_lisp::Runtime;
use zako_lisp::native::{core_err, err, n, prim, vector};
use zako_lisp::task::{DefinitionTarget, TaskResult};

use crate::extension::LspState;
use crate::session::{Session, char_at, path_to_uri, position_of, uri_to_path};

fn id_of(value: usize) -> BufferId {
    buffer_from_u64(value as u64)
}

/// Params shared by hover and definition requests.
fn document_params(rt: &Runtime, buffer: usize, position: CharPos) -> Result<Value, SteelErr> {
    let editor = rt.editor.lock();
    let buffer = editor
        .buffers
        .get(id_of(buffer))
        .ok_or_else(|| err("no such buffer"))?;
    let path = buffer
        .file
        .as_deref()
        .ok_or_else(|| err("buffer has no file"))?;
    Ok(json!({
        "textDocument": { "uri": path_to_uri(path) },
        "position": position_of(buffer, position),
    }))
}

/// Workspace root: the nearest ancestor with a `.git`, else the file's folder.
fn project_root(file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent()?;
    loop {
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        dir = dir.parent()?;
    }
}

pub(crate) fn register(engine: &mut Engine, rt: Arc<Runtime>, state: Arc<LspState>) {
    let start_state = state.clone();
    prim(engine, &rt, "%lsp-start", move |rt| {
        let state = start_state.clone();
        move || -> Result<String, SteelErr> {
            if state.session().is_some() {
                return Ok(state.status_text());
            }

            let (root, globals) = {
                let editor = rt.editor.lock();
                let buffer = editor
                    .buffers
                    .get(editor.current_buffer_id())
                    .ok_or_else(|| err("no current buffer"))?;
                let root = buffer
                    .file
                    .as_deref()
                    .and_then(|path| {
                        project_root(path).or_else(|| path.parent().map(Path::to_path_buf))
                    })
                    .or_else(|| Some(rt.cwd.clone()))
                    .ok_or_else(|| err("cannot determine workspace root"))?;
                (root, rt.globals())
            };

            let command = std::env::var("ZAKO_LSP_COMMAND")
                .unwrap_or_else(|_| "steel-language-server".to_string());
            let args: Vec<String> = std::env::var("ZAKO_LSP_ARGS")
                .map(|args| args.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default();

            match Session::start(&root, &globals, &command, &args) {
                Ok(session) => {
                    state.set(Some(Arc::new(session)), "running");
                    Ok(state.status_text())
                }
                Err(error) => {
                    state.set(None, format!("error: {error}"));
                    Err(err(error))
                }
            }
        }
    });
    let stop_state = state.clone();
    prim(engine, &rt, "%lsp-stop", move |rt| {
        let state = stop_state.clone();
        move || -> String {
            state.set(None, "off");
            let mut editor = rt.editor.lock();
            for (_, buffer) in editor.buffers.iter_mut() {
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
            let session = state.session().ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, buffer, CharPos::new(position))?;
            let result = session.request("textDocument/hover", params).map_err(err)?;
            Ok(hover_text(&result).unwrap_or_default())
        }
    });
    let definition_state = state.clone();
    prim(engine, &rt, "%lsp-definition", move |rt| {
        let state = definition_state.clone();
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let session = state.session().ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, buffer, CharPos::new(position))?;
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
            let buffer = editor
                .buffers
                .get(buffer_id)
                .ok_or_else(|| err("opened buffer vanished"))?;
            let start = char_at(buffer, start_line, start_column);
            let end = char_at(buffer, end_line, end_column);
            Ok(vector(vec![
                n(key_to_u64(buffer_id) as usize),
                n(start.get()),
                n(end.get()),
            ]))
        }
    });
    let task_state = state.clone();
    prim(engine, &rt, "%task-spawn-lsp", move |rt| {
        let state = task_state.clone();
        move |kind: String, buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let session = state.session().ok_or_else(|| err("no language server"))?;
            let method = match kind.as_str() {
                "hover" => "textDocument/hover",
                "definition" => "textDocument/definition",
                other => return Err(err(format!("unknown LSP task: {other}"))),
            };
            let params = document_params(&rt, buffer, CharPos::new(position))?;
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
                            |(uri, start, end)| resolve_target(&runtime, &uri, start, end),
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
    uri: &str,
    start: Position,
    end: Position,
) -> Option<DefinitionTarget> {
    let path = uri_to_path(uri)?;
    let (start, end) = match positions_in_editor(rt, &path, start, end) {
        Some(positions) => positions,
        None => {
            let text = zako_core::encoding::read_file(&path).ok()?.text;
            let buffer = zako_core::Buffer::from_text("definition-target", &text);
            (
                char_at(&buffer, start.0, start.1).get(),
                char_at(&buffer, end.0, end.1).get(),
            )
        }
    };
    Some(DefinitionTarget { path, start, end })
}

fn positions_in_editor(
    rt: &Runtime,
    path: &Path,
    start: Position,
    end: Position,
) -> Option<(usize, usize)> {
    let editor = rt.editor.lock();
    let buffer = editor
        .buffers
        .values()
        .find(|buffer| buffer.file.as_deref() == Some(path))?;
    Some((
        char_at(buffer, start.0, start.1).get(),
        char_at(buffer, end.0, end.1).get(),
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
