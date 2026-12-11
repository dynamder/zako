use crate::harness::zako;
use crate::support::root;

#[test]
fn large_files_disable_highlighting() {
    let path = root().join("target/big-highlight.scm");
    let line = "(define (f) (+ x 1))\n";
    std::fs::write(&path, line.repeat(40_000)).expect("write big file");
    let output = zako()
        .args([
            "--load",
            "lisp/tests/integration/harness.scm",
            "--load",
            "lisp/tests/integration/display/highlight-threshold.scm",
        ])
        .output()
        .expect("run big file script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ansi_dump_emits_sgr() {
    let script = root().join("target/ansi-faces.scm");
    std::fs::write(
        &script,
        "(set-buffer (get-buffer-create \"*ansi*\"))\n(insert \"(define x 1) ; note\")\n(%redisplay)\n",
    )
    .expect("write ansi script");
    let output = zako()
        .arg("--batch")
        .arg(&script)
        .arg("--dump-frame=ansi")
        .output()
        .expect("run ansi dump");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("\u{1b}["), "no SGR in output: {text:?}");
    let _ = std::fs::remove_file(&script);
}
