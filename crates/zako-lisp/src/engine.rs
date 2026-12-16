//! Steel engine setup: loading the on-disk Scheme core, native registration and
//! init files. The core is never embedded in the binary.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::steel_vm::engine::Engine;

use crate::native;
use crate::runtime::Runtime;

/// Load the Scheme core from disk.
///
/// `init.scm` is the entry module and every module it pulls in declares its own
/// `require`/`provide` edges. Only the modules that replace built-ins the rest
/// of the core depends on (`with-handler`, `eval`) are loaded ahead of it.
pub fn resolve_core_dir(core_dir: Option<&Path>) -> Result<PathBuf, String> {
    match core_dir {
        Some(dir) => Ok(dir.to_path_buf()),
        None => zako_platform::core_dir().ok_or_else(|| {
            "cannot find lisp/core; set ZAKO_CORE_DIR to the directory holding init.scm".to_string()
        }),
    }
}

pub fn load_core(engine: &mut Engine, core_dir: Option<&Path>) -> Result<(), String> {
    let dir = resolve_core_dir(core_dir)?;
    load_core_from(engine, &dir)
}

fn load_core_from(engine: &mut Engine, dir: &Path) -> Result<(), String> {
    capture_raw_eval_primitives(engine)?;
    // These replace Steel built-ins, so they have to be in scope before any
    // module that uses the replacements is loaded.
    load_module(engine, dir, "handler.scm")?;
    load_module(engine, dir, "eval-raw.scm")?;
    load_module(engine, dir, "eval.scm")?;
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
    // Loading the core imports `steel/base` into the module scope, which
    // binds `eval` back to the native primitive. Re-install the wrapper once
    // the imports are done so user scripts and the event loop see it.
    load_module(engine, dir, "eval.scm")?;
    guard_eval_bindings(engine)?;
    scrub_client_eval_primitives(engine);
    Ok(())
}

fn scrub_client_eval_primitives(engine: &mut Engine) {
    for name in [
        "%client-eval-begin!",
        "%client-eval-end!",
        "%client-eval-result!",
        "%client-eval-failed!",
        "%end-async-event!",
        "%async-scope-enter!",
        "%async-scope-leave!",
        "%load-path-enter!",
        "%load-path-leave!",
    ] {
        engine.register_value(name, steel::SteelVal::Void);
    }
}

fn capture_raw_eval_primitives(engine: &mut Engine) -> Result<(), String> {
    let base = engine
        .builtin_modules()
        .get("steel/base")
        .ok_or_else(|| "missing steel/base module".to_string())?;
    for (raw, name) in [
        ("%raw-eval-string-primitive", "eval-string"),
        ("%raw-load-primitive", "load"),
        ("%raw-eval-bang-primitive", "eval!"),
        ("%raw-read-bang-primitive", "read!"),
        ("%raw-run-bang-primitive", "run!"),
        ("%raw-expand-bang-primitive", "expand!"),
        ("%raw-emit-expanded-primitive", "emit-expanded"),
        ("%raw-load-expanded-primitive", "load-expanded"),
        ("%raw-engine-add-module-primitive", "Engine::add-module"),
        ("%raw-expand-syntax-primitive", "#%expand"),
    ] {
        let value = base
            .try_get_ref(name)
            .ok_or_else(|| format!("missing steel/base primitive: {name}"))?;
        engine.register_value(raw, value);
    }
    for (raw, name) in [
        ("%raw-read-primitive", "read"),
        ("%raw-read-syntax-object-primitive", "read-syntax-object"),
    ] {
        let value = engine
            .extract_value(name)
            .map_err(|error| format!("missing global primitive {name}: {error}"))?;
        engine.register_value(raw, value);
    }
    Ok(())
}

