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
    (
        "minibuffer",
        include_str!("../../../lisp/core/minibuffer.scm"),
    ),
    ("commands", include_str!("../../../lisp/core/commands.scm")),
    ("scm", include_str!("../../../lisp/core/scm.scm")),
    (
        "command-loop",
        include_str!("../../../lisp/core/command-loop.scm"),
    ),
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
    path.to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"")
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
        if let Some(rest) = trimmed.strip_prefix("paste:") {
            let literal = rest.strip_prefix(' ').unwrap_or(rest);
            events.push(zako_core::InputEvent::Paste(literal.to_string()));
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
            events.push(zako_core::InputEvent::Key(zako_core::KeyInput::press(
                chord,
            )));
        }
    }
    events
}

pub fn init_path() -> PathBuf {
    zako_platform::init_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use parking_lot::Mutex;
    use zako_core::Editor;
    use zako_render::RenderSlot;

    use crate::runtime::Runtime;

    fn test_runtime() -> (
        Arc<Runtime>,
        crossbeam_channel::Sender<zako_core::InputEvent>,
    ) {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let render = RenderSlot::new();
        let (tx, rx) = crossbeam_channel::unbounded();
        let runtime = Runtime::new(
            editor,
            rx,
            render,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        (runtime, tx)
    }

    #[test]
    fn key_script_parsing() {
        let events = parse_key_script("# comment\nC-x C-s\ntext: hi 你\npaste: pasted\n");
        assert_eq!(events.len(), 2 + 4 + 1);
    }

    #[test]
    fn embedded_core_loads_and_interrupts() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("embedded core");

        engine
            .run("(define (zako-runaway) (let loop () (loop)))".to_string())
            .expect("define runaway");
        let controller = engine.get_thread_state_controller();
        let worker = controller.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            worker.interrupt();
        });

        let error = engine
            .call_function_by_name_with_args("zako-runaway", vec![])
            .expect_err("runaway should be interrupted");
        assert!(
            error.to_string().contains("Interrupted"),
            "unexpected error: {error}"
        );
        controller.resume();
        assert!(engine.run("(+ 1 2)".to_string()).is_ok());
    }
}
