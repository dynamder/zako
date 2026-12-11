//! The only cross-thread rendering contract: an immutable snapshot that the
//! UI thread can paint without locking the editor.

use std::sync::Arc;

use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use zako_core::Rect as CoreRect;

use zako_core::face::{FaceId, FaceTable};
use zako_core::pos::{ByteRange, CellPos, CellRange};

pub type Rect = CoreRect;

/// Latest-wins render slot shared by the owner and UI threads. Publishing is
/// non-blocking: a newer frame replaces an undrawn one.
pub struct RenderSlot {
    state: Mutex<SlotState>,
    condvar: Condvar,
}

#[derive(Default)]
struct SlotState {
    frame: Option<Arc<FrameDisplay>>,
    quit: bool,
}

impl RenderSlot {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SlotState::default()),
            condvar: Condvar::new(),
        })
    }

    pub fn publish(&self, frame: Arc<FrameDisplay>) {
        let mut state = self.state.lock();
        state.frame = Some(frame);
        self.condvar.notify_one();
    }

    pub fn quit(&self) {
        let mut state = self.state.lock();
        state.quit = true;
        self.condvar.notify_all();
    }

    pub fn take(&self) -> Option<Arc<FrameDisplay>> {
        self.state.lock().frame.take()
    }

    pub fn is_quit(&self) -> bool {
        self.state.lock().quit
    }

    /// Wait until a frame arrives, quit is requested or the timeout elapses.
    pub fn wait_timeout(&self, duration: std::time::Duration) {
        let mut state = self.state.lock();
        if state.frame.is_none() && !state.quit {
            self.condvar.wait_for(&mut state, duration);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameDisplay {
    pub size: (u16, u16),
    pub windows: Vec<WindowDisplay>,
    pub minibuffer: Option<TextLine>,
    pub echo: Option<TextLine>,
    pub faces: Arc<FaceTable>,
    pub title: String,
    pub cursor: Option<(u16, u16)>,
}

impl FrameDisplay {
    /// Plain text of one zero-based screen row, as seen by the renderer.
    pub fn row_text(&self, row: usize) -> String {
        for window in &self.windows {
            for line in &window.lines {
                if line.row as usize == row {
                    return line.text.clone();
                }
            }
            let bottom = window.rect.y as usize + window.rect.h as usize;
            if let Some(modeline) = &window.modeline
                && bottom > 0
                && bottom - 1 == row
            {
                return modeline.text.clone();
            }
        }
        if self.size.1 as usize > 0 && row == self.size.1 as usize - 1 {
            if let Some(line) = &self.minibuffer {
                return line.text.clone();
            }
            if let Some(line) = &self.echo {
                return line.text.clone();
            }
        }
        String::new()
    }

    /// Whole frame as plain text, one line per screen row.
    pub fn frame_text(&self) -> String {
        (0..self.size.1 as usize)
            .map(|row| self.row_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Face name at a zero-based screen cell, if the row carries one.
    pub fn face_at(&self, row: usize, col: usize) -> Option<&str> {
        for window in &self.windows {
            let left = window.rect.x as usize;
            let right = left + window.rect.w as usize;
            if !(left..right).contains(&col) {
                continue;
            }
            for line in &window.lines {
                if line.row as usize != row {
                    continue;
                }
                let cell = col - left;
                for run in &line.faces {
                    if run.cells.contains(CellPos::new(cell)) {
                        return self.faces.name(run.face);
                    }
                }
                return self.faces.name(zako_core::face::FaceId::DEFAULT);
            }
            let bottom = window.rect.y as usize + window.rect.h as usize;
            if let Some(modeline) = &window.modeline
                && bottom > 0
                && bottom - 1 == row
            {
                let cell = col - left;
                for run in &modeline.runs {
                    if run.cells.contains(CellPos::new(cell)) {
                        return self.faces.name(run.face);
                    }
                }
                return self.faces.name(modeline.face);
            }
        }
        if self.size.1 as usize > 0 && row == self.size.1 as usize - 1 {
            if let Some(line) = self.minibuffer.as_ref().or(self.echo.as_ref()) {
                for run in &line.runs {
                    if run.cells.contains(CellPos::new(col)) {
                        return self.faces.name(run.face);
                    }
                }
                return self.faces.name(line.face);
            }
        }
        None
    }

    pub fn empty(size: (u16, u16)) -> Self {
        Self {
            size,
            windows: Vec::new(),
            minibuffer: None,
            echo: None,
            faces: Arc::new(FaceTable::default()),
            title: "zako".to_string(),
            cursor: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowDisplay {
    pub rect: Rect,
    pub buffer: u64,
    pub version: u64,
    pub lines: Vec<LineDisplay>,
    pub modeline: Option<TextLine>,
    pub selected: bool,
}

/// One visible line, already tab-expanded and clipped to the window width.
/// `faces` index `text` by bytes and display cells; any cell without a run
/// keeps the base face. `region` marks the selected cells: the renderer paints
/// its background first, so faces with their own background still win.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineDisplay {
    pub row: u16,
    pub text: String,
    pub faces: Vec<FaceRun>,
    #[serde(default)]
    pub region: Option<CellRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceRun {
    /// Byte range in the rendered text.
    pub bytes: ByteRange,
    /// Display-cell range in the rendered text, starting at 0.
    pub cells: CellRange,
    pub face: FaceId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub face: FaceId,
    pub runs: Vec<FaceRun>,
}

impl TextLine {
    pub fn new(text: impl Into<String>, face: FaceId) -> Self {
        Self {
            text: text.into(),
            face,
            runs: Vec::new(),
        }
    }
}

impl Default for WindowDisplay {
    fn default() -> Self {
        Self {
            rect: Rect::ZERO,
            buffer: 0,
            version: 0,
            lines: Vec::new(),
            modeline: None,
            selected: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn zero_height_windows_do_not_underflow() {
        let mut frame = FrameDisplay::empty((10, 5));
        frame.windows.push(WindowDisplay {
            rect: Rect::new(0, 0, 10, 0),
            buffer: 1,
            version: 0,
            lines: Vec::new(),
            modeline: Some(TextLine::new("mode", FaceId::DEFAULT)),
            selected: true,
        });
        assert_eq!(frame.row_text(0), "");
        assert_eq!(frame.face_at(0, 0), None);
    }

    #[test]
    fn render_slot_is_latest_wins_and_wakes() {
        let slot = RenderSlot::new();
        assert!(slot.take().is_none());

        let first = FrameDisplay::empty((10, 4));
        slot.publish(Arc::new(first));
        let second = FrameDisplay::empty((20, 6));
        slot.publish(Arc::new(second));
        let frame = slot.take().expect("latest frame");
        assert_eq!(frame.size, (20, 6));
        assert!(slot.take().is_none());

        let waker = {
            let slot = slot.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                slot.quit();
            })
        };
        slot.wait_timeout(Duration::from_secs(2));
        assert!(slot.is_quit());
        waker.join().unwrap();
    }
}
