use std::path::{Path, PathBuf};

use crate::harness::{outside_workspace_file, python_command, zako};
use crate::support::root;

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

fn collect_scripts(dir: &Path, scripts: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("integration test dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_scripts(&path, scripts);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("scm")
            && path.file_name().and_then(|name| name.to_str()) != Some("harness.scm")
        {
            scripts.push(path);
        }
    }
}

#[test]
fn integration_scripts_pass() {
    let mut scripts = Vec::new();
    collect_scripts(&root().join("lisp/tests/integration"), &mut scripts);
    scripts.sort();
    assert!(!scripts.is_empty(), "no integration tests");

    let python = python_command();
    let secret = outside_workspace_file(&format!(
        "zako-integration-secret-{}.txt",
        std::process::id()
    ));
    let secret_text = "ZAKO-INTEGRATION-SECRET-9f3c";
    std::fs::write(&secret, format!("{secret_text}\n")).expect("write secret fixture");

    let mut skipped = Vec::new();
    for script in scripts {
        let text = std::fs::read_to_string(&script).expect("read script");
        let needs_python = text.contains("test-lsp-start");
        if needs_python && python.is_none() {
            skipped.push(script.display().to_string());
            continue;
        }
        let mut command = zako();
        command
            .args([
                "--load",
                "lisp/tests/integration/harness.scm",
                "--load",
                script.to_str().expect("utf8 script"),
            ])
            .env("STEEL_HOME", root().join("target/steel-home"))
            .env("ZAKO_TEST_SECRET_PATH", &secret)
            .env("ZAKO_TEST_SECRET_TEXT", secret_text);
        if let Some(python) = python {
            command.env("ZAKO_TEST_PYTHON", python);
        }
        let output = command.output().expect("run integration script");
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
}
