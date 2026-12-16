use crate::harness::zako;

#[test]
fn missing_script_names_the_path() {
    for flag in ["--batch", "--load"] {
        let output = zako()
            .args([flag, "target/typo-does-not-exist.scm"])
            .output()
            .expect("run missing script");
        assert!(!output.status.success(), "{flag} accepted a missing script");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("cannot read target/typo-does-not-exist.scm: not found"),
            "{flag} stderr: {stderr}"
        );
    }
}

#[test]
fn batch_rejects_a_directory() {
    let output = zako()
        .args(["--batch", "crates"])
        .output()
        .expect("run directory as a script");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot read crates: is a directory"),
        "stderr: {stderr}"
    );
}

#[test]
fn one_shot_eval_reports_errors() {
    let output = zako()
        .args(["--eval", "(car 1)"])
        .output()
        .expect("run failing eval");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("car expected"), "stderr: {stderr}");
}

#[test]
fn cli_queries_and_evals_the_local_session() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = zako()
        .arg("--cli")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn zako --cli");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, ":version").expect("write");
        writeln!(stdin, "(+ 1 2)").expect("write");
        writeln!(stdin, ":quit").expect("write");
    }
    let output = child.wait_with_output().expect("wait for cli");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "cli failed:\n{stdout}\n{stderr}");
    assert!(stdout.contains("zako cli"), "missing banner:\n{stdout}");
    assert!(stdout.contains('3'), "eval result missing:\n{stdout}");
}

#[test]
fn one_shot_query_and_state_eval() {
    let output = zako()
        .args(["--eval", "(zako-state)"])
        .output()
        .expect("run --eval (zako-state)");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = String::from_utf8_lossy(&output.stdout);
    assert!(state.contains("buffers"), "no buffers: {state}");
    assert!(state.contains("windows"), "no windows: {state}");

    let output = zako()
        .args(["--query", "snapshot-version"])
        .output()
        .expect("run --query snapshot-version");
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
            .is_ok(),
        "snapshot version is not a number: {}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = zako()
        .args(["--size", "40x10", "--query", "frame", "--json"])
        .output()
        .expect("run --query frame");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let frame: serde_json::Value = serde_json::from_slice(&output.stdout).expect("frame is JSON");
    assert_eq!(frame["size"], serde_json::json!([40, 10]));
}

#[test]
fn one_shot_eval_prints_the_value() {
    let output = zako()
        .args(["--eval", "(+ 20 22)"])
        .output()
        .expect("run --eval");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
}

/// `--version`, the startup banner and `--query version` must agree, because
/// they all come from the crate version.
#[test]
fn version_surfaces_agree() {
    let version = env!("CARGO_PKG_VERSION");

    let output = zako().arg("--version").output().expect("run --version");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("zako {version}")
    );

    let output = zako()
        .args(["--query", "version"])
        .output()
        .expect("run --query version");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), version);

    let output = zako()
        .args(["--eval", "(current-message)"])
        .output()
        .expect("run --eval (current-message)");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("zako {version}  C-x C-f open  C-x C-s save  C-x C-c quit  M-x  C-c h i manual")
    );
}
