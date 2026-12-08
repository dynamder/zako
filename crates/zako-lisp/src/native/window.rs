//! Window / frame primitives.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::{key_to_u64, window_from_u64};

use super::{core_err, n, vector};
use crate::runtime::Runtime;

/// Rows kept in common between two screenfuls, like Emacs'
/// `next-screen-context-lines`.
const SCROLL_CONTEXT_LINES: usize = 2;

fn win_of(value: usize) -> zako_core::WindowId {
    window_from_u64(value as u64)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn("%selected-window", move || -> usize {
            key_to_u64(rt.editor.lock().selected_window_id()) as usize
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%window-list", move || -> SteelVal {
            let editor = rt.editor.lock();
            let ids: Vec<SteelVal> = editor
                .selected_frame()
                .leaves()
                .into_iter()
                .map(|id| n(key_to_u64(id) as usize))
                .collect();
            vector(ids)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-buffer",
            move |window: usize| -> Result<usize, SteelErr> {
                let editor = rt.editor.lock();
                Ok(key_to_u64(editor.window(win_of(window)).map_err(core_err)?.buffer) as usize)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-window-buffer!",
            move |window: usize, buffer: usize| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .set_window_buffer(
                        win_of(window),
                        zako_core::ids::buffer_from_u64(buffer as u64),
                    )
                    .map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-start",
            move |window: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .window(win_of(window))
                    .map_err(core_err)?
                    .start)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-window-start!",
            move |window: usize, start: usize| -> Result<(), SteelErr> {
                let mut editor = rt.editor.lock();
                editor.window_mut(win_of(window)).map_err(core_err)?.start = start;
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-rect",
            move |window: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let rect = editor.window(win_of(window)).map_err(core_err)?.rect;
                Ok(vector(vec![
                    n(rect.x as usize),
                    n(rect.y as usize),
                    n(rect.w as usize),
                    n(rect.h as usize),
                ]))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-body-height",
            move |window: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .window(win_of(window))
                    .map_err(core_err)?
                    .text_rows())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-width",
            move |window: usize| -> Result<usize, SteelErr> {
                Ok(rt
                    .editor
                    .lock()
                    .window(win_of(window))
                    .map_err(core_err)?
                    .rect
                    .w as usize)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%split-window",
            move |window: usize, side_by_side: bool| -> Result<usize, SteelErr> {
                let id = rt
                    .editor
                    .lock()
                    .split_window(win_of(window), side_by_side)
                    .map_err(core_err)?;
                Ok(key_to_u64(id) as usize)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%delete-window",
            move |window: usize| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .delete_window(win_of(window))
                    .map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn("%other-window", move || -> Result<usize, SteelErr> {
            let id = rt.editor.lock().other_window().map_err(core_err)?;
            Ok(key_to_u64(id) as usize)
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%select-window!",
            move |window: usize| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .select_window(win_of(window))
                    .map_err(core_err)
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-recenter!",
            move |window: usize| -> Result<(), SteelErr> {
                rt.editor.lock().recenter(win_of(window));
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%scroll-window!",
            move |window: usize, direction: i64| -> bool {
                rt.editor
                    .lock()
                    .scroll_window(win_of(window), direction, SCROLL_CONTEXT_LINES)
            },
        );
    }
}
