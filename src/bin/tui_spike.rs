//! TUI spike: exercise the terminal behaviours the editor actually depends on.
//!
//! Interactive:
//!     cargo run --offline --release --bin tui_spike
//!
//! Headless cell dump:
//!     cargo run --offline --bin tui_spike -- --dump
//!
//! Restore test (run inside each terminal; the shell must come back intact):
//!     target/release/tui_spike.exe --panic
//!
//! Keys:
//!   Ctrl-Q / F10   quit
//!   F12            intentional panic (terminal restore test)
//!   F2             toggle kitty keyboard enhancement
//!   Ctrl-R         reset key/mouse/paste logs
//!   Backspace      edit the typed line
//!   Enter          insert a visible newline into the typed line

use std::collections::VecDeque;
use std::env;
use std::io::{self, IsTerminal, Stdout, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ratatui::backend::{CrosstermBackend, TestBackend};
use ratatui::buffer::Buffer;
use ratatui::crossterm::cursor::{MoveTo, Show, position as cursor_position};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::layout::Position;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear as ClearWidget;
use ratatui::{Frame, Terminal};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const TAB_WIDTH: usize = 8;

const SAMPLES: &[(&str, &str)] = &[
    ("CJK", "你好世界"),
    ("ZWJ", "👨‍👩‍👧‍👦"),
    ("FLAG", "🇨🇳"),
    ("COMB", "e\u{301}"),
    ("AMBIG", "· ·"),
    ("FULL", "ＡＢ"),
    ("TAB", "a\tb"),
    ("EMOJI", "🙂 😀"),
    ("KANA", "こんにちは"),
    ("ASCII", "hello"),
];

static CLEANED_UP: AtomicBool = AtomicBool::new(false);
static SAVED_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);

struct State {
    typed: String,
    key_log: VecDeque<String>,
    mouse: String,
    paste: String,
    focused: bool,
    size: (u16, u16),
    kitty: bool,
    kitty_note: Option<String>,
    color_level: &'static str,
}

impl State {
    fn new() -> Self {
        Self {
            typed: String::new(),
            key_log: VecDeque::new(),
            mouse: "-".to_string(),
            paste: "-".to_string(),
            focused: true,
            size: (80, 24),
            kitty: false,
            kitty_note: None,
            color_level: detect_color_level(),
        }
    }

    fn dump() -> Self {
        let mut state = Self::new();
        state.typed = "中文 e\u{301} 👨‍👩‍👧‍👦".to_string();
        state.mouse = "Down(Left) @ 12,18 mods=empty".to_string();
        state.paste = "12 chars: 你好\nworld".to_string();
        state
            .key_log
            .push_back("Char('i') mods=CONTROL kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Tab mods=empty kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Char('m') mods=CONTROL kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Enter mods=empty kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Char('[') mods=CONTROL kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Esc mods=empty kind=Press state=empty".to_string());
        state
            .key_log
            .push_back("Char('x') mods=ALT kind=Press state=empty".to_string());
        state
    }

    fn log_key(&mut self, key: KeyEvent) {
        self.key_log.push_back(format!(
            "{:?} mods={:?} kind={:?} state={:?}",
            key.code, key.modifiers, key.kind, key.state
        ));
        while self.key_log.len() > 8 {
            self.key_log.pop_front();
        }
    }
}

fn detect_color_level() -> &'static str {
    if env::var_os("NO_COLOR").is_some() {
        return "none (NO_COLOR)";
    }
    let colorterm = env::var("COLORTERM").unwrap_or_default().to_lowercase();
    let term = env::var("TERM").unwrap_or_default().to_lowercase();
    let term_program = env::var("TERM_PROGRAM").unwrap_or_default();
    if colorterm.contains("truecolor")
        || colorterm.contains("24bit")
        || term_program == "WezTerm"
        || env::var_os("WT_SESSION").is_some()
    {
        "truecolor"
    } else if term.contains("256color") {
        "256"
    } else {
        "16"
    }
}

