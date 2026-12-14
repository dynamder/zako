//! Window / frame primitives.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::CoreError;
use zako_core::ids::{key_to_u64, window_from_u64};
use zako_core::pos::CharPos;

use super::register::prim;
use super::{core_err, n, vector};
use crate::runtime::Runtime;

/// Rows kept in common between two screenfuls, like Emacs'
/// `next-screen-context-lines`.
const SCROLL_CONTEXT_LINES: usize = 2;

fn win_of(value: usize) -> zako_core::WindowId {
    window_from_u64(value as u64)
}

fn window_error(value: usize) -> impl FnOnce(CoreError) -> SteelErr {
    move |error| match error {
        CoreError::NoSuchWindow(_) => core_err(CoreError::NoSuchWindow(value as u64)),
        error => core_err(error),
    }
}

fn window_or_error(
    editor: &zako_core::Editor,
    value: usize,
) -> Result<zako_core::WindowId, SteelErr> {
    let id = win_of(value);
    editor.window(id).map_err(window_error(value))?;
    Ok(id)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%selected-window", |rt| {
        move || -> usize { key_to_u64(rt.editor.lock().selected_window_id()) as usize }
    });
    prim(engine, &rt, "%window-list", |rt| {
        move || -> SteelVal {
            let editor = rt.editor.lock();
            let ids: Vec<SteelVal> = editor
                .selected_frame()
                .leaves()
                .into_iter()
                .map(|id| n(key_to_u64(id) as usize))
                .collect();
            vector(ids)
        }
    });
    prim(engine, &rt, "%window-buffer", |rt| {
        move |window: usize| -> Result<usize, SteelErr> {
            let editor = rt.editor.lock();
            Ok(key_to_u64(
                editor
                    .window(win_of(window))
                    .map_err(window_error(window))?
                    .buffer(),
            ) as usize)
        }
    });
    prim(engine, &rt, "%set-window-buffer!", |rt| {
        move |window: usize, buffer: usize| -> Result<(), SteelErr> {
            rt.editor
                .lock()
                .set_window_buffer(
                    win_of(window),
                    zako_core::ids::buffer_from_u64(buffer as u64),
                )
                .map_err(window_error(window))
        }
    });
    prim(engine, &rt, "%set-window-modeline!", |rt| {
        move |window: usize, text: String| -> Result<(), SteelErr> {
            let mut editor = rt.editor.lock();
            let target = editor
                .window_mut(win_of(window))
                .map_err(window_error(window))?;
            target.set_modeline_text(text);
            Ok(())
        }
    });
    prim(engine, &rt, "%window-modeline", |rt| {
        move |window: usize| -> Result<String, SteelErr> {
            let editor = rt.editor.lock();
            Ok(editor
                .window(win_of(window))
                .map_err(window_error(window))?
                .modeline_text()
                .to_string())
        }
    });
    prim(engine, &rt, "%window-start", |rt| {
        move |window: usize| -> Result<usize, SteelErr> {
            let mut editor = rt.editor.lock();
            Ok(editor
                .materialize_window_start(win_of(window))
                .map_err(window_error(window))?
                .get())
        }
    });
    prim(engine, &rt, "%set-window-start!", |rt| {
        move |window: usize, start: usize| -> Result<(), SteelErr> {
            let mut editor = rt.editor.lock();
            editor
                .set_window_start(win_of(window), CharPos::new(start))
                .map_err(window_error(window))?;
            Ok(())
        }
    });
    prim(engine, &rt, "%window-rect", |rt| {
        move |window: usize| -> Result<SteelVal, SteelErr> {
            let editor = rt.editor.lock();
            let rect = editor
                .window(win_of(window))
                .map_err(window_error(window))?
                .rect();
            Ok(vector(vec![
                n(rect.x as usize),
                n(rect.y as usize),
                n(rect.w as usize),
                n(rect.h as usize),
            ]))
        }
    });
    prim(engine, &rt, "%window-body-height", |rt| {
        move |window: usize| -> Result<usize, SteelErr> {
            Ok(rt
                .editor
                .lock()
                .window(win_of(window))
                .map_err(window_error(window))?
                .text_rows())
        }
    });
    prim(engine, &rt, "%window-visible-range", |rt| {
        move |window: usize| -> Result<SteelVal, SteelErr> {
            let editor = rt.editor.lock();
            let (start, end) = editor
                .visible_range(win_of(window))
                .map_err(window_error(window))?;
            Ok(vector(vec![n(start.get()), n(end.get())]))
        }
    });
    prim(engine, &rt, "%window-width", |rt| {
        move |window: usize| -> Result<usize, SteelErr> {
            Ok(rt
                .editor
                .lock()
                .window(win_of(window))
                .map_err(window_error(window))?
                .rect()
                .w as usize)
        }
    });
    prim(engine, &rt, "%split-window", |rt| {
        move |window: usize, side_by_side: bool| -> Result<usize, SteelErr> {
            match rt.editor.lock().split_window(win_of(window), side_by_side) {
                Ok(id) => Ok(key_to_u64(id) as usize),
                // Scheme's split commands are best-effort: a window that cannot
                // hold two text rows simply refuses instead of failing the key.
                Err(zako_core::CoreError::WindowTooSmall) => Ok(0),
                Err(error) => Err(window_error(window)(error)),
            }
        }
    });
    prim(engine, &rt, "%delete-window", |rt| {
        move |window: usize| -> Result<(), SteelErr> {
            rt.editor
                .lock()
                .delete_window(win_of(window))
                .map_err(window_error(window))
        }
    });
    prim(engine, &rt, "%other-window", |rt| {
        move || -> Result<usize, SteelErr> {
            let id = rt.editor.lock().other_window().map_err(core_err)?;
            Ok(key_to_u64(id) as usize)
        }
    });
    prim(engine, &rt, "%select-window!", |rt| {
        move |window: usize| -> Result<(), SteelErr> {
            rt.editor
                .lock()
                .select_window(win_of(window))
                .map_err(window_error(window))
        }
    });
    prim(engine, &rt, "%window-recenter!", |rt| {
        move |window: usize| -> Result<(), SteelErr> {
            let mut editor = rt.editor.lock();
            let window = window_or_error(&editor, window)?;
            editor.recenter(window);
            Ok(())
        }
    });
    prim(engine, &rt, "%scroll-window!", |rt| {
        move |window: usize, direction: i64| -> Result<bool, SteelErr> {
            let mut editor = rt.editor.lock();
            let window = window_or_error(&editor, window)?;
            Ok(editor.scroll_window(window, direction, SCROLL_CONTEXT_LINES))
        }
    });
}
