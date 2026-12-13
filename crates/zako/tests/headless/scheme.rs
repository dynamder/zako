use std::path::{Path, PathBuf};

use crate::harness::{outside_workspace_file, python_command, zako};
use crate::support::root;

const IGNORED_MARKER: &str = ";;; IGNORED:";

#[test]
fn scheme_core_tests_pass() {
    let output = zako()
        .args(["--batch", "lisp/tests/core-test.scm"])
        .output()
        .expect("run zako --batch");
    assert!(
        output.status.success(),
        "batch failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn scm_mode_tests_pass() {
    let output = zako()
        .args(["--batch", "lisp/tests/scm-test.scm"])
        .output()
        .expect("run zako --batch scm-test");
    assert!(
        output.status.success(),
        "scm tests failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn collect_cases(dir: &Path, cases: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("test directory") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_cases(&path, cases);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("scm") {
            cases.push(path);
        }
    }
}

#[test]
#[ignore = "Steel 0.8.3 panics with an out-of-bounds env slot when a builtin is redefined inside with-handler"]
fn upstream_with_handler_redefinition() {
    let output = zako()
        .args([
            "--load",
            "lisp/tests/harness.scm",
            "--load",
            "lisp/tests/scheme/define-with-handler.scm",
        ])
        .output()
        .expect("run with-handler script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn behavior_scripts_pass() {
    let tests = root().join("lisp/tests");
    let mut scripts = Vec::new();
    for entry in std::fs::read_dir(&tests).expect("lisp/tests") {
        let path = entry.expect("dir entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if path.is_dir() && name != "fixtures" && name != "snapshots" && name != "issues" {
            collect_cases(&path, &mut scripts);
        }
    }
    scripts.sort();
    assert!(!scripts.is_empty(), "no behavior tests");

    let python = python_command();
    let secret =
        outside_workspace_file(&format!("zako-behavior-secret-{}.txt", std::process::id()));
    let secret_text = "ZAKO-BEHAVIOR-SECRET-9f3c";
    std::fs::write(&secret, format!("{secret_text}\n")).expect("write secret fixture");

    let mut skipped = Vec::new();
    let mut ignored = Vec::new();
    for script in scripts {
        let text = std::fs::read_to_string(&script).expect("read script");
        if let Some(reason) = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix(IGNORED_MARKER))
        {
            ignored.push(format!("{} ({})", script.display(), reason.trim()));
            continue;
        }
        let needs_python = text.contains("test-lsp-start");
        if needs_python && python.is_none() {
            skipped.push(script.display().to_string());
            continue;
        }
        let mut command = zako();
        command
            .args([
                "--load",
                "lisp/tests/harness.scm",
                "--load",
                script.to_str().expect("utf8 script"),
            ])
            .env("STEEL_HOME", root().join("target/steel-home"))
            .env("ZAKO_TEST_SECRET_PATH", &secret)
            .env("ZAKO_TEST_SECRET_TEXT", secret_text);
        if let Some(python) = python {
            command.env("ZAKO_TEST_PYTHON", python);
        }
        let output = command.output().expect("run behavior script");
        assert!(
            output.status.success(),
            "{} failed:\n{}{}",
            script.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_file(&secret);
    if !skipped.is_empty() {
        println!("skipped (no python): {}", skipped.join(", "));
    }
    if !ignored.is_empty() {
        println!("ignored:\n  {}", ignored.join("\n  "));
    }
}
