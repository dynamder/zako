//! Display / redisplay primitives. Scheme owns minibuffer and echo-area text;
//! this module only mirrors it into the snapshot builder.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;

use super::register::prim;
use super::{core_err, err, n, s, vector};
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
    prim(engine, &rt, "%define-face", |rt| {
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
        }
    });
    prim(engine, &rt, "%face-id", |rt| {
        move |name: String| -> Result<usize, SteelErr> {
            rt.editor
                .lock()
                .faces
                .id(&name)
                .map(|id| id.0 as usize)
                .ok_or_else(|| err(format!("unknown face: {name}")))
        }
    });
    prim(engine, &rt, "%redisplay", |rt| {
        move || {
            rt.redisplay();
        }
    });
    prim(engine, &rt, "%set-minibuffer!", |rt| {
        move |active: bool, prompt: String, input: String| {
            if active {
                rt.set_minibuffer(Some((prompt, input)));
            } else {
                rt.set_minibuffer(None);
            }
        }
    });
    prim(engine, &rt, "%set-echo!", |rt| {
        move |message: String, error: bool| {
            rt.set_echo(Some(message), error);
        }
    });
    prim(engine, &rt, "%frame-text", |rt| {
        move || -> String { rt.view().frame_text() }
    });
    prim(engine, &rt, "%frame-snapshot", |rt| {
        move || -> String {
            let frame = rt.view();
            let editor = rt.editor.lock();
            crate::frame_text::snapshot(&frame, &editor)
        }
    });
    prim(engine, &rt, "%frame-row", |rt| {
        move |row: usize| -> String { rt.view().row_text(row.saturating_sub(1)) }
    });
    prim(engine, &rt, "%frame-face", |rt| {
        move |row: usize, col: usize| -> String {
            rt.view()
                .face_at(row.saturating_sub(1), col.saturating_sub(1))
                .unwrap_or("")
                .to_string()
        }
    });
    prim(engine, &rt, "%frame-cursor", |rt| {
        move || -> SteelVal {
            match rt.view().cursor {
                Some((col, row)) => vector(vec![n(col as usize + 1), n(row as usize + 1)]),
                None => SteelVal::BoolV(false),
            }
        }
    });
    prim(engine, &rt, "%frame-size", |rt| {
        move || -> SteelVal {
            let size = rt.editor.lock().size;
            vector(vec![n(size.0 as usize), n(size.1 as usize)])
        }
    });
    prim(engine, &rt, "%resize-frame!", |rt| {
        move |width: usize, height: usize| {
            rt.editor.lock().resize(
                width.min(u16::MAX as usize) as u16,
                height.min(u16::MAX as usize) as u16,
            );
        }
    });
    prim(engine, &rt, "%set-display-option!", |rt| {
        move |name: String, value: usize| -> Result<(), SteelErr> {
            let mut editor = rt.editor.lock();
            match name.as_str() {
                "tab-width" => editor.options.tab_width = value.max(1),
                "truncate-lines" => editor.options.truncate_lines = value != 0,
                other => return Err(err(format!("unknown display option: {other}"))),
            }
            Ok(())
        }
    });
    prim(engine, &rt, "%set-mode-name!", |rt| {
        move |id: usize, name: String| -> Result<(), SteelErr> {
            rt.editor
                .lock()
                .buffer_mut(buffer_from_u64(id as u64))
                .map_err(core_err)?
                .mode_name = name;
            Ok(())
        }
    });
    prim(engine, &rt, "%minibuffer-state", |rt| {
        move || -> SteelVal {
            let editor = rt.editor.lock();
            match &editor.chrome.minibuffer {
                Some((prompt, input)) => vector(vec![s(prompt.clone()), s(input.clone())]),
                None => SteelVal::BoolV(false),
            }
        }
    });
    prim(engine, &rt, "%set-diagnostic-face!", |rt| {
        move |severity: usize, face: usize| -> Result<(), SteelErr> {
            if !(1..=3).contains(&severity) {
                return Err(err(format!("unknown severity: {severity}")));
            }
            rt.editor.lock().options.diagnostic_faces[severity] =
                Some(zako_core::FaceId(face as u16));
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-diagnostics-count", |rt| {
        move |id: usize| -> Result<usize, SteelErr> {
            let editor = rt.editor.lock();
            let buffer = editor
                .buffers
                .get(buffer_from_u64(id as u64))
                .ok_or_else(|| err("no such buffer"))?;
            Ok(buffer.diagnostics.len())
        }
    });
}
