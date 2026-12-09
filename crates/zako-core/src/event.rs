use std::fmt;

use serde::{Deserialize, Serialize};

/// Backend-agnostic input events. `zako-tui` turns crossterm events into
/// these; the Scheme command loop consumes them through `%next-event`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    Key(KeyInput),
    Mouse {
        x: u16,
        y: u16,
        kind: MouseKind,
    },
    Resize(u16, u16),
    Paste(String),
    Focus(bool),
    Quit,
    /// Posted by a background subsystem (LSP, timers, ...). Scheme dispatches
    /// it by topic before the next key is read; it never reaches the keymap.
    Async {
        topic: String,
        payload: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyKind {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseKind {
    Down,
    Up,
    Drag,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    Move,
}

impl MouseKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MouseKind::Down => "down",
            MouseKind::Up => "up",
            MouseKind::Drag => "drag",
            MouseKind::ScrollUp => "scroll-up",
            MouseKind::ScrollDown => "scroll-down",
            MouseKind::ScrollLeft => "scroll-left",
            MouseKind::ScrollRight => "scroll-right",
            MouseKind::Move => "move",
        }
    }
}

/// A single key press in canonical zako spelling, e.g. `C-x`, `M-x`,
/// `S-Left`, `Backspace`. The canonical form is computed by the TUI backend
/// (see `zako_tui::input`); keymaps store the same spelling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInput {
    pub key: String,
    pub kind: KeyKind,
}

impl KeyInput {
    pub fn press(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: KeyKind::Press,
        }
    }
}

impl fmt::Display for KeyInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key)
    }
}