fn guard_eval_bindings(engine: &mut Engine) -> Result<(), String> {
    let bindings = [
        ("eval-string", "eval-string"),
        ("load", "load"),
        ("eval", "eval"),
        ("eval!", "%guarded-eval-bang"),
        ("read!", "%guarded-read-bang"),
        ("read", "%guarded-read"),
        ("read-syntax-object", "%guarded-read-syntax-object"),
        ("run!", "%guarded-run-bang"),
        ("expand!", "%guarded-expand-bang"),
        ("emit-expanded", "%guarded-emit-expanded"),
        ("load-expanded", "%guarded-load-expanded"),
        ("Engine::add-module", "%guarded-engine-add-module"),
        ("Engine::new", "%guarded-engine-new"),
        ("#%expand", "%guarded-expand-syntax"),
    ]
    .into_iter()
    .map(|(name, guarded)| {
        let value = engine
            .extract_value(guarded)
            .map_err(|error| format!("missing guarded binding {guarded}: {error}"))?;
        Ok((name, value))
    })
    .collect::<Result<Vec<_>, String>>()?;

    for (name, value) in &bindings {
        if engine.update_value(name, value.clone()).is_none() {
            engine.register_value(name, value.clone());
        }
    }

    const BLOCKED_READER_BINDINGS: &[&str] = &[
        "new-reader",
        "reader-push-string",
        "reader-read-one",
        "reader-empty?",
        "reader-read-one-syntax-object",
    ];
    let is_alias_of = |name: &str, base: &str| {
        name == base
            || name
                .rsplit_once('.')
                .is_some_and(|(_, suffix)| suffix == base)
    };

    let module_names = engine
        .builtin_modules()
        .inner()
        .keys()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    for module_name in module_names {
        let blocked = module_name == "#%private/steel/reader";
        let Some(existing) = engine.builtin_modules().get(&module_name) else {
            continue;
        };
        let names = existing.names();
        let replace = bindings
            .iter()
            .any(|(name, _)| names.iter().any(|existing| existing == name));
        if !replace && !blocked {
            continue;
        }
        let mut module =
            steel::steel_vm::builtin::BuiltInModule::new(existing.name()).with_module(existing);
        for (name, value) in &bindings {
            if names.iter().any(|existing| existing == name) {
                module.register_value(name, value.clone());
            }
        }
        if blocked {
            for name in BLOCKED_READER_BINDINGS {
                module.remove(name);
            }
        }
        engine.register_module(module);
    }

    let globals = engine
        .globals()
        .iter()
        .map(|name| name.resolve().to_string())
        .collect::<Vec<_>>();
    for name in globals {
        let replacement = bindings
            .iter()
            .find(|(base, _)| is_alias_of(&name, base))
            .map(|(_, value)| value.clone())
            .or_else(|| {
                BLOCKED_READER_BINDINGS
                    .iter()
                    .any(|base| is_alias_of(&name, base))
                    .then_some(steel::SteelVal::Void)
            });
        let Some(value) = replacement else {
            continue;
        };
        if engine.update_value(&name, value.clone()).is_none() {
            engine.register_value(&name, value);
        }
    }
    Ok(())
}

