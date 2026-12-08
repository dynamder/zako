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
