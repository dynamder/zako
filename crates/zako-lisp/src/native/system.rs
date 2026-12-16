//! Small system primitives: time, env, key parsing, string helpers.

use std::sync::Arc;
use std::time::{Duration, Instant};

use steel::SteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use zako_core::grapheme;

use super::register::prim;
use super::{b, err, s, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%doc-dir", |rt| {
        move || -> Result<String, steel::SteelErr> {
            rt.doc_dir()
                .map(|dir| dir.to_string_lossy().replace('\\', "/"))
                .ok_or_else(|| err("documentation is not available"))
        }
    });
    prim(engine, &rt, "%extension-status", |rt| {
        move |name: String| -> SteelVal {
            match rt.extension_status(&name) {
                Some(status) => s(status),
                None => b(false),
            }
        }
    });
    prim(engine, &rt, "%now-ms", |rt| {
        move || -> usize { rt.started.elapsed().as_millis() as usize }
    });
    prim(engine, &rt, "%quit!", |rt| {
        move || -> Result<(), steel::SteelErr> { rt.try_quit().map_err(err) }
    });
    prim(engine, &rt, "%quit?", |rt| move || -> bool { rt.is_quit() });
    engine.register_fn(
        "%ensure-eval-depth",
        |source: String| -> Result<bool, steel::SteelErr> {
            crate::engine::ensure_eval_depth(&source).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn(
        "%ensure-value-depth",
        |value: SteelVal| -> Result<bool, steel::SteelErr> {
            crate::engine::ensure_value_depth(&value).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn("%version", || -> String {
        zako_protocol::VERSION.to_string()
    });
    engine.register_fn("%getenv", |name: String| -> String {
        std::env::var(name).unwrap_or_default()
    });
    engine.register_fn("%key-char", |key: String| -> String {
        zako_core::key::key_char(&key)
            .map(|ch| ch.to_string())
            .unwrap_or_default()
    });
    engine.register_fn("%kbd", |spec: String| -> SteelVal {
        let chords: Vec<SteelVal> = zako_core::key::parse_kbd(&spec)
            .into_iter()
            .map(s)
            .collect();
        vector(chords)
    });
    engine.register_fn("%value->string", |value: SteelVal| -> String {
        match value {
            SteelVal::StringV(text) => text.to_string(),
            SteelVal::SymbolV(symbol) => symbol.to_string(),
            other => without_error_header(format!("{other}")),
        }
    });
    engine.register_fn("%string-drop-last", |text: String| -> String {
        grapheme::drop_last_grapheme(&text).to_string()
    });
    engine.register_fn("%display-width", |text: String| -> usize {
        grapheme::display_width_with_tabs(&text, 8)
    });
    prim(engine, &rt, "%sleep-ms", |rt| {
        move |millis: usize| -> Result<(), steel::SteelErr> {
            let deadline = Instant::now() + Duration::from_millis(millis as u64);
            loop {
                if rt.is_quit() || rt.interrupt_requested() {
                    return Err(err("Interrupted by user"));
                }
                let now = Instant::now();
                if now >= deadline {
                    return Ok(());
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
            }
        }
    });
}

/// Steel renders a raised value as `Error: <Kind>: <message>`; the echo area
/// wants the message only.
fn without_error_header(text: String) -> String {
    let message = text
        .strip_prefix("Error: ")
        .and_then(|rest| rest.split_once(": "))
        .map(|(_kind, message)| message.trim_start().to_string());
    message.unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_the_steel_error_header() {
        assert_eq!(
            without_error_header("Error: Generic:  Quit".to_string()),
            "Quit"
        );
        assert_eq!(
            without_error_header("Error: TypeMismatch: car expected a pair".to_string()),
            "car expected a pair"
        );
        assert_eq!(without_error_header("plain text".to_string()), "plain text");
    }
}