fn load_module(engine: &mut Engine, dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(name);
    if !path.is_file() {
        return Err(format!("missing core prelude: {}", path.display()));
    }
    let source = format!("(load \"{}\")", scheme_path(&path));
    engine
        .run(source)
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Reject paths that cannot be read as a Scheme file, with a message that
/// always names the path. Callers use this before handing the path to Steel,
/// whose own `load` reports only the bare OS error.
pub fn ensure_readable_file(path: &Path) -> Result<(), String> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(metadata) if metadata.is_dir() => {
            Err(format!("cannot read {}: is a directory", path.display()))
        }
        Ok(_) => Err(format!(
            "cannot read {}: is not a regular file",
            path.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("cannot read {}: not found", path.display()))
        }
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// Deepest delimiter nesting Steel is allowed to read and compile.
///
/// Steel's reader, compiler and VM recurse per nested form. This limit keeps
/// that recursion well inside the owner thread stack, so a hostile source is
/// rejected as data instead of aborting the process.
pub const MAX_EVAL_DEPTH: usize = 1024;

/// Reject a source string that is nested too deeply for the engine stack.
pub fn ensure_eval_depth(source: &str) -> Result<(), String> {
    ensure_source_depth(source, None, &mut HashSet::new())
}

/// Read `path` and reject it when loading it would overflow the engine stack.
pub fn ensure_file_depth(path: &Path) -> Result<(), String> {
    ensure_file_depth_inner(path, &mut HashSet::new())
}

/// Reject a nested Scheme value before printing or re-reading it.
pub fn ensure_value_depth(value: &steel::SteelVal) -> Result<(), String> {
    use steel::SteelVal;

    const MAX_NODES: usize = 1_000_000;

    let mut stack = vec![(value.clone(), 0usize)];
    let mut nodes = 0usize;
    while let Some((current, depth)) = stack.pop() {
        if depth > MAX_EVAL_DEPTH {
            return Err(format!(
                "value nests {depth} levels deep; the editor accepts at most {MAX_EVAL_DEPTH}"
            ));
        }
        nodes += 1;
        if nodes > MAX_NODES {
            return Err("value is too large to evaluate".to_string());
        }
        match current {
            SteelVal::ListV(list) => {
                for item in list.iter() {
                    stack.push((item.clone(), depth + 1));
                }
            }
            SteelVal::VectorV(vector) => {
                for item in vector.iter() {
                    stack.push((item.clone(), depth + 1));
                }
            }
            SteelVal::Pair(pair) => {
                stack.push((pair.car(), depth + 1));
                stack.push((pair.cdr(), depth + 1));
            }
            _ => {}
        }
    }
    Ok(())
}

fn ensure_source_depth(
    source: &str,
    base_dir: Option<&Path>,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let depth = nesting_depth(source);
    if depth > MAX_EVAL_DEPTH {
        return Err(format!(
            "source nests {depth} levels deep; the editor accepts at most {MAX_EVAL_DEPTH}"
        ));
    }
    ensure_required_files(source, base_dir, visited)
}

fn ensure_file_depth_inner(path: &Path, visited: &mut HashSet<PathBuf>) -> Result<(), String> {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(key) {
        return Ok(());
    }
    ensure_readable_file(path)?;
    let bytes =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let source = String::from_utf8_lossy(&bytes);
    let base = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    ensure_source_depth(&source, base, visited)
        .map_err(|message| format!("{}: {message}", path.display()))
}

fn ensure_required_files(
    source: &str,
    base_dir: Option<&Path>,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let base = base_dir.unwrap_or_else(|| Path::new(""));
    for (directive, raw) in source_paths(source) {
        let path = PathBuf::from(&raw);
        let absolute = path.is_absolute();
        let candidate = if absolute { path } else { base.join(&path) };
        match directive {
            Directive::Require => {
                if candidate.is_file() {
                    ensure_file_depth_inner(&candidate, visited)?;
                }
            }
            Directive::Load => {
                if candidate.is_file() {
                    ensure_file_depth_inner(&candidate, visited)?;
                } else if absolute || base_dir.is_some() {
                    ensure_readable_file(&candidate)?;
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Directive {
    Require,
    Load,
}

fn source_paths(source: &str) -> Vec<(Directive, String)> {
    struct Frame {
        first: bool,
        directive: Option<Directive>,
        inherited_require: bool,
    }

    let mut paths = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    let mut chars = source.chars().peekable();
    let active_require = |frames: &[Frame]| frames.iter().any(|frame| frame.inherited_require);

    while let Some(ch) = chars.next() {
        match ch {
            ';' => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '#' if chars.peek() == Some(&'|') => {
                chars.next();
                skip_block_comment(&mut chars);
            }
            '#' if chars.peek() == Some(&'\\') => {
                chars.next();
                chars.next();
            }
            '"' => {
                let text = read_string(&mut chars);
                if let Some(frame) = frames.last_mut() {
                    frame.first = false;
                    match frame.directive {
                        Some(Directive::Require) | Some(Directive::Load) => {
                            paths.push((frame.directive.expect("matched"), text));
                        }
                        None if frame.inherited_require => {
                            paths.push((Directive::Require, text));
                        }
                        None => {}
                    }
                }
            }
            '(' | '[' => {
                let inherit = active_require(&frames)
                    || frames
                        .last()
                        .is_some_and(|frame| frame.directive == Some(Directive::Require));
                if let Some(frame) = frames.last_mut() {
                    frame.first = false;
                }
                frames.push(Frame {
                    first: true,
                    directive: None,
                    inherited_require: inherit,
                });
            }
            ')' | ']' => {
                frames.pop();
            }
            ch if ch.is_whitespace() => {}
            ch => {
                let mut atom = String::from(ch);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace()
                        || matches!(next, '(' | ')' | '[' | ']' | '"' | '\'' | ';' | ',')
                    {
                        break;
                    }
                    atom.push(next);
                    chars.next();
                }
                let Some(frame) = frames.last_mut() else {
                    continue;
                };
                if frame.first {
                    frame.directive = match atom.as_str() {
                        "require" => Some(Directive::Require),
                        "load" => Some(Directive::Load),
                        _ => None,
                    };
                    frame.first = false;
                }
            }
        }
    }
    paths
}

#[cfg(test)]
fn require_paths(source: &str) -> Vec<String> {
    source_paths(source)
        .into_iter()
        .filter(|(directive, _)| *directive == Directive::Require)
        .map(|(_, path)| path)
        .collect()
}

fn skip_block_comment(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    let mut depth = 1usize;
    while let Some(ch) = chars.next() {
        if ch == '#' && chars.peek() == Some(&'|') {
            chars.next();
            depth += 1;
        } else if ch == '|' && chars.peek() == Some(&'#') {
            chars.next();
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
    }
}

fn read_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => {
                if let Some(escaped) = chars.next() {
                    match escaped {
                        'n' => text.push('\n'),
                        'r' => text.push('\r'),
                        't' => text.push('\t'),
                        other => text.push(other),
                    }
                }
            }
            other => text.push(other),
        }
    }
    text
}

/// Deepest reader recursion in `source`, counting both delimiters and reader
/// prefixes, ignoring strings, comments and character literals. An
/// over-estimate is safe: it only rejects more eagerly.
fn nesting_depth(source: &str) -> usize {
    #[derive(Clone, Copy)]
    enum Frame {
        List,
        Prefix,
    }

    fn is_delimiter(ch: char) -> bool {
        ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | '"' | ';' | '\'' | '`' | ',')
    }

    fn consume_atom(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
        while chars.peek().is_some_and(|next| !is_delimiter(*next)) {
            chars.next();
        }
    }

    fn finish_datum(stack: &mut Vec<Frame>) {
        while matches!(stack.last(), Some(Frame::Prefix)) {
            stack.pop();
        }
    }

    let mut stack = Vec::new();
    let mut deepest = 0usize;
    let mut chars = source.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            ';' => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut escaped = false;
                for next in chars.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if next == '\\' {
                        escaped = true;
                    } else if next == '"' {
                        break;
                    }
                }
                finish_datum(&mut stack);
            }
            '#' => match chars.peek().copied() {
                Some('|') => {
                    chars.next();
                    skip_block_comment(&mut chars);
                }
                Some('\\') => {
                    chars.next();
                    if chars.next().is_some_and(|first| !is_delimiter(first)) {
                        consume_atom(&mut chars);
                    }
                    finish_datum(&mut stack);
                }
                Some('\'') | Some(';') => {
                    chars.next();
                    stack.push(Frame::Prefix);
                    deepest = deepest.max(stack.len());
                }
                Some('(') | Some('[') => {
                    chars.next();
                    stack.push(Frame::List);
                    deepest = deepest.max(stack.len());
                }
                _ => {
                    consume_atom(&mut chars);
                    finish_datum(&mut stack);
                }
            },
            '\'' | '`' => {
                stack.push(Frame::Prefix);
                deepest = deepest.max(stack.len());
            }
            ',' => {
                if chars.peek() == Some(&'@') {
                    chars.next();
                }
                stack.push(Frame::Prefix);
                deepest = deepest.max(stack.len());
            }
            '(' | '[' => {
                stack.push(Frame::List);
                deepest = deepest.max(stack.len());
            }
            ')' | ']' => {
                if matches!(stack.last(), Some(Frame::List)) {
                    stack.pop();
                }
                finish_datum(&mut stack);
            }
            ch if ch.is_whitespace() => {}
            _ => {
                consume_atom(&mut chars);
                finish_datum(&mut stack);
            }
        }
    }
    deepest
}

