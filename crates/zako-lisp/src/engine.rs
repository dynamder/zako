//! Steel engine setup: loading the on-disk Scheme core, native registration and
//! init files. The core is never embedded in the binary.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::steel_vm::engine::Engine;

use crate::native;
use crate::runtime::Runtime;

/// Load the Scheme core from disk.
///
/// There is no file list here on purpose: `init.scm` is the entry module and
/// every other file declares its own `require`/`provide` edges. Adding a core
/// file means adding a `require` line in Scheme, not editing Rust.
pub fn load_core(engine: &mut Engine, core_dir: Option<&Path>) -> Result<(), String> {
    let dir = match core_dir {
        Some(dir) => dir.to_path_buf(),
        None => zako_platform::core_dir().ok_or_else(|| {
            "cannot find lisp/core; set ZAKO_CORE_DIR to the directory holding init.scm"
                .to_string()
        })?,
    };
    let entry = dir.join("init.scm");
    if !entry.is_file() {
        return Err(format!("missing core entry point: {}", entry.display()));
    }
    // The entry is `load`ed, not `require`d: every module it pulls in binds its
    // exports into the entry's scope, which for a loaded file is the global
    // environment. That keeps the editor's top level (user `eval`, test
    // scripts, the Rust-called `command-loop`) seeing the whole core.
    let source = format!("(load \"{}\")", scheme_path(&entry));
    engine
        .run(source)
        .map_err(|error| format!("{}: {error}", entry.display()))?;
    Ok(())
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
            tx.clone(),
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
    fn scheme_buffers_get_highlight_runs() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");

        engine
            .run(
                r#"
                (let ((buffer (get-buffer-create "*highlight-test*")))
                  (set-buffer buffer)
                  (insert "(define x 1) ; note")
                  (%set-buffer-language! buffer "scheme")
                  (%redisplay))
                "#
                .to_string(),
            )
            .expect("highlight pass");

        let editor = runtime.editor.lock();
        let buffer = editor
            .buffers
            .get(editor.current_buffer)
            .expect("current buffer");
        let layer = buffer.highlight.as_ref().expect("highlight layer");
        let keyword = editor.faces.id("keyword").expect("keyword face");
        let comment = editor.faces.id("comment").expect("comment face");
        assert!(
            layer.runs.iter().any(|run| run.face == keyword),
            "no keyword run: {:?}",
            layer.runs
        );
        assert!(
            layer.runs.iter().any(|run| run.face == comment),
            "no comment run: {:?}",
            layer.runs
        );
    }

    #[test]
    fn async_events_reach_the_event_stream() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");

        runtime.post("test-topic", "42");
        let value = engine
            .run("(let ((event (%next-event))) (vector-ref event 1))".to_string())
            .expect("async event should be queued")
            .pop()
            .expect("one value");
        match value {
            steel::SteelVal::StringV(text) => assert_eq!(text.as_str(), "test-topic"),
            other => panic!("unexpected event value: {other:?}"),
        }
    }

    #[test]
    fn core_loads_and_interrupts() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");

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
