//! Spike: verify the Steel integration assumptions before building the editor.
//!
//! Run with:
//!     cargo run --bin steel_spike
//!
//! Checks:
//!   1. Engine startup cost.
//!   2. `register_fn` can capture `Arc<Mutex<T>>` (the editor state pattern).
//!   3. `eval` can define globals visible to later top-level forms.
//!   4. `load` can load a file and keep its definitions.
//!   5. Error reporting includes source path/line when a path is supplied.
//!   6. `ThreadStateController::interrupt()` stops a tight Scheme loop and the
//!      engine recovers.
//!   7. `load` re-executes a file, so hot reload updates global definitions.
//!   8. Native errors map back into Scheme without killing the engine.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use steel::SteelErr;
use steel::rerrs::ErrorKind;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;

#[derive(Default)]
struct SpikeState {
    bumps: i64,
}

fn cwd() -> PathBuf {
    std::env::current_dir().expect("current dir")
}

fn fixture_dir() -> PathBuf {
    let dir = cwd().join("target").join("spike-fixtures");
    std::fs::create_dir_all(&dir).expect("create spike fixture dir");
    dir
}

fn scheme_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn run_and_trace(engine: &mut Engine, label: &str, src: impl AsRef<str> + Into<Cow<'static, str>>) {
    match engine.run(src) {
        Ok(values) => println!("[ok] {label}: {values:?}"),
        Err(err) => {
            println!("[err] {label}: {err}");
            if let Some(trace) = engine.raise_error_to_string(err) {
                println!("[trace {label}]\n{trace}");
            } else {
                println!("[trace {label}] no source/span information");
            }
        }
    }
}

fn run_and_print(engine: &mut Engine, label: &str, src: impl AsRef<str> + Into<Cow<'static, str>>) {
    match engine.run(src) {
        Ok(values) => println!("[ok] {label}: {values:?}"),
        Err(err) => println!("[err] {label}: {err}"),
    }
}

