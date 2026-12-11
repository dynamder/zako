//! A single text buffer: rope, point, markers, overlays, undo and the file
//! metadata needed to round-trip bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::diagnostics::Diagnostic;
use crate::edit::TextEdit;
use crate::encoding::{self, Eol, TextEncoding};
use crate::error::{CoreError, Result};
use crate::grapheme;
use crate::highlight::HighlightLayer;
use crate::ids::ClientId;
use crate::marker::{InsertionType, MarkerSet};
use crate::overlay::OverlaySet;
use crate::pos::{CellPos, CharPos, SourcePos};
use crate::undo::UndoLog;
use crate::virtuals::{Region, TextProjection, VirtualSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferVisibility {
    Shared,
    Private(ClientId),
}

/// Disk fingerprint captured when the buffer was read or last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

impl DiskStamp {
    fn read(path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }
}

#[derive(Debug)]
pub struct Buffer {
    pub name: String,
    pub file: Option<PathBuf>,
    rope: Rope,
    point: CharPos,
    /// Which region `point` belongs to at a span boundary.
    point_region: Region,
    /// Marker id of the mark; resolves through `markers` so edits move it.
    mark_id: Option<u32>,
    pub markers: MarkerSet,
    pub overlays: OverlaySet,
    /// Display-only/replacement ranges over `rope`; see `virtuals`.
    pub spans: VirtualSet,
    pub undo: UndoLog,
    pub modified: bool,
    /// Fingerprint of the file as last read or written; `None` when the buffer
    /// has never observed its file on disk.
    pub disk: Option<DiskStamp>,
    pub version: u64,
    /// Version of the source projection; spans alone do not bump it.
    pub source_version: u64,
    pub eol: Eol,
    pub encoding: TextEncoding,
    pub mode_name: String,
    /// Grammar to highlight with; set by the major mode, `None` disables it.
    pub language: Option<String>,
    /// Filled by `zako-lang`; the renderer only reads it.
    pub highlight: Option<HighlightLayer>,
    /// Pushed by the language server; the renderer underlines the ranges.
    pub diagnostics: Vec<Diagnostic>,
    /// Shared buffers are visible to every client; private buffers only to
    /// their owner. This is a UI visibility rule, not a security boundary.
    pub visibility: BufferVisibility,
}

impl Buffer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            file: None,
            rope: Rope::new(),
            point: CharPos::ZERO,
            point_region: Region::Real,
            mark_id: None,
            markers: MarkerSet::default(),
            overlays: OverlaySet::default(),
            spans: VirtualSet::default(),
            undo: UndoLog::default(),
            modified: false,
            disk: None,
            version: 0,
            source_version: 0,
            eol: Eol::Lf,
            encoding: TextEncoding::utf8(),
            mode_name: "fundamental-mode".to_string(),
            language: None,
            highlight: None,
            diagnostics: Vec::new(),
            visibility: BufferVisibility::Shared,
        }
    }

    pub fn from_text(name: impl Into<String>, text: &str) -> Self {
        let mut buffer = Self::new(name);
        buffer.rope = Rope::from_str(text);
        buffer
    }

    pub fn open(path: &Path) -> Result<Self> {
        let data = encoding::read_file(path)?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let mut buffer = Self::from_text(name, &data.text);
        buffer.file = Some(path.to_path_buf());
        buffer.eol = data.eol;
        buffer.encoding = data.encoding;
        buffer.modified = false;
        buffer.disk = Some(DiskStamp::read(path)?);
        Ok(buffer)
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Position one past the last char.
    pub fn end(&self) -> CharPos {
        CharPos::new(self.len())
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn point(&self) -> CharPos {
        self.point
    }

    pub fn mark(&self) -> Option<CharPos> {
        self.mark_id
            .and_then(|id| self.markers.get(id))
            .map(|pos| pos.min(self.end()))
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn projection(&self) -> TextProjection<'_> {
        TextProjection::new(&self.rope, &self.spans)
    }

    /// Text that is saved and sent to language tools: display text minus
    /// `Insert` spans, with each `Replace` stand-in swapped for its hidden text.
    pub fn source_text(&self) -> String {
        self.projection().source_text()
    }

    /// Display text with every virtual span removed.
    pub fn real_text(&self) -> String {
        self.projection().real_text()
    }

    pub fn source_len(&self) -> usize {
        self.projection().source_len()
    }

    pub fn source_of_display(&self, pos: CharPos) -> Option<SourcePos> {
        self.projection().source_of_display(pos)
    }

    pub fn display_of_source(&self, pos: SourcePos) -> Option<CharPos> {
        self.projection().display_of_source(pos)
    }

    pub fn point_region(&self) -> Region {
        self.point_region
    }

    pub fn set_text(&mut self, text: &str) {
        self.rope = Rope::from_str(text);
        self.point = CharPos::ZERO;
        self.point_region = Region::Real;
        self.mark_id = None;
        self.markers.clear();
        self.overlays.clear();
        self.spans.clear();
        self.undo.clear();
        self.modified = false;
        self.version += 1;
        self.source_version += 1;
    }

    pub fn clamp_pos(&self, pos: CharPos) -> CharPos {
        pos.min(self.end())
    }

    pub fn set_point(&mut self, pos: CharPos) -> CharPos {
        let pos = self.clamp_pos(pos);
        let (point, region) = self.spans.normalize_region(pos, Region::Real, self.len());
        self.point = point;
        self.point_region = region;
        self.point
    }

    /// Place point in a specific region. Missing/non-enterable spans fall back
    /// to `Real`; positions outside a span clamp to its boundary.
    pub fn set_point_region(&mut self, pos: CharPos, region: Region) -> CharPos {
        let pos = self.clamp_pos(pos);
        let (point, region) = self.spans.normalize_region(pos, region, self.len());
        self.point = point;
        self.point_region = region;
        self.point
    }

    fn normalize_cursor(&mut self) {
        let (point, region) =
            self.spans
                .normalize_region(self.point, self.point_region, self.len());
        self.point = point;
        self.point_region = region;
    }

    pub fn set_mark(&mut self, pos: CharPos) -> CharPos {
        let pos = self.clamp_pos(pos);
        if let Some(id) = self.mark_id {
            if self.markers.get(id).is_some() {
                let end = self.end();
                self.markers.set(id, pos, end);
                return pos;
            }
        }
        self.mark_id = Some(self.markers.add(pos, InsertionType::Before));
        pos
    }

    pub fn clear_mark(&mut self) {
        if let Some(id) = self.mark_id.take() {
            self.markers.remove(id);
        }
    }

    pub fn region(&self) -> Option<(CharPos, CharPos)> {
        self.mark().map(|mark| {
            if mark <= self.point {
                (mark, self.point)
            } else {
                (self.point, mark)
            }
        })
    }

    fn touch(&mut self) {
        self.modified = true;
        self.version = self.version.wrapping_add(1);
        // P1b: no virtual writes exist yet, so every edit reaches source.
        // P1c splits this once region-aware edits land.
        self.source_version = self.source_version.wrapping_add(1);
    }

    /// Insert `text` at char position `pos`, returning the new position.
    pub fn insert(&mut self, pos: CharPos, text: &str) -> Result<CharPos> {
        if pos > self.end() {
            return Err(CoreError::OutOfRange {
                pos: pos.get(),
                len: self.len(),
            });
        }
        let inserted = text.chars().count();
        if inserted == 0 {
            return Ok(pos);
        }
        let point_before = self.point;
        self.undo.record_insert(pos.get(), text, point_before.get());
        self.raw_insert(pos, text);
        Ok(pos + inserted)
    }

    pub fn delete(&mut self, start: CharPos, end: CharPos) -> Result<String> {
        if start > end || end > self.end() {
            return Err(CoreError::BadRange {
                start: start.get(),
                end: end.get(),
                len: self.len(),
            });
        }
        if start == end {
            return Ok(String::new());
        }
        let removed: String = self.rope.slice(start.get()..end.get()).to_string();
        let point_before = self.point;
        self.undo
            .record_delete(start.get(), &removed, point_before.get());
        self.raw_delete(start, end);
        Ok(removed)
    }

    /// Check a batch of edits before mutating anything. Ranges are sorted by
    /// start; a range may touch the previous range's end but not cross it.
    pub fn check_edits(&self, edits: &[TextEdit]) -> Result<()> {
        let len = self.len();
        let mut ordered: Vec<&TextEdit> = edits.iter().collect();
        ordered.sort_by_key(|edit| (edit.range.start, edit.range.end));
        let mut previous_end = CharPos::ZERO;
        for edit in ordered {
            let start = edit.range.start.get();
            let end = edit.range.end.get();
            if start > end || end > len {
                return Err(CoreError::BadRange { start, end, len });
            }
            if edit.range.start < previous_end {
                return Err(CoreError::OverlappingEdits { start });
            }
            previous_end = previous_end.max(edit.range.end);
        }
        Ok(())
    }

    /// Apply a checked batch as one undo group. Edits are applied backwards so
    /// earlier character positions stay valid.
    pub fn apply_edits(&mut self, edits: &[TextEdit]) -> Result<()> {
        self.check_edits(edits)?;
        if edits.is_empty() {
            return Ok(());
        }
        let mut ordered: Vec<&TextEdit> = edits.iter().collect();
        ordered.sort_by_key(|edit| (edit.range.start, edit.range.end));
        self.undo_boundary();
        for edit in ordered.into_iter().rev() {
            self.delete(edit.range.start, edit.range.end)?;
            self.insert(edit.range.start, &edit.text)?;
        }
        self.undo_boundary();
        Ok(())
    }

    fn raw_insert(&mut self, pos: CharPos, text: &str) {
        let inserted = text.chars().count();
        self.rope.insert(pos.get(), text);
        self.markers.after_insert(pos, inserted);
        self.overlays.after_insert(pos, inserted);
        self.spans.after_insert_gap(pos, inserted);
        if pos <= self.point {
            self.point += inserted;
        }
        self.normalize_cursor();
        self.touch();
    }

    fn raw_delete(&mut self, start: CharPos, end: CharPos) -> String {
        let removed: String = self.rope.slice(start.get()..end.get()).to_string();
        self.rope.remove(start.get()..end.get());
        self.markers.after_delete(start, end);
        self.overlays.after_delete(start, end);
        self.spans.after_delete(start, end);
        if self.point >= end {
            self.point -= end - start;
        } else if self.point > start {
            self.point = start;
        }
        self.normalize_cursor();
        self.touch();
        removed
    }

    pub fn undo(&mut self) -> Option<CharPos> {
        let group = self.undo.undo()?;
        for edit in group.edits.iter().rev() {
            let inserted = edit.inserted_len();
            if inserted > 0 {
                let start = CharPos::new(edit.pos);
                self.raw_delete(start, start + inserted);
            }
            if !edit.removed.is_empty() {
                self.raw_insert(CharPos::new(edit.pos), &edit.removed);
            }
        }
        self.point = CharPos::new(group.point_before).min(self.end());
        self.normalize_cursor();
        self.modified = true;
        self.version = self.version.wrapping_add(1);
        self.source_version = self.source_version.wrapping_add(1);
        Some(self.point)
    }

    pub fn redo(&mut self) -> Option<CharPos> {
        let group = self.undo.redo()?;
        for edit in group.edits.iter() {
            let removed = edit.removed.chars().count();
            if removed > 0 {
                let start = CharPos::new(edit.pos);
                self.raw_delete(start, start + removed);
            }
            if !edit.inserted.is_empty() {
                self.raw_insert(CharPos::new(edit.pos), &edit.inserted);
            }
        }
        self.point = CharPos::new(group.point_after).min(self.end());
        self.normalize_cursor();
        self.modified = true;
        self.version = self.version.wrapping_add(1);
        self.source_version = self.source_version.wrapping_add(1);
        Some(self.point)
    }

    pub fn undo_boundary(&mut self) {
        self.undo.boundary();
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Char range of `line`, excluding the trailing newline.
    pub fn line_bounds(&self, line: usize) -> (CharPos, CharPos) {
        let line = line.min(self.line_count().saturating_sub(1));
        let start = CharPos::new(self.rope.line_to_char(line));
        let slice = self.rope.line(line);
        let mut len = slice.len_chars();
        while len > 0 && slice.char(len - 1) == '\n' {
            len -= 1;
        }
        (start, start + len)
    }

    pub fn line_text(&self, line: usize) -> String {
        let (start, end) = self.line_bounds(line);
        self.rope.slice(start.get()..end.get()).to_string()
    }

    pub fn char_line(&self, pos: CharPos) -> usize {
        let pos = self.clamp_pos(pos);
        if self.rope.len_chars() == 0 {
            return 0;
        }
        self.rope.char_to_line(pos.get())
    }

    /// Grapheme column (0-based) within the line.
    pub fn char_col(&self, pos: CharPos) -> usize {
        let pos = self.clamp_pos(pos);
        let line = self.char_line(pos);
        let (start, _) = self.line_bounds(line);
        self.rope
            .slice(start.get()..pos.get())
            .to_string()
            .graphemes(true)
            .count()
    }

    /// Display cell column (tabs expanded, wide chars count 2).
    pub fn display_col(&self, pos: CharPos, tab_width: usize) -> CellPos {
        let pos = self.clamp_pos(pos);
        let line = self.char_line(pos);
        let (start, _) = self.line_bounds(line);
        CellPos::new(grapheme::display_column(
            &self.rope,
            start.get(),
            pos.get(),
            tab_width,
        ))
    }

    pub fn prev_boundary(&self, pos: CharPos) -> CharPos {
        CharPos::new(grapheme::prev_boundary(
            &self.rope,
            self.clamp_pos(pos).get(),
        ))
    }

    pub fn next_boundary(&self, pos: CharPos) -> CharPos {
        CharPos::new(grapheme::next_boundary(
            &self.rope,
            self.clamp_pos(pos).get(),
        ))
    }

    pub fn move_graphemes(&mut self, delta: isize) -> CharPos {
        let mut pos = self.point;
        if delta >= 0 {
            for _ in 0..delta {
                pos = self.next_boundary(pos);
            }
        } else {
            for _ in 0..(-delta) {
                pos = self.prev_boundary(pos);
            }
        }
        self.point = pos;
        self.point
    }

    pub fn beginning_of_line(&mut self) -> CharPos {
        let line = self.char_line(self.point);
        let (start, _) = self.line_bounds(line);
        self.point = start;
        self.point
    }

    pub fn end_of_line(&mut self) -> CharPos {
        let line = self.char_line(self.point);
        let (_, end) = self.line_bounds(line);
        self.point = end;
        self.point
    }

    /// Move `delta` visual lines, trying to keep the display column.
    pub fn move_vertical(&mut self, delta: isize, tab_width: usize) -> CharPos {
        let line = self.char_line(self.point) as isize;
        let target = (line + delta).clamp(0, self.line_count().saturating_sub(1) as isize) as usize;
        if target == line as usize {
            return self.point;
        }
        let column = self.display_col(self.point, tab_width).get();
        let (start, end) = self.line_bounds(target);
        let slice = self.rope.slice(start.get()..end.get()).to_string();
        let mut pos = start;
        let mut column_now = 0;
        for grapheme in slice.graphemes(true) {
            let width = if grapheme == "\t" {
                tab_width.max(1) - (column_now % tab_width.max(1))
            } else {
                UnicodeWidthStr::width(grapheme)
            };
            if column_now + width > column {
                break;
            }
            column_now += width;
            pos += grapheme.chars().count();
        }
        self.point = pos;
        self.point
    }

    /// Simple word movement: runs of alphanumeric/underscore are one word.
    /// Scans the rope directly so large buffers do not need a full copy.
    pub fn move_word(&mut self, direction: isize) -> CharPos {
        let len = self.len();
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let mut pos = self.point;
        if direction >= 0 {
            while pos.get() < len && !is_word(self.rope.char(pos.get())) {
                pos += 1;
            }
            while pos.get() < len && is_word(self.rope.char(pos.get())) {
                pos += 1;
            }
        } else {
            while pos > CharPos::ZERO && !is_word(self.rope.char(pos.get() - 1)) {
                pos -= 1;
            }
            while pos > CharPos::ZERO && is_word(self.rope.char(pos.get() - 1)) {
                pos -= 1;
            }
        }
        self.point = pos;
        self.point
    }

    pub fn delete_backward(&mut self) -> Result<Option<String>> {
        if self.point == CharPos::ZERO {
            return Ok(None);
        }
        let start = self.prev_boundary(self.point);
        let removed = self.delete(start, self.point)?;
        Ok(Some(removed))
    }

    pub fn delete_forward(&mut self) -> Result<Option<String>> {
        if self.point >= self.end() {
            return Ok(None);
        }
        let end = self.next_boundary(self.point);
        let removed = self.delete(self.point, end)?;
        Ok(Some(removed))
    }

    pub fn save(&mut self) -> Result<usize> {
        self.save_checked(false)
    }

    /// Save even when the file changed on disk since the buffer last saw it.
    pub fn save_force(&mut self) -> Result<usize> {
        self.save_checked(true)
    }

    fn save_checked(&mut self, force: bool) -> Result<usize> {
        let path = self.file.clone().ok_or_else(|| {
            CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "buffer is not visiting a file",
            ))
        })?;
        if !force {
            self.ensure_disk_unchanged(&path)?;
        }
        let written = encoding::write_file(&path, &self.source_text(), self.eol, self.encoding)?;
        self.disk = Some(DiskStamp::read(&path)?);
        self.modified = false;
        self.version = self.version.wrapping_add(1);
        Ok(written)
    }

    fn ensure_disk_unchanged(&self, path: &Path) -> Result<()> {
        let Some(recorded) = self.disk else {
            return Ok(());
        };
        let current = match DiskStamp::read(path) {
            Ok(current) => current,
            Err(CoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(CoreError::StaleFile(path.to_path_buf()));
            }
            Err(error) => return Err(error),
        };
        if current != recorded {
            return Err(CoreError::StaleFile(path.to_path_buf()));
        }
        Ok(())
    }

    /// Whether the file on disk differs from the last state this buffer saw.
    pub fn is_stale(&self) -> Result<bool> {
        let (Some(path), Some(recorded)) = (self.file.as_deref(), self.disk) else {
            return Ok(false);
        };
        match DiskStamp::read(path) {
            Ok(current) => Ok(current != recorded),
            Err(CoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        }
    }

    pub fn save_as(&mut self, path: &Path) -> Result<usize> {
        let written = encoding::write_file(path, &self.source_text(), self.eol, self.encoding)?;
        self.file = Some(path.to_path_buf());
        self.name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        self.disk = Some(DiskStamp::read(path)?);
        self.modified = false;
        self.version = self.version.wrapping_add(1);
        Ok(written)
    }

    pub fn insert_file(&mut self, path: &Path) -> Result<usize> {
        let data = encoding::read_file(path)?;
        let point = self.point;
        self.insert(point, &data.text)
            .map(|end| end.get())
            .map_err(|err| {
                CoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    err.to_string(),
                ))
            })
    }

    pub fn add_marker(&mut self, pos: CharPos, insertion: InsertionType) -> u32 {
        let pos = self.clamp_pos(pos);
        self.markers.add(pos, insertion)
    }

    pub fn mode_name(&self) -> &str {
        &self.mode_name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pos::CharRange;
    use crate::virtuals::{SpanSpec, VirtualAccess};

    fn p(n: usize) -> CharPos {
        CharPos::new(n)
    }

    #[test]
    fn insert_and_point() {
        let mut buffer = Buffer::new("t");
        buffer.insert(p(0), "ab").unwrap();
        buffer.set_point(p(1));
        buffer.insert(p(1), "X").unwrap();
        assert_eq!(buffer.text(), "aXb");
        assert_eq!(buffer.point(), p(2));
    }

    #[test]
    fn delete_clamps_point() {
        let mut buffer = Buffer::from_text("t", "hello");
        buffer.set_point(p(4));
        buffer.delete(p(1), p(3)).unwrap();
        assert_eq!(buffer.text(), "hlo");
        assert_eq!(buffer.point(), p(2));
    }

    #[test]
    fn grapheme_delete_backward() {
        let mut buffer = Buffer::from_text("t", "e\u{301}x");
        buffer.set_point(p(2));
        buffer.delete_backward().unwrap();
        assert_eq!(buffer.text(), "x");
        assert_eq!(buffer.point(), p(0));
    }

    #[test]
    fn backward_movement_crosses_line_boundary() {
        let mut buffer = Buffer::from_text("t", "ab\ncd");
        buffer.set_point(p(3));
        assert_eq!(buffer.move_graphemes(-1), p(2));
        buffer.set_point(p(3));
        buffer.delete_backward().unwrap();
        assert_eq!(buffer.text(), "abcd");
    }

    #[test]
    fn undo_merges_typing_and_restores_point() {
        let mut buffer = Buffer::new("t");
        for (index, ch) in "abc".chars().enumerate() {
            buffer.insert(p(index), &ch.to_string()).unwrap();
        }
        assert_eq!(buffer.text(), "abc");
        let point = buffer.undo().unwrap();
        assert_eq!(buffer.text(), "");
        assert_eq!(point, p(0));
    }

    #[test]
    fn markers_follow_edits() {
        let mut buffer = Buffer::from_text("t", "abcdef");
        let marker = buffer.add_marker(p(3), InsertionType::After);
        buffer.insert(p(0), "XY").unwrap();
        assert_eq!(buffer.markers.get(marker), Some(p(5)));
        buffer.delete(p(0), p(2)).unwrap();
        assert_eq!(buffer.markers.get(marker), Some(p(3)));
    }

    #[test]
    fn add_marker_clamps_and_never_overflows() {
        let mut buffer = Buffer::from_text("t", "abc");
        buffer.add_marker(p(usize::MAX), InsertionType::Before);
        buffer.insert(p(0), "x").unwrap();
        assert_eq!(buffer.text(), "xabc");
    }

    #[test]
    fn mark_is_a_marker() {
        let mut buffer = Buffer::from_text("t", "abcdef");
        buffer.set_point(p(6));
        buffer.set_mark(p(6));
        buffer.set_point(p(0));
        buffer.insert(p(0), "XY").unwrap();
        assert_eq!(buffer.mark(), Some(p(8)));
        assert_eq!(buffer.region(), Some((p(2), p(8))));
        assert_eq!(buffer.delete(p(0), p(2)).unwrap(), "XY");
    }

    #[test]
    fn mark_insertion_type_is_before() {
        let mut buffer = Buffer::from_text("t", "ab");
        buffer.set_mark(p(1));
        buffer.insert(p(1), "XY").unwrap();
        assert_eq!(buffer.mark(), Some(p(1)));
    }

    #[test]
    fn line_bounds_and_text() {
        let buffer = Buffer::from_text("t", "one\ntwo\n");
        assert_eq!(buffer.line_count(), 3);
        assert_eq!(buffer.line_bounds(0), (p(0), p(3)));
        assert_eq!(buffer.line_bounds(1), (p(4), p(7)));
        assert_eq!(buffer.line_text(1), "two");
        assert_eq!(buffer.line_text(2), "");
    }

    #[test]
    fn vertical_movement_keeps_column() {
        let mut buffer = Buffer::from_text("t", "abcdef\nxy\nabcdef");
        buffer.set_point(p(4));
        buffer.move_vertical(1, 8);
        assert_eq!(buffer.point(), p(9));
    }

    #[test]
    fn failed_save_as_keeps_name_and_file() {
        let dir = crate::test_support::dir("buffer-save-as-fail");
        let mut buffer = Buffer::from_text("old.txt", "x");
        buffer.file = Some(std::path::PathBuf::from("old.txt"));
        assert!(buffer.save_as(&dir).is_err());
        assert_eq!(buffer.name, "old.txt");
        assert_eq!(buffer.file, Some(std::path::PathBuf::from("old.txt")));
    }

    #[test]
    fn save_roundtrip_crlf() {
        let dir = crate::test_support::dir("buffer-crlf");
        let path = dir.join("x.txt");
        let mut buffer = Buffer::from_text("x.txt", "a\nb\n");
        buffer.file = Some(path.clone());
        buffer.eol = Eol::CrLf;
        buffer.insert(p(0), "z").unwrap();
        buffer.save().unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(raw, b"za\r\nb\r\n");
        let reopened = Buffer::open(&path).unwrap();
        assert_eq!(reopened.text(), "za\nb\n");
        assert_eq!(reopened.eol, Eol::CrLf);
    }

    #[test]
    fn lossy_save_keeps_modified_and_does_not_write() {
        let dir = crate::test_support::dir("buffer-lossy-save");
        let path = dir.join("emoji.txt");
        let mut buffer = Buffer::from_text("emoji.txt", "");
        buffer.file = Some(path.clone());
        buffer.encoding = TextEncoding::from_label("gbk").unwrap();
        buffer.insert(p(0), "😀").unwrap();
        assert!(buffer.save().is_err());
        assert!(buffer.modified, "a failed save must keep the dirty flag");
        assert!(!path.exists(), "a failed save must not create the file");
    }

    #[test]
    fn external_change_makes_save_stale_and_force_wins() {
        let dir = crate::test_support::dir("buffer-stale-save");
        let path = dir.join("doc.txt");
        std::fs::write(&path, "on disk").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        buffer.insert(p(0), "local ").unwrap();

        std::fs::write(&path, "changed externally").unwrap();
        assert!(buffer.is_stale().unwrap());
        let result = buffer.save();
        assert!(
            matches!(result, Err(CoreError::StaleFile(ref stale)) if stale == &path),
            "expected StaleFile, got {result:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "changed externally"
        );
        assert!(buffer.modified, "a stale save must keep the dirty flag");
        assert_eq!(buffer.text(), "local on disk");

        buffer.save_force().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "local on disk");
        assert!(!buffer.modified);
        assert!(!buffer.is_stale().unwrap());
        buffer.save().unwrap();
    }

    #[test]
    fn save_after_success_detects_later_external_write() {
        let dir = crate::test_support::dir("buffer-save-then-stale");
        let path = dir.join("doc.txt");
        let mut buffer = Buffer::from_text("doc.txt", "one");
        buffer.file = Some(path.clone());
        buffer.insert(p(0), "x").unwrap();
        buffer.save().unwrap();

        std::fs::write(&path, "two words").unwrap();
        let result = buffer.save();
        assert!(
            matches!(result, Err(CoreError::StaleFile(ref stale)) if stale == &path),
            "expected StaleFile, got {result:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two words");
        assert_eq!(buffer.text(), "xone");
    }

    #[test]
    fn deleted_file_is_stale() {
        let dir = crate::test_support::dir("buffer-deleted-stale");
        let path = dir.join("doc.txt");
        std::fs::write(&path, "gone").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        buffer.insert(p(0), "x").unwrap();

        std::fs::remove_file(&path).unwrap();
        assert!(buffer.is_stale().unwrap());
        let result = buffer.save();
        assert!(
            matches!(result, Err(CoreError::StaleFile(ref stale)) if stale == &path),
            "expected StaleFile, got {result:?}"
        );
        assert!(!path.exists(), "a stale save must not recreate the file");
    }

    #[test]
    fn save_as_updates_disk_state() {
        let dir = crate::test_support::dir("buffer-save-as-stamp");
        let path = dir.join("new.txt");
        let mut buffer = Buffer::from_text("old.txt", "content");
        buffer.save_as(&path).unwrap();
        assert_eq!(buffer.name, "new.txt");
        assert!(!buffer.is_stale().unwrap());
        buffer.save().unwrap();

        std::fs::write(&path, "changed externally").unwrap();
        assert!(buffer.is_stale().unwrap());
        assert!(matches!(
            buffer.save(),
            Err(CoreError::StaleFile(ref stale)) if stale == &path
        ));
    }

    #[test]
    fn text_edits_apply_as_one_undo_group() {
        let mut buffer = Buffer::from_text("t", "abc");
        let edits = [
            TextEdit {
                range: CharRange::new(p(0), p(1)),
                text: "A".to_string(),
            },
            TextEdit {
                range: CharRange::new(p(2), p(3)),
                text: "C".to_string(),
            },
        ];
        buffer.apply_edits(&edits).unwrap();
        assert_eq!(buffer.text(), "AbC");
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "abc");
    }

    #[test]
    fn text_edits_reject_overlaps() {
        let buffer = Buffer::from_text("t", "abc");
        let edits = [
            TextEdit {
                range: CharRange::new(p(0), p(2)),
                text: "x".to_string(),
            },
            TextEdit {
                range: CharRange::new(p(1), p(3)),
                text: "y".to_string(),
            },
        ];
        assert!(matches!(
            buffer.check_edits(&edits),
            Err(CoreError::OverlappingEdits { start: 1 })
        ));
    }

    #[test]
    fn insertions_at_the_same_position_keep_their_order() {
        let mut buffer = Buffer::from_text("t", "abc");
        let edits = [
            TextEdit {
                range: CharRange::new(p(1), p(1)),
                text: "X".to_string(),
            },
            TextEdit {
                range: CharRange::new(p(1), p(1)),
                text: "Y".to_string(),
            },
        ];
        buffer.apply_edits(&edits).unwrap();
        assert_eq!(buffer.text(), "aXYbc");
    }

    #[test]
    fn insert_spans_stay_out_of_source_and_save() {
        let dir = crate::test_support::dir("buffer-virtual-insert");
        let path = dir.join("x.txt");
        let mut buffer = Buffer::from_text("x.txt", "abXYcd");
        buffer.file = Some(path.clone());
        buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(4)),
                    None,
                    VirtualAccess::ReadOnly { enterable: false },
                ),
                buffer.len(),
            )
            .unwrap();

        assert_eq!(buffer.text(), "abXYcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.real_text(), "abcd");
        let source_version = buffer.source_version;
        buffer.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "abcd");
        assert_eq!(buffer.source_version, source_version);
        assert_eq!(buffer.spans.len(), 1);
    }

    #[test]
    fn replace_spans_save_the_hidden_text() {
        let dir = crate::test_support::dir("buffer-virtual-replace");
        let path = dir.join("x.txt");
        let mut buffer = Buffer::from_text("x.txt", "abZcd");
        buffer.file = Some(path.clone());
        buffer
            .spans
            .add(
                SpanSpec::replace(
                    CharRange::new(p(2), p(3)),
                    "XY",
                    None,
                    VirtualAccess::ReadOnly { enterable: false },
                ),
                buffer.len(),
            )
            .unwrap();

        assert_eq!(buffer.text(), "abZcd");
        assert_eq!(buffer.source_text(), "abXYcd");
        assert_eq!(buffer.real_text(), "abcd");
        assert_eq!(buffer.source_of_display(p(3)), Some(SourcePos::new(4)));
        buffer.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "abXYcd");
    }

    #[test]
    fn set_text_clears_virtual_state() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(4)),
                    None,
                    VirtualAccess::ReadOnly { enterable: true },
                ),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point_region(p(3), Region::Virtual(span));
        assert_eq!(buffer.point_region(), Region::Virtual(span));

        buffer.set_text("new");
        assert!(buffer.spans.is_empty());
        assert_eq!(buffer.point_region(), Region::Real);
        assert_eq!(buffer.source_text(), "new");
    }

    #[test]
    fn set_point_and_region_normalize_at_span_boundaries() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(4)),
                    None,
                    VirtualAccess::ReadOnly { enterable: true },
                ),
                buffer.len(),
            )
            .unwrap();

        assert_eq!(buffer.set_point_region(p(3), Region::Virtual(span)), p(3));
        assert_eq!(buffer.point_region(), Region::Virtual(span));
        assert_eq!(buffer.set_point(p(3)), p(2));
        assert_eq!(buffer.point_region(), Region::Real);
        assert_eq!(buffer.set_point_region(p(1), Region::Virtual(span)), p(2));
        assert_eq!(buffer.point_region(), Region::Virtual(span));
    }

    #[test]
    fn source_version_tracks_source_edits() {
        let mut buffer = Buffer::from_text("t", "a");
        let before = buffer.source_version;
        buffer.insert(p(1), "b").unwrap();
        assert!(buffer.source_version > before);
    }
}
