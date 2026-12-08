//! Screen composition and snapshot rendering for session checks.
//!
//! Windows are composed into screen rows by their `x`, so side-by-side splits
//! and per-window face runs stay addressable by 1-based screen coordinates.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use zako_core::Editor;
use zako_core::ids::buffer_from_u64;
use zako_render::{FaceId, FaceRun, FrameDisplay};

#[derive(Clone, Debug)]
struct Segment {
    x: u16,
    width: u16,
    text: String,
    base: FaceId,
    runs: Vec<FaceRun>,
}

#[derive(Clone, Debug)]
pub(super) struct ScreenRow {
    segments: Vec<Segment>,
}

impl ScreenRow {
    fn blank() -> Self {
        Self {
            segments: Vec::new(),
        }
    }

    fn push(&mut self, segment: Segment) {
        self.segments.push(segment);
        self.segments.sort_by_key(|segment| segment.x);
    }

    /// The row as displayed: window text at its `x`, gaps filled with spaces.
    pub(super) fn text(&self) -> String {
        let mut out = String::new();
        let mut cursor = 0usize;
        for segment in &self.segments {
            let start = segment.x as usize;
            if start > cursor {
                out.extend(std::iter::repeat_n(' ', start - cursor));
            }
            out.push_str(&segment.text);
            cursor = start + UnicodeWidthStr::width(segment.text.as_str());
        }
        out
    }

    pub(super) fn trimmed_text(&self) -> String {
        self.text().trim_end().to_string()
    }
}

pub(super) fn screen_rows(frame: &FrameDisplay) -> Vec<ScreenRow> {
    let mut rows: Vec<ScreenRow> = (0..frame.size.1).map(|_| ScreenRow::blank()).collect();
    for window in &frame.windows {
        for line in &window.lines {
            if let Some(row) = rows.get_mut(line.row as usize) {
                row.push(Segment {
                    x: window.rect.x,
                    width: window.rect.w,
                    text: line.text.clone(),
                    base: FaceId::DEFAULT,
                    runs: line.faces.clone(),
                });
            }
        }
        if let Some(modeline) = &window.modeline {
            let row = window.rect.y as usize + window.rect.h as usize - 1;
            if let Some(slot) = rows.get_mut(row) {
                slot.push(Segment {
                    x: window.rect.x,
                    width: window.rect.w,
                    text: modeline.text.clone(),
                    base: modeline.face,
                    runs: modeline.runs.clone(),
                });
            }
        }
    }
    if let Some(bottom) = rows.len().checked_sub(1) {
        let row = &mut rows[bottom];
        if let Some(echo) = &frame.echo {
            row.segments.clear();
            row.push(Segment {
                x: 0,
                width: frame.size.0,
                text: echo.text.clone(),
                base: echo.face,
                runs: echo.runs.clone(),
            });
        }
        if let Some(minibuffer) = &frame.minibuffer {
            row.segments.clear();
            row.push(Segment {
                x: 0,
                width: frame.size.0,
                text: minibuffer.text.clone(),
                base: minibuffer.face,
                runs: minibuffer.runs.clone(),
            });
        }
    }
    rows
}

pub(super) fn face_at(frame: &FrameDisplay, row: usize, col: usize) -> Option<String> {
    let rows = screen_rows(frame);
    let line = rows.get(row.checked_sub(1)?)?;
    let target = col.checked_sub(1)?;
    for segment in &line.segments {
        let start = segment.x as usize;
        if target < start || target >= start + segment.width as usize {
            continue;
        }
        let local = target - start;
        let index = char_at_display_column(&segment.text, local);
        let mut face = segment.base;
        if let Some(index) = index {
            for run in &segment.runs {
                if index >= run.start && index < run.start + run.len {
                    face = run.face;
                }
            }
        }
        return Some(frame.faces.name(face).unwrap_or("default").to_string());
    }
    Some("default".to_string())
}

fn char_at_display_column(text: &str, column: usize) -> Option<usize> {
    let mut width = 0;
    for (index, ch) in text.chars().enumerate() {
        let char_width = ch.width().unwrap_or(0);
        if column < width + char_width {
            return Some(index);
        }
        width += char_width;
    }
    None
}

/// A stable, human-readable snapshot of everything the user can see.
pub fn snapshot(frame: &FrameDisplay, editor: &Editor) -> String {
    let mut out = String::from("# zako frame snapshot v1\n");
    out.push_str(&format!("size {}x{}\n", frame.size.0, frame.size.1));
    match frame.cursor {
        Some((x, y)) => out.push_str(&format!("cursor {} {}\n", x + 1, y + 1)),
        None => out.push_str("cursor none\n"),
    }
    for (index, window) in frame.windows.iter().enumerate() {
        let name = editor
            .buffer(buffer_from_u64(window.buffer))
            .map(|buffer| buffer.name.as_str())
            .unwrap_or("<missing>");
        out.push_str(&format!(
            "window {} {}:{} {}x{} {} {}\n",
            index + 1,
            window.rect.x as usize + 1,
            window.rect.y as usize + 1,
            window.rect.w,
            window.rect.h,
            if window.selected {
                "selected"
            } else {
                "unselected"
            },
            quote(name),
        ));
    }
    let rows = screen_rows(frame);
    for (index, row) in rows.iter().enumerate() {
        let text = row.trimmed_text();
        out.push_str(&format!("row {} {}\n", index + 1, quote(&text)));
        for segment in &row.segments {
            let Some(start) = char_at_display_column(&text, segment.x as usize) else {
                continue;
            };
            let chars = segment.text.chars().count();
            if segment.base != FaceId::DEFAULT && chars > 0 {
                out.push_str(&format!(
                    "face {} {} {} {}\n",
                    index + 1,
                    start + 1,
                    chars,
                    face_name(frame, segment.base)
                ));
            }
            for run in &segment.runs {
                if run.len == 0 {
                    continue;
                }
                out.push_str(&format!(
                    "face {} {} {} {}\n",
                    index + 1,
                    start + run.start + 1,
                    run.len,
                    face_name(frame, run.face)
                ));
            }
        }
    }
    out
}

fn face_name(frame: &FrameDisplay, face: FaceId) -> &str {
    frame.faces.name(face).unwrap_or("default")
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The frame as numbered text rows, for failure reports and artifacts.
pub fn frame_text(frame: &FrameDisplay) -> String {
    let rows = screen_rows(frame);
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        out.push_str(&format!("{:>3} | {}\n", index + 1, row.trimmed_text()));
    }
    out
}

pub fn compare_snapshot(expected: &str, actual: &str) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    for (index, (left, right)) in expected.lines().zip(actual.lines()).enumerate() {
        if left != right {
            return Err(format!(
                "snapshot 第 {} 行不同:\n  期望 {left:?}\n  实际 {right:?}",
                index + 1
            ));
        }
    }
    Err(format!(
        "snapshot 行数不同: 期望 {} 行，实际 {} 行",
        expected.lines().count(),
        actual.lines().count()
    ))
}