pub fn load_file(engine: &mut Engine, path: &Path) -> Result<(), String> {
    ensure_file_depth(path)?;
    let source = format!("(load \"{}\")", scheme_path(path));
    match engine.run(source) {
        Ok(_) => Ok(()),
        Err(error) => {
            let fallback = format!("{error}");
            let detail = engine.raise_error_to_string(error).unwrap_or(fallback);
            Err(format!("{}: {detail}", path.display()))
        }
    }
}

pub fn create_engine(runtime: &Arc<Runtime>) -> Engine {
    let mut engine = Engine::new();
    native::register(&mut engine, runtime.clone());
    for extension in runtime.extensions() {
        extension.register(&mut engine, runtime.clone());
    }
    engine
}

/// Create an engine, load the Scheme core and publish the visible globals.
pub fn bootstrap(runtime: &Arc<Runtime>, core_dir: Option<&Path>) -> Result<Engine, String> {
    let mut engine = create_engine(runtime);
    let dir = resolve_core_dir(core_dir)?;
    runtime.set_core_dir(&dir);
    load_core_from(&mut engine, &dir)?;
    for extension in runtime.extensions() {
        if let Err(error) = extension.load(&mut engine, &dir) {
            let message = format!("extension {}: {error}", extension.name());
            runtime.set_echo(Some(message.clone()), true);
            eprintln!("zako: {message}");
        }
    }
    runtime.set_globals(
        engine
            .globals()
            .iter()
            .map(|name| name.resolve().to_string())
            .collect(),
    );
    Ok(engine)
}

pub fn scheme_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"")
}

