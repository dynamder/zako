//! Language-server primitives.
//!
//! Scheme owns the commands; these natives own the session, document sync and
//! the JSON conversion. Nothing here blocks for longer than one request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::{buffer_from_u64, key_to_u64};

use super::{core_err, err, n, vector};
use crate::lsp::{Session, char_at, path_to_uri, position_of, uri_to_path};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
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
    {
        let rt = rt.clone();
        engine.register_fn("%lsp-start", move || -> Result<String, SteelErr> {
            if rt.lsp_session().is_some() {
                return Ok(rt.lsp_status());
            }

            let (root, globals) = {
                let editor = rt.editor.lock();
                let buffer = editor
                    .buffers
                    .get(editor.current_buffer)
                    .ok_or_else(|| err("no current buffer"))?;
                let root = buffer
                    .file
                    .as_deref()
                    .and_then(|path| {
                        project_root(path).or_else(|| path.parent().map(Path::to_path_buf))
                    })
                    .or_else(|| std::env::current_dir().ok())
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
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%lsp-stop", move || -> String {
            rt.set_lsp(None, "off");
            let mut editor = rt.editor.lock();
            for (_, buffer) in editor.buffers.iter_mut() {
                buffer.diagnostics.clear();
            }
            "off".to_string()
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%lsp-status", move || -> String { rt.lsp_status() });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%lsp-diagnostics-count",
            move |buffer: usize| -> Result<usize, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor
                    .buffers
                    .get(id_of(buffer))
                    .ok_or_else(|| err("no such buffer"))?;
                Ok(buffer.diagnostics.len())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%lsp-hover",
            move |buffer: usize, position: usize| -> Result<String, SteelErr> {
                let session = rt.lsp_session().ok_or_else(|| err("no language server"))?;
                let params = {
                    let editor = rt.editor.lock();
                    let buffer = editor
                        .buffers
                        .get(id_of(buffer))
                        .ok_or_else(|| err("no such buffer"))?;
                    let path = buffer
                        .file
                        .as_deref()
                        .ok_or_else(|| err("buffer has no file"))?;
                    json!({
                        "textDocument": { "uri": path_to_uri(path) },
                        "position": position_of(buffer, position),
                    })
                };
                let result = session.request("textDocument/hover", params).map_err(err)?;
                Ok(hover_text(&result).unwrap_or_default())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%lsp-definition",
            move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
                let session = rt.lsp_session().ok_or_else(|| err("no language server"))?;
                let params = {
                    let editor = rt.editor.lock();
                    let buffer = editor
                        .buffers
                        .get(id_of(buffer))
                        .ok_or_else(|| err("no such buffer"))?;
                    let path = buffer
                        .file
                        .as_deref()
                        .ok_or_else(|| err("buffer has no file"))?;
                    json!({
                        "textDocument": { "uri": path_to_uri(path) },
                        "position": position_of(buffer, position),
                    })
                };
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
            },
        );
    }
    // Exposed so tests and `M-x` can construct a client without the real server.
    {
        let rt = rt.clone();
        engine.register_fn(
            "%lsp-spawn",
            move |command: String, args: String| -> Result<String, SteelErr> {
                let root = std::env::current_dir().map_err(io_err)?;
                let args: Vec<String> = args.split_whitespace().map(str::to_string).collect();
                let globals = rt.globals();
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
            },
        );
    }
}

fn io_err(error: std::io::Error) -> SteelErr {
    err(format!("io: {error}"))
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
