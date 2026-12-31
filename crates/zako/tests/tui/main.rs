//! End-to-end TUI tests: a real ConPTY/pty, the session daemon, and CLI eval.
//!
//! The harness lives in `tui/harness.rs`; this file only contains cases.

mod harness;

#[path = "../support.rs"]
mod support;

use std::fs;

use harness::{Daemon, Tui};
use support::root;

#[test]
fn tui_shows_the_session_startup() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*Welcome*");
    tui.wait_for("欢迎使用 zako");
    tui.wait_for("C-c h i");
    tui.wait_for(concat!("zako ", env!("CARGO_PKG_VERSION")));
    tui.wait_for_cursor(0, 0);
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    insta::assert_snapshot!("startup", tui.screen_text());

    tui.send(b"t");
    tui.wait_for("新手教程 · 1/19");
    tui.send(b"\x03q");
    tui.wait_for("*Welcome*");
    tui.send(b"q");
    tui.wait_for("*scratch*");
    tui.quit();
}

#[test]
fn tui_welcome_page_can_be_disabled_to_start_in_scratch() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    tui.wait_for(concat!("zako ", env!("CARGO_PKG_VERSION")));
    tui.wait_for_cursor(0, 0);
    assert!(
        !tui.screen_text().contains("*Welcome*"),
        "disabled welcome page still opened:\n{}",
        tui.screen_text()
    );
    tui.quit();
}

#[test]
fn tui_manual_leads_into_paginated_tutorials() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x03hi");
    tui.wait_for("File: manual");
    let manual = tui.screen_text();
    assert!(
        manual.contains("按 n 打开新手教程"),
        "manual first page has no tutorial hint:\n{manual}"
    );

    tui.send(b"n");
    tui.wait_for(" *Tutorial*  Tutorial  L1:1  -");
    tui.wait_for("新手教程 · 1/19");
    let tutorial = tui.screen_text();
    assert!(
        tutorial.contains("动手：") && tutorial.contains("PageDown"),
        "tutorial first page does not teach page turning:\n{tutorial}"
    );

    tui.send(b"Z");
    tui.wait_for("Z新手教程 · 1/19");
    assert_eq!(
        daemon
            .eval("(buffer-modified? (find-buffer \"*Tutorial*\"))")
            .trim(),
        "#false",
        "tutorial edits should not look like unsaved file changes"
    );

    tui.send(b"\x1b[6~");
    tui.wait_for("新手教程 · 2/19 · zako 的界面");
    assert!(
        !tui.screen_text().contains("Z新手教程"),
        "turning a page should reload pristine tutorial text:\n{}",
        tui.screen_text()
    );

    tui.send(b"\x1b[5~");
    tui.wait_for("新手教程 · 1/19");
    tui.wait_for_absent("Z新手教程");

    tui.send(&b"\x1b[6~".repeat(18));
    tui.wait_for("新手教程 · 19/19 · 退出");
    assert!(
        tui.screen_text().contains("Discard"),
        "tutorial last page is missing quit instructions:\n{}",
        tui.screen_text()
    );

    tui.send(b"\x03q");
    tui.wait_for("File: manual");
    assert_eq!(
        daemon.eval("(find-buffer \"*Tutorial*\")").trim(),
        "#false",
        "leaving the tutorial should discard its temporary buffer"
    );

    tui.send(b"\x03hs");
    tui.wait_for("Steel Scheme 入门 · 1/28");
    tui.send(b"\x1bn");
    tui.wait_for("Steel Scheme 入门 · 2/28 · Lisp 是什么");
    tui.send(&b"\x1b[6~".repeat(4));
    tui.wait_for("Steel Scheme 入门 · 6/28 · 表达式和括号");

    tui.send(b"\x13(* (+ 1 2) (- 5 2))\r");
    tui.wait_for_absent("I-search:");
    tui.send(b"\x05");
    tui.send(b"\x18\x05");
    tui.wait_for("=> 9");
    assert_eq!(
        daemon
            .eval("(buffer-modified? (find-buffer \"*Tutorial*\"))")
            .trim(),
        "#false",
        "evaluating expressions in the Scheme tutorial should not dirty it"
    );

    tui.send(b"\x03q");
    tui.wait_for("File: manual");
    tui.quit();
}