pub fn init_path() -> PathBuf {
    zako_platform::init_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use parking_lot::Mutex;
    use zako_core::Editor;
    use zako_core::pos::CharPos;
    use zako_render::RenderSlot;

    use crate::runtime::Runtime;
    use crate::task::{TaskResult, WaitOutcome};
    use zako_protocol::{ClientEnvelope, ClientId, ClientMessage, ServerEnvelope, SessionId};

    fn test_runtime() -> (
        Arc<Runtime>,
        crossbeam_channel::Sender<ClientEnvelope>,
        crossbeam_channel::Receiver<ServerEnvelope>,
    ) {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let render = RenderSlot::new();
        let (request_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, reply_rx) = crossbeam_channel::unbounded();
        let runtime = Runtime::new(
            editor,
            mailbox,
            replies,
            zako_protocol::ReplyRoutes::new(),
            render,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            std::env::current_dir().unwrap_or_default(),
            Default::default(),
        );
        (runtime, request_tx, reply_rx)
    }

    fn send_key(tx: &crossbeam_channel::Sender<ClientEnvelope>, key: &str) {
        tx.send(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Attach {
                role: zako_protocol::ClientRole::Tui,
                cwd: std::path::PathBuf::from("."),
                name: "test".to_string(),
            },
        })
        .expect("queue attach");
        tx.send(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Input(zako_core::InputEvent::Key(zako_core::KeyInput::press(key))),
        })
        .expect("queue key");
    }

    #[test]
    fn scheme_buffers_get_highlight_runs() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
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
        let buffer = editor.current_buffer();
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
        let (runtime, _tx, _replies) = test_runtime();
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
    fn input_events_reach_the_event_pump() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");

        send_key(&tx, "C-f");
        let value = engine
            .run("(let ((event (%next-event))) (vector-ref event 1))".to_string())
            .expect("key should be delivered")
            .pop()
            .expect("one value");
        match value {
            steel::SteelVal::StringV(text) => assert_eq!(text.as_str(), "C-f"),
            other => panic!("unexpected event value: {other:?}"),
        }
    }

    #[test]
    fn async_is_delivered_before_queued_input() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");

        runtime.post("test-topic", "payload");
        send_key(&tx, "C-f");

        let first = engine
            .run("(vector-ref (%next-event) 0)".to_string())
            .expect("async should be delivered")
            .pop()
            .expect("one value");
        assert!(matches!(first, steel::SteelVal::StringV(ref text) if text.as_str() == "async"));
        let second = engine
            .run("(vector-ref (%next-event) 1)".to_string())
            .expect("key should follow")
            .pop()
            .expect("one value");
        assert!(matches!(second, steel::SteelVal::StringV(ref text) if text.as_str() == "C-f"));
    }

    #[test]
    fn view_is_pure_and_does_not_move_the_model() {
        let (runtime, _tx, _replies) = test_runtime();
        {
            let mut editor = runtime.editor.lock();
            editor
                .current_buffer_mut()
                .insert(CharPos::ZERO, "hello\nworld\n")
                .expect("insert");
            editor.current_buffer_mut().set_point(CharPos::new(8));
            let selected = editor.selected_window_id();
            editor.ensure_point_visible(selected);
        }
        runtime.finalize();

        let before = {
            let editor = runtime.editor.lock();
            (
                editor.size(),
                editor.current_buffer().point(),
                editor.window(editor.selected_window_id()).unwrap().start(),
            )
        };
        let version = runtime.committed_version();
        let first = runtime.view();
        let second = runtime.view();

        assert_eq!(first, second);
        assert_eq!(runtime.committed_version(), version);
        let after = {
            let editor = runtime.editor.lock();
            (
                editor.size(),
                editor.current_buffer().point(),
                editor.window(editor.selected_window_id()).unwrap().start(),
            )
        };
        assert_eq!(before, after);
    }

    #[test]
    fn tasks_finish_and_await() {
        let (runtime, _tx, _replies) = test_runtime();
        let (id, _task) = runtime.start_task("sleep");
        let worker = runtime.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            worker.finish_task(id, TaskResult::Done);
        });
        match runtime.await_task(id) {
            Some((kind, WaitOutcome::Done(TaskResult::Done))) => assert_eq!(kind, "sleep"),
            other => panic!("unexpected task outcome: {other:?}"),
        }
        assert!(runtime.task_list().is_empty());
    }

    #[test]
    fn task_await_honours_interrupt() {
        let (runtime, _tx, _replies) = test_runtime();
        let (id, _task) = runtime.start_task("sleep");
        let worker = runtime.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            worker.finish_task(id, TaskResult::Done);
        });
        runtime.request_interrupt();
        assert!(matches!(
            runtime.await_task(id),
            Some((_, WaitOutcome::Interrupted))
        ));
    }

    #[test]
    fn sleep_ms_honours_interrupt() {
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        runtime.request_interrupt();
        let started = Instant::now();
        let error = engine
            .run("(%sleep-ms 5000)".to_string())
            .expect_err("interrupted sleep must fail");
        assert!(
            error.to_string().contains("Interrupted by user"),
            "unexpected error: {error}"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn core_loads_and_interrupts() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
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

    #[test]
    fn eval_depth_ignores_literals_and_comments() {
        assert_eq!(super::nesting_depth("(+ 1 2)"), 1);
        assert_eq!(super::nesting_depth("(a [b (c)])"), 3);
        assert_eq!(super::nesting_depth("(insert \"(((((\")"), 1);
        assert_eq!(super::nesting_depth("(insert #\\()"), 1);
        assert_eq!(super::nesting_depth("#| (( #| (( |# |# (+ 1 2)"), 1);
        assert_eq!(super::nesting_depth("; (((\n(+ 1 2)"), 1);
        assert_eq!(super::nesting_depth("(insert \"'''''\")"), 1);
        assert_eq!(super::nesting_depth("; '''''\n(+ 1 2)"), 1);
        assert_eq!(super::nesting_depth("(insert #\\')"), 1);
    }

    #[test]
    fn eval_depth_counts_reader_prefixes() {
        assert_eq!(super::nesting_depth("'x"), 1);
        assert_eq!(super::nesting_depth("''x"), 2);
        assert_eq!(super::nesting_depth("'a 'b"), 1);
        assert_eq!(super::nesting_depth("'(a)"), 2);
        assert_eq!(super::nesting_depth("'((1))"), 3);
        assert_eq!(super::nesting_depth("`(a ,b ,@c)"), 3);
        assert_eq!(super::nesting_depth("#'(a)"), 2);
        assert_eq!(super::nesting_depth("#;((1)) (+ 1 2)"), 3);
        assert_eq!(super::nesting_depth("'#(1 2)"), 2);
        assert_eq!(super::nesting_depth("#\\space 'x"), 1);
    }

    #[test]
    fn eval_depth_rejects_what_would_overflow_the_engine() {
        let allowed = format!(
            "{}1{}",
            "(".repeat(super::MAX_EVAL_DEPTH),
            ")".repeat(super::MAX_EVAL_DEPTH)
        );
        assert!(super::ensure_eval_depth(&allowed).is_ok());
        let rejected = format!(
            "{}1{}",
            "(".repeat(super::MAX_EVAL_DEPTH + 1),
            ")".repeat(super::MAX_EVAL_DEPTH + 1)
        );
        assert!(super::ensure_eval_depth(&rejected).is_err());
        assert!(super::ensure_eval_depth("(+ 1 2)").is_ok());
    }

    #[test]
    fn eval_depth_rejects_deep_reader_prefixes() {
        for prefix in ["'", "`", ",", ",@", "#'", "#;"] {
            let allowed = format!("{}1", prefix.repeat(super::MAX_EVAL_DEPTH));
            assert!(
                super::ensure_eval_depth(&allowed).is_ok(),
                "prefix {prefix:?} rejected at the limit"
            );
            let rejected = format!("{}1", prefix.repeat(super::MAX_EVAL_DEPTH + 1));
            assert!(
                super::ensure_eval_depth(&rejected).is_err(),
                "prefix {prefix:?} accepted past the limit"
            );
        }
        let quotes = format!("{}1", "'".repeat(100_000));
        let error = super::ensure_eval_depth(&quotes).expect_err("deep quotes must be rejected");
        assert!(error.contains("source nests 100000 levels deep"), "{error}");
    }

    #[test]
    fn require_builtin_and_reader_entries_are_guarded() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");
        let deep = "(string-append (make-string 100000 #\\') \"1\")";
        for source in [
            format!("(require-builtin steel/base)\n(eval-string {deep})"),
            format!("(require-builtin steel/meta)\n(eval-string {deep})"),
            format!("(require-builtin steel/meta)\n(eval! {deep})"),
            format!("(read! {deep})"),
            format!("(read (open-input-string {deep}))"),
        ] {
            let error = engine
                .run(source.clone())
                .expect_err("deep source must be rejected");
            assert!(
                error
                    .to_string()
                    .contains("source nests 100000 levels deep"),
                "unexpected error for {source}: {error}"
            );
        }
        assert!(engine.run("(eval-string \"(+ 1 2)\")".to_string()).is_ok());
    }

    #[test]
    fn raw_eval_primitives_are_guarded() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");
        let deep = format!(
            "{}1{}",
            "(".repeat(super::MAX_EVAL_DEPTH + 1),
            ")".repeat(super::MAX_EVAL_DEPTH + 1)
        );
        let error = engine
            .run(format!("(%raw-eval-string \"{deep}\")"))
            .expect_err("raw eval-string must reject deep input");
        assert!(
            error.to_string().contains("source nests 1025 levels deep"),
            "unexpected error: {error}"
        );
        let error = engine
            .run("(eval-string (string-append (make-string 100000 #\\') \"1\"))".to_string())
            .expect_err("eval-string must reject deep quote prefixes");
        assert!(
            error
                .to_string()
                .contains("source nests 100000 levels deep"),
            "unexpected error: {error}"
        );
        assert!(engine.run("(eval-string \"(+ 1 2)\")".to_string()).is_ok());
    }

    #[test]
    fn prefixed_eval_aliases_are_guarded_and_fresh_engines_are_disabled() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");
        let deep_quotes = r#"(string-append (make-string 100000 #\') "1")"#;
        let deep_parens = r#"(string-append (make-string 50000 #\() "1" (make-string 50000 #\)))"#;
        let deep_value = r#"(let loop ((n 2000) (x '1)) (if (= n 0) x (loop (- n 1) (list x))))"#;
        let exploit = r#"(eval! "(eval-string (string-append (make-string 100000 (integer->char 39)) (string (integer->char 49))))")"#;

        for (label, source, expected) in [
            (
                "eval-string",
                format!("(#%prim.eval-string {deep_quotes})"),
                "source nests 100000 levels deep",
            ),
            (
                "read!",
                format!("(#%prim.read! {deep_quotes})"),
                "source nests 100000 levels deep",
            ),
            (
                "parens",
                format!("(#%prim.eval-string {deep_parens})"),
                "source nests 50000 levels deep",
            ),
            (
                "eval",
                format!("(#%prim.eval {deep_value})"),
                "value nests 1025 levels deep",
            ),
            (
                "expand!",
                format!("(#%prim.expand! (list {deep_value}))"),
                "value nests",
            ),
            (
                "expand-syntax",
                format!("(#%prim.#%expand {deep_value})"),
                "value nests",
            ),
            (
                "run!",
                format!("(#%prim.run! 'engine {deep_quotes})"),
                "source nests 100000 levels deep",
            ),
            (
                "eval!",
                format!("(#%prim.eval! {deep_quotes})"),
                "source nests 100000 levels deep",
            ),
        ] {
            let error = engine
                .run(source.clone())
                .expect_err(&format!("{label} accepted deep input"));
            assert!(
                error.to_string().contains(expected),
                "unexpected {label} error for {source}: {error}"
            );
        }

        for (label, source) in [
            ("global eval!", exploit.to_string()),
            ("prefixed eval!", "(#%prim.eval! \"1\")".to_string()),
            (
                "required eval!",
                format!("(require-builtin steel/meta)\n{exploit}"),
            ),
            ("prefixed Engine::new", "(#%prim.Engine::new)".to_string()),
            (
                "global Engine::new",
                "(let ((engine (Engine::new))) (run! engine \"1\"))".to_string(),
            ),
            (
                "aliased Engine::new",
                "(require-builtin steel/meta as meta.)\n(meta.Engine::new)".to_string(),
            ),
            (
                "aliased eval-string",
                format!("(require-builtin steel/meta as meta.)\n(meta.eval-string {deep_quotes})"),
            ),
        ] {
            let error = engine
                .run(source.clone())
                .expect_err(&format!("{label} must not create an unguarded engine"));
            let message = error.to_string();
            assert!(
                message.contains("disabled") || message.contains("source nests 100000 levels deep"),
                "unexpected {label} error: {message}"
            );
            assert!(
                !message.contains("overflowed its stack"),
                "{label} overflowed: {message}"
            );
        }

        assert!(
            engine
                .run("(procedure? reader.new-reader)".to_string())
                .is_err()
        );
        assert!(
            engine
                .run(
                    "(require-builtin #%private/steel/reader as r.)\n(r.reader-read-one)"
                        .to_string()
                )
                .is_err()
        );
        assert!(engine.run("(eval-string \"(+ 1 2)\")".to_string()).is_ok());
        assert!(
            engine
                .run("(#%prim.eval-string \"(+ 1 2)\")".to_string())
                .is_ok()
        );
    }

    #[test]
    fn guarded_read_preserves_ports_and_ignores_later_deep_forms() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");
        engine
            .run(
                r#"
                (let* ((p1 (open-input-string "(a) (b)"))
                       (p2 (open-input-string "(c)")))
                  (list (read p1) (read p2) (read p2)))
                "#
                .to_string(),
            )
            .expect("multi-port reads");
        let value = engine
            .run(
                r#"
                (let ((p (open-input-string "(a) (b) (c)")))
                  (list (read p) (read p) (read p)))
                "#
                .to_string(),
            )
            .expect("sequential reads")
            .pop()
            .expect("one value");
        let steel::SteelVal::ListV(items) = value else {
            panic!("unexpected read result: {value:?}");
        };
        let rendered: Vec<String> = items.iter().map(ToString::to_string).collect();
        assert_eq!(rendered, vec!["(a)", "(b)", "(c)"]);

        let shallow_then_deep = r#"
            (define deep-tail
              (string-append (make-string 50000 #\() "1" (make-string 50000 #\))))
            (define p (open-input-string (string-append "(a) " deep-tail)))
            (list (read p)
                  (with-handler (lambda (e) (value->string e)) (read p) #f))
        "#;
        let value = engine
            .run(shallow_then_deep.to_string())
            .expect("shallow read should succeed before the deep tail")
            .pop()
            .expect("one value");
        let rendered = value.to_string();
        assert!(rendered.contains("(a)"), "{rendered}");
        assert!(
            rendered.contains("source nests 50000 levels deep"),
            "{rendered}"
        );
    }

    #[test]
    fn guarded_read_returns_a_complete_form_from_a_streaming_port() {
        use std::io::Write;
        use std::sync::mpsc;

        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let address = listener.local_addr().expect("local address").to_string();
        let (release_tx, release_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.write_all(b"(a)").expect("write form");
            stream.flush().expect("flush");
            let _ = release_rx.recv_timeout(Duration::from_secs(3));
        });
        let (runtime, _tx, _replies) = test_runtime();
        let mut engine = create_engine(&runtime);
        load_core(&mut engine, None).expect("core from disk");
        let started = Instant::now();
        let value = engine
            .run(format!(
                r#"
                (require-builtin steel/tcp)
                (let* ((stream (tcp-connect "{address}"))
                       (port (tcp-stream-buffered-reader stream)))
                  (read port))
                "#
            ))
            .expect("streaming read")
            .pop()
            .expect("one value");
        assert_eq!(value.to_string(), "(a)");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "read waited for EOF or extra bytes: {:?}",
            started.elapsed()
        );
        let _ = release_tx.send(());
        server.join().expect("server");
    }

    #[test]
    fn require_paths_ignore_literals_and_comments() {
        assert_eq!(
            super::require_paths("(require \"a.scm\" (only-in \"b.scm\" x))"),
            vec!["a.scm".to_string(), "b.scm".to_string()]
        );
        assert!(super::require_paths("(insert \"(require \\\"a.scm\\\")\")").is_empty());
        assert!(super::require_paths("#| (require \"a.scm\") |#").is_empty());
        assert!(super::require_paths("; (require \"a.scm\")\n(+ 1 2)").is_empty());
    }

    #[test]
    fn require_targets_are_depth_checked() {
        let dir = std::env::temp_dir().join(format!("zako-require-depth-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let deep = dir.join("deep.scm");
        let shallow = dir.join("shallow.scm");
        std::fs::write(
            &deep,
            format!(
                "{}1{}",
                "(".repeat(super::MAX_EVAL_DEPTH + 1),
                ")".repeat(super::MAX_EVAL_DEPTH + 1)
            ),
        )
        .expect("write deep file");
        std::fs::write(&shallow, "(+ 1 2)").expect("write shallow file");
        let deep_path = deep.to_string_lossy().replace('\\', "/");
        let shallow_path = shallow.to_string_lossy().replace('\\', "/");

        let error = super::ensure_eval_depth(&format!("(require \"{deep_path}\")"))
            .expect_err("deep required file must be rejected");
        assert!(
            error.contains(&format!(
                "source nests {} levels deep",
                super::MAX_EVAL_DEPTH + 1
            )),
            "unexpected error: {error}"
        );
        assert!(super::ensure_eval_depth(&format!("(require \"{shallow_path}\")")).is_ok());
        assert!(super::ensure_eval_depth("(require \"does-not-exist.scm\")").is_ok());
        for source in [
            format!("( load \"{deep_path}\")"),
            format!("(\nload \"{deep_path}\")"),
            format!("(\trequire \"{deep_path}\")"),
        ] {
            let error = super::ensure_eval_depth(&source)
                .expect_err("whitespace-separated nested target must be checked");
            assert!(
                error.contains(&format!(
                    "source nests {} levels deep",
                    super::MAX_EVAL_DEPTH + 1
                )),
                "unexpected error for {source:?}: {error}"
            );
        }

        let _ = std::fs::remove_file(&deep);
        let _ = std::fs::remove_file(&shallow);
        let _ = std::fs::remove_dir(&dir);
    }
}
