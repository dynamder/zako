use crate::harness::{python_command, zako};
use crate::support::root;

#[test]
fn missing_lsp_server_is_reported() {
    let home = root().join(format!("target/lsp-home-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let output = zako()
        .args([
            "--load",
            "lisp/tests/harness.scm",
            "--load",
            "lisp/tests/lsp/missing-server.scm",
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
fn lsp_auto_starts_without_manual_start() {
    let Some(python) = python_command() else {
        eprintln!("skipping LSP auto-start: no Python interpreter");
        return;
    };
    let work = root().join("target/lsp-auto-work");
    std::fs::create_dir_all(&work).expect("create lsp auto work dir");
    let sample = work.join("auto.scm");
    std::fs::write(&sample, "(define x 1)\n(display x)\n").expect("write auto sample");
    let home = root().join(format!("target/lsp-home-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let source = r#"
        (let ((buffer (set-buffer (visit-file "target/lsp-auto-work/auto.scm"))))
          (set-auto-mode)
          (let loop ((left 150))
            (cond
              ((>= (%buffer-diagnostics-count buffer) 3)
               (string-append "auto-ok:" (number->string (%buffer-diagnostics-count buffer))))
              ((<= left 0)
               (string-append "auto-timeout:" (number->string (%buffer-diagnostics-count buffer))))
              (else (%sleep-ms 20) (%redisplay) (loop (- left 1))))))
    "#;
    let output = zako()
        .args(["--eval", source])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fixtures/fake-lsp.py")
        .output()
        .expect("run auto-start eval");
    assert!(
        output.status.success(),
        "auto-start failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "auto-ok:3");
    let _ = std::fs::remove_file(&sample);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn lsp_auto_start_can_be_disabled_in_scheme_init() {
    let Some(python) = python_command() else {
        eprintln!("skipping LSP auto-start disable: no Python interpreter");
        return;
    };
    let work = root().join("target/lsp-auto-work");
    std::fs::create_dir_all(&work).expect("create lsp auto work dir");
    let sample = work.join("disabled.scm");
    std::fs::write(&sample, "(define x 1)\n(display x)\n").expect("write disabled sample");
    let init = root().join(format!("target/lsp-auto-off-{}.scm", std::process::id()));
    std::fs::write(&init, "(set-box! *lsp-auto-start* #f)\n").expect("write lsp init");
    let home = root().join(format!("target/lsp-home-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let source = r#"
        (let ((buffer (set-buffer (visit-file "target/lsp-auto-work/disabled.scm"))))
          (set-auto-mode)
          (let loop ((left 50))
            (if (<= left 0)
                (string-append "auto-off:"
                               (number->string (%buffer-diagnostics-count buffer)))
                (begin (%sleep-ms 20) (%redisplay) (loop (- left 1))))))
    "#;
    let output = zako()
        .args(["--eval", source, "--init"])
        .arg(&init)
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fixtures/fake-lsp.py")
        .output()
        .expect("run auto-start disabled eval");
    assert!(
        output.status.success(),
        "auto-start disable failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "auto-off:0");
    let _ = std::fs::remove_file(&sample);
    let _ = std::fs::remove_file(&init);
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
            "lisp/tests/harness.scm",
            "--load",
            "lisp/tests/lsp/session.scm",
        ])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fixtures/fake-lsp.py")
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
