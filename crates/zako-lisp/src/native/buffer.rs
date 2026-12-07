//! Buffer primitives. Positions are char indices; movement and deletion are
//! grapheme-cluster aware through `zako_core::Buffer`.

use std::path::PathBuf;
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::encoding::Eol;
use zako_core::ids::{buffer_from_u64, key_to_u64};
use zako_core::marker::InsertionType;

use super::{b, core_err, err, io_err, n, s, vector};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn("%current-buffer", move || -> usize {
            key_to_u64(rt.editor.lock().current_buffer) as usize
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%focus-buffer", move |id: usize| -> Result<(), SteelErr> {
            rt.editor.lock().focus_buffer(id_of(id)).map_err(core_err)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%buffer-list", move || -> SteelVal {
            let editor = rt.editor.lock();
            let ids: Vec<SteelVal> = editor
                .buffers
                .keys()
                .map(|id| n(key_to_u64(id) as usize))
                .collect();
            vector(ids)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-create",
            move |name: String| -> Result<usize, SteelErr> {
                let id = rt.editor.lock().create_buffer(&name);
                Ok(key_to_u64(id) as usize)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn("%buffer-find", move |name: String| -> usize {
            rt.editor
                .lock()
                .find_buffer_by_name(&name)
                .map(|id| key_to_u64(id) as usize)
                .unwrap_or(0)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%buffer-kill", move |id: usize| -> Result<(), SteelErr> {
            rt.editor.lock().kill_buffer(id_of(id)).map_err(core_err)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-name",
            move |id: usize| -> Result<String, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .name
                    .clone())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-name!",
            move |id: usize, name: String| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .name = name;
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-file-name",
            move |id: usize| -> Result<String, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .file
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-file-name!",
            move |id: usize, path: String| -> Result<(), SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                buffer.file = if path.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(path))
                };
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-insert!",
            move |id: usize, pos: usize, text: String| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                buffer.insert(pos, &text).map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-delete!",
            move |id: usize, start: usize, end: usize| -> Result<String, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                buffer.delete(start, end).map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-text",
            move |id: usize| -> Result<String, SteelErr> {
                Ok(rt.editor.lock().buffer(id_of(id)).map_err(core_err)?.text())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-length",
            move |id: usize| -> Result<usize, SteelErr> {
                Ok(rt.editor.lock().buffer(id_of(id)).map_err(core_err)?.len())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-point",
            move |id: usize| -> Result<usize, SteelErr> {
                Ok(rt.editor.lock().buffer(id_of(id)).map_err(core_err)?.point)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-point!",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                Ok(buffer.set_point(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn("%buffer-mark", move |id: usize| -> Result<i64, SteelErr> {
            Ok(rt
                .editor
                .lock()
                .buffer(id_of(id))
                .map_err(core_err)?
                .mark
                .map(|mark| mark as i64)
                .unwrap_or(-1))
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-mark!",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                Ok(buffer.set_mark(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%clear-buffer-mark!",
            move |id: usize| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .clear_mark();
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-region",
            move |id: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                match buffer.region() {
                    Some((start, end)) => Ok(vector(vec![n(start), n(end)])),
                    None => Ok(vector(Vec::new())),
                }
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-substring",
            move |id: usize, start: usize, end: usize| -> Result<String, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                if start > end || end > buffer.len() {
                    return Err(err("bad substring range"));
                }
                Ok(buffer.rope.slice(start..end).to_string())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-modified?",
            move |id: usize| -> Result<bool, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .modified)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-modified!",
            move |id: usize, modified: bool| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .modified = modified;
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-line-count",
            move |id: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .line_count())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-line-text",
            move |id: usize, line: usize| -> Result<String, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .line_text(line))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-line-bounds",
            move |id: usize, line: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let (start, end) = buffer.line_bounds(line);
                Ok(vector(vec![n(start), n(end)]))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-char-line",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .char_line(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-char-col",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .char_col(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-display-col",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                let editor = rt.editor.lock();
                let tab_width = editor.options.tab_width;
                Ok(editor
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .display_col(pos, tab_width))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-prev-boundary",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .prev_boundary(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-next-boundary",
            move |id: usize, pos: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .next_boundary(pos))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-move-graphemes!",
            move |id: usize, delta: i64| -> Result<usize, SteelErr> {
                let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                Ok(buffer.move_graphemes(delta))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-move-vertical!",
            move |id: usize, delta: i64| -> Result<usize, SteelErr> {
                let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
                let mut editor = rt.editor.lock();
                let tab_width = editor.options.tab_width;
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                Ok(buffer.move_vertical(delta, tab_width))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-move-word!",
            move |id: usize, direction: i64| -> Result<usize, SteelErr> {
                let direction = if direction < 0 { -1 } else { 1 };
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                Ok(buffer.move_word(direction))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-beginning-of-line!",
            move |id: usize| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                Ok(editor
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .beginning_of_line())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-end-of-line!",
            move |id: usize| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                Ok(editor
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .end_of_line())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-delete-backward!",
            move |id: usize| -> Result<bool, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                match buffer.delete_backward().map_err(core_err)? {
                    Some(_) => Ok(true),
                    None => Ok(false),
                }
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-delete-forward!",
            move |id: usize| -> Result<bool, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                match buffer.delete_forward().map_err(core_err)? {
                    Some(_) => Ok(true),
                    None => Ok(false),
                }
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-undo!",
            move |id: usize| -> Result<bool, SteelErr> {
                let mut editor = rt.editor.lock();
                Ok(editor
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .undo()
                    .is_some())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-redo!",
            move |id: usize| -> Result<bool, SteelErr> {
                let mut editor = rt.editor.lock();
                Ok(editor
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .redo()
                    .is_some())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%undo-boundary!",
            move |id: usize| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .undo_boundary();
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-save!",
            move |id: usize| -> Result<usize, SteelErr> {
                rt.editor.lock().save_buffer(id_of(id)).map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-save-as!",
            move |id: usize, path: String| -> Result<usize, SteelErr> {
                rt.editor
                    .lock()
                    .save_buffer_as(id_of(id), &PathBuf::from(path))
                    .map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-insert-file!",
            move |id: usize, path: String| -> Result<usize, SteelErr> {
                let mut editor = rt.editor.lock();
                let buffer = editor.buffer_mut(id_of(id)).map_err(core_err)?;
                buffer
                    .insert_file(&PathBuf::from(path))
                    .map_err(|error| io_err(error))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-eol",
            move |id: usize| -> Result<String, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .eol
                    .as_str()
                    .to_string())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-buffer-eol!",
            move |id: usize, value: String| -> Result<(), SteelErr> {
                let eol =
                    Eol::from_str(&value).ok_or_else(|| err(format!("unknown eol: {value}")))?;
                rt.editor
                    .lock()
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .eol = eol;
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-encoding",
            move |id: usize| -> Result<String, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .buffer(id_of(id))
                    .map_err(core_err)?
                    .encoding
                    .label()
                    .to_string())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-add-marker!",
            move |id: usize, pos: usize, after: bool| -> Result<usize, SteelErr> {
                let insertion = if after {
                    InsertionType::After
                } else {
                    InsertionType::Before
                };
                let mut editor = rt.editor.lock();
                Ok(editor
                    .buffer_mut(id_of(id))
                    .map_err(core_err)?
                    .add_marker(pos, insertion) as usize)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-search-forward",
            move |id: usize, from: usize, needle: String| -> Result<i64, SteelErr> {
                if needle.is_empty() {
                    return Ok(from as i64);
                }
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let from = from.min(buffer.len());
                let text = buffer.rope.slice(from..buffer.len()).to_string();
                if let Some(byte) = text.find(&needle) {
                    let offset = text[..byte].chars().count();
                    Ok((from + offset) as i64)
                } else {
                    Ok(-1)
                }
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%buffer-sexp-before",
            move |id: usize, pos: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let pos = pos.min(buffer.len());
                let text = buffer.rope.slice(0..pos).to_string();
                match sexp_before(&text) {
                    Some((start, sexp)) => Ok(vector(vec![b(true), s(sexp), n(start)])),
                    None => Ok(vector(vec![b(false)])),
                }
            },
        );
    }
}

/// Find the sexp that ends at the end of `text` (the buffer text before
/// point). Handles strings and `;` comments; good enough for eval-last-sexp.
fn sexp_before(text: &str) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut end = chars.len();
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    if end == 0 {
        return None;
    }
    let last = chars[end - 1];

    if last == ')' || last == ']' {
        let mut depth = 0i32;
        let mut index = end;
        let mut in_string = false;
        let mut escaped = false;
        let mut comment = false;
        while index > 0 {
            index -= 1;
            let ch = chars[index];
            if comment {
                if ch == '\n' {
                    comment = false;
                }
                continue;
            }
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                ';' => comment = true,
                ')' | ']' => depth += 1,
                '(' | '[' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((index, chars[index..end].iter().collect()));
                    }
                }
                _ => {}
            }
        }
        return None;
    }

    if last == '"' {
        let mut index = end - 1;
        let mut escaped = false;
        while index > 0 {
            index -= 1;
            let ch = chars[index];
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some((index, chars[index..end].iter().collect()));
            }
        }
        return None;
    }

    let mut start = end;
    while start > 0 {
        let ch = chars[start - 1];
        if ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | ';' | '"') {
            break;
        }
        start -= 1;
    }
    if start == end {
        None
    } else {
        Some((start, chars[start..end].iter().collect()))
    }
}
