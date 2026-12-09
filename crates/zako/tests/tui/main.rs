//! End-to-end TUI tests: a real ConPTY/pty, the session daemon, and CLI eval.
//!
//! The harness lives in `tui/harness.rs`; this file only contains cases.

mod harness;

#[path = "../support/mod.rs"]
mod support;

use std::fs;

use harness::{Daemon, Tui};
use support::root;

#[test]
fn tui_shows_the_session_startup() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    tui.wait_for("zako 0.1");
    assert_eq!(tui.cursor(), (0, 0), "point starts at the first cell");
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    insta::assert_snapshot!("startup", tui.screen_text());
    tui.quit();
}

#[test]
fn cli_eval_opens_the_file_in_the_tui() {
    let mut daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-cli-eval.txt");
    fs::write(&fixture, "hello from cli\nsecond line\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-cli-eval.txt\") \
         (%session-focus-buffer! (current-buffer)))",
    );

    tui.wait_for("hello from cli");
    tui.wait_for("Opened tui-cli-eval.txt");
    let screen = tui.screen_text();
    assert!(
        screen.contains("tui-cli-eval.txt  Text"),
        "mode line missing:\n{screen}"
    );
    assert!(
        !screen.contains("*client-"),
        "CLI context buffer leaked into the TUI frame:\n{screen}"
    );
    insta::assert_snapshot!("cli_eval_opened", tui.screen_text());
    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn cli_eval_edits_the_shared_buffer() {
    let mut daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-cli-edit.txt");
    fs::write(&fixture, "hello\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-cli-edit.txt\") (insert \"AI \") \
         (%session-focus-buffer! (current-buffer)))",
    );

    tui.wait_for("AI hello");
    tui.wait_for("L1:4  *");
    let screen = tui.screen_text();
    assert!(
        screen.contains("tui-cli-edit.txt  Text  L1:4  *"),
        "dirty mode line missing:\n{screen}"
    );
    assert_eq!(tui.cursor(), (0, 3), "point sits after the inserted text");
    insta::assert_snapshot!("cli_edit_dirty", screen);
    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_typing_updates_the_frame() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"hello");
    tui.wait_for("hello");
    assert_eq!(tui.cursor(), (0, 5), "point follows the typed text");
    let screen = tui.screen_text();
    assert!(
        screen.contains(" *scratch*  Scheme  L1:6  *"),
        "typed dirty mode line missing:\n{screen}"
    );
    insta::assert_snapshot!("typed_text", screen);
    tui.quit();
}

#[test]
fn tui_typing_does_not_reach_the_cli_context() {
    let mut daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"human");
    tui.wait_for("human");
    assert_eq!(
        daemon
            .eval("(string-length (buffer-text (current-buffer)))")
            .trim(),
        "0"
    );
    assert_eq!(
        daemon
            .eval("(string=? (buffer-text (find-buffer \"*scratch*\")) \"human\")")
            .trim(),
        "#true"
    );
    tui.quit();
}

#[test]
fn tui_find_file_prompt_cancels_with_c_g() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x18\x06");
    tui.wait_for("Find file:");
    let prompt = tui.screen_text();
    assert!(prompt.contains("Find file:"), "prompt missing:\n{prompt}");
    assert_eq!(tui.cursor(), (23, 11), "cursor waits after the prompt");
    insta::assert_snapshot!("find_file_prompt", prompt);

    tui.send(b"\x07");
    tui.wait_for_absent("Find file:");
    tui.wait_for("Quit");
    assert_eq!(tui.cursor(), (0, 0), "cancel returns point to the buffer");
    insta::assert_snapshot!("find_file_cancelled", tui.screen_text());
    tui.quit();
}

#[test]
fn tui_splits_windows_with_c_x_3() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x18\x33");
    tui.wait_for_count("*scratch*", 2);
    let screen = tui.screen_text();
    assert_eq!(
        screen.matches("*scratch*").count(),
        2,
        "split should leave two mode lines:\n{screen}"
    );
    insta::assert_snapshot!("split_windows", screen);
    tui.quit();
}

#[test]
fn tui_quit_restores_the_terminal() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    tui.quit();
}
