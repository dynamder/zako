//! Buffer primitives. Positions are char indices; movement and deletion are
//! grapheme-cluster aware through `zako_core::Buffer`.

use std::path::PathBuf;
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::BufferEditMode;
use zako_core::TextEdit;
use zako_core::encoding::Eol;
use zako_core::ids::key_to_u64;
use zako_core::marker::InsertionType;
use zako_core::pos::{CharPos, CharRange};

use super::register::prim;
use super::{buffer_id, core_err, err, missing_id, n, vector};
use crate::runtime::Runtime;

/// Resolve an id coming from Scheme, rejecting buffers the current viewer may
/// not see. A guessed id must behave like an id that does not exist.
pub fn visible_buffer_id(rt: &Runtime, id: i64) -> Result<zako_core::BufferId, SteelErr> {
    let buffer = buffer_id(id)?;
    if !rt.buffer_visible_to_current(buffer) {
        return Err(missing_id("buffer", id));
    }
    Ok(buffer)
}

fn sequence_items(value: &SteelVal, what: &str) -> Result<Vec<SteelVal>, SteelErr> {
    match value {
        SteelVal::ListV(list) => Ok(list.iter().cloned().collect()),
        SteelVal::VectorV(values) => Ok(values.iter().cloned().collect()),
        SteelVal::MutableVector(values) => Ok(values.get()),
        _ => Err(err(format!("{what} must be a list or vector"))),
    }
}

fn edit_position(value: &SteelVal, which: &str) -> Result<CharPos, SteelErr> {
    match value {
        SteelVal::IntV(position) if *position >= 0 => Ok(CharPos::new(*position as usize)),
        SteelVal::IntV(position) => Err(err(format!("edit {which} out of range: {position}"))),
        _ => Err(err(format!("edit {which} must be an integer"))),
    }
}

