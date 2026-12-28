//! Display / redisplay primitives. Scheme owns minibuffer and echo-area text;
//! this module only mirrors it into the snapshot builder.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;

use super::buffer::visible_buffer_id;
use super::register::prim;
use super::{core_err, err, n, s, vector};
use crate::runtime::Runtime;

const MAX_FRAME_SIDE: u16 = 1024;

fn frame_dimension(name: &str, value: i64) -> Result<u16, SteelErr> {
    u16::try_from(value)
        .ok()
        .filter(|side| *side <= MAX_FRAME_SIDE)
        .ok_or_else(|| err(format!("frame {name} out of range: {value}")))
}

fn invalid_color(name: &str) -> String {
    format!("invalid colour: {name} (expected a colour name or #RRGGBB)")
}

/// Resolve a Scheme-side colour name or `#RRGGBB` into a concrete colour.
///
/// An empty name, `default` and `none` mean "unset" and resolve to `None`.
/// Anything else is rejected, so a theme typo reaches Scheme as an error
/// instead of silently painting nothing.
fn parse_color(value: &str) -> Result<Option<zako_core::Color>, String> {
    use zako_core::Color;
    let name = value.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("none")
    {
        return Ok(None);
    }
    if let Some(hex) = name.strip_prefix('#') {
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid_color(name));
        }
        let rgb = u32::from_str_radix(hex, 16).map_err(|_| invalid_color(name))?;
        return Ok(Some(Color::Rgb(
            ((rgb >> 16) & 0xff) as u8,
            ((rgb >> 8) & 0xff) as u8,
            (rgb & 0xff) as u8,
        )));
    }
    let color = match name.to_ascii_lowercase().as_str() {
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
        _ => return Err(invalid_color(name)),
    };
    Ok(Some(color))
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
              -> Result<usize, SteelErr> {
            let face = zako_core::Face {
                fg: parse_color(&fg).map_err(err)?,
                bg: parse_color(&bg).map_err(err)?,
                bold,
                italic,
                underline,
                dim,
            };
            let id = rt.editor.lock().faces.define(&name, face);
            Ok(id.0 as usize)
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
        move |active: bool, prompt: String, input: String| -> Result<(), SteelErr> {
            if active {
                rt.set_minibuffer(Some((prompt, input))).map_err(core_err)?;
            } else {
                rt.set_minibuffer(None).map_err(core_err)?;
            }
            Ok(())
        }
    });
    prim(engine, &rt, "%minibuffer-window", |rt| {
        move || -> usize { key_to_u64(rt.editor.lock().minibuffer_window_id()) as usize }
    });
    prim(engine, &rt, "%minibuffer-buffer", |rt| {
        move || -> usize { key_to_u64(rt.editor.lock().minibuffer_buffer_id()) as usize }
    });
    prim(engine, &rt, "%minibuffer-height", |rt| {
        move || -> usize { rt.editor.lock().minibuffer_height() as usize }
    });
    prim(engine, &rt, "%set-minibuffer-height!", |rt| {
        move |height: i64| -> Result<(), SteelErr> {
            let height = u16::try_from(height)
                .map_err(|_| err(format!("minibuffer height out of range: {height}")))?;
            rt.editor
                .lock()
                .set_minibuffer_height(height)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%minibuffer-content", |rt| {
        move || -> Result<String, SteelErr> {
            rt.editor.lock().minibuffer_content().map_err(core_err)
        }
    });
    prim(engine, &rt, "%set-minibuffer-content!", |rt| {
        move |text: String| -> Result<(), SteelErr> {
            rt.editor
                .lock()
                .set_minibuffer_content(&text)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%set-minibuffer-active!", |rt| {
        move |active: bool| {
            rt.editor.lock().set_minibuffer_active(active);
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
            let size = rt.editor.lock().size();
            vector(vec![n(size.0 as usize), n(size.1 as usize)])
        }
    });
    prim(engine, &rt, "%resize-frame!", |rt| {
        move |width: i64, height: i64| -> Result<(), SteelErr> {
            rt.editor.lock().resize(
                frame_dimension("width", width)?,
                frame_dimension("height", height)?,
            );
            Ok(())
        }
    });
    prim(engine, &rt, "%set-display-option!", |rt| {
        move |name: String, value: i64| -> Result<(), SteelErr> {
            let mut editor = rt.editor.lock();
            match name.as_str() {
                "tab-width" => {
                    let width = usize::try_from(value)
                        .map_err(|_| err(format!("tab width out of range: {value}")))?;
                    editor.options.tab_width = width.max(1);
                }
                "insert-spaces" => {
                    let flag = usize::try_from(value)
                        .map_err(|_| err(format!("display option value out of range: {value}")))?;
                    editor.options.insert_spaces = flag != 0;
                }
                "truncate-lines" => {
                    let flag = usize::try_from(value)
                        .map_err(|_| err(format!("display option value out of range: {value}")))?;
                    editor.options.truncate_lines = flag != 0;
                }
                other => return Err(err(format!("unknown display option: {other}"))),
            }
            Ok(())
        }
    });
    prim(engine, &rt, "%set-mode-name!", |rt| {
        move |id: i64, name: String| -> Result<(), SteelErr> {
            let buffer = visible_buffer_id(&rt, id)?;
            rt.editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .mode_name = name;
            Ok(())
        }
    });
    prim(engine, &rt, "%minibuffer-state", |rt| {
        move || -> Result<SteelVal, SteelErr> {
            let editor = rt.editor.lock();
            match editor.minibuffer_state().map_err(core_err)? {
                Some((prompt, input)) => Ok(vector(vec![s(prompt), s(input)])),
                None => Ok(SteelVal::BoolV(false)),
            }
        }
    });
    prim(engine, &rt, "%set-diagnostic-face!", |rt| {
        move |severity: i64, face: i64| -> Result<(), SteelErr> {
            if !(1..=3).contains(&severity) {
                return Err(err(format!("unknown severity: {severity}")));
            }
            let raw =
                u16::try_from(face).map_err(|_| err(format!("face id out of range: {face}")))?;
            let face = zako_core::FaceId(raw);
            let mut editor = rt.editor.lock();
            if !editor.faces.contains(face) {
                return Err(err(format!("unknown face id: {raw}")));
            }
            editor.options.diagnostic_faces[severity as usize] = Some(face);
            Ok(())
        }
    });
    prim(engine, &rt, "%buffer-diagnostics-count", |rt| {
        move |id: i64| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, id)?;
            let editor = rt.editor.lock();
            let buffer = editor.buffer(buffer).map_err(core_err)?;
            Ok(buffer.diagnostics.len())
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use zako_core::Color;

    #[test]
    fn parses_hex_colours_in_any_case() {
        assert_eq!(
            parse_color("#0aB1c2"),
            Ok(Some(Color::Rgb(0x0a, 0xb1, 0xc2)))
        );
    }

    #[test]
    fn parses_names_and_unset_markers() {
        assert_eq!(parse_color("light-blue"), Ok(Some(Color::LightBlue)));
        assert_eq!(parse_color(" Grey "), Ok(Some(Color::Gray)));
        assert_eq!(parse_color(""), Ok(None));
        assert_eq!(parse_color("default"), Ok(None));
        assert_eq!(parse_color("NONE"), Ok(None));
    }

    #[test]
    fn rejects_malformed_hex_without_panicking() {
        for value in ["#ab😀", "#fff", "#gggggg", "#1234567", "#", "#12 456"] {
            assert!(parse_color(value).is_err(), "{value:?} should be rejected");
        }
    }

    #[test]
    fn rejects_unknown_names() {
        assert!(parse_color("gren").is_err());
        assert!(parse_color("rgb(1,2,3)").is_err());
    }
}
