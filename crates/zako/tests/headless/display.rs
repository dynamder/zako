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
            "lisp/tests/harness.scm",
            "--load",
            "lisp/tests/display/highlight-threshold.scm",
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

#[test]
fn virtual_text_is_painted_with_a_background() {
    let script = root().join("target/virtual-background.scm");
    std::fs::write(
        &script,
        "(set-buffer (get-buffer-create \"*virtual-bg*\"))\n\
         (insert \"abcdef\")\n\
         (%session-focus-buffer! (current-buffer))\n\
         (%set-buffer-point! (current-buffer) 2)\n\
         (insert-virtual-text \"XY\")\n\
         (%redisplay)\n",
    )
    .expect("write virtual background script");
    let output = zako()
        .arg("--batch")
        .arg(&script)
        .arg("--dump-frame=ansi")
        .output()
        .expect("run virtual background dump");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let row = text
        .lines()
        .find(|line| line.contains("cdef"))
        .expect("virtual text row");
    assert!(
        row.contains("48;"),
        "virtual text has no background: {row:?}"
    );
    let _ = std::fs::remove_file(&script);
}
