//! Buffer primitives. Positions are char indices; movement and deletion are
//! grapheme-cluster aware through `zako_core::Buffer`.

use std::path::PathBuf;
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::BufferEditMode;
use zako_core::encoding::Eol;
use zako_core::ids::{buffer_from_u64, key_to_u64};
use zako_core::marker::InsertionType;
use zako_core::pos::CharPos;

use super::register::prim;
use super::{core_err, err, n, vector};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

/// Resolve an id coming from Scheme, rejecting buffers the current viewer may
/// not see. A guessed id must behave like an id that does not exist.
pub(super) fn visible_buffer_id(rt: &Runtime, id: usize) -> Result<zako_core::BufferId, SteelErr> {
    let buffer = id_of(id);
    if !rt.buffer_visible_to_current(buffer) {
        return Err(err("no such buffer"));
    }
    Ok(buffer)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%set-buffer-language!", |rt| {
        move |buffer: usize, language: String| -> Result<(), SteelErr> {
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
        move |buffer: usize, start: usize, end: usize, face: String| -> Result<usize, SteelErr> {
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
        move |buffer: usize| -> Result<(), SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            buffer.overlays.clear();
            Ok(())
        }
    });
    prim(engine, &rt, "%overlay-remove", |rt| {
        move |buffer: usize, id: usize| -> Result<bool, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(buffer).map_err(core_err)?;
            Ok(buffer.overlays.remove(id as u32))
        }
    });
    prim(engine, &rt, "%current-buffer", |rt| {
        move || -> usize { key_to_u64(rt.current_buffer_id()) as usize }
    });
    prim(engine, &rt, "%focus-buffer", |rt| {
        move |id: usize| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.focus_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%session-focus-buffer!", |rt| {
        move |id: usize| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().focus_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-list", |rt| {
        move || -> SteelVal {
            let ids: Vec<SteelVal> = rt
                .visible_buffer_ids()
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
            let viewer = rt.current_viewer();
            let editor = rt.editor.lock();
            let Some(id) = editor.find_buffer_by_name(&name) else {
                return 0;
            };
            if editor.buffer_visible_to(id, viewer) {
                key_to_u64(id) as usize
            } else {
                0
            }
        }
    });
    prim(engine, &rt, "%buffer-kill", |rt| {
        move |id: usize| -> Result<(), SteelErr> {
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
        move |id: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.name.clone())
        }
    });
    prim(engine, &rt, "%set-buffer-name!", |rt| {
        move |id: usize, name: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().buffer_mut(id).map_err(core_err)?.name = name;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-file-name", |rt| {
        move |id: usize| -> Result<String, SteelErr> {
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
        move |id: usize, path: String| -> Result<(), SteelErr> {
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
        move |id: usize, pos: usize, text: String| -> Result<usize, SteelErr> {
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
        move |id: usize, start: usize, end: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer
                .delete(CharPos::new(start), CharPos::new(end))
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-text", |rt| {
        move |id: usize| -> Result<String, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.text())
        }
    });
    prim(engine, &rt, "%buffer-length", |rt| {
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.len())
        }
    });
    prim(engine, &rt, "%buffer-point", |rt| {
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.point().get())
        }
    });
    prim(engine, &rt, "%set-buffer-point!", |rt| {
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize| -> Result<i64, SteelErr> {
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
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.set_mark(CharPos::new(pos)).get())
        }
    });
    prim(engine, &rt, "%clear-buffer-mark!", |rt| {
        move |id: usize| -> Result<(), SteelErr> {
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
        move |id: usize| -> Result<SteelVal, SteelErr> {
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
        move |id: usize, start: usize, end: usize| -> Result<String, SteelErr> {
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
        move |id: usize| -> Result<bool, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.modified)
        }
    });
    prim(engine, &rt, "%buffer-mode-name", |rt| {
        move |id: usize| -> Result<String, SteelErr> {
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
        move |id: usize, modified: bool| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().buffer_mut(id).map_err(core_err)?.modified = modified;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-read-only?", |rt| {
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize| -> Result<String, SteelErr> {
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
        move |id: usize, mode: String| -> Result<(), SteelErr> {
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
        move |id: usize, read_only: bool| -> Result<(), SteelErr> {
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
        move |id: usize, text: String| -> Result<(), SteelErr> {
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
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            Ok(rt.editor.lock().buffer(id).map_err(core_err)?.line_count())
        }
    });
    prim(engine, &rt, "%buffer-line-text", |rt| {
        move |id: usize, line: usize| -> Result<String, SteelErr> {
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
        move |id: usize, line: usize| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let buffer = editor.buffer(id).map_err(core_err)?;
            let (start, end) = buffer.line_bounds(line);
            Ok(vector(vec![n(start.get()), n(end.get())]))
        }
    });
    prim(engine, &rt, "%buffer-char-line", |rt| {
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize, pos: usize| -> Result<usize, SteelErr> {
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
        move |id: usize, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_graphemes(delta).get())
        }
    });
    prim(engine, &rt, "%buffer-move-vertical!", |rt| {
        move |id: usize, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let tab_width = editor.options.tab_width;
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_vertical(delta, tab_width).get())
        }
    });
    prim(engine, &rt, "%buffer-move-word!", |rt| {
        move |id: usize, direction: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let direction = if direction < 0 { -1 } else { 1 };
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_word(direction).get())
        }
    });
    prim(engine, &rt, "%buffer-move-graphemes-display!", |rt| {
        move |id: usize, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_graphemes_display(delta).get())
        }
    });
    prim(engine, &rt, "%buffer-move-vertical-display!", |rt| {
        move |id: usize, delta: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let delta = delta.clamp(-1_000_000, 1_000_000) as isize;
            let mut editor = rt.editor.lock();
            let tab_width = editor.options.tab_width;
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_vertical_display(delta, tab_width).get())
        }
    });
    prim(engine, &rt, "%buffer-move-word-display!", |rt| {
        move |id: usize, direction: i64| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let direction = if direction < 0 { -1 } else { 1 };
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            Ok(buffer.move_word_display(direction).get())
        }
    });
    prim(engine, &rt, "%buffer-beginning-of-line!", |rt| {
        move |id: usize| -> Result<usize, SteelErr> {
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
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            Ok(editor.buffer_mut(id).map_err(core_err)?.end_of_line().get())
        }
    });
    prim(engine, &rt, "%buffer-delete-backward!", |rt| {
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize| -> Result<(), SteelErr> {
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
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().save_buffer(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-save-force!", |rt| {
        move |id: usize| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor.lock().save_buffer_force(id).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-stale?", |rt| {
        move |id: usize| -> Result<bool, SteelErr> {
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
        move |id: usize, path: String| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .save_buffer_as(id, &PathBuf::from(path))
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-insert-file!", |rt| {
        move |id: usize, path: String| -> Result<usize, SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let mut editor = rt.editor.lock();
            let buffer = editor.buffer_mut(id).map_err(core_err)?;
            buffer.insert_file(&PathBuf::from(path)).map_err(core_err)
        }
    });
    prim(engine, &rt, "%buffer-eol", |rt| {
        move |id: usize| -> Result<String, SteelErr> {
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
        move |id: usize, value: String| -> Result<(), SteelErr> {
            let id = visible_buffer_id(&rt, id)?;
            let eol = Eol::from_name(&value).ok_or_else(|| err(format!("unknown eol: {value}")))?;
            rt.editor.lock().buffer_mut(id).map_err(core_err)?.eol = eol;
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-encoding", |rt| {
        move |id: usize| -> Result<String, SteelErr> {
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
        move |id: usize, pos: usize, after: bool| -> Result<usize, SteelErr> {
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
