use crate::harness::zako;
use crate::support::root;

#[test]
fn quit_can_save_a_modified_buffer() {
    let file = root().join("target/session-unnamed-save.txt");
    let _ = std::fs::remove_file(&file);
    let output = zako()
        .args([
            "--load",
            "lisp/tests/integration/harness.scm",
            "--load",
            "lisp/tests/integration/session/quit-save-unnamed.scm",
        ])
        .output()
        .expect("run quit-save session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&file).expect("saved file"), b"scratch");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn cli_eval_uses_a_private_context_buffer() {
    use std::io::Write;
    use std::process::Stdio;

    let path = root().join("target/ai-context.txt");
    std::fs::write(&path, "hello\n").expect("write fixture");

    let mut child = zako()
        .args(["--cli", path.to_str().expect("utf8 path")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn zako --cli");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "(insert \"AI\")").expect("write");
        writeln!(stdin, "(buffer-text (current-buffer))").expect("write");
        writeln!(stdin, "(buffer-text (find-buffer \"ai-context.txt\"))").expect("write");
        writeln!(stdin, "(buffer-name (current-buffer))").expect("write");
        writeln!(stdin, ":quit").expect("write");
    }
    let output = child.wait_with_output().expect("wait for cli");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "cli failed:\n{stdout}\n{stderr}");
    assert!(stdout.contains("AI"), "context insert missing:\n{stdout}");
    assert!(stdout.contains("hello"), "file buffer missing:\n{stdout}");
    assert!(
        stdout.contains(" *client-1*"),
        "context buffer name missing:\n{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("read fixture"),
        "hello\n",
        "CLI eval wrote into the visited file buffer"
    );
}