fn main() {
    // Keep Steel's package/cogs directory inside the workspace. `Engine::new()`
    // otherwise tries to create `%USERPROFILE%\.steel`, which the sandbox may deny.
    unsafe {
        std::env::set_var("STEEL_HOME", cwd().join("target").join("steel-home"));
    }

    // 1. Startup cost.
    let started = Instant::now();
    let mut engine = Engine::new();
    println!("[time] Engine::new(): {:?}", started.elapsed());

    // 2. register_fn with captured, Send + Sync state.
    let state = Arc::new(Mutex::new(SpikeState::default()));
    {
        let state = state.clone();
        engine.register_fn("%spike-bump!", move || -> i64 {
            let mut state = state.lock().unwrap();
            state.bumps += 1;
            state.bumps
        });
    }
    run_and_print(&mut engine, "native fn", "(%spike-bump!)");
    run_and_print(&mut engine, "native fn", "(%spike-bump!)");
    println!("[info] native state = {}", state.lock().unwrap().bumps);

    engine.register_fn("%spike-fail", || -> Result<i64, SteelErr> {
        Err(SteelErr::new(ErrorKind::Generic, "native boom".to_string()))
    });
    run_and_trace(&mut engine, "expected native error", "(%spike-fail)");
    run_and_print(&mut engine, "native error recovery", "(+ 1 2)");

    // 3. eval defining a global.
    run_and_print(&mut engine, "eval expr", "(eval '(+ 1 2))");
    run_and_print(&mut engine, "eval define", "(eval '(define spike-x 123))");
    run_and_print(&mut engine, "eval result", "spike-x");
    run_and_print(
        &mut engine,
        "eval function",
        "(eval '(define (spike-add a b) (+ a b)))",
    );
    run_and_print(&mut engine, "eval function call", "(spike-add 20 22)");
    // Steel 0.8.3 has no `read-string`; `read` + `open-input-string` is the
    // working pair. This is what eval-last-sexp / load-file will use.
    run_and_print(
        &mut engine,
        "read+eval",
        "(eval (read (open-input-string \"(+ 1 2)\")))",
    );

    // 4. load a file and keep its definitions.
    let load_path = fixture_dir().join("spike_load.scm");
    std::fs::write(
        &load_path,
        "(define loaded-value 777)\n(provide loaded-value)\n",
    )
    .expect("write spike_load.scm");
    run_and_print(
        &mut engine,
        "load file",
        format!("(load \"{}\")", scheme_path(&load_path)),
    );
    run_and_print(&mut engine, "loaded value", "loaded-value");

    // 4b. load a second time: does it actually re-execute (hot reload)?
    let hot_path = fixture_dir().join("spike_hot.scm");
    std::fs::write(&hot_path, "(define hot-value 1)\n").expect("write spike_hot.scm");
    run_and_print(
        &mut engine,
        "hot load 1",
        format!("(load \"{}\")", scheme_path(&hot_path)),
    );
    run_and_print(&mut engine, "hot value 1", "hot-value");
    std::fs::write(&hot_path, "(define hot-value 2)\n").expect("rewrite spike_hot.scm");
    run_and_print(
        &mut engine,
        "hot load 2",
        format!("(load \"{}\")", scheme_path(&hot_path)),
    );
    run_and_print(&mut engine, "hot value 2", "hot-value");

    // 5. Error span/backtrace with a source path.
    let error_path = fixture_dir().join("spike_error.scm");
    let error_src = "(define (boom)\n  (error \"boom\"))\n(boom)\n";
    std::fs::write(&error_path, error_src).expect("write spike_error.scm");
    match engine.compile_and_run_raw_program_with_path(error_src, error_path.clone()) {
        Ok(values) => println!("[unexpected] error source returned: {values:?}"),
        Err(err) => {
            println!("[err] expected source error: {err}");
            if let Some(trace) = engine.raise_error_to_string(err) {
                println!("[trace]\n{trace}");
            } else {
                println!("[trace] no source/span information");
            }
        }
    }

    // 5b. Error raised through `load`; does the path survive?
    let load_error_path = fixture_dir().join("spike_load_error.scm");
    std::fs::write(
        &load_error_path,
        "(define (boom-load)\n  (error \"load-boom\"))\n(boom-load)\n",
    )
    .expect("write spike_load_error.scm");
    run_and_trace(
        &mut engine,
        "expected load error",
        format!("(load \"{}\")", scheme_path(&load_error_path)),
    );
    run_and_print(&mut engine, "load error recovery", "(+ 1 2)");

    // 5c. Error raised through `eval`. Steel's `eval` does not carry a source
    // location, so this trace is expected to be source-less. `load` is the
    // path that gives us file:line for user code.
    run_and_trace(
        &mut engine,
        "expected eval error (no source span)",
        "(eval '(error \"eval-boom\"))",
    );
    run_and_print(&mut engine, "eval error recovery", "(+ 1 2)");

    // 6. Interrupt a tight loop from another thread.
    //
    // `Engine::with_interrupted` only stores the flag in 0.8.3; the VM does not
    // read it. The working mechanism is `ThreadStateController::interrupt()`,
    // which flips the per-thread state that `safepoint_or_interrupt` checks on
    // every instruction. This is also what Steel's own InterruptHandler uses.
    let controller = engine.get_thread_state_controller();

    let done = Arc::new(AtomicBool::new(false));
    {
        let controller = controller.clone();
        let done = done.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            controller.interrupt();
            for _ in 0..100 {
                if done.load(Ordering::SeqCst) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            eprintln!("[fatal] interrupt did not return within 5s");
            std::process::exit(2);
        });
    }

    let loop_src = "(let loop ([i 0]) (loop (+ i 1)))";
    let loop_started = Instant::now();
    let loop_result = engine.run(loop_src);
    let loop_elapsed = loop_started.elapsed();
    done.store(true, Ordering::SeqCst);
    controller.resume();
    match loop_result {
        Ok(values) => println!("[warn] loop returned after {loop_elapsed:?}: {values:?}"),
        Err(err) => println!("[ok] interrupted after {loop_elapsed:?}: {err}"),
    }

    // Engine must still be usable after an interrupt.
    run_and_print(&mut engine, "recovery", "(+ 1 2)");

    println!("[done] all spike checks executed");
}
