use crate::harness::{python_command, zako};
use crate::support::root;

#[test]
fn missing_lsp_server_is_reported() {
    let home = root().join(format!("target/lsp-home-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let output = zako()
        .args([
            "--load",
            "lisp/tests/integration/harness.scm",
            "--load",
            "lisp/tests/integration/lsp/missing-server.scm",
        ])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", "does-not-exist-zako-lsp")
        .env_remove("ZAKO_LSP_ARGS")
        .output()
        .expect("run missing-server session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn lsp_session_covers_diagnostics_definition_and_hover() {
    let Some(python) = python_command() else {
        eprintln!("skipping LSP session: no Python interpreter");
        return;
    };
    let work = root().join("target/lsp-work");
    std::fs::create_dir_all(&work).expect("create lsp work dir");
    let sample = work.join("sample.scm");
    std::fs::write(&sample, "(define x 1)\n(display x)\n").expect("write sample");
    let home = root().join(format!("target/lsp-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);

    let output = zako()
        .args([
            "--load",
            "lisp/tests/integration/harness.scm",
            "--load",
            "lisp/tests/integration/lsp/session.scm",
        ])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fake-lsp.py")
        .output()
        .expect("run LSP session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&sample);
    let _ = std::fs::remove_dir_all(&home);
}
