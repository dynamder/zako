//! A window is a viewport into a buffer. v1 keeps one point per buffer, not
//! per window, which matches the prototype scope (Emacs proper would keep
//! per-window points).

use crate::ids::BufferId;
use crate::pos::{CellPos, CharPos};
use crate::rect::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    buffer: BufferId,
    /// Char index of the first visible line, materialized from `start_marker`
    /// before each frame is built.
    start: CharPos,
    /// Marker in the viewed buffer that tracks edits above the viewport.
    start_marker: Option<u32>,
    /// Horizontal scroll offset in display cells.
    hscroll: CellPos,
    rect: Rect,
    floating: Option<u16>,
    minibuffer: bool,
    minibuffer_active: bool,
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
            start_marker: None,
            hscroll: CellPos::ZERO,
            rect,
            floating: None,
            minibuffer: false,
            minibuffer_active: false,
            modeline: true,
            modeline_text: String::new(),
        }
    }

    pub fn new_floating(buffer: BufferId, rect: Rect, z: u16) -> Self {
        let mut window = Self::new(buffer, rect);
        window.floating = Some(z);
        window.modeline = false;
        window
    }

    pub fn new_minibuffer(buffer: BufferId, rect: Rect) -> Self {
        let mut window = Self::new(buffer, rect);
        window.minibuffer = true;
        window.modeline = false;
        window
    }

    pub fn floating(&self) -> Option<u16> {
        self.floating
    }

    pub fn is_minibuffer(&self) -> bool {
        self.minibuffer
    }

    pub fn minibuffer_active(&self) -> bool {
        self.minibuffer_active
    }

    pub(crate) fn set_minibuffer_active(&mut self, active: bool) {
        self.minibuffer_active = active;
    }

    pub fn buffer(&self) -> BufferId {
        self.buffer
    }

    pub(crate) fn set_buffer(&mut self, buffer: BufferId) {
        self.buffer = buffer;
    }

    /// Materialized viewport start; rendering must call
    /// `Editor::materialize_window_starts` first so edits above the viewport
    /// are reflected.
    pub fn start(&self) -> CharPos {
        self.start
    }

    /// Set the materialized value only. Callers outside `Editor` must not use
    /// this; the editor keeps `start_marker` in sync through
    /// `Editor::place_window_start`.
    pub(crate) fn set_start(&mut self, start: CharPos) {
        self.start = start;
    }

    pub(crate) fn start_marker(&self) -> Option<u32> {
        self.start_marker
    }

    pub(crate) fn set_start_marker(&mut self, marker: Option<u32>) {
        self.start_marker = marker;
    }

    pub fn hscroll(&self) -> CellPos {
        self.hscroll
    }

    pub fn set_hscroll(&mut self, hscroll: CellPos) {
        self.hscroll = hscroll;
    }

    /// Return to the top-left of the buffer, e.g. when the viewed buffer
    /// changes.
    pub(crate) fn reset_view(&mut self) {
        self.start = CharPos::ZERO;
        self.start_marker = None;
        self.hscroll = CellPos::ZERO;
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub(crate) fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
    }

    pub fn modeline(&self) -> bool {
        self.modeline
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
