//! zako-tui: crossterm backend. The UI process owns the terminal, decodes
//! input into client messages, and paints immutable frames from the session.
//! It has no editor state and no update logic.

pub mod input;
pub mod paint;
pub mod terminal;

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event;
use zako_core::InputEvent;
use zako_protocol::{Client, ClientMessage, ServerMessage};
use zako_render::FrameDisplay;

pub use terminal::{TerminalGuard, cleanup_terminal, install_panic_hook, setup_terminal};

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

/// How long the first `F10` / `C-q` press stays armed.
const FORCE_QUIT_WINDOW: Duration = Duration::from_millis(1500);

/// Run the view loop until the session stops publishing.
///
/// The terminal stays owned by this process; `C-g` and the emergency quit keys
/// are the only policy that lives here, and they go through the client
/// interface so a socket client can behave the same way. A single `F10` / `C-q`
/// press only arms a notice; the second press within `FORCE_QUIT_WINDOW` quits
/// without consulting the owner, which may be stuck.
pub fn run_ui(client: Arc<dyn Client>, startup: Startup) -> io::Result<()> {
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
    client.send(ClientMessage::Input(InputEvent::Resize(
        size.width,
        size.height,
    )));

    let mut quit_requested: Option<Instant> = None;
    let mut force_quit: Option<ForceQuit> = None;
    let mut last_frame: Option<Arc<FrameDisplay>> = None;
    'outer: loop {
        while let Some(message) = client.recv_timeout(Duration::ZERO) {
            if let ServerMessage::Frame(display) = message {
                let notice = force_quit.as_ref().map(|armed| armed.notice.as_str());
                terminal.draw(|frame| paint::paint_with_notice(frame, &display, notice))?;
                last_frame = Some(display);
            }
        }
        if client.is_stopped() {
            break;
        }

        while event::poll(Duration::ZERO)? {
            let event = event::read()?;
            let Some(input) = input::map_event(event) else {
                continue;
            };
            if let InputEvent::Key(key) = &input {
                if key.key == "C-g" {
                    client.interrupt();
                }
                if key.key == "F10" || key.key == "C-q" {
                    if force_quit
                        .take()
                        .is_some_and(|armed| armed.armed_at.elapsed() <= FORCE_QUIT_WINDOW)
                    {
                        client.quit();
                        quit_requested = Some(Instant::now());
                    } else {
                        let notice = format!(
                            "Press {} again to force quit; unsaved changes will be lost",
                            key.key
                        );
                        force_quit = Some(ForceQuit {
                            armed_at: Instant::now(),
                            notice,
                        });
                        // The last frame may have arrived on the blocking path
                        // below, before `last_frame` was ever filled; paint the
                        // empty display rather than dropping the notice.
                        let display = last_frame.clone().unwrap_or_else(|| {
                            Arc::new(FrameDisplay::empty((size.width, size.height)))
                        });
                        let notice = force_quit.as_ref().map(|armed| armed.notice.as_str());
                        terminal.draw(|frame| {
                            paint::paint_with_notice(frame, display.as_ref(), notice)
                        })?;
                    }
                    continue;
                }
                force_quit = None;
            }
            client.send(ClientMessage::Input(input.clone()));
            if matches!(input, InputEvent::Quit) {
                break 'outer;
            }
        }

        if force_quit
            .as_ref()
            .is_some_and(|armed| armed.armed_at.elapsed() > FORCE_QUIT_WINDOW)
        {
            force_quit = None;
            if let Some(display) = &last_frame {
                terminal.draw(|frame| paint::paint(frame, display))?;
            }
        }

        if client.is_stopped() || quit_timed_out(quit_requested) {
            break;
        }
        if let Some(ServerMessage::Frame(display)) = client.recv_timeout(Duration::from_millis(16))
        {
            let notice = force_quit.as_ref().map(|armed| armed.notice.as_str());
            terminal.draw(|frame| paint::paint_with_notice(frame, &display, notice))?;
            last_frame = Some(display);
        }
    }

    Ok(())
}

struct ForceQuit {
    armed_at: Instant,
    notice: String,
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