fn env_summary() -> String {
    ["TERM", "COLORTERM", "TERM_PROGRAM", "WT_SESSION"]
        .iter()
        .map(|key| {
            format!(
                "{key}={}",
                env::var(key).unwrap_or_else(|_| "-".to_string())
            )
        })
        .collect::<Vec<_>>()
        .join("  ")
}

fn sanitize(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\n' => '⏎',
            '\t' => '→',
            '\r' => '␍',
            ch if ch.is_control() => '·',
            ch => ch,
        })
        .collect()
}

fn grapheme_width(grapheme: &str) -> usize {
    UnicodeWidthStr::width(grapheme)
}

fn display_width(text: &str, tab_width: usize) -> usize {
    let mut column = 0;
    for grapheme in text.graphemes(true) {
        if grapheme == "\t" {
            column += tab_width - (column % tab_width);
        } else {
            column += grapheme_width(grapheme);
        }
    }
    column
}

fn expand_tabs(text: &str, tab_width: usize) -> String {
    let mut out = String::new();
    let mut column = 0;
    for grapheme in text.graphemes(true) {
        if grapheme == "\t" {
            let spaces = tab_width - (column % tab_width);
            out.push_str(&" ".repeat(spaces));
            column += spaces;
        } else {
            out.push_str(grapheme);
            column += grapheme_width(grapheme);
        }
    }
    out
}

fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style) -> u16 {
    let (next_x, _) = buf.set_stringn(x, y, text, usize::MAX, style);
    next_x
}

fn draw_sample(buf: &mut Buffer, y: u16, label: &str, sample: &str, area_width: u16) {
    let label_style = Style::default().fg(Color::DarkGray);
    let text_style = Style::default().fg(Color::White);
    let marker_style = Style::default().fg(Color::Yellow);
    let info_style = Style::default().fg(Color::DarkGray);

    put(buf, 1, y, label, label_style);

    let x = 13;
    let expanded = expand_tabs(sample, TAB_WIDTH);
    let max_width = area_width.saturating_sub(x + 10) as usize;
    buf.set_stringn(x, y, &expanded, max_width, text_style);

    let width = display_width(sample, TAB_WIDTH);
    let marker_x = x.saturating_add(width as u16);
    if marker_x + 1 < area_width {
        put(buf, marker_x, y, "|", marker_style);
    }

    let info = format!("w={width}");
    let info_x = area_width.saturating_sub(9);
    if info_x > marker_x + 2 {
        put(buf, info_x, y, &info, info_style);
    }
}

