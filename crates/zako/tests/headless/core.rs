use crate::harness::{copy_dir_all, zako};
use crate::support::{root, zako_binary};

#[test]
fn core_override_is_used() {
    let id = std::process::id();
    let copy = root().join("target").join(format!("core-copy-{id}"));
    let _ = std::fs::remove_dir_all(&copy);
    copy_dir_all(&root().join("lisp/core"), &copy);
    let init = copy.join("init.scm");
    let source = std::fs::read_to_string(&init).expect("read init");
    let patched = format!("{source}\n(message \"custom core loaded\")\n");
    std::fs::write(&init, patched).expect("write init");

    let output = zako()
        .arg("--core")
        .arg(&copy)
        .args(["--eval", "(current-message)"])
        .output()
        .expect("run custom core");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "custom core loaded"
    );
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&copy);
}

#[test]
fn distributed_binary_finds_core_next_to_itself() {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("zako-dist-{id}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dist dir");
    let binary = dir.join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(zako_binary(), &binary).expect("copy binary");
    copy_dir_all(&root().join("lisp/core"), &dir.join("lisp/core"));

    let output = std::process::Command::new(&binary)
        .current_dir(&dir)
        .env_remove("ZAKO_CORE_DIR")
        .args(["--eval", "(+ 1 2)"])
        .output()
        .expect("run distributed binary");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_core_is_a_clear_error() {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("zako-no-core-{id}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let binary = dir.join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(zako_binary(), &binary).expect("copy binary");
    let output = std::process::Command::new(&binary)
        .current_dir(&dir)
        .env("ZAKO_CORE_DIR", dir.join("no-such-core"))
        .args(["--eval", "(+ 1 2)"])
        .output()
        .expect("run copied binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("missing core entry point")
            || stderr.contains("missing core prelude")
            || stderr.contains("cannot find lisp/core"),
        "stderr: {stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_root_walks_up_to_the_git_ancestor() {
    let nested = root().join("lisp").join("core");
    let output = zako()
        .current_dir(&nested)
        .args(["--eval", "(%workspace-root)"])
        .output()
        .expect("run workspace root eval");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = std::path::PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    assert_eq!(
        actual.canonicalize().expect("canonical workspace root"),
        root().canonicalize().expect("canonical expected root")
    );
}

#[test]
fn init_file_is_loaded_in_headless_mode() {
    let id = std::process::id();
    let init = root().join(format!("target/init-loaded-{id}.scm"));
    std::fs::write(&init, "(message \"init loaded\")\n").expect("write init");
    let output = zako()
        .args(["--eval", "(current-message)", "--init"])
        .arg(&init)
        .output()
        .expect("run init-loaded session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "init loaded"
    );
    let _ = std::fs::remove_file(&init);
}

#[test]
fn init_errors_are_visible_and_do_not_stop_startup() {
    let id = std::process::id();
    let init = root().join(format!("target/init-error-{id}.scm"));
    std::fs::write(&init, "(error \"boom\")\n").expect("write init");
    let output = zako()
        .args(["--eval", "(%frame-row 24)", "--init"])
        .arg(&init)
        .output()
        .expect("run init-error session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("init error"), "stderr: {stderr}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("init error:"),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let _ = std::fs::remove_file(&init);
}

#[test]
fn panic_requires_a_real_terminal() {
    let output = zako().arg("--panic").output().expect("run --panic");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not a terminal; use --cli or --batch"),
        "stderr: {stderr}"
    );
}

#[test]
fn panic_is_rejected_in_headless_modes() {
    let output = zako()
        .args(["--panic", "--batch", "lisp/tests/core-test.scm"])
        .output()
        .expect("run --panic --batch");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--panic only applies to the TUI"),
        "stderr: {stderr}"
    );
}