#[test]
fn cli_eval_opens_the_file_in_the_tui() {
    let mut daemon = Daemon::start_without_welcome();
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
    let mut daemon = Daemon::start_without_welcome();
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
    tui.wait_for_cursor(0, 3);
    insta::assert_snapshot!("cli_edit_dirty", screen);
    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_typing_updates_the_frame() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"hello");
    tui.wait_for("hello");
    tui.wait_for_cursor(0, 5);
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
    let mut daemon = Daemon::start_without_welcome();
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
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x18\x06");
    tui.wait_for("Find file:");
    let prompt = tui.screen_text();
    assert!(prompt.contains("Find file:"), "prompt missing:\n{prompt}");
    tui.wait_for_cursor(23, 11);
    insta::assert_snapshot!("find_file_prompt", prompt);

    tui.send(b"\x07");
    tui.wait_for_absent("Find file:");
    tui.wait_for("Quit");
    tui.wait_for_cursor(0, 0);
    insta::assert_snapshot!("find_file_cancelled", tui.screen_text());
    tui.quit();
}

#[test]
fn tui_splits_windows_with_c_x_3() {
    let daemon = Daemon::start_without_welcome();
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
fn tui_isearch_finds_and_accepts() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-forward.txt");
    fs::write(&fixture, "alpha beta gamma beta\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-forward.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("alpha beta gamma beta");

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"beta");
    tui.wait_for("I-search: beta");
    tui.wait_for_cursor(0, 6);
    tui.send(b"\r");
    tui.wait_for_absent("I-search:");
    tui.wait_for_cursor(0, 6);

    tui.send(b"\x13");
    tui.wait_for("I-search: beta");
    tui.send(b"\x13");
    tui.wait_for_cursor(0, 17);
    tui.send(b"\r");
    tui.wait_for_absent("I-search:");
    tui.wait_for_cursor(0, 17);

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_highlights_visible_matches() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-lazy.txt");
    fs::write(&fixture, "alpha beta gamma beta\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-lazy.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("alpha beta gamma beta");

    tui.send(b"\x13beta");
    tui.wait_for("I-search: beta");
    tui.wait_for_cell_bg(0, 6, vt100::Color::Idx(11));
    tui.wait_for_cell_bg(0, 17, vt100::Color::Idx(7));

    tui.send(b"\r");
    tui.wait_for_absent("I-search:");
    tui.wait_for_cell_bg(0, 6, vt100::Color::Default);
    tui.wait_for_cell_bg(0, 17, vt100::Color::Default);

    tui.send(b"\x13");
    tui.wait_for("I-search: beta");
    tui.send(b"\x13");
    tui.wait_for_cursor(0, 17);
    tui.send(b"zzz");
    tui.wait_for("Failing I-search: betazzz");
    tui.wait_for_cell_bg(0, 6, vt100::Color::Default);
    tui.wait_for_cell_bg(0, 17, vt100::Color::Idx(9));

    tui.send(b"\x07");
    tui.wait_for("Quit");
    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_lazy_highlights_follow_scrolling() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-scroll.txt");
    let mut text = String::from("beta first\n");
    for index in 0..58 {
        text.push_str(&format!("filler {index}\n"));
    }
    text.push_str("beta second\nbeta third\n");
    fs::write(&fixture, text).expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-scroll.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("beta first");

    tui.send(b"\x13beta");
    tui.wait_for("I-search: beta");
    tui.wait_for_cell_bg(0, 0, vt100::Color::Idx(11));

    tui.send(b"\x13");
    tui.wait_for_cursor(21, 0);
    tui.wait_for_cell_bg(21, 0, vt100::Color::Idx(11));

    tui.send(b"\x13");
    tui.wait_for_cell_bg(21, 0, vt100::Color::Idx(11));
    tui.wait_for_cell_bg(20, 0, vt100::Color::Idx(7));

    tui.send(b"\r");
    tui.wait_for_absent("I-search:");
    tui.wait_for_cell_bg(20, 0, vt100::Color::Default);
    tui.wait_for_cell_bg(21, 0, vt100::Color::Default);

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_cancels_with_c_g() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-cancel.txt");
    fs::write(&fixture, "alpha beta gamma\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-cancel.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("alpha beta gamma");

    tui.send(b"\x13gamma");
    tui.wait_for("I-search: gamma");
    tui.wait_for_cursor(0, 11);

    tui.send(b"\x07");
    tui.wait_for("Quit");
    tui.wait_for_cursor(0, 0);

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_reports_failure_and_wrap() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-wrap.txt");
    fs::write(&fixture, "alpha beta gamma\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-wrap.txt\") \
         (%session-focus-buffer! (current-buffer)) \
         (%set-buffer-point! (current-buffer) 16))",
    );
    tui.wait_for("alpha beta gamma");
    tui.wait_for_cursor(0, 16);

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"a");
    tui.wait_for("[Wrapped]");
    tui.send(b"lpha");
    tui.wait_for("I-search: alpha");
    tui.wait_for_cursor(0, 0);
    tui.wait_for("L1:1");
    tui.send(b"\x07");
    tui.wait_for("Quit");

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"zzz");
    tui.wait_for("Failing I-search: zzz");
    tui.wait_for_cursor(0, 16);
    tui.send(b"\x07");
    tui.wait_for("Quit");

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"alpha");
    tui.wait_for_cursor(0, 0);
    tui.send(b"x");
    tui.wait_for("Failing I-search: alphax");
    tui.send(b"\x12");
    tui.wait_for("Failing I-search backward: alphax");
    tui.wait_for_cursor(0, 0);
    tui.send(b"\x07");
    tui.wait_for("Quit");

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_regexp_recovers_from_an_invalid_pattern() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-regexp.txt");
    fs::write(&fixture, "alpha 123 gamma 456\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-regexp.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("alpha 123 gamma 456");

    tui.send(b"\x1bxisearch-forward-regexp\r");
    tui.wait_for("Regexp I-search:");
    tui.send(b"[0-9]+");
    tui.wait_for("Regexp I-search: [0-9]+");
    tui.wait_for_cursor(0, 6);

    tui.send(b"(");
    tui.wait_for("Invalid regexp:");
    tui.wait_for_cursor(0, 6);

    tui.send(b"\x7f");
    tui.wait_for("Regexp I-search: [0-9]+");
    tui.wait_for_cursor(0, 6);

    tui.send(b"\x13");
    tui.wait_for_cursor(0, 16);
    tui.send(b"\r");
    tui.wait_for_absent("Regexp I-search:");
    tui.wait_for_cursor(0, 16);

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_regexp_binding_starts_regexp_mode() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x1b\x13");
    tui.wait_for("Regexp I-search:");
    tui.send(b"\x07");
    tui.wait_for("Quit");

    tui.quit();
}

