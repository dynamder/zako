//! The only cross-thread rendering contract: an immutable snapshot that the
//! UI thread can paint without locking the editor.

use std::sync::Arc;

use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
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
    #[serde(default)]
    pub floating: Vec<WindowDisplay>,
    pub minibuffer_window: Option<WindowDisplay>,
    pub echo: Option<TextLine>,
    pub faces: Arc<FaceTable>,
    pub title: String,
    pub cursor: Option<(u16, u16)>,
}

impl FrameDisplay {
    /// Plain text of one zero-based screen row, as seen by the renderer.
    pub fn row_text(&self, row: usize) -> String {
        if let Some(minibuffer) = &self.minibuffer_window {
            let top = minibuffer.rect.y as usize;
            let bottom = top + minibuffer.rect.h as usize;
            if row >= top && row < bottom {
                if let Some(echo) = &self.echo
                    && row == top
                {
                    return echo.text.clone();
                }
                return minibuffer
                    .lines
                    .iter()
                    .find(|line| line.row as usize == row)
                    .map(|line| line.text.clone())
                    .unwrap_or_default();
            }
        }
        let cells = self.composed_row(row);
        let end = cells
            .iter()
            .rposition(|cell| cell.written)
            .map_or(0, |index| index + 1);
        let mut out = String::new();
        for cell in cells.iter().take(end) {
            out.push_str(&cell.glyph);
        }
        out
    }

    /// Composed cells of one zero-based screen row: tiled windows, floating
    /// layers in list order (opaque), then the minibuffer window, with echo
    /// painted on its top row.
    pub fn composed_row(&self, row: usize) -> Vec<ComposedCell> {
        let width = self.size.0 as usize;
        if width == 0 || row >= self.size.1 as usize {
            return Vec::new();
        }
        let mut cells: Vec<ComposedCell> = (0..width)
            .map(|_| ComposedCell {
                glyph: " ".to_string(),
                face: FaceId::DEFAULT,
                written: false,
            })
            .collect();
        for window in &self.windows {
            paint_window_cells(&mut cells, window, row, false);
        }
        for window in &self.floating {
            paint_window_cells(&mut cells, window, row, true);
        }
        if let Some(minibuffer) = &self.minibuffer_window {
            paint_window_cells(&mut cells, minibuffer, row, true);
            if row == minibuffer.rect.y as usize
                && let Some(echo) = &self.echo
            {
                paint_chrome(&mut cells, echo);
            }
        }
        cells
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
        let mut found = None;
        for window in self.windows.iter().chain(self.floating.iter()) {
            let left = window.rect.x as usize;
            let right = left + window.rect.w as usize;
            if !(left..right).contains(&col) {
                continue;
            }
            if let Some(line) = window.lines.iter().find(|line| line.row as usize == row) {
                let cell = col - left;
                let face = line
                    .faces
                    .iter()
                    .find(|run| run.cells.contains(CellPos::new(cell)))
                    .map(|run| run.face)
                    .unwrap_or(FaceId::DEFAULT);
                found = self.faces.name(face);
                continue;
            }
            let bottom = window.rect.y as usize + window.rect.h as usize;
            if let Some(modeline) = &window.modeline
                && bottom > 0
                && bottom - 1 == row
            {
                let cell = col - left;
                let face = modeline
                    .runs
                    .iter()
                    .find(|run| run.cells.contains(CellPos::new(cell)))
                    .map(|run| run.face)
                    .unwrap_or(modeline.face);
                found = self.faces.name(face);
            }
        }
        if let Some(minibuffer) = &self.minibuffer_window {
            let left = minibuffer.rect.x as usize;
            let right = left + minibuffer.rect.w as usize;
            let top = minibuffer.rect.y as usize;
            let bottom = top + minibuffer.rect.h as usize;
            if left <= col && col < right && top <= row && row < bottom {
                if let Some(line) = minibuffer
                    .lines
                    .iter()
                    .find(|line| line.row as usize == row)
                {
                    let cell = col - left;
                    for run in &line.faces {
                        if run.cells.contains(CellPos::new(cell)) {
                            return self.faces.name(run.face);
                        }
                    }
                }
                if row == top
                    && let Some(echo) = &self.echo
                {
                    return self.faces.name(echo.face);
                }
                return self.faces.name(FaceId::DEFAULT);
            }
        }
        found
    }

