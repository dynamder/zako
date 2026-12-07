//! Display / redisplay primitives. Scheme owns minibuffer and echo-area text;
//! this module only mirrors it into the snapshot builder.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;

use super::{core_err, err, n, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn("%redisplay", move || {
            rt.redisplay();
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-minibuffer!",
            move |active: bool, prompt: String, input: String| {
                if active {
                    rt.set_minibuffer(Some((prompt, input)));
                } else {
                    rt.set_minibuffer(None);
                }
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn("%set-echo!", move |message: String, error: bool| {
            rt.set_echo(Some(message), error);
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%frame-size", move || -> SteelVal {
            let size = rt.editor.lock().size;
            vector(vec![n(size.0 as usize), n(size.1 as usize)])
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%resize-frame!", move |width: usize, height: usize| {
            rt.editor.lock().resize(
                width.min(u16::MAX as usize) as u16,
                height.min(u16::MAX as usize) as u16,
            );
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-display-option!",
            move |name: String, value: usize| -> Result<(), SteelErr> {
                let mut editor = rt.editor.lock();
                match name.as_str() {
                    "tab-width" => editor.options.tab_width = value.max(1),
                    "truncate-lines" => editor.options.truncate_lines = value != 0,
                    other => return Err(err(format!("unknown display option: {other}"))),
                }
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%set-mode-name!",
            move |id: usize, name: String| -> Result<(), SteelErr> {
                rt.editor
                    .lock()
                    .buffer_mut(buffer_from_u64(id as u64))
                    .map_err(core_err)?
                    .mode_name = name;
                Ok(())
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%window-scroll-by!",
            move |window: usize, delta: i64| -> Result<(), SteelErr> {
                let mut editor = rt.editor.lock();
                let (buffer_id, start) = {
                    let window = editor
                        .window(zako_core::ids::window_from_u64(window as u64))
                        .map_err(core_err)?;
                    (window.buffer, window.start)
                };
                let target_line = {
                    let buffer = editor.buffer(buffer_id).map_err(core_err)?;
                    let line = buffer.char_line(start) as i64 + delta;
                    line.clamp(0, buffer.line_count().saturating_sub(1) as i64) as usize
                };
                let new_start = {
                    let buffer = editor.buffer(buffer_id).map_err(core_err)?;
                    buffer.line_bounds(target_line).0
                };
                editor
                    .window_mut(zako_core::ids::window_from_u64(window as u64))
                    .map_err(core_err)?
                    .start = new_start;
                Ok(())
            },
        );
    }
}
