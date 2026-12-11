//! Known-bug dashboard.
//!
//! `lisp/tests/bugs/*.scm` each assert the correct behavior for one documented
//! defect. While the defect is unfixed the script fails, panics, or times out;
//! this runner treats that as expected and lists the outcome. A script that
//! starts passing means the bug is fixed: move it to `lisp/tests/integration/` and
//! delete its row here so the dashboard keeps reporting real defects.
//!
//! Run with `cargo test -p zako --test bugs -- --nocapture`, or `cargo xtask bugs`.

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use support::{root, zako_binary};

const SCRIPT_TIMEOUT: Duration = Duration::from_secs(12);

/// A script whose header starts with this marker is skipped by default. Set
/// `ZAKO_BUGS_INCLUDE_IGNORED=1` to run it (for example after upgrading Steel).
const IGNORED_MARKER: &str = ";;; IGNORED:";

fn python_command() -> Option<&'static str> {
    ["python3", "python", "py"].into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

struct Outcome {
    timed_out: bool,
    status: Option<std::process::ExitStatus>,
    stdout: String,
    stderr: String,
}

impl Outcome {
    fn failed(&self) -> bool {
        self.timed_out || self.status.is_some_and(|status| !status.success())
    }
}

fn run_script(command: Command, script: &Path) -> Outcome {
    let mut command = command;
    command
        .current_dir(root())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn zako");
    let deadline = Instant::now() + SCRIPT_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(error) => panic!("wait {}: {error}", script.display()),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().expect("collect timed-out script");
            return Outcome {
                timed_out: true,
                status: None,
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            };
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().expect("collect script output");
    Outcome {
        timed_out: false,
        status: Some(output.status),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn scripts() -> Vec<PathBuf> {
    let dir = root().join("lisp/tests/bugs");
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("bug suite directory")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("scm")
                && path.file_name().and_then(|name| name.to_str()) != Some("harness.scm"))
            .then_some(path)
        })
        .collect();
    scripts.sort();
    scripts
}

#[test]
fn documented_bugs_still_reproduce() {
    let scripts = scripts();
    assert!(!scripts.is_empty(), "no known-bug scripts");

    let python = python_command();
    let secret = std::env::temp_dir().join(format!("zako-bug-secret-{}.txt", std::process::id()));
    let secret_text = "ZAKO-KNOWN-BUG-SECRET-9f3c";
    std::fs::write(&secret, format!("{secret_text}\n")).expect("write secret fixture");
    let _ = std::fs::remove_dir_all(root().join("target/bugs"));

    let mut fixed = Vec::new();
    let mut skipped = Vec::new();
    let mut ignored = Vec::new();
    let mut problems = Vec::new();
    let include_ignored = std::env::var_os("ZAKO_BUGS_INCLUDE_IGNORED").is_some();

    for script in scripts {
        let name = script
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("?")
            .to_string();
        let text = std::fs::read_to_string(&script).expect("read script");
        if let Some(reason) = text
            .lines()
            .find_map(|line| line.strip_prefix(IGNORED_MARKER).map(str::trim))
            && !include_ignored
        {
            ignored.push(format!("{name}: {reason}"));
            continue;
        }
        let needs_python = text.contains("bug-lsp-start");
        if needs_python && python.is_none() {
            skipped.push(name);
            continue;
        }

        let mut command = Command::new(zako_binary());
        command
            .args([
                "--load",
                "lisp/tests/integration/harness.scm",
                "--load",
                "lisp/tests/bugs/harness.scm",
                "--load",
            ])
            .arg(&script)
            .env("STEEL_HOME", root().join("target/steel-home"))
            .env("ZAKO_TEST_SECRET_PATH", &secret)
            .env("ZAKO_TEST_SECRET_TEXT", secret_text);
        if let Some(python) = python {
            command.env("ZAKO_TEST_PYTHON", python);
        }

        let outcome = run_script(command, &script);
        let started = outcome
            .stdout
            .lines()
            .any(|line| line.starts_with("BUG ") && line.ends_with(" START"));

        if !started {
            problems.push(format!(
                "{name}: script never printed its `BUG ... START` marker (infrastructure problem)\n\
                 stdout:\n{}\nstderr:\n{}",
                outcome.stdout, outcome.stderr
            ));
            continue;
        }
        if !outcome.failed() {
            fixed.push(name.clone());
            continue;
        }

        let reason = if outcome.timed_out {
            "timeout".to_string()
        } else {
            outcome
                .status
                .map(|status| status.to_string())
                .unwrap_or_default()
        };
        let signature = outcome
            .stderr
            .lines()
            .chain(outcome.stdout.lines())
            .find(|line| {
                line.contains("panicked")
                    || line.contains("expected ")
                    || line.contains("Unable to ")
                    || line.contains("allocation of")
                    || line.contains("Error:")
                    || line.contains("timed out")
            })
            .map(|line| line.trim().chars().take(110).collect::<String>())
            .unwrap_or_default();
        println!("bug {name}: still reproduces [{reason}] {signature}");
    }

    let _ = std::fs::remove_file(&secret);

    if !skipped.is_empty() {
        println!("skipped (no python): {}", skipped.join(", "));
    }
    if !ignored.is_empty() {
        println!(
            "ignored upstream/tracked case(s) (set ZAKO_BUGS_INCLUDE_IGNORED=1 to run): {}",
            ignored.join(", ")
        );
    }
    if !problems.is_empty() {
        panic!(
            "{} known-bug scripts could not run:\n\n{}",
            problems.len(),
            problems.join("\n\n")
        );
    }
    if !fixed.is_empty() {
        panic!(
            "{} documented bug(s) no longer reproduce: {}\n\
             Move the matching script(s) from lisp/tests/bugs/ into the matching \
             lisp/tests/integration/<feature>/ directory (they now pass) so the \
             dashboard only lists real defects.",
            fixed.len(),
            fixed.join(", ")
        );
    }

    let _ = std::io::stdout().flush();
}
