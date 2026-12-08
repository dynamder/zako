//! Display / redisplay primitives. Scheme owns minibuffer and echo-area text;
//! this module only mirrors it into the snapshot builder.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;

use super::{core_err, err, n, vector};
use crate::runtime::Runtime;

/// Parse a Scheme-side colour name into a resolved colour.
fn parse_color(value: &str) -> Option<zako_core::Color> {
    use zako_core::Color;
    let name = value.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("none")
    {
        return None;
    }
    if let Some(hex) = name.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }
    Some(match name.to_ascii_lowercase().as_str() {
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "gray" | "grey" => Color::Gray,
        "dark-gray" | "dark-grey" => Color::DarkGray,
        "light-red" => Color::LightRed,
        "light-green" => Color::LightGreen,
        "light-yellow" => Color::LightYellow,
        "light-blue" => Color::LightBlue,
        "light-magenta" => Color::LightMagenta,
        "light-cyan" => Color::LightCyan,
        "white" => Color::White,
        _ => return None,
    })
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn(
            "%define-face",
            move |name: String,
                  fg: String,
                  bg: String,
                  bold: bool,
                  italic: bool,
                  underline: bool,
                  dim: bool|
                  -> usize {
                let mut editor = rt.editor.lock();
                let face = zako_core::Face {
                    fg: parse_color(&fg),
                    bg: parse_color(&bg),
                    bold,
                    italic,
                    underline,
                    dim,
                };
                editor.faces.define(&name, face).0 as usize
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn("%face-id", move |name: String| -> Result<usize, SteelErr> {
            rt.editor
                .lock()
                .faces
                .id(&name)
                .map(|id| id.0 as usize)
                .ok_or_else(|| err(format!("unknown face: {name}")))
        });
    }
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