    pub fn empty(size: (u16, u16)) -> Self {
        Self {
            size,
            windows: Vec::new(),
            floating: Vec::new(),
            minibuffer_window: None,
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
    #[serde(default)]
    pub z: Option<u16>,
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
            z: None,
        }
    }
}

/// One composed screen cell: glyph (empty for the trailing half of a wide
/// glyph), resolved face, and whether any layer wrote the cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedCell {
    pub glyph: String,
    pub face: FaceId,
    pub written: bool,
}

fn paint_window_cells(
    cells: &mut [ComposedCell],
    window: &WindowDisplay,
    row: usize,
    opaque: bool,
) {
    let width = cells.len();
    let left = window.rect.x as usize;
    let right = left.saturating_add(window.rect.w as usize).min(width);
    let top = window.rect.y as usize;
    let bottom = top.saturating_add(window.rect.h as usize);
    if left >= right || row < top || row >= bottom {
        return;
    }
    if opaque {
        for cell in &mut cells[left..right] {
            cell.glyph = " ".to_string();
            cell.face = FaceId::DEFAULT;
            cell.written = true;
        }
    }
    let (text, base, runs) =
        if let Some(line) = window.lines.iter().find(|line| line.row as usize == row) {
            (line.text.as_str(), FaceId::DEFAULT, line.faces.as_slice())
        } else if window.modeline.is_some()
            && row + 1 == bottom
            && let Some(modeline) = &window.modeline
        {
            (
                modeline.text.as_str(),
                modeline.face,
                modeline.runs.as_slice(),
            )
        } else {
            return;
        };
    paint_row_text(cells, left, right, text, base, runs);
}

fn paint_chrome(cells: &mut Vec<ComposedCell>, line: &TextLine) {
    let needed = UnicodeWidthStr::width(line.text.as_str()).max(cells.len());
    cells.resize_with(needed, || ComposedCell {
        glyph: " ".to_string(),
        face: FaceId::DEFAULT,
        written: true,
    });
    for cell in cells.iter_mut() {
        cell.glyph = " ".to_string();
        cell.face = FaceId::DEFAULT;
        cell.written = true;
    }
    let limit = cells.len();
    paint_row_text(cells, 0, limit, &line.text, line.face, &line.runs);
}

fn paint_row_text(
    cells: &mut [ComposedCell],
    start: usize,
    limit: usize,
    text: &str,
    base: FaceId,
    runs: &[FaceRun],
) {
    let limit = limit.min(cells.len());
    if start >= limit {
        return;
    }
    let mut x = start;
    for grapheme in text.graphemes(true) {
        let width = UnicodeWidthStr::width(grapheme);
        if width == 0 {
            if x > start
                && let Some(previous) = cells.get_mut(x - 1)
            {
                previous.glyph.push_str(grapheme);
            }
            continue;
        }
        if x >= limit || width > limit - x {
            break;
        }
        cells[x].glyph = grapheme.to_string();
        cells[x].face = base;
        cells[x].written = true;
        for offset in 1..width {
            cells[x + offset].glyph.clear();
            cells[x + offset].face = base;
            cells[x + offset].written = true;
        }
        x += width;
    }
    let text_end = x;
    for run in runs {
        if run.cells.is_empty() {
            continue;
        }
        let run_start = start + run.cells.start.get();
        let run_end = run_start + run.cells.len();
        let from = run_start.max(start);
        let to = run_end.min(limit).min(text_end);
        if from < to {
            for cell in &mut cells[from..to] {
                cell.face = run.face;
            }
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
            z: None,
        });
        assert_eq!(frame.row_text(0), "");
        assert_eq!(frame.face_at(0, 0), None);
    }

    #[test]
    fn minibuffer_unoverlaid_cells_report_default_face() {
        let mut frame = FrameDisplay::empty((20, 6));
        frame.minibuffer_window = Some(WindowDisplay {
            rect: Rect::new(0, 5, 20, 1),
            buffer: 2,
            version: 0,
            lines: vec![LineDisplay {
                row: 5,
                text: "M-x".to_string(),
                faces: Vec::new(),
                region: None,
            }],
            modeline: None,
            selected: false,
            z: None,
        });
        assert_eq!(frame.face_at(5, 10), Some("default"));
        assert_eq!(frame.row_text(5), "M-x");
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
