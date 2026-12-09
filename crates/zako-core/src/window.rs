//! A window is a viewport into a buffer. v1 keeps one point per buffer, not
//! per window, which matches the prototype scope (Emacs proper would keep
//! per-window points).

use crate::ids::BufferId;
use crate::pos::{CellPos, CharPos};
use crate::rect::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    buffer: BufferId,
    /// Char index of the first visible line.
    start: CharPos,
    /// Horizontal scroll offset in display cells.
    hscroll: CellPos,
    rect: Rect,
    modeline: bool,
    /// Content of the mode line, owned and formatted by Scheme. The renderer
    /// only clips and colours it.
    modeline_text: String,
}

impl Window {
    pub fn new(buffer: BufferId, rect: Rect) -> Self {
        Self {
            buffer,
            start: CharPos::ZERO,
            hscroll: CellPos::ZERO,
            rect,
            modeline: true,
            modeline_text: String::new(),
        }
    }

    pub fn buffer(&self) -> BufferId {
        self.buffer
    }

    pub(crate) fn set_buffer(&mut self, buffer: BufferId) {
        self.buffer = buffer;
    }

    pub fn start(&self) -> CharPos {
        self.start
    }

    pub(crate) fn set_start(&mut self, start: CharPos) {
        self.start = start;
    }

    pub fn hscroll(&self) -> CellPos {
        self.hscroll
    }

    pub fn set_hscroll(&mut self, hscroll: CellPos) {
        self.hscroll = hscroll;
    }

    /// Return to the top-left of the buffer, e.g. when the viewed buffer
    /// changes.
    pub fn reset_view(&mut self) {
        self.start = CharPos::ZERO;
        self.hscroll = CellPos::ZERO;
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
    }

    pub fn modeline(&self) -> bool {
        self.modeline
    }

    pub fn set_modeline(&mut self, modeline: bool) {
        self.modeline = modeline;
    }

    pub fn modeline_text(&self) -> &str {
        &self.modeline_text
    }

    pub fn set_modeline_text(&mut self, text: String) {
        self.modeline_text = text;
    }

    /// Rows available for text (the modeline takes one row when enabled).
    pub fn text_rows(&self) -> usize {
        let modeline = if self.modeline { 1 } else { 0 };
        self.rect.h.saturating_sub(modeline) as usize
    }

    pub fn text_rect(&self) -> Rect {
        if self.modeline {
            self.rect.without_modeline()
        } else {
            self.rect
        }
    }
}
