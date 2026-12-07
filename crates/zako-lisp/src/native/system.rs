//! Small system primitives: time, env, key parsing, string helpers.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::SteelVal;
use zako_core::grapheme;

use super::{n, s, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn("%now-ms", move || -> usize {
            rt.started.elapsed().as_millis() as usize
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%quit!", move || {
            rt.request_quit();
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%quit?", move || -> bool { rt.is_quit() });
    }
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
            other => format!("{other}"),
        }
    });
    engine.register_fn("%string-drop-last", |text: String| -> String {
        grapheme::drop_last_grapheme(&text).to_string()
    });
    engine.register_fn("%display-width", |text: String| -> usize {
        grapheme::display_width_with_tabs(&text, 8)
    });
    engine.register_fn("%sleep-ms", |millis: usize| {
        std::thread::sleep(std::time::Duration::from_millis(millis as u64));
    });
    let _ = n(0);
}
