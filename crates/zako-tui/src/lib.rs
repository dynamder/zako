//! zako-tui: crossterm backend. The UI thread owns the terminal, maps input
//! to canonical keys, and paints immutable snapshots from the owner thread.

pub mod input;
pub mod paint;
pub mod terminal;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use crossterm::event;
use zako_core::InputEvent;
use zako_render::{FrameDisplay, RenderSlot};

pub use terminal::{TerminalGuard, cleanup_terminal, install_panic_hook, setup_terminal};

pub struct UiChannels {
    pub render: Arc<RenderSlot>,
    pub input: Sender<InputEvent>,
}

/// Extra diagnostic step run after the first frame, before the event loop.
///
/// `PanicAfterFirstFrame` exists so the terminal cleanup path can be checked by
/// a human: the panic hook and `TerminalGuard` must leave the shell usable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    #[default]
    Normal,
    PanicAfterFirstFrame,
}

/// Run the UI loop until the owner thread says quit (or its channel closes).
///
/// `waiting` is true while the owner is blocked in `%next-event`; a C-g in
/// that state is delivered as a normal key event. Otherwise C-g also calls
/// `interrupt()` so a runaway Scheme command can be aborted.
pub fn run_ui(
    channels: UiChannels,
    waiting: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    interrupt: Arc<dyn Fn() + Send + Sync>,
    startup: Startup,
) -> io::Result<()> {
    install_panic_hook();
    let _guard = TerminalGuard::new();
    let mut terminal = setup_terminal()?;

    let size = terminal.size()?;
    terminal.draw(|frame| {
        paint::paint(frame, &FrameDisplay::empty((size.width, size.height)));
    })?;
    if startup == Startup::PanicAfterFirstFrame {
        panic!("intentional panic: terminal restore test");
    }
    let _ = channels
        .input
        .send(InputEvent::Resize(size.width, size.height));

    let mut quit_requested: Option<Instant> = None;
    'outer: loop {
        if let Some(display) = channels.render.take() {
            terminal.draw(|frame| paint::paint(frame, &display))?;
        }
        if channels.render.is_quit() {
            break;
        }

        while event::poll(Duration::ZERO)? {
            let event = event::read()?;
            let Some(input) = input::map_event(event) else {
                continue;
            };
            if let InputEvent::Key(key) = &input {
                if key.key == "C-g" && !waiting.load(Ordering::SeqCst) {
                    // The owner is busy in Scheme; ask the VM safepoint to
                    // abort the command. The key event stays queued.
                    interrupt();
                }
                if key.key == "F10" || key.key == "C-q" {
                    // Emergency quit, independent of the Scheme keymap.
                    quit.store(true, Ordering::SeqCst);
                    interrupt();
                    quit_requested = Some(Instant::now());
                }
            }
            if channels.input.send(input).is_err() {
                break 'outer;
            }
        }

        if channels.render.is_quit()
            || quit.load(Ordering::SeqCst) && quit_timed_out(quit_requested)
        {
            break;
        }
        channels.render.wait_timeout(Duration::from_millis(16));
    }

    Ok(())
}

fn quit_timed_out(started: Option<Instant>) -> bool {
    started
        .map(|instant| instant.elapsed() > Duration::from_secs(2))
        .unwrap_or(false)
}

/// Headless helper: draw a display into an in-memory backend (tests/batch).
pub fn render_text(display: &FrameDisplay) -> String {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    let (width, height) = display.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    terminal
        .draw(|frame| paint::paint(frame, display))
        .expect("draw frame");
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        let mut line = String::new();
        for x in 0..buffer.area.width {
            line.push_str(buffer[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Headless helper: paint the frame and emit it as ANSI SGR, so a human can
/// inspect colors and backgrounds without opening the TUI.
pub fn render_ansi(display: &FrameDisplay) -> String {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Style;
    let (width, height) = display.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    terminal
        .draw(|frame| paint::paint(frame, display))
        .expect("draw frame");
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        out.push_str("\x1b[0m");
        let mut current = Style::default();
        for x in 0..buffer.area.width {
            let cell = &buffer[(x, y)];
            let style = cell.style();
            if style != current {
                out.push_str(&style_sgr(style));
                current = style;
            }
            let symbol = cell.symbol();
            if !symbol.is_empty() {
                out.push_str(symbol);
            }
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

fn style_sgr(style: ratatui::style::Style) -> String {
    use ratatui::style::Modifier;
    let mut codes = vec!["0".to_string()];
    if let Some(color) = style.fg {
        codes.push(color_code(color, false));
    }
    if let Some(color) = style.bg {
        codes.push(color_code(color, true));
    }
    let modifiers = [
        (Modifier::BOLD, "1"),
        (Modifier::DIM, "2"),
        (Modifier::ITALIC, "3"),
        (Modifier::UNDERLINED, "4"),
        (Modifier::REVERSED, "7"),
    ];
    for (flag, code) in modifiers {
        if style.add_modifier.contains(flag) {
            codes.push(code.to_string());
        }
    }
    format!("\x1b[{}m", codes.join(";"))
}

fn color_code(color: ratatui::style::Color, background: bool) -> String {
    use ratatui::style::Color;
    let base = if background { 40 } else { 30 };
    let bright = if background { 100 } else { 90 };
    match color {
        Color::Reset => (if background { "49" } else { "39" }).to_string(),
        Color::Black => (base).to_string(),
        Color::Red => (base + 1).to_string(),
        Color::Green => (base + 2).to_string(),
        Color::Yellow => (base + 3).to_string(),
        Color::Blue => (base + 4).to_string(),
        Color::Magenta => (base + 5).to_string(),
        Color::Cyan => (base + 6).to_string(),
        Color::Gray => (base + 7).to_string(),
        Color::DarkGray => (bright).to_string(),
        Color::LightRed => (bright + 1).to_string(),
        Color::LightGreen => (bright + 2).to_string(),
        Color::LightYellow => (bright + 3).to_string(),
        Color::LightBlue => (bright + 4).to_string(),
        Color::LightMagenta => (bright + 5).to_string(),
        Color::LightCyan => (bright + 6).to_string(),
        Color::White => (bright + 7).to_string(),
        Color::Indexed(index) => {
            format!("{};5;{index}", if background { 48 } else { 38 })
        }
        Color::Rgb(r, g, b) => {
            format!("{};2;{r};{g};{b}", if background { 48 } else { 38 })
        }
    }
}
