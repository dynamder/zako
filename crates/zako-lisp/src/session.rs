//! Session scripts: `.zkeys` extended with expectations.
//!
//! The headless runner walks the steps in order. A check is evaluated where it
//! appears, an `eval:` runs through the Scheme command loop, and a `sleep:`
//! gives background work a deterministic window before the next check.

use std::path::{Path, PathBuf};
use std::time::Duration;

use zako_core::InputEvent;

mod check;
mod frame;
mod parse;

pub use check::evaluate;
pub use frame::{compare_snapshot, frame_text, snapshot};
pub use parse::{ParseError, parse};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Event(InputEvent),
    Check(Check),
    /// Run Scheme at this point in the timeline. `line` is where the step was
    /// written, so failures point at the script rather than the core.
    Eval {
        line: usize,
        source: String,
    },
    Sleep(Duration),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub line: usize,
    pub kind: CheckKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// The whole text of the current buffer.
    Buffer(String),
    /// One 1-based line of the current buffer, without its newline.
    Line { index: usize, text: String },
    /// 1-based line and column of point, as shown in the mode-line.
    Point { line: usize, col: usize },
    /// 1-based screen cell of the text cursor.
    Cursor { col: usize, row: usize },
    /// One 1-based row of the rendered frame.
    FrameRow { row: usize, text: String },
    /// The mode-line of the selected window.
    ModeLine(String),
    /// The echo area; the empty string means "nothing echoed".
    Echo(String),
    /// A prefix of the echo area, for messages with volatile tails.
    EchoPrefix(String),
    /// The minibuffer, as `prompt + input`; empty means "not open".
    Minibuffer(String),
    /// A window rectangle, its buffer and (optionally) selection state.
    Window {
        index: usize,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        buffer: String,
        selected: Option<bool>,
    },
    /// The face name at a 1-based screen cell.
    Face {
        row: usize,
        col: usize,
        face: String,
    },
    /// Compare the whole frame against `snapshots/<script>.<name>.frame`.
    Snapshot { name: String },
}

/// The script itself plus where its snapshots live.
pub struct Session {
    source: String,
    steps: Vec<Step>,
    cursor: usize,
    snapshot_dir: PathBuf,
    bless: bool,
}

impl Session {
    pub fn new(
        source: impl Into<String>,
        steps: Vec<Step>,
        snapshot_dir: impl Into<PathBuf>,
        bless: bool,
    ) -> Self {
        Self {
            source: source.into(),
            steps,
            cursor: 0,
            snapshot_dir: snapshot_dir.into(),
            bless,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn bless(&self) -> bool {
        self.bless
    }

    pub fn advance(&mut self) -> Option<Step> {
        let step = self.steps.get(self.cursor).cloned();
        if step.is_some() {
            self.cursor += 1;
        }
        step
    }

    /// `snapshots/<script-stem>.<name>.frame`.
    pub fn snapshot_path(&self, name: &str) -> PathBuf {
        self.snapshot_dir
            .join(format!("{}.{name}.frame", self.stem()))
    }

    fn stem(&self) -> String {
        Path::new(&self.source)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "session".to_string())
    }
}
