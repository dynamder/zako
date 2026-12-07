//! Steel engine setup: embedded Scheme core, native registration, init files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::steel_vm::engine::Engine;

use crate::native;
use crate::runtime::Runtime;

/// Scheme core files, in load order. Embedded with `include_str!` so a
/// release binary does not depend on the checkout; `ZAKO_CORE_DIR` switches
/// to disk files for development and hot reload.
pub const CORE_FILES: &[(&str, &str)] = &[
    ("util", include_str!("../../../lisp/core/util.scm")),
    ("vars", include_str!("../../../lisp/core/vars.scm")),
    ("messages", include_str!("../../../lisp/core/messages.scm")),
    ("hooks", include_str!("../../../lisp/core/hooks.scm")),
    ("keymap", include_str!("../../../lisp/core/keymap.scm")),
    ("buffer", include_str!("../../../lisp/core/buffer.scm")),
    ("window", include_str!("../../../lisp/core/window.scm")),
    ("undo", include_str!("../../../lisp/core/undo.scm")),
    ("files", include_str!("../../../lisp/core/files.scm")),
    ("modes", include_str!("../../../lisp/core/modes.scm")),
    ("minibuffer", include_str!("../../../lisp/core/minibuffer.scm")),
    ("commands", include_str!("../../../lisp/core/commands.scm")),
    ("command-loop", include_str!("../../../lisp/core/command-loop.scm")),
    ("init", include_str!("../../../lisp/core/init.scm")),
];

pub fn core_source() -> String {
    let mut source = String::new();
    for (name, text) in CORE_FILES {
        source.push_str(&format!("; ==== lisp/core/{name}.scm ====\n"));
        source.push_str(text);
        if !text.ends_with('\n') {
            source.push('\n');
        }
    }
    source
}

pub fn load_core(engine: &mut Engine, core_dir: Option<&Path>) -> Result<(), String> {
    if let Some(dir) = core_dir {
        for (name, _) in CORE_FILES {
            let path = dir.join(format!("{name}.scm"));
            let source = format!("(load \"{}\")", scheme_path(&path));
            engine
                .run(source)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        return Ok(());
    }

    let source = core_source();
    engine
        .run(source)
        .map(|_| ())
        .map_err(|error| format!("loading embedded core: {error}"))
}

pub fn load_file(engine: &mut Engine, path: &Path) -> Result<(), String> {
    let source = format!("(load \"{}\")", scheme_path(path));
    match engine.run(source) {
        Ok(_) => Ok(()),
        Err(error) => {
            let detail = engine
                .raise_error_to_string(error)
                .unwrap_or_else(|| "no source information".to_string());
            Err(detail)
        }
    }
}

pub fn create_engine(runtime: &Arc<Runtime>) -> Engine {
    let mut engine = Engine::new();
    native::register(&mut engine, runtime.clone());
    engine
}

pub fn scheme_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").replace('"', "\\\"")
}

/// Parse a batch key script: one chord per token, `text: ...` for literal
/// input, `#` comments, blank lines ignored.
pub fn parse_key_script(text: &str) -> Vec<zako_core::InputEvent> {
    let mut events = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("text:") {
            let literal = rest.strip_prefix(' ').unwrap_or(rest);
            for ch in literal.chars() {
                events.push(zako_core::InputEvent::Key(zako_core::KeyInput::press(
                    ch.to_string(),
                )));
            }
            continue;
        }
        for chord in zako_core::key::parse_kbd(trimmed) {
            events.push(zako_core::InputEvent::Key(zako_core::KeyInput::press(chord)));
        }
    }
    events
}

pub fn init_path() -> PathBuf {
    zako_platform::init_file()
}