fn parse_edits(value: &SteelVal) -> Result<Vec<TextEdit>, SteelErr> {
    sequence_items(value, "edits")?
        .iter()
        .map(|row| {
            let fields = sequence_items(row, "edit")?;
            if fields.len() != 3 {
                return Err(err("edit must be #(start end replacement)"));
            }
            let start = edit_position(&fields[0], "start")?;
            let end = edit_position(&fields[1], "end")?;
            if start > end {
                return Err(err(format!(
                    "edit range starts after it ends: {}..{}",
                    start.get(),
                    end.get()
                )));
            }
            let text = match &fields[2] {
                SteelVal::StringV(text) => text.to_string(),
                _ => return Err(err("edit replacement must be a string")),
            };
            Ok(TextEdit {
                range: CharRange::new(start, end),
                text,
            })
        })
        .collect()
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%set-buffer-language!", |rt| {
        move |buffer: i64, language: String| -> Result<(), SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            buffer.language = if language.is_empty() {
                None
            } else {
                Some(language)
            };
            buffer.highlight = None;
            buffer.diagnostics.clear();
            Ok(())
        }
    });
    prim(engine, &rt, "%overlay-add", |rt| {
        move |buffer: i64, start: usize, end: usize, face: String| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let mut editor = rt.editor.lock();
            let face = editor
                .faces
                .id(&face)
                .ok_or_else(|| err(format!("unknown face: {face}")))?;
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            if start > end || end > buffer.rope().len_chars() {
                return Err(err("overlay range out of bounds"));
            }
            Ok(buffer
                .overlays
                .add(CharPos::new(start), CharPos::new(end), face.0) as usize)
        }
    });
    prim(engine, &rt, "%overlay-clear", |rt| {
        move |buffer: i64| -> Result<(), SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            buffer.overlays.clear();
            Ok(())
        }
    });
    prim(engine, &rt, "%overlay-remove", |rt| {
        move |buffer: i64, id: i64| -> Result<bool, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id =
                u32::try_from(id).map_err(|_| err(format!("overlay id out of range: {id}")))?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            Ok(buffer.overlays.remove(id))
        }
    });
    prim(engine, &rt, "%current-buffer", |rt| {
        move || -> usize { key_to_u64(rt.current_buffer_id()) as usize }
    });
    prim(engine, &rt, "%focus-buffer", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.focus_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%session-focus-buffer!", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().focus_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-list", |rt| {
        move || -> SteelVal {
            let ids: Vec<SteelVal> = rt
                .listed_buffer_ids()
                .into_iter()
                .map(|id| n(key_to_u64(id) as usize))
                .collect();
            vector(ids)
        }
    });
    prim(engine, &rt, "%buffer-create", |rt| {
        move |name: String| -> Result<usize, SteelErr> {
            let id = rt.editor.lock().create_buffer(&name);
            Ok(key_to_u64(id) as usize)
        }
    });
    prim(engine, &rt, "%buffer-find", |rt| {
        move |name: String| -> usize {
            let editor = rt.editor.lock();
            editor
                .find_buffer_by_name(&name)
                .map(|id| key_to_u64(id) as usize)
                .unwrap_or(0)
        }
    });
    prim(engine, &rt, "%buffer-kill", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            if rt.is_client_context_buffer(id) {
                return Err(err("cannot kill a client's eval context buffer"));
            }
            let viewer = rt.current_viewer();
            rt.editor
                .lock()
                .kill_buffer_for(id, viewer)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-name", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.name.clone())
        }
    });
    prim(engine, &rt, "%set-buffer-name!", |rt| {
        move |id: i64, name: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().rename_buffer(id, &name).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-file-name", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .file
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default())
        }
    });
    prim(engine, &rt, "%set-buffer-file-name!", |rt| {
        move |id: i64, path: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer.file = if path.is_empty() {
                None
            } else {
                Some(PathBuf::from(path))
            };
            buffer.disk = None;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-insert!", |rt| {
        move |id: i64, pos: usize, text: String| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer
                .insert(CharPos::new(pos), &text)
                .map(CharPos::get)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-delete!", |rt| {
        move |id: i64, start: usize, end: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer
                .delete(CharPos::new(start), CharPos::new(end))
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-apply-edits!", |rt| {
        move |id: i64, edits: SteelVal| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let edits = parse_edits(&edits)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            if edits.iter().any(|edit| buffer.edit_touches_virtual(edit)) {
                return Err(err("edits cannot touch virtual content"));
            }
            buffer.apply_edits(&edits).map_err(core_err)?;
            Ok(true)
        }
    });
    prim(engine, &rt, "%buffer-text", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.text())
        }
    });
    prim(engine, &rt, "%buffer-length", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.len())
        }
    });
    prim(engine, &rt, "%buffer-point", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.point().get())
        }
    });
    prim(engine, &rt, "%set-buffer-point!", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let point = editor
                .buffer_mut(buffer)
                .map_err(core_err)?
                .set_point(CharPos::new(pos));
            let selected = editor.selected_window_id();
            if matches!(editor.window(selected), Ok(window) if window.buffer() == buffer) {
                editor.follow_point(selected);
            }
            Ok(point.get())
        }
    });
    prim(engine, &rt, "%buffer-mark", |rt| {
        move |id: i64| -> Result<i64, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .mark()
                .map(|mark| mark.get() as i64)
                .unwrap_or(-1))
        }
    });
    prim(engine, &rt, "%set-buffer-mark!", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.set_mark(CharPos::new(pos)).get())
        }
    });
    prim(engine, &rt, "%clear-buffer-mark!", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer_mut(id)
                .map_err(core_err)?
                .clear_mark();
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-region", |rt| {
        move |id: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let buffer = editor.buffer(id).map_err(core_err)?;
            match buffer.region() {
                Some((start, end)) => Ok(vector(vec![n(start.get()), n(end.get())])),
                None => Ok(vector(Vec::new())),
            }
        }
    });
    prim(engine, &rt, "%buffer-substring", |rt| {
        move |id: i64, start: usize, end: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let buffer = editor.buffer(id).map_err(core_err)?;
            if start > end || end > buffer.len() {
                return Err(err("bad substring range"));
            }
            Ok(buffer.rope().slice(start..end).to_string())
        }
    });
    prim(engine, &rt, "%buffer-modified?", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.modified)
        }
    });
    prim(engine, &rt, "%buffer-version", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.version as usize)
        }
    });
    prim(engine, &rt, "%buffer-mode-name", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .mode_name
                .clone())
        }
    });
    prim(engine, &rt, "%set-buffer-modified!", |rt| {
        move |id: i64, modified: bool| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().buffer_mut(id).map_err(core_err)?.modified = modified;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-read-only?", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .is_read_only())
        }
    });
    prim(engine, &rt, "%buffer-edit-mode", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mode = rt.editor.lock().buffer(id).map_err(core_err)?.edit_mode();
            Ok(match mode {
                BufferEditMode::Writable => "writable",
                BufferEditMode::ReadOnly => "read-only",
                BufferEditMode::Locked => "locked",
            }
            .to_string())
        }
    });
    prim(engine, &rt, "%set-buffer-edit-mode!", |rt| {
        move |id: i64, mode: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mode = match mode.as_str() {
                "writable" => BufferEditMode::Writable,
                "read-only" => BufferEditMode::ReadOnly,
                "locked" => BufferEditMode::Locked,
                other => return Err(err(format!("unknown buffer edit mode: {other}"))),
            };
            rt.editor
                .lock()
                .buffer_mut(id)
                .map_err(core_err)?
                .set_edit_mode(mode);
            Ok(())
        }
    });
    prim(engine, &rt, "%set-buffer-read-only!", |rt| {
        move |id: i64, read_only: bool| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer_mut(id)
                .map_err(core_err)?
                .set_read_only(read_only);
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-set-text!", |rt| {
        move |id: i64, text: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer_mut(id)
                .map_err(core_err)?
                .set_text(&text)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-line-count", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.line_count())
        }
    });
    prim(engine, &rt, "%buffer-line-text", |rt| {
        move |id: i64, line: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .line_text(line))
        }
    });
    prim(engine, &rt, "%buffer-line-bounds", |rt| {
        move |id: i64, line: usize| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let buffer = editor.buffer(id).map_err(core_err)?;
            let (start, end) = buffer.line_bounds(line);
            Ok(vector(vec![n(start.get()), n(end.get())]))
        }
    });
    prim(engine, &rt, "%buffer-char-line", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .char_line(CharPos::new(pos)))
        }
    });
    prim(engine, &rt, "%buffer-char-col", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .char_col(CharPos::new(pos)))
        }
    });
    prim(engine, &rt, "%buffer-display-col", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let tab_width = editor.options.tab_width;
            Ok(editor
                .buffer(id)
                .map_err(core_err)?
                .display_col(CharPos::new(pos), tab_width)
                .get())
        }
    });
    prim(engine, &rt, "%buffer-prev-boundary", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .prev_boundary(CharPos::new(pos))
                .get())
        }
    });
    prim(engine, &rt, "%buffer-next-boundary", |rt| {
        move |id: i64, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .next_boundary(CharPos::new(pos))
                .get())
        }
    });
    prim(engine, &rt, "%buffer-move-graphemes!", |rt| {
        move |id: i64, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_graphemes(delta).get())
        }
    });
    prim(engine, &rt, "%buffer-move-vertical!", |rt| {
        move |id: i64, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let tab_width = editor.options.tab_width;
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_vertical(delta, tab_width).get())
        }
    });
    prim(engine, &rt, "%buffer-move-word!", |rt| {
        move |id: i64, direction: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let direction = if direction < 0 { -1 } else { 1 };
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_word(direction).get())
        }
    });
    prim(engine, &rt, "%buffer-move-graphemes-display!", |rt| {
        move |id: i64, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_graphemes_display(delta).get())
        }
    });
    prim(engine, &rt, "%buffer-move-vertical-display!", |rt| {
        move |id: i64, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let tab_width = editor.options.tab_width;
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_vertical_display(delta, tab_width).get())
        }
    });
    prim(engine, &rt, "%buffer-move-word-display!", |rt| {
        move |id: i64, direction: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let direction = if direction < 0 { -1 } else { 1 };
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_word_display(direction).get())
        }
    });
    prim(engine, &rt, "%buffer-beginning-of-line!", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            Ok(editor
                .buffer_mut(id)
                .map_err(core_err)?
                .beginning_of_line()
                .get())
        }
    });
    prim(engine, &rt, "%buffer-end-of-line!", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            Ok(editor.buffer_mut(id).map_err(core_err)?.end_of_line().get())
        }
    });
    prim(engine, &rt, "%buffer-delete-backward!", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            match buffer.delete_backward().map_err(core_err)? {
                Some(_) => Ok(true),
                None => Ok(false),
            }
        }
    });
    prim(engine, &rt, "%buffer-delete-forward!", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            match buffer.delete_forward().map_err(core_err)? {
                Some(_) => Ok(true),
                None => Ok(false),
            }
        }
    });
    prim(engine, &rt, "%buffer-undo!", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            Ok(editor
                .buffer_mut(id)
                .map_err(core_err)?
                .undo()
                .map_err(core_err)?
                .is_some())
        }
    });
    prim(engine, &rt, "%buffer-redo!", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            Ok(editor
                .buffer_mut(id)
                .map_err(core_err)?
                .redo()
                .map_err(core_err)?
                .is_some())
        }
    });
    prim(engine, &rt, "%undo-boundary!", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer_mut(id)
                .map_err(core_err)?
                .undo_boundary();
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-save!", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().save_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-save-force!", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().save_buffer_force(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-stale?", |rt| {
        move |id: i64| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .is_stale()
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-save-as!", |rt| {
        move |id: i64, path: String| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .save_buffer_as(id, &PathBuf::from(path))
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-insert-file!", |rt| {
        move |id: i64, path: String| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer.insert_file(&PathBuf::from(path)).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-eol", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .eol
                .as_str()
                .to_string())
        }
    });
    prim(engine, &rt, "%set-buffer-eol!", |rt| {
        move |id: i64, value: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let eol = Eol::from_name(&value).ok_or_else(|| err(format!("unknown eol: {value}")))?;
            rt.editor.lock().buffer_mut(id).map_err(core_err)?.eol = eol;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-encoding", |rt| {
        move |id: i64| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt
                .editor
                .lock()
                .buffer(id)
                .map_err(core_err)?
                .encoding
                .label()
                .to_string())
        }
    });
    prim(engine, &rt, "%buffer-add-marker!", |rt| {
        move |id: i64, pos: usize, after: bool| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let insertion = if after {
                InsertionType::After
            } else {
                InsertionType::Before
            };
            let mut editor = rt.editor.lock();
            Ok(editor
                .buffer_mut(id)
                .map_err(core_err)?
                .add_marker(CharPos::new(pos), insertion) as usize)
        }
    });
}
