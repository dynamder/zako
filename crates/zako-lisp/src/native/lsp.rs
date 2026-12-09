//! Language-server primitives.
//!
//! Scheme owns the commands; these natives own the session, document sync and
//! the JSON conversion. Nothing here blocks for longer than one request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::{buffer_from_u64, key_to_u64};

use super::register::prim;
use super::{core_err, err, n, vector};
use crate::lsp::{Session, char_at, path_to_uri, position_of, uri_to_path};
use crate::runtime::Runtime;
use crate::task::{DefinitionTarget, TaskResult};

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

/// Params shared by hover and definition requests.
fn document_params(rt: &Runtime, buffer: usize, position: usize) -> Result<Value, SteelErr> {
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

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%lsp-poll", |rt| {
        move || {
            rt.poll_lsp();
        }
    });
    prim(engine, &rt, "%lsp-start", |rt| {
        move || -> Result<String, SteelErr> {
            if rt.lsp_session().is_some() {
                return Ok(rt.lsp_status());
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
                    rt.set_lsp(Some(Arc::new(session)), "running");
                    Ok(rt.lsp_status())
                }
                Err(error) => {
                    rt.set_lsp(None, format!("error: {error}"));
                    Err(err(error))
                }
            }
        }
    });
    prim(engine, &rt, "%lsp-stop", |rt| {
        move || -> String {
            rt.set_lsp(None, "off");
            let mut editor = rt.editor.lock();
            for (_, buffer) in editor.buffers.iter_mut() {
                buffer.diagnostics.clear();
            }
            "off".to_string()
        }
    });
    prim(engine, &rt, "%lsp-status", |rt| {
        move || -> String { rt.lsp_status() }
    });
    prim(engine, &rt, "%lsp-diagnostics-count", |rt| {
        move |buffer: usize| -> Result<usize, SteelErr> {
            let editor = rt.editor.lock();
            let buffer = editor
                .buffers
                .get(id_of(buffer))
                .ok_or_else(|| err("no such buffer"))?;
            Ok(buffer.diagnostics.len())
        }
    });
    prim(engine, &rt, "%lsp-hover", |rt| {
        move |buffer: usize, position: usize| -> Result<String, SteelErr> {
            let session = rt.lsp_session().ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, buffer, position)?;
            let result = session.request("textDocument/hover", params).map_err(err)?;
            Ok(hover_text(&result).unwrap_or_default())
        }
    });
    prim(engine, &rt, "%lsp-definition", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let session = rt.lsp_session().ok_or_else(|| err("no language server"))?;
            let params = document_params(&rt, buffer, position)?;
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
                n(start),
                n(end),
            ]))
        }
    });
    prim(engine, &rt, "%task-spawn-lsp", |rt| {
        move |kind: String, buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let session = rt.lsp_session().ok_or_else(|| err("no language server"))?;
            let method = match kind.as_str() {
                "hover" => "textDocument/hover",
                "definition" => "textDocument/definition",
                other => return Err(err(format!("unknown LSP task: {other}"))),
            };
            let params = document_params(&rt, buffer, position)?;
            let (id, _task) = rt.start_task(kind.clone());
            let runtime = rt.clone();
            let spawned = std::thread::Builder::new()
                .name("zako-lsp-task".to_string())
                .spawn(move || {
                    let result = match session.request(method, params) {
                        Ok(value) if kind == "hover" => {
                            TaskResult::Text(hover_text(&value).unwrap_or_default())
                        }
                        Ok(value) => TaskResult::Definition(
                            first_location(&value).map(|(uri, start, end)| DefinitionTarget {
                                uri,
                                start,
                                end,
                            }),
                        ),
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
