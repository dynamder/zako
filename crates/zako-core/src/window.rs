//! A window is a viewport into a buffer. v1 keeps one point per buffer, not
//! per window, which matches the prototype scope (Emacs proper would keep
//! per-window points).

use crate::ids::BufferId;
use crate::rect::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub buffer: BufferId,
    /// Char index of the first visible line.
    pub start: usize,
    /// Horizontal scroll offset in display cells.
    pub hscroll: usize,
    pub rect: Rect,
    pub modeline: bool,
    /// Content of the mode line, owned and formatted by Scheme. The renderer
    /// only clips and colours it.
    pub modeline_text: String,
}

impl Window {
    pub fn new(buffer: BufferId, rect: Rect) -> Self {
        Self {
            buffer,
            start: 0,
            hscroll: 0,
            rect,
            modeline: true,
            modeline_text: String::new(),
        }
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
