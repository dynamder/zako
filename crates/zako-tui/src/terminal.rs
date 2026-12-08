//! Terminal setup and the cleanup contract from docs/design.md 5.2.
//!
//! The UI thread owns the terminal. `LeaveAlternateScreen` is executed first
//! and on its own; every best-effort capability reset runs separately so a
//! Windows `Unsupported` error can never skip the leave.

use std::env;
use std::io::{self, IsTerminal, Stdout, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{MoveTo, Show, position as cursor_position};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, PopKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

static CLEANED_UP: AtomicBool = AtomicBool::new(false);
static SAVED_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);

/// RAII guard: normal exit, IO error and panic all run the same cleanup.
pub struct TerminalGuard;

impl TerminalGuard {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TerminalGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        cleanup_terminal();
    }
}

pub fn install_panic_hook() {
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        cleanup_terminal();
        old_hook(info);
    }));
}

pub fn setup_terminal() -> io::Result<Terminal<CrosstermBackend<Stdout>>> {
    // Windows Terminal occasionally does not restore the cursor after leaving
    // the alternate screen. Query it only there; other terminals rely on the
    // 1049 sequence and a stale WinAPI row would move panic text far away.
    let saved =
        if cfg!(windows) && env::var_os("WT_SESSION").is_some() && io::stdout().is_terminal() {
            cursor_position().ok()
        } else {
            None
        };
    *SAVED_CURSOR.lock().expect("cursor mutex") = saved;

    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen)?;
    let _ = execute!(out, Clear(ClearType::All));

    let backend = CrosstermBackend::new(out);
    let terminal = Terminal::new(backend)?;

    // Capability enables are independent best-effort calls; none of them may
    // prevent the rest of the setup. v1 deliberately does not capture the
    // mouse: there is no mouse editing yet, and leaving it alone keeps normal
    // terminal text selection usable. Cleanup still disables it defensively.
    let _ = execute!(io::stdout(), EnableBracketedPaste);
    let _ = execute!(io::stdout(), EnableFocusChange);
    Ok(terminal)
}

pub fn cleanup_terminal() {
    if CLEANED_UP.swap(true, Ordering::SeqCst) {
        return;
    }
    let saved = SAVED_CURSOR.lock().ok().and_then(|mut slot| slot.take());
    let _ = disable_raw_mode();
    let mut out = io::stdout();

    // Leave first, alone: on Windows `PopKeyboardEnhancementFlags` returns
    // Unsupported, and batching it with the leave would skip the leave.
    let _ = execute!(out, LeaveAlternateScreen);
    let _ = execute!(out, Show);
    let _ = execute!(out, DisableMouseCapture);
    let _ = execute!(out, DisableBracketedPaste);
    let _ = execute!(out, DisableFocusChange);
    let _ = execute!(out, PopKeyboardEnhancementFlags);

    // Belt-and-braces sequences for ConPTY terminals. Skip legacy conhost
    // where VT processing may be off.
    if modern_ansi_terminal() {
        let _ = out.write_all(
            b"\x1b[0m\x1b[?1049l\x1b[?25h\
              \x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\
              \x1b[?2004l\x1b[?1004l",
        );
        let _ = out.flush();
    }

    if let Some((x, y)) = saved {
        let _ = execute!(out, MoveTo(x, y));
    }
}

fn modern_ansi_terminal() -> bool {
    env::var_os("WT_SESSION").is_some()
        || env::var("TERM_PROGRAM")
            .map(|value| !value.is_empty())
            .unwrap_or(false)
        || env::var("TERM")
            .map(|term| !term.is_empty() && term != "dumb")
            .unwrap_or(false)
}

/// Convenience for the binary: whether we are attached to a real terminal.
pub fn stdout_is_tty() -> bool {
    io::stdout().is_terminal()
}

pub fn terminal_size() -> io::Result<(u16, u16)> {
    let size = terminal::size()?;
    Ok(size)
}