fn draw(frame: &mut Frame, state: &mut State) {
    let area = frame.area();
    state.size = (area.width, area.height);
    frame.render_widget(ClearWidget, area);

    let typed_y = area.height.saturating_sub(4);
    let prompt = "TYPE (IME): ";
    let shown = sanitize(&state.typed);
    let cursor_x = 1 + display_width(prompt, TAB_WIDTH) + display_width(&shown, TAB_WIDTH);
    let cursor = Some((
        cursor_x.min(area.width.saturating_sub(1) as usize) as u16,
        typed_y,
    ));

    {
        let buf = frame.buffer_mut();
        let width = area.width;
        let height = area.height;
        if width < 20 || height < 8 {
            return;
        }

        let title = Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD);
        put(buf, 1, 0, "ZAKO TUI SPIKE", title);
        put(
            buf,
            19,
            0,
            "ratatui 0.30.2 / crossterm 0.29",
            Style::default().fg(Color::DarkGray),
        );

        let kitty_status = if state.kitty {
            "on".to_string()
        } else if let Some(note) = &state.kitty_note {
            format!("off ({note})")
        } else {
            "off".to_string()
        };
        let header = format!(
            "size={}x{}  color={}  kitty={}",
            state.size.0, state.size.1, state.color_level, kitty_status
        );
        put(buf, 1, 1, &header, Style::default().fg(Color::Gray));
        put(
            buf,
            1,
            2,
            &env_summary(),
            Style::default().fg(Color::DarkGray),
        );

        put(
            buf,
            1,
            4,
            "WIDTH TEST  marker | = expected end (unicode-width)",
            Style::default().fg(Color::Gray),
        );
        let ruler: String = (0..80).map(|i| char::from(b'0' + (i % 10) as u8)).collect();
        put(buf, 13, 5, &ruler, Style::default().fg(Color::DarkGray));

        let sample_budget = height.saturating_sub(17) as usize;
        let sample_count = SAMPLES.len().min(sample_budget);
        for (index, (label, sample)) in SAMPLES.iter().take(sample_count).enumerate() {
            draw_sample(buf, 6 + index as u16, label, sample, width);
        }

        // Bottom-up layout so the important lines always stay visible.
        let typed_y = height.saturating_sub(4);
        let colors_y = height.saturating_sub(5);
        let status_y = height.saturating_sub(2);
        let footer_y = height.saturating_sub(1);

        // Colors.
        if colors_y > 6 {
            let mut x = put(
                buf,
                1,
                colors_y,
                "COLORS:",
                Style::default().fg(Color::DarkGray),
            ) + 1;
            x = put(buf, x, colors_y, "RGB", Style::default().fg(Color::Gray)) + 1;
            for color in [
                Color::Rgb(255, 80, 80),
                Color::Rgb(80, 255, 80),
                Color::Rgb(80, 120, 255),
            ] {
                x = put(buf, x, colors_y, "████", Style::default().fg(color)) + 1;
            }
            x = put(buf, x, colors_y, " 256", Style::default().fg(Color::Gray)) + 1;
            for color in [Color::Indexed(196), Color::Indexed(46), Color::Indexed(21)] {
                x = put(buf, x, colors_y, "████", Style::default().fg(color)) + 1;
            }
            x = put(buf, x, colors_y, " 16", Style::default().fg(Color::Gray)) + 1;
            for color in [Color::Red, Color::Green, Color::Blue] {
                x = put(buf, x, colors_y, "████", Style::default().fg(color)) + 1;
            }
        }

        // Typed line / IME.
        put(
            buf,
            1,
            typed_y,
            &format!("{prompt}{shown}"),
            Style::default().fg(Color::White),
        );

        // Key log, in the space between samples/colors.
        let key_start = 6 + sample_count as u16 + 1;
        let key_end = colors_y.saturating_sub(1);
        if key_start + 1 < key_end {
            put(buf, 1, key_start, "KEYS:", Style::default().fg(Color::Gray));
            let max_lines = (key_end - key_start - 1).min(6) as usize;
            for (index, line) in state.key_log.iter().rev().take(max_lines).enumerate() {
                put(
                    buf,
                    1,
                    key_start + 1 + index as u16,
                    line,
                    Style::default().fg(Color::DarkGray),
                );
            }
        }

        let status = format!(
            "mouse: {}  |  paste: {}  |  focus: {}",
            state.mouse,
            state.paste,
            if state.focused { "in" } else { "out" }
        );
        put(
            buf,
            1,
            status_y,
            &sanitize(&status),
            Style::default().fg(Color::DarkGray),
        );

        put(
            buf,
            1,
            footer_y,
            "Ctrl-Q/F10 quit  F12 panic  F2 kitty  Ctrl-R reset  |  type/IME/paste/mouse/resize",
            Style::default().fg(Color::DarkGray),
        );
    }
    if let Some((x, y)) = cursor {
        frame.set_cursor_position(Position::new(x, y));
    }
}

fn setup_terminal() -> io::Result<Terminal<CrosstermBackend<Stdout>>> {
    // Windows Terminal does not always restore the cursor to the shell prompt
    // after leaving the alternate screen. Query it only for WT; on other
    // terminals the raw 1049/DECRC path is more reliable, and a stale WinAPI
    // cursor row can move the panic text far away from the prompt.
    let saved =
        if cfg!(windows) && env::var_os("WT_SESSION").is_some() && io::stdout().is_terminal() {
            cursor_position().ok()
        } else {
            None
        };
    *SAVED_CURSOR.lock().unwrap() = saved;

    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, Clear(ClearType::All))?;
    let backend = CrosstermBackend::new(out);
    let mut terminal = Terminal::new(backend)?;
    execute!(
        terminal.backend_mut(),
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    Ok(terminal)
}