#[test]
fn tui_query_replace_asks_and_undoes_one_replacement() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-query-replace.txt");
    fs::write(&fixture, "foo FOO Foo\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-query-replace.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("foo FOO Foo");

    tui.send(b"\x1b%");
    tui.wait_for("Query replace:");
    tui.send(b"foo\r");
    tui.wait_for("Query replace foo with:");
    tui.send(b"bar\r");
    tui.wait_for("Query replacing foo with bar:");

    tui.send(b"y");
    tui.wait_for_cursor(0, 7);
    tui.send(b"y");
    tui.wait_for_cursor(0, 11);
    tui.send(b"q");
    tui.wait_for("Replaced 2 occurrences");

    assert_eq!(
        daemon
            .eval("(buffer-text (find-buffer \"tui-query-replace.txt\"))")
            .trim(),
        "bar BAR Foo"
    );

    tui.send(b"\x18u");
    tui.wait_for("Undo");
    assert_eq!(
        daemon
            .eval("(buffer-text (find-buffer \"tui-query-replace.txt\"))")
            .trim(),
        "foo FOO Foo",
        "one undo reverts the whole query-replace session"
    );

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_query_replace_skips_and_exits_on_dot() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-query-replace-skip.txt");
    fs::write(&fixture, "foo foo\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-query-replace-skip.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("foo foo");

    tui.send(b"\x1b%");
    tui.wait_for("Query replace:");
    tui.send(b"foo\r");
    tui.wait_for("Query replace foo with:");
    tui.send(b"bar\r");
    tui.wait_for("Query replacing foo with bar:");

    tui.send(b"n");
    tui.wait_for_cursor(0, 7);
    tui.send(b".");
    tui.wait_for("Replaced 1 occurrence");

    assert_eq!(
        daemon
            .eval("(buffer-text (find-buffer \"tui-query-replace-skip.txt\"))")
            .trim(),
        "foo bar"
    );

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_query_replace_regexp_expands_groups() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-query-replace-regexp.txt");
    fs::write(&fixture, "a1 b2\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-query-replace-regexp.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("a1 b2");

    tui.send(b"\x1bxquery-replace-regexp\r");
    tui.wait_for("Query replace regexp:");
    tui.send(b"([a-z])([0-9])\r");
    tui.wait_for("Query replace regexp ([a-z])([0-9]) with:");
    tui.send(b"\\2\\1\r");
    tui.wait_for("Query replacing regexp");
    tui.send(b"!");
    tui.wait_for("Replaced 2 occurrences");

    assert_eq!(
        daemon
            .eval("(buffer-text (find-buffer \"tui-query-replace-regexp.txt\"))")
            .trim(),
        "1a 2b"
    );

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_isearch_survives_a_concurrent_edit() {
    let mut daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-isearch-race.txt");
    fs::write(&fixture, "alpha beta alpha\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-isearch-race.txt\") \
         (%session-focus-buffer! (current-buffer)) (goto-char 0))",
    );
    tui.wait_for("alpha beta alpha");

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"alpha");
    tui.wait_for("I-search: alpha");
    tui.wait_for_cursor(0, 0);
    tui.send(b"\x13");
    tui.wait_for_cursor(0, 11);

    daemon.eval(
        "(let ((target (find-buffer \"tui-isearch-race.txt\"))) \
         (%buffer-delete! target 2 (%buffer-length target)))",
    );
    assert_eq!(
        daemon
            .eval("(buffer-text (find-buffer \"tui-isearch-race.txt\"))")
            .trim(),
        "al",
        "the concurrent edit truncated the shared buffer"
    );

    tui.send(b"\x06");
    tui.send(b"\x07");
    tui.wait_for("Quit");
    tui.wait_for_cursor(0, 0);

    tui.send(b"\x13");
    tui.wait_for("I-search:");
    tui.send(b"al");
    tui.wait_for("I-search: al");
    tui.wait_for_cursor(0, 0);
    tui.send(b"\x13");
    tui.wait_for("[Wrapped]");
    tui.send(b"\r");
    tui.wait_for_absent("I-search:");

    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_quit_restores_the_terminal() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    tui.quit();
}

#[test]
fn tui_quit_confirms_before_discarding() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    tui.send(b"kept");
    tui.wait_for("kept");

    tui.send(b"\x18\x03");
    tui.wait_for("Save modified buffers? (y/n)");
    tui.send(b"\r");
    tui.wait_for("Quit canceled");
    assert!(tui.alternate_screen(), "an empty answer must not quit");

    tui.send(b"\x18\x03");
    tui.wait_for("Save modified buffers? (y/n)");
    tui.send(b"n\r");
    tui.wait_for("Discard 1 unsaved buffer (*scratch*)? (y/n)");
    tui.send(b"N\r");
    tui.wait_for_absent("Discard 1 unsaved buffer");
    tui.wait_for("Quit canceled");
    assert!(
        tui.alternate_screen(),
        "declining the discard must not quit"
    );

    tui.send(b"\x18\x03");
    tui.wait_for("Save modified buffers? (y/n)");
    tui.send(b"n\r");
    tui.wait_for("Discard 1 unsaved buffer (*scratch*)? (y/n)");
    tui.send(b"Y");
    tui.wait_for("(y/n) Y");
    tui.send(b"\r");
    tui.wait_for_exit();
}

#[test]
fn tui_force_quit_needs_two_presses() {
    let daemon = Daemon::start_without_welcome();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    tui.send(b"\x11");
    tui.wait_for("Press C-q again to force quit");
    assert!(tui.alternate_screen(), "a single C-q must not quit");

    tui.send(b"\x11");
    tui.wait_for_exit();
}
