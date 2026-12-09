//! Syntax highlighting produced by tree-sitter.
//!
//! `zako-lang` fills this in; `zako-render` reads it. Plain data in char
//! indices, so neither side needs to know about the other.

use crate::face::FaceId;
use crate::pos::{CharPos, CharRange};

/// A half-open `[start, end)` span of chars carrying one face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightRun {
    pub start: CharPos,
    pub end: CharPos,
    pub face: FaceId,
}

impl HighlightRun {
    pub fn range(&self) -> CharRange {
        CharRange::new(self.start, self.end)
    }
}

/// All highlight runs for one buffer version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightLayer {
    /// Sorted by `start`; nested runs are ordered outer-first so later runs win.
    pub runs: Vec<HighlightRun>,
    /// Buffer version this layer was computed from.
    pub version: u64,
    /// Char range the runs cover (usually just the visible viewport).
    pub covered: CharRange,
}

impl HighlightLayer {
    pub fn is_current(&self, version: u64) -> bool {
        self.version == version
    }

    /// True when the layer already has runs for the whole of `range`.
    pub fn covers(&self, range: CharRange) -> bool {
        self.covered.start <= range.start && self.covered.end >= range.end
    }

    /// Runs overlapping `[start, end)`, in paint order.
    pub fn overlapping(&self, start: CharPos, end: CharPos) -> impl Iterator<Item = &HighlightRun> {
        self.runs
            .iter()
            .filter(move |run| run.start < end && run.end > start)
    }
}