fn cleanup_terminal() {
    if CLEANED_UP.swap(true, Ordering::SeqCst) {
        return;
    }
    let saved = SAVED_CURSOR.lock().unwrap().take();
    let _ = disable_raw_mode();
    let mut out = io::stdout();

    // Leave the alternate screen first, and execute every best-effort command
    // separately. On Windows `PopKeyboardEnhancementFlags` returns Unsupported;
    // if it shared an `execute!` batch with LeaveAlternateScreen, the leave
    // command would be skipped and the app's screen would stay behind.
    let _ = execute!(out, LeaveAlternateScreen);
    let _ = execute!(out, Show);
    let _ = execute!(out, DisableMouseCapture);
    let _ = execute!(out, DisableBracketedPaste);
    let _ = execute!(out, DisableFocusChange);
    let _ = execute!(out, PopKeyboardEnhancementFlags);

    // Belt-and-suspenders for ConPTY terminals (WezTerm/Alacritty/WT): crossterm
    // may choose a WinAPI path that does not fully restore the screen, and the
    // last SGR state can leave the panic text dim. Send the raw sequences too.
    // Skip on legacy conhost where VT processing may be off.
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
        || env::var("TERM_PROGRAM").is_ok()
        || env::var("TERM")
            .map(|term| !term.is_empty() && term != "dumb")
            .unwrap_or(false)
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        cleanup_terminal();
    }
}

fn install_panic_hook() {
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        cleanup_terminal();
        old_hook(info);
    }));
}

fn toggle_kitty(state: &mut State) -> io::Result<()> {
    if state.kitty {
        match execute!(io::stdout(), PopKeyboardEnhancementFlags) {
            Ok(()) => {
                state.kitty = false;
                state.kitty_note = None;
            }
            Err(err) => state.kitty_note = Some(err.to_string()),
        }
        return Ok(());
    }

    match ratatui::crossterm::terminal::supports_keyboard_enhancement() {
        Ok(false) => {
            state.kitty_note = Some("unsupported by this terminal".to_string());
            return Ok(());
        }
        Err(err) => {
            state.kitty_note = Some(err.to_string());
            return Ok(());
        }
        Ok(true) => {}
    }

    match execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        )
    ) {
        Ok(()) => {
            state.kitty = true;
            state.kitty_note = None;
        }
        Err(err) => {
            state.kitty = false;
            state.kitty_note = Some(err.to_string());
        }
    }
    Ok(())
}

fn is_quit(key: KeyEvent) -> bool {
    key.code == KeyCode::F(10)
        || (key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL))
}

fn run_interactive(panic_after_init: bool) -> io::Result<()> {
    let _guard = TerminalGuard;
    let mut terminal = setup_terminal()?;
    if panic_after_init {
        panic!("tui_spike: intentional panic to test terminal restore");
    }

    let mut state = State::new();
    let mut dirty = true;
    loop {
        if dirty {
            terminal.draw(|frame| draw(frame, &mut state))?;
            dirty = false;
        }

        if !event::poll(Duration::from_millis(100))? {
            continue;
        }

        dirty = true;
        match event::read()? {
            Event::Key(key) => {
                state.log_key(key);
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                if is_quit(key) {
                    break;
                }
                if key.code == KeyCode::F(12) {
                    panic!("tui_spike: intentional panic");
                }
                if key.code == KeyCode::F(2) {
                    toggle_kitty(&mut state)?;
                    continue;
                }
                if key.code == KeyCode::F(1) {
                    state.key_log.clear();
                    continue;
                }
                if key.code == KeyCode::Char('r') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    state.key_log.clear();
                    state.mouse = "-".to_string();
                    state.paste = "-".to_string();
                    continue;
                }
                match key.code {
                    KeyCode::Backspace => {
                        state.typed.pop();
                    }
                    KeyCode::Enter => {
                        state.typed.push('\n');
                    }
                    KeyCode::Char(ch)
                        if !key.modifiers.intersects(
                            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
                        ) =>
                    {
                        state.typed.push(ch);
                    }
                    _ => {}
                }
                if state.typed.chars().count() > 200 {
                    state.typed.remove(0);
                }
            }
            Event::Mouse(mouse) => {
                state.mouse = format!(
                    "{:?} @ {},{} mods={:?}",
                    mouse.kind, mouse.column, mouse.row, mouse.modifiers
                );
            }
            Event::Paste(text) => {
                state.paste = format!("{} chars: {}", text.chars().count(), sanitize(&text));
            }
            Event::FocusGained => state.focused = true,
            Event::FocusLost => state.focused = false,
            Event::Resize(width, height) => state.size = (width, height),
        }
    }

    cleanup_terminal();
    Ok(())
}

fn run_dump() -> io::Result<()> {
    let backend = TestBackend::new(100, 36);
    let mut terminal = Terminal::new(backend).expect("test backend terminal");
    let mut state = State::dump();
    terminal
        .draw(|frame| draw(frame, &mut state))
        .expect("draw test frame");

    let buffer = terminal.backend().buffer();
    for y in 0..buffer.area.height {
        let mut line = String::new();
        for x in 0..buffer.area.width {
            let symbol = buffer[(x, y)].symbol();
            if symbol.is_empty() {
                line.push('·');
            } else {
                line.push_str(symbol);
            }
        }
        println!("|{line}|");
    }

    println!("\nwidths:");
    for (label, sample) in SAMPLES {
        println!(
            "{label:8} width={} sample={sample:?}",
            display_width(sample, TAB_WIDTH)
        );
    }
    Ok(())
}

fn print_help() {
    println!("tui_spike [--dump] [--panic]");
    println!();
    println!("  --dump   render one frame to a TestBackend and print cells");
    println!("  --panic  initialize the terminal, then panic to test restore");
    println!();
    println!("interactive keys:");
    println!("  Ctrl-Q / F10  quit");
    println!("  F12           intentional panic");
    println!("  F2            toggle kitty keyboard enhancement (Windows: unsupported)");
    println!("  F1            clear key log");
    println!("  Backspace     edit typed line");
    println!("  Enter         insert a visible newline");
    println!("  type text     IME/preedit/commit test");
}

pub fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--dump") {
        return run_dump();
    }

    install_panic_hook();
    let panic_after_init = args.iter().any(|arg| arg == "--panic");
    run_interactive(panic_after_init)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    #[test]
    fn unicode_widths() {
        assert_eq!(display_width("hello", TAB_WIDTH), 5);
        assert_eq!(display_width("你好世界", TAB_WIDTH), 8);
        assert_eq!(display_width("こんにちは", TAB_WIDTH), 10);
        assert_eq!(display_width("🙂 😀", TAB_WIDTH), 5);
        assert_eq!(display_width("👨‍👩‍👧‍👦", TAB_WIDTH), 2);
        assert_eq!(display_width("🇨🇳", TAB_WIDTH), 2);
        assert_eq!(display_width("e\u{301}", TAB_WIDTH), 1);
        assert_eq!(display_width("· ·", TAB_WIDTH), 3);
        assert_eq!(display_width("ＡＢ", TAB_WIDTH), 4);
        assert_eq!(display_width("a\tb", TAB_WIDTH), 9);
    }

    #[test]
    fn tab_expansion() {
        assert_eq!(expand_tabs("a\tb", TAB_WIDTH), "a       b");
    }

    #[test]
    fn ratatui_wide_cell() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 1));
        buffer.set_stringn(0, 0, "你", 10, Style::default());
        assert_eq!(buffer[(0, 0)].symbol(), "你");
        // The continuation cell is reset; ratatui's diff knows to skip it.
        assert_eq!(buffer[(1, 0)].symbol(), " ");
    }

    #[cfg(windows)]
    #[test]
    fn kitty_is_reported_unsupported_on_windows() {
        let mut state = State::new();
        toggle_kitty(&mut state).expect("F2 must not propagate the unsupported error");
        assert!(!state.kitty);
        assert!(state.kitty_note.is_some());
    }
}
