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
use crate::face::FaceId;
use crate::grapheme;
use crate::highlight::HighlightLayer;
use crate::ids::ClientId;
use crate::marker::{InsertionType, MarkerSet};
use crate::overlay::OverlaySet;
use crate::pos::{CellPos, CharPos, CharRange, RealPos, SourcePos};
use crate::undo::{Edit, FoldRecord, UndoGroup, UndoLog, UndoTarget};
use crate::virtuals::{
    Bias, Region, SourceAnchor, SpanId, SpanKind, SpanSpec, TextProjection, VirtualAccess,
    VirtualError, VirtualSet, VirtualSpan,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferVisibility {
    Shared,
    Private(ClientId),
    /// Editor-owned buffers (the minibuffer) never enter the shared namespace
    /// or user-facing listings, but stay addressable through their primitives.
    Internal,
}

/// What a buffer accepts. `ReadOnly` still allows display-only virtual content;
/// `Locked` rejects both source and virtual mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferEditMode {
    Writable,
    ReadOnly,
    Locked,
}

impl BufferEditMode {
    pub fn source_writable(self) -> bool {
        matches!(self, Self::Writable)
    }

    pub fn virtual_writable(self) -> bool {
        !matches!(self, Self::Locked)
    }
}

/// Disk fingerprint captured when the buffer was read or last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    /// Content hash, so a same-size rewrite with a restored mtime is visible.
    pub fingerprint: u64,
}

impl DiskStamp {
    fn capture(path: &Path, fingerprint: u64) -> Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
            fingerprint,
        })
    }

    fn matches_file(&self, path: &Path) -> Result<bool> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        if self.modified != metadata.modified().ok() || self.len != metadata.len() {
            return Ok(false);
        }
        Ok(self.fingerprint == encoding::fingerprint_file(path)?)
    }
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub name: String,
    pub file: Option<PathBuf>,
    rope: Rope,
    point: CharPos,
    /// Which region `point` belongs to at a span boundary.
    point_region: Region,
    /// Marker id of the mark; resolves through `markers` so edits move it.
    mark_id: Option<u32>,
    /// Region the mark belongs to; range commands require it to match point.
    mark_region: Region,
    pub markers: MarkerSet,
    pub overlays: OverlaySet,
    /// Display-only/replacement ranges over `rope`; see `virtuals`.
    pub spans: VirtualSet,
    pub undo: UndoLog,
    pub modified: bool,
    /// Rejects source changes; virtual display content stays editable unless
    /// the mode is `Locked`.
    edit_mode: BufferEditMode,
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

#[derive(Clone, Copy, Debug)]
enum SegmentTarget {
    Source { anchor: SourceAnchor },
    Virtual { span: SpanId, offset: usize },
}

#[derive(Clone, Copy, Debug)]
enum GapInsertion {
    Bias(Bias),
    Source {
        offset: usize,
        source_at_pos: usize,
        bias: Bias,
    },
}

#[derive(Clone, Debug)]
struct DeleteSegment {
    display: CharRange,
    target: SegmentTarget,
    removed: String,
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
            mark_region: Region::Real,
            markers: MarkerSet::default(),
            overlays: OverlaySet::default(),
            spans: VirtualSet::default(),
            undo: UndoLog::default(),
            modified: false,
            edit_mode: BufferEditMode::Writable,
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

    /// Opens `path`, preserving its encoding, BOM and EOL style. A file whose
    /// decoded text contains a NUL is opened read-only: editing it as text
    /// would silently rewrite bytes the editor did not preserve.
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
        if data.binary {
            buffer.set_read_only(true);
        }
        buffer.disk = Some(DiskStamp::capture(path, data.fingerprint)?);
        Ok(buffer)
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_read_only(&self) -> bool {
        !self.edit_mode.source_writable()
    }

    pub fn edit_mode(&self) -> BufferEditMode {
        self.edit_mode
    }

    pub fn set_edit_mode(&mut self, mode: BufferEditMode) {
        self.edit_mode = mode;
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.edit_mode = if read_only {
            BufferEditMode::ReadOnly
        } else {
            BufferEditMode::Writable
        };
    }

    fn ensure_source_writable(&self) -> Result<()> {
        match self.edit_mode {
            BufferEditMode::Writable => Ok(()),
            BufferEditMode::ReadOnly => Err(CoreError::ReadOnly),
            BufferEditMode::Locked => Err(CoreError::Locked),
        }
    }

    fn ensure_virtual_writable(&self) -> Result<()> {
        if self.edit_mode.virtual_writable() {
            Ok(())
        } else {
            Err(CoreError::Locked)
        }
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
    ///
    /// The projection assumes spans are sorted and disjoint; an overlapping set
    /// is an internal bug, caught by a debug assertion in the projection and
    /// refused by [`Buffer::save`].
    pub fn source_text(&self) -> String {
        self.projection().source_text()
    }

    /// The part of [`Buffer::source_text`] covered by `range`.
    pub fn source_range_text(&self, range: CharRange) -> String {
        self.projection().source_slice(range)
    }

    /// Display text with every virtual span removed.
    pub fn real_text(&self) -> String {
        self.projection().real_text()
    }

    pub fn source_len(&self) -> usize {
        self.spans.source_len_for(self.len())
    }

    pub fn source_of_display(&self, pos: CharPos) -> Option<SourcePos> {
        self.projection().source_of_display(pos)
    }

    pub fn display_of_source(&self, pos: SourcePos) -> Option<CharPos> {
        self.projection().display_of_source(pos)
    }

    pub fn display_of_source_biased(&self, pos: SourcePos, bias: Bias) -> Option<CharPos> {
        self.projection().display_of_source_biased(pos, bias)
    }

    pub fn real_of_display(&self, pos: CharPos) -> Option<RealPos> {
        self.projection().real_of_display(pos)
    }

    pub fn display_of_real(&self, pos: RealPos, bias: Bias) -> Option<CharPos> {
        self.projection().display_of_real(pos, bias)
    }

    pub fn point_region(&self) -> Region {
        self.point_region
    }

    /// Replace the whole display text and reset point, markers, spans and undo
    /// history. This is a wholesale reload, not an edit: it keeps `modified`
    /// false and refuses read-only/locked buffers.
    pub fn set_text(&mut self, text: &str) -> Result<()> {
        self.ensure_source_writable()?;
        self.rope = Rope::from_str(text);
        self.point = CharPos::ZERO;
        self.point_region = Region::Real;
        self.mark_id = None;
        self.mark_region = Region::Real;
        self.markers.clear();
        self.overlays.clear();
        self.spans.clear();
        self.undo.clear();
        self.modified = false;
        self.version += 1;
        self.source_version += 1;
        Ok(())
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

    fn cursor_target(&self, point: CharPos, region: Region) -> Result<UndoTarget> {
        match region {
            Region::Virtual(id) => match self.spans.get(id) {
                Some(span) => Ok(UndoTarget::Virtual {
                    span: id,
                    offset: point.max(span.range.start).min(span.range.end) - span.range.start,
                }),
                None => {
                    let offset = self
                        .source_of_display(point)
                        .ok_or(CoreError::RegionMismatch)?
                        .get();
                    self.source_target_at(point, offset)
                }
            },
            Region::Real => {
                let offset = self
                    .source_of_display(point)
                    .ok_or(CoreError::RegionMismatch)?
                    .get();
                self.source_target_at(point, offset)
            }
        }
    }

    fn source_target_at(&self, display: CharPos, offset: usize) -> Result<UndoTarget> {
        let anchor = self
            .projection()
            .source_anchor_at(display, offset)
            .ok_or(CoreError::RegionMismatch)?;
        Ok(UndoTarget::Source(anchor))
    }

    /// Source offset a Real insertion at `display` lands on. A pure fold sits on
    /// the same display gap as the text after its hidden string, so insertion
    /// goes after that hidden text.
    fn source_insert_offset(&self, display: CharPos) -> Option<usize> {
        let mut offset = self.source_of_display(display)?.get();
        for span in self.spans.boundary_spans(display) {
            if span.range.is_empty() {
                offset += span.source_len();
            }
        }
        Some(offset)
    }

    fn insert_source_target(&self, display: CharPos, offset: usize) -> Result<UndoTarget> {
        self.source_target_at(display, offset)
    }

    /// Route a deleted source segment by its exact start anchor. A segment that
    /// contains hidden source (a pure fold gap inside the display range) or
    /// whose endpoints do not map back uniquely is rejected instead of guessed.
    fn source_segment_target(&self, display: CharRange) -> Option<SegmentTarget> {
        let projection = self.projection();
        let offset = self.source_insert_offset(display.start)?;
        let end_offset = self.source_of_display(display.end)?.get();
        if end_offset < offset || end_offset - offset != display.len() {
            return None;
        }
        let anchor = projection.source_anchor_at(display.start, offset)?;
        let end_anchor = SourceAnchor {
            offset: end_offset,
            zero_spans_before: 0,
        };
        if projection.display_of_source_anchor(end_anchor) != Some(display.end) {
            return None;
        }
        Some(SegmentTarget::Source { anchor })
    }

    fn restore_cursor(&mut self, target: UndoTarget, region: Region) {
        let point = match target {
            UndoTarget::Source(anchor) => self
                .projection()
                .display_of_source_anchor(anchor)
                .unwrap_or_else(|| self.end()),
            UndoTarget::Virtual { span, offset } => self
                .spans
                .get(span)
                .map(|span| span.range.start + offset)
                .unwrap_or_else(|| self.end()),
        };
        let (point, region) = self.spans.normalize_region(point, region, self.len());
        self.point = point;
        self.point_region = region;
    }

    pub fn set_mark(&mut self, pos: CharPos) -> CharPos {
        let pos = self.clamp_pos(pos);
        if let Some(id) = self.mark_id
            && self.markers.get(id).is_some()
        {
            let end = self.end();
            self.markers.set(id, pos, end);
            self.mark_region = self.point_region;
            return pos;
        }
        self.mark_id = Some(self.markers.add(pos, InsertionType::Before));
        self.mark_region = self.point_region;
        pos
    }

    pub fn clear_mark(&mut self) {
        if let Some(id) = self.mark_id.take() {
            self.markers.remove(id);
        }
        self.mark_region = Region::Real;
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

    /// Region recorded with the mark, normalized to an existing enterable span.
    pub fn mark_region(&self) -> Region {
        match self.mark_region {
            Region::Virtual(id) => match self.spans.get(id) {
                Some(span) if span.access.enterable() => Region::Virtual(id),
                _ => Region::Real,
            },
            Region::Real => Region::Real,
        }
    }

    /// The shared region of mark and point, or an error when they differ.
    pub fn selection_region(&self) -> Result<Option<Region>> {
        if self.mark().is_none() {
            return Ok(None);
        }
        let mark = self.mark_region();
        if mark != self.point_region {
            return Err(CoreError::RegionMismatch);
        }
        Ok(Some(mark))
    }

    pub fn region_substring(&self, start: CharPos, end: CharPos, region: Region) -> Result<String> {
        if start > end || end > self.end() {
            return Err(CoreError::BadRange {
                start: start.get(),
                end: end.get(),
                len: self.len(),
            });
        }
        match region {
            Region::Real => {
                if self.spans.contains_strictly(start) || self.spans.contains_strictly(end) {
                    return Err(CoreError::RegionMismatch);
                }
                let Some(start) = self.real_of_display(start) else {
                    return Err(CoreError::RegionMismatch);
                };
                let Some(end) = self.real_of_display(end) else {
                    return Err(CoreError::RegionMismatch);
                };
                let text = self.real_text();
                Ok(text
                    .chars()
                    .skip(start.get())
                    .take(end.get().saturating_sub(start.get()))
                    .collect())
            }
            Region::Virtual(id) => {
                let span = self
                    .spans
                    .get(id)
                    .ok_or_else(|| CoreError::Virtual(VirtualError::UnknownSpan(id.get())))?;
                if !span.access.enterable() {
                    return Err(CoreError::RegionMismatch);
                }
                if start < span.range.start || end > span.range.end {
                    return Err(CoreError::RegionMismatch);
                }
                Ok(self.rope.slice(start.get()..end.get()).to_string())
            }
        }
    }

    pub fn region_line_bounds(&self, pos: CharPos, region: Region) -> Result<(CharPos, CharPos)> {
        match region {
            Region::Virtual(id) => {
                let span = self
                    .spans
                    .get(id)
                    .ok_or_else(|| CoreError::Virtual(VirtualError::UnknownSpan(id.get())))?;
                if !span.access.enterable() {
                    return Err(CoreError::RegionMismatch);
                }
                if pos < span.range.start || pos > span.range.end {
                    return Err(CoreError::RegionMismatch);
                }
                let text: String = self
                    .rope
                    .slice(span.range.start.get()..span.range.end.get())
                    .to_string();
                let offset = pos - span.range.start;
                let (start, end) = line_bounds_text(&text, offset);
                Ok((span.range.start + start, span.range.start + end))
            }
            Region::Real => {
                if self.spans.contains_strictly(pos) {
                    return Err(CoreError::RegionMismatch);
                }
                let offset = self.real_of_display(pos).ok_or(CoreError::RegionMismatch)?;
                let text = self.real_text();
                let (start, end) = line_bounds_text(&text, offset.get());
                let projection = self.projection();
                if start == end {
                    let at = projection
                        .display_of_real(RealPos::new(start), Bias::After)
                        .ok_or(CoreError::RegionMismatch)?;
                    return Ok((at, at));
                }
                let start = projection
                    .display_of_real(RealPos::new(start), Bias::After)
                    .ok_or(CoreError::RegionMismatch)?;
                let end = projection
                    .display_of_real(RealPos::new(end), Bias::Before)
                    .ok_or(CoreError::RegionMismatch)?;
                Ok((start, end))
            }
        }
    }

    /// Source position mapped to a display gap; positions inside a
    /// replacement's hidden text clamp to the stand-in.
    pub fn display_of_source_clamped(&self, pos: SourcePos) -> CharPos {
        if let Some(display) = self.display_of_source(pos) {
            return display;
        }
        let source_len = self.source_len();
        if pos.get() >= source_len {
            return self.end();
        }
        let mut source_cursor = 0;
        let mut display_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let gap = start.saturating_sub(display_cursor);
            source_cursor += gap;
            if let Some(hidden) = span.kind.hidden() {
                let hidden_end = source_cursor + hidden.chars().count();
                if source_cursor < pos.get() && pos.get() < hidden_end {
                    return span.range.start;
                }
                if pos.get() == hidden_end {
                    return span.range.end;
                }
                source_cursor = hidden_end;
            }
            display_cursor = span.range.end.get();
        }
        self.end()
    }

    /// Convert a source edit range to a display range. Edits that cross a
    /// `Replace` span are rejected; edits over `Insert` spans expand over them.
    pub fn display_range_of_source(&self, start: SourcePos, end: SourcePos) -> Result<CharRange> {
        if start > end || end.get() > self.source_len() {
            return Err(CoreError::RegionMismatch);
        }
        let projection = self.projection();
        for span in self.spans.iter() {
            if span.kind.hidden().is_none() {
                continue;
            }
            let Some(range) = projection.source_range_of_span(span.id) else {
                continue;
            };
            if start < range.end && end > range.start {
                return Err(CoreError::RegionMismatch);
            }
        }
        let start = projection
            .display_of_source(start)
            .ok_or(CoreError::RegionMismatch)?;
        let end = projection
            .display_of_source(end)
            .ok_or(CoreError::RegionMismatch)?;
        if start > end {
            return Err(CoreError::RegionMismatch);
        }
        Ok(CharRange::new(start, end))
    }

    pub fn region_end(&self, region: Region) -> Result<CharPos> {
        match region {
            Region::Real => Ok(self.end()),
            Region::Virtual(id) => Ok(self
                .spans
                .get(id)
                .ok_or_else(|| CoreError::Virtual(VirtualError::UnknownSpan(id.get())))?
                .range
                .end),
        }
    }

    fn touch(&mut self) {
        self.modified = true;
        self.version = self.version.wrapping_add(1);
        // P1b: no virtual writes exist yet, so every edit reaches source.
        // P1c splits this once region-aware edits land.
        self.source_version = self.source_version.wrapping_add(1);
    }

    /// Insert at a display position. Callers that know the cursor region should
    /// use [`Buffer::insert_region`]; this picks `Virtual` only when the
    /// position is strictly inside an editable span.
    pub fn insert(&mut self, pos: CharPos, text: &str) -> Result<CharPos> {
        if pos > self.end() {
            return Err(CoreError::OutOfRange {
                pos: pos.get(),
                len: self.len(),
            });
        }
        let region = match self.spans.strictly_containing(pos) {
            Some(span) => {
                if !span.access.editable() {
                    return Err(CoreError::VirtualReadOnly(span.id.get()));
                }
                Region::Virtual(span.id)
            }
            None => Region::Real,
        };
        self.insert_region(pos, text, region)
    }

    pub fn insert_region(&mut self, pos: CharPos, text: &str, region: Region) -> Result<CharPos> {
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
        let point_before = self.cursor_target(self.point, self.point_region)?;
        let region_before = self.point_region;
        match region {
            Region::Real => {
                self.ensure_source_writable()?;
                if self.spans.contains_strictly(pos) {
                    return Err(CoreError::RegionMismatch);
                }
                let source = self
                    .source_insert_offset(pos)
                    .ok_or(CoreError::RegionMismatch)?;
                let target = self.insert_source_target(pos, source)?;
                self.raw_insert(pos, text, GapInsertion::Bias(Bias::After));
                let point_after = self.cursor_target(self.point, self.point_region)?;
                self.undo.record(
                    target,
                    text,
                    "",
                    point_before,
                    point_after,
                    region_before,
                    self.point_region,
                );
            }
            Region::Virtual(id) => {
                self.ensure_virtual_writable()?;
                let span = self
                    .spans
                    .get(id)
                    .ok_or_else(|| CoreError::Virtual(VirtualError::UnknownSpan(id.get())))?;
                if !span.access.enterable() {
                    return Err(CoreError::RegionMismatch);
                }
                if !span.access.editable() {
                    return Err(CoreError::VirtualReadOnly(id.get()));
                }
                if pos < span.range.start || pos > span.range.end {
                    return Err(CoreError::RegionMismatch);
                }
                let offset = pos - span.range.start;
                self.raw_insert_virtual(id, pos, text)?;
                let point_after = self.cursor_target(self.point, self.point_region)?;
                self.undo.record(
                    UndoTarget::Virtual { span: id, offset },
                    text,
                    "",
                    point_before,
                    point_after,
                    region_before,
                    self.point_region,
                );
            }
        }
        Ok(pos + inserted)
    }

    /// Display-space delete used by language-server batches and legacy callers.
    /// User commands should pass an explicit region to [`Buffer::delete_region`].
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
        let segments = self.delete_segments(start, end)?;
        if segments
            .iter()
            .any(|segment| matches!(segment.target, SegmentTarget::Source { .. }))
        {
            self.ensure_source_writable()?;
        }
        if segments
            .iter()
            .any(|segment| matches!(segment.target, SegmentTarget::Virtual { .. }))
        {
            self.ensure_virtual_writable()?;
        }
        self.commit_delete(segments, Vec::new())
    }

    pub fn delete_region(
        &mut self,
        start: CharPos,
        end: CharPos,
        region: Region,
    ) -> Result<String> {
        self.delete_region_with_folds(start, end, region, true)
    }

    /// Delete a real region without absorbing pure folds at its boundaries.
    /// Callers that already planned complete spans (such as `kill-sexp`) use
    /// this so an unrelated fold at the end of the buffer survives.
    pub fn delete_region_exact(
        &mut self,
        start: CharPos,
        end: CharPos,
        region: Region,
    ) -> Result<String> {
        self.delete_region_with_folds(start, end, region, false)
    }

    fn delete_region_with_folds(
        &mut self,
        start: CharPos,
        end: CharPos,
        region: Region,
        absorb_folds: bool,
    ) -> Result<String> {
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
        match region {
            Region::Real => {
                self.ensure_source_writable()?;
                if self.spans.contains_strictly(start) || self.spans.contains_strictly(end) {
                    return Err(CoreError::RegionMismatch);
                }
                let mut folds = Vec::new();
                let mut extended_end = end;
                if absorb_folds {
                    let end_reaches_end = end == self.end();
                    let projection = self.projection();
                    let ids: Vec<SpanId> = self
                        .spans
                        .iter()
                        .filter(|span| {
                            span.range.is_empty()
                                && matches!(span.kind, SpanKind::Replace { .. })
                                && start <= span.range.start
                                && (span.range.start < end
                                    || (end_reaches_end && span.range.start == end))
                        })
                        .map(|span| span.id)
                        .collect();
                    let mut records = Vec::with_capacity(ids.len());
                    for id in ids {
                        let span = self.spans.get(id).ok_or(CoreError::StaleUndoTarget)?;
                        let hidden = span
                            .kind
                            .hidden()
                            .ok_or(CoreError::StaleUndoTarget)?
                            .to_string();
                        let source_start = projection
                            .source_range_of_span(id)
                            .ok_or(CoreError::StaleUndoTarget)?
                            .start
                            .get();
                        records.push(FoldRecord {
                            id,
                            hidden,
                            face: span.face,
                            access: span.access,
                            source_start,
                        });
                    }
                    folds = records;
                    for record in &folds {
                        extended_end += record.hidden.chars().count();
                    }
                    for record in &folds {
                        self.remove_span(record.id)?;
                    }
                }
                let segments: Vec<DeleteSegment> = self
                    .delete_segments(start, extended_end)?
                    .into_iter()
                    .filter(|segment| matches!(segment.target, SegmentTarget::Source { .. }))
                    .collect();
                self.commit_delete(segments, folds)
            }
            Region::Virtual(id) => {
                self.ensure_virtual_writable()?;
                let span = self
                    .spans
                    .get(id)
                    .ok_or_else(|| CoreError::Virtual(VirtualError::UnknownSpan(id.get())))?;
                if !span.access.enterable() {
                    return Err(CoreError::RegionMismatch);
                }
                if !span.access.editable() {
                    return Err(CoreError::VirtualReadOnly(id.get()));
                }
                if start < span.range.start || end > span.range.end {
                    return Err(CoreError::RegionMismatch);
                }
                let removed = self.rope.slice(start.get()..end.get()).to_string();
                let segment = DeleteSegment {
                    display: CharRange::new(start, end),
                    target: SegmentTarget::Virtual {
                        span: id,
                        offset: start - span.range.start,
                    },
                    removed,
                };
                self.commit_delete(vec![segment], Vec::new())
            }
        }
    }

    fn delete_segments(&self, start: CharPos, end: CharPos) -> Result<Vec<DeleteSegment>> {
        let mut segments = Vec::new();
        let mut cursor = start;
        for span in self.spans.overlapping_live(start, end) {
            let segment_start = cursor.max(span.range.start);
            if cursor < segment_start {
                let display = CharRange::new(cursor, segment_start);
                segments.push(DeleteSegment {
                    display,
                    target: self
                        .source_segment_target(display)
                        .ok_or(CoreError::RegionMismatch)?,
                    removed: self
                        .rope
                        .slice(display.start.get()..display.end.get())
                        .to_string(),
                });
            }
            let segment_end = span.range.end.min(end);
            if segment_start < segment_end {
                let display = CharRange::new(segment_start, segment_end);
                segments.push(DeleteSegment {
                    display,
                    target: SegmentTarget::Virtual {
                        span: span.id,
                        offset: segment_start - span.range.start,
                    },
                    removed: self
                        .rope
                        .slice(display.start.get()..display.end.get())
                        .to_string(),
                });
            }
            cursor = cursor.max(segment_end);
        }
        if cursor < end {
            let display = CharRange::new(cursor, end);
            segments.push(DeleteSegment {
                display,
                target: self
                    .source_segment_target(display)
                    .ok_or(CoreError::RegionMismatch)?,
                removed: self
                    .rope
                    .slice(display.start.get()..display.end.get())
                    .to_string(),
            });
        }
        Ok(segments)
    }

    fn commit_delete(
        &mut self,
        segments: Vec<DeleteSegment>,
        folds: Vec<FoldRecord>,
    ) -> Result<String> {
        if segments.is_empty() && folds.is_empty() {
            return Ok(String::new());
        }
        let point_before = self.cursor_target(self.point, self.point_region)?;
        let region_before = self.point_region;
        for segment in segments.iter().rev() {
            match segment.target {
                SegmentTarget::Source { .. } => {
                    self.raw_delete(segment.display.start, segment.display.end);
                }
                SegmentTarget::Virtual { .. } => {
                    self.raw_delete_virtual(segment.display.start, segment.display.end);
                }
            }
        }
        let point_after = self.cursor_target(self.point, self.point_region)?;
        let region_after = self.point_region;
        for segment in segments.iter().rev() {
            let target = match segment.target {
                SegmentTarget::Source { anchor } => UndoTarget::Source(anchor),
                SegmentTarget::Virtual { span, offset } => UndoTarget::Virtual { span, offset },
            };
            self.undo.record(
                target,
                "",
                &segment.removed,
                point_before,
                point_after,
                region_before,
                region_after,
            );
        }
        self.undo.record_folds(folds, point_after, region_after);
        Ok(segments
            .iter()
            .map(|segment| segment.removed.as_str())
            .collect())
    }

    /// Provider operation: insert display-only text and annotate it. Bypasses
    /// undo and `modified`; `source_version` does not change.
    pub fn add_insert_span(
        &mut self,
        at: CharPos,
        text: &str,
        face: Option<FaceId>,
        access: VirtualAccess,
    ) -> Result<SpanId> {
        self.ensure_virtual_writable()?;
        if at > self.end() {
            return Err(CoreError::OutOfRange {
                pos: at.get(),
                len: self.len(),
            });
        }
        let inserted = text.chars().count();
        if inserted == 0 {
            return Err(VirtualError::EmptyInsert.into());
        }
        if self.spans.contains_strictly(at) {
            return Err(CoreError::RegionMismatch);
        }
        let spec = SpanSpec::insert(CharRange::new(at, at + inserted), face, access);
        self.provider_insert_display(at, text, Bias::Before);
        match self.spans.add(spec, self.len()) {
            Ok(id) => Ok(id),
            Err(error) => {
                self.provider_delete_display(at, at + inserted);
                Err(error.into())
            }
        }
    }

    /// Provider operation: replace a source range with display text, keeping
    /// the source in the span's hidden string. Complete `Insert` spans inside
    /// the range are absorbed; partial/`Replace` overlaps are rejected.
    pub fn add_replace_span(
        &mut self,
        source_start: SourcePos,
        source_end: SourcePos,
        text: &str,
        face: Option<FaceId>,
        access: VirtualAccess,
    ) -> Result<SpanId> {
        self.ensure_virtual_writable()?;
        let display_len = self.len();
        let source_len = self.spans.source_len_for(display_len);
        if source_start > source_end || source_end.get() > source_len {
            return Err(CoreError::RegionMismatch);
        }
        let start = self
            .spans
            .display_of_source_biased_live(source_start, Bias::Before, display_len)
            .ok_or(CoreError::RegionMismatch)?;
        let end = self
            .spans
            .display_of_source_biased_live(source_end, Bias::Before, display_len)
            .ok_or(CoreError::RegionMismatch)?;
        if start > end {
            return Err(CoreError::RegionMismatch);
        }
        if self.spans.has_empty_span_in(start, end) {
            return Err(VirtualError::Overlap { start: start.get() }.into());
        }
        let mut absorbed = Vec::new();
        let mut hidden = String::with_capacity(source_end.get() - source_start.get());
        let mut cursor = start;
        for span in self.spans.overlapping_live(start, end) {
            if span.is_insert() && start <= span.range.start && span.range.end <= end {
                hidden.push_str(
                    &self
                        .rope
                        .slice(cursor.get()..span.range.start.get())
                        .to_string(),
                );
                cursor = span.range.end;
                absorbed.push(span.id);
            } else {
                return Err(CoreError::RegionMismatch);
            }
        }
        hidden.push_str(&self.rope.slice(cursor.get()..end.get()).to_string());
        let inserted = text.chars().count();
        let spec = SpanSpec::replace(
            CharRange::new(start, start + inserted),
            hidden,
            face,
            access,
        );
        let new_len = self.len() - (end - start) + inserted;
        self.spans.validate_replace(&spec, new_len, start)?;
        let id = self.spans.reserve_id()?;
        for id in absorbed {
            self.spans.remove(id);
        }
        self.provider_delete_display(start, end);
        self.provider_insert_display(start, text, Bias::After);
        self.spans.insert_span(id, spec);
        Ok(id)
    }

    /// Provider operation: remove a span. `Insert` text disappears; a
    /// `Replace` stand-in is swapped back for its hidden source text. Source
    /// text itself is unchanged.
    pub fn remove_span(&mut self, id: SpanId) -> Result<()> {
        self.ensure_virtual_writable()?;
        let hidden_source_start = match self.spans.get(id) {
            Some(span) if matches!(span.kind, SpanKind::Replace { .. }) => Some(
                self.projection()
                    .source_range_of_span(id)
                    .ok_or(CoreError::StaleUndoTarget)?
                    .start
                    .get(),
            ),
            Some(_) => None,
            None => return Err(VirtualError::UnknownSpan(id.get()).into()),
        };
        let span = self
            .spans
            .remove(id)
            .ok_or(VirtualError::UnknownSpan(id.get()))?;
        match span.kind {
            SpanKind::Insert => {
                self.provider_delete_display(span.range.start, span.range.end);
            }
            SpanKind::Replace { hidden } => {
                self.provider_delete_display(span.range.start, span.range.end);
                let source_offset = hidden_source_start.ok_or(CoreError::StaleUndoTarget)?;
                self.provider_insert_display_at_source(
                    span.range.start,
                    &hidden,
                    source_offset,
                    Bias::Before,
                )?;
            }
        }
        Ok(())
    }

    pub fn set_span_access(&mut self, id: SpanId, access: VirtualAccess) -> Result<()> {
        self.spans.set_access(id, access)?;
        self.normalize_cursor();
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    /// Cycle the cursor through the regions that share the current display
    /// gap: `Real` first, then enterable spans by start. Returns false when
    /// there is no second region.
    pub fn toggle_point_region(&mut self) -> bool {
        let point = self.point;
        let mut candidates = Vec::new();
        if self.spans.strictly_containing(point).is_none() {
            candidates.push(Region::Real);
        }
        for span in self.spans.boundary_spans(point) {
            if span.access.enterable() {
                candidates.push(Region::Virtual(span.id));
            }
        }
        if candidates.len() < 2 {
            return false;
        }
        let current = candidates
            .iter()
            .position(|region| *region == self.point_region)
            .unwrap_or(0);
        let next = candidates[(current + 1) % candidates.len()];
        let (point, region) = self.spans.normalize_region(point, next, self.len());
        self.point = point;
        self.point_region = region;
        true
    }

    pub fn span(&self, id: SpanId) -> Option<&VirtualSpan> {
        self.spans.get(id)
    }

    pub fn span_text(&self, id: SpanId) -> Option<String> {
        self.spans.get(id).map(|span| {
            self.rope
                .slice(span.range.start.get()..span.range.end.get())
                .to_string()
        })
    }

    fn provider_insert_display(&mut self, pos: CharPos, text: &str, bias: Bias) {
        let inserted = text.chars().count();
        if inserted == 0 {
            return;
        }
        self.rope.insert(pos.get(), text);
        self.markers.after_insert(pos, inserted);
        self.overlays.after_insert(pos, inserted);
        self.spans.after_insert_gap(pos, inserted, bias);
        if pos < self.point {
            self.point += inserted;
        }
        self.normalize_cursor();
        self.version = self.version.wrapping_add(1);
    }

    fn provider_insert_display_at_source(
        &mut self,
        pos: CharPos,
        text: &str,
        source_offset: usize,
        bias: Bias,
    ) -> Result<()> {
        let inserted = text.chars().count();
        if inserted == 0 {
            return Ok(());
        }
        let source_at_pos = self
            .projection()
            .source_of_display(pos)
            .ok_or(CoreError::RegionMismatch)?
            .get();
        self.rope.insert(pos.get(), text);
        self.markers.after_insert(pos, inserted);
        self.overlays.after_insert(pos, inserted);
        self.spans
            .after_insert_gap_split(pos, inserted, source_at_pos, source_offset, bias);
        if pos < self.point {
            self.point += inserted;
        }
        self.normalize_cursor();
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    fn provider_delete_display(&mut self, start: CharPos, end: CharPos) {
        if start >= end {
            return;
        }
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
        self.version = self.version.wrapping_add(1);
    }

    /// True when the edit intersects a virtual span or inserts strictly inside
    /// one. Batches that stay in real text use this to reject touching spans.
    pub fn edit_touches_virtual(&self, edit: &TextEdit) -> bool {
        let start = edit.range.start;
        let end = edit.range.end;
        self.spans.strictly_containing(start).is_some()
            || self.spans.overlapping(start, end).next().is_some()
            || (start < end
                && self
                    .spans
                    .boundary_spans(start)
                    .any(|span| span.range.is_empty() && span.range.start == start))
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
        self.ensure_source_writable()?;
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

    fn raw_insert(&mut self, pos: CharPos, text: &str, insertion: GapInsertion) {
        let inserted = text.chars().count();
        self.rope.insert(pos.get(), text);
        self.markers.after_insert(pos, inserted);
        self.overlays.after_insert(pos, inserted);
        match insertion {
            GapInsertion::Bias(bias) => self.spans.after_insert_gap(pos, inserted, bias),
            GapInsertion::Source {
                offset,
                source_at_pos,
                bias,
            } => self
                .spans
                .after_insert_gap_split(pos, inserted, source_at_pos, offset, bias),
        }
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

    fn raw_insert_virtual(&mut self, span: SpanId, pos: CharPos, text: &str) -> Result<()> {
        let inserted = text.chars().count();
        if inserted == 0 {
            return Ok(());
        }
        self.spans.after_insert_virtual(span, inserted)?;
        self.rope.insert(pos.get(), text);
        self.markers.after_insert(pos, inserted);
        self.overlays.after_insert(pos, inserted);
        if pos <= self.point {
            self.point += inserted;
        }
        self.normalize_cursor();
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    fn raw_delete_virtual(&mut self, start: CharPos, end: CharPos) {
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
        self.version = self.version.wrapping_add(1);
    }

    fn check_group_writable(&self, group: &UndoGroup) -> Result<()> {
        if group.source_touched {
            self.ensure_source_writable()?;
        }
        if !group.removed_folds.is_empty()
            || group
                .edits
                .iter()
                .any(|edit| matches!(edit.target, UndoTarget::Virtual { .. }))
        {
            self.ensure_virtual_writable()?;
        }
        Ok(())
    }

    pub fn undo(&mut self) -> Result<Option<CharPos>> {
        let Some(group) = self.undo.undo() else {
            return Ok(None);
        };
        if let Err(error) = self.check_group_writable(&group) {
            self.undo.restore_undo(group);
            return Err(error);
        }
        let inverse = match self.apply_group_transactional(&group, false) {
            Ok(inverse) => inverse,
            Err(error) => {
                self.undo.restore_undo(group);
                return Err(error);
            }
        };
        self.undo.set_redo_edits(inverse);
        Ok(Some(self.point))
    }

    pub fn redo(&mut self) -> Result<Option<CharPos>> {
        let Some(group) = self.undo.redo() else {
            return Ok(None);
        };
        if let Err(error) = self.check_group_writable(&group) {
            self.undo.restore_redo(group);
            return Err(error);
        }
        if let Err(error) = self.apply_group_transactional(&group, true) {
            self.undo.restore_redo(group);
            return Err(error);
        }
        Ok(Some(self.point))
    }

    /// Apply a group to a detached copy, then adopt it. A mapping failure
    /// leaves the buffer and both undo stacks untouched. Returns the recipe
    /// that reverses the applied direction.
    fn apply_group_transactional(&mut self, group: &UndoGroup, forward: bool) -> Result<Vec<Edit>> {
        let log = std::mem::take(&mut self.undo);
        let mut probe = self.clone();
        self.undo = log;
        let inverse = probe.apply_group_collect(group, forward)?;
        let (point, region) = if forward {
            (group.point_after, group.region_after)
        } else {
            (group.point_before, group.region_before)
        };
        probe.restore_cursor(point, region);
        if group.source_touched {
            probe.modified = true;
        }
        probe.version = probe.version.wrapping_add(1);
        probe.undo = std::mem::take(&mut self.undo);
        *self = probe;
        Ok(inverse)
    }

    fn apply_group_collect(&mut self, group: &UndoGroup, forward: bool) -> Result<Vec<Edit>> {
        if forward {
            self.remove_removed_folds(&group.removed_folds)?;
        }
        let mut blocks = Vec::new();
        if forward {
            for edit in &group.edits {
                blocks.extend(self.apply_edit_collect(edit, true)?);
            }
        } else {
            for edit in group.edits.iter().rev() {
                blocks.extend(self.apply_edit_collect(edit, false)?);
            }
        }
        if !forward {
            self.restore_removed_folds(&group.removed_folds)?;
        }
        let mut inverse = Vec::new();
        for block in blocks.into_iter().rev() {
            inverse.extend(block);
        }
        Ok(inverse)
    }

    fn remove_removed_folds(&mut self, folds: &[FoldRecord]) -> Result<()> {
        for record in folds {
            let span = self
                .spans
                .get(record.id)
                .ok_or(CoreError::StaleUndoTarget)?;
            if !span.range.is_empty() || span.kind.hidden() != Some(record.hidden.as_str()) {
                return Err(CoreError::StaleUndoTarget);
            }
            self.remove_span(record.id)?;
        }
        Ok(())
    }

    fn restore_removed_folds(&mut self, folds: &[FoldRecord]) -> Result<()> {
        let mut ordered: Vec<&FoldRecord> = folds.iter().collect();
        ordered.sort_by_key(|record| (record.source_start, record.id));
        for record in ordered {
            self.restore_fold(record)?;
        }
        Ok(())
    }

    fn restore_fold(&mut self, record: &FoldRecord) -> Result<()> {
        if self.spans.get(record.id).is_some() {
            return Err(CoreError::StaleUndoTarget);
        }
        let hidden_len = record.hidden.chars().count();
        let source_end = record
            .source_start
            .checked_add(hidden_len)
            .ok_or(CoreError::StaleUndoTarget)?;
        let (start, end) = {
            let projection = self.projection();
            if source_end > projection.source_len() {
                return Err(CoreError::StaleUndoTarget);
            }
            let slice = projection.source_slice(CharRange::new(
                CharPos::new(record.source_start),
                CharPos::new(source_end),
            ));
            if slice != record.hidden {
                return Err(CoreError::StaleUndoTarget);
            }
            let start = projection
                .display_of_source_biased(SourcePos::new(record.source_start), Bias::Before)
                .ok_or(CoreError::StaleUndoTarget)?;
            let end = projection
                .display_of_source_biased(SourcePos::new(source_end), Bias::Before)
                .ok_or(CoreError::StaleUndoTarget)?;
            if start > end || end - start != hidden_len {
                return Err(CoreError::StaleUndoTarget);
            }
            if self.spans.overlapping(start, end).next().is_some() {
                return Err(CoreError::StaleUndoTarget);
            }
            (start, end)
        };
        if !self
            .rope
            .slice(start.get()..end.get())
            .chars()
            .eq(record.hidden.chars())
        {
            return Err(CoreError::StaleUndoTarget);
        }
        self.provider_delete_display(start, end);
        let spec = SpanSpec::replace(
            CharRange::new(start, start),
            record.hidden.clone(),
            record.face,
            record.access,
        );
        self.spans.insert_span(record.id, spec);
        self.normalize_cursor();
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    /// Run the delete half then the insert half of one edit, returning the
    /// inverse blocks in execution order. The caller reverses block order so
    /// the inverse runs last-operation-first.
    fn apply_edit_collect(&mut self, edit: &Edit, forward: bool) -> Result<Vec<Vec<Edit>>> {
        let (delete_len, insert_text) = if forward {
            (edit.removed_len(), edit.inserted.as_str())
        } else {
            (edit.inserted_len(), edit.removed.as_str())
        };
        let mut inverse = Vec::new();
        if delete_len > 0 {
            inverse.push(self.delete_target_collect(edit.target, delete_len)?);
        }
        if !insert_text.is_empty() {
            self.insert_target(edit.target, insert_text)?;
            inverse.push(vec![Edit {
                target: edit.target,
                inserted: String::new(),
                removed: insert_text.to_string(),
            }]);
        }
        Ok(inverse)
    }

    fn delete_target_collect(&mut self, target: UndoTarget, len: usize) -> Result<Vec<Edit>> {
        match target {
            UndoTarget::Source(anchor) => {
                let end_offset = anchor
                    .offset
                    .checked_add(len)
                    .ok_or(CoreError::StaleUndoTarget)?;
                let projection = self.projection();
                let start = projection
                    .display_of_source_anchor(anchor)
                    .ok_or(CoreError::StaleUndoTarget)?;
                let end = projection
                    .display_of_source_anchor(SourceAnchor {
                        offset: end_offset,
                        zero_spans_before: 0,
                    })
                    .ok_or(CoreError::StaleUndoTarget)?;
                if start > end {
                    return Err(CoreError::StaleUndoTarget);
                }
                self.delete_source_range_collect(start, end)
            }
            UndoTarget::Virtual { span, offset } => {
                let (span, start, end) = {
                    let span = self.spans.get(span).ok_or(CoreError::StaleUndoTarget)?;
                    let start = span.range.start + offset;
                    let end = start + len;
                    if end > span.range.end {
                        return Err(CoreError::StaleUndoTarget);
                    }
                    (span.id, start, end)
                };
                let removed: String = self.rope.slice(start.get()..end.get()).to_string();
                self.raw_delete_virtual(start, end);
                Ok(vec![Edit {
                    target: UndoTarget::Virtual { span, offset },
                    inserted: removed,
                    removed: String::new(),
                }])
            }
        }
    }

    fn insert_target(&mut self, target: UndoTarget, text: &str) -> Result<()> {
        match target {
            UndoTarget::Source(anchor) => {
                let (point, source_at_pos, bias) = {
                    let projection = self.projection();
                    let point = projection
                        .display_of_source_anchor(anchor)
                        .ok_or(CoreError::StaleUndoTarget)?;
                    let source_at_pos = projection
                        .source_of_display(point)
                        .ok_or(CoreError::StaleUndoTarget)?
                        .get();
                    let bias = if self
                        .spans
                        .boundary_spans(point)
                        .any(|span| span.range.is_empty())
                    {
                        Bias::After
                    } else if projection
                        .display_of_source_biased(SourcePos::new(anchor.offset), Bias::Before)
                        == Some(point)
                    {
                        Bias::Before
                    } else {
                        Bias::After
                    };
                    (point, source_at_pos, bias)
                };
                self.raw_insert(
                    point,
                    text,
                    GapInsertion::Source {
                        offset: anchor.offset,
                        source_at_pos,
                        bias,
                    },
                );
                Ok(())
            }
            UndoTarget::Virtual { span, offset } => {
                let span = self.spans.get(span).ok_or(CoreError::StaleUndoTarget)?;
                let point = span.range.start + offset;
                if point > span.range.end {
                    return Err(CoreError::StaleUndoTarget);
                }
                self.raw_insert_virtual(span.id, point, text)
            }
        }
    }

    fn delete_source_range_collect(&mut self, start: CharPos, end: CharPos) -> Result<Vec<Edit>> {
        let segments = self.delete_segments(start, end)?;
        let mut inverse = Vec::new();
        for segment in segments.iter().rev() {
            if let SegmentTarget::Source { anchor } = segment.target {
                self.raw_delete(segment.display.start, segment.display.end);
                inverse.push(Edit {
                    target: UndoTarget::Source(anchor),
                    inserted: segment.removed.clone(),
                    removed: String::new(),
                });
            }
        }
        if inverse.is_empty() {
            return Err(CoreError::StaleUndoTarget);
        }
        inverse.reverse();
        Ok(inverse)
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

    /// Grapheme position on `line`, clamped to the line end.
    pub fn pos_at_grapheme_col(&self, line: usize, column: usize) -> CharPos {
        let (start, end) = self.line_bounds(line);
        let text = self.rope.slice(start.get()..end.get()).to_string();
        let offset: usize = text
            .graphemes(true)
            .take(column)
            .map(|grapheme| grapheme.chars().count())
            .sum();
        start + offset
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

    fn span_chain_starting_at(&self, pos: CharPos) -> Option<CharPos> {
        let start = pos;
        let mut pos = pos;
        loop {
            let next = self
                .spans
                .boundary_spans(pos)
                .filter(|span| span.range.start == pos && span.range.end > pos)
                .map(|span| span.range.end)
                .max();
            match next {
                Some(end) if end > pos => pos = end,
                _ => break,
            }
        }
        if pos != start { Some(pos) } else { None }
    }

    fn next_real_boundary(&self, pos: CharPos) -> Option<CharPos> {
        let mut pos = pos;
        loop {
            if let Some(end) = self.span_chain_starting_at(pos) {
                pos = end;
                continue;
            }
            let next = self.next_boundary(pos);
            if next <= pos {
                return None;
            }
            if let Some(end) = self.span_chain_starting_at(next) {
                return Some(end);
            }
            if let Some(span) = self.spans.strictly_containing(next) {
                pos = span.range.end;
                continue;
            }
            return Some(next);
        }
    }

    fn prev_real_boundary(&self, pos: CharPos) -> Option<CharPos> {
        let mut pos = pos;
        loop {
            let skip = self
                .spans
                .boundary_spans(pos)
                .filter(|span| span.range.end == pos && span.range.start < pos)
                .map(|span| span.range.start)
                .min();
            if let Some(start) = skip
                && start < pos
            {
                pos = start;
                continue;
            }
            let prev = self.prev_boundary(pos);
            if prev >= pos {
                return None;
            }
            if let Some(span) = self.spans.strictly_containing(prev) {
                pos = span.range.start;
                continue;
            }
            return Some(prev);
        }
    }

    pub fn move_graphemes(&mut self, delta: isize) -> CharPos {
        let region = self.point_region;
        let mut pos = self.point;
        for _ in 0..delta.unsigned_abs() {
            let next = match region {
                Region::Virtual(id) => self.spans.get(id).and_then(|span| {
                    if delta >= 0 {
                        let next = self.next_boundary(pos);
                        (next > pos && next <= span.range.end).then_some(next)
                    } else {
                        let prev = self.prev_boundary(pos);
                        (prev < pos && prev >= span.range.start).then_some(prev)
                    }
                }),
                Region::Real => {
                    if delta >= 0 {
                        self.next_real_boundary(pos)
                    } else {
                        self.prev_real_boundary(pos)
                    }
                }
            };
            match next {
                Some(next) => pos = next,
                None => break,
            }
        }
        self.set_point_region(pos, region);
        self.point
    }

    fn display_target(&self, pos: CharPos, forward: bool) -> (CharPos, Region) {
        if let Some(span) = self.spans.strictly_containing(pos) {
            if span.access.enterable() {
                return (pos, Region::Virtual(span.id));
            }
            return if forward {
                (span.range.end, Region::Real)
            } else {
                (span.range.start, Region::Real)
            };
        }
        let boundary = if forward {
            self.spans
                .boundary_spans(pos)
                .find(|span| span.range.start == pos && span.access.enterable())
        } else {
            self.spans
                .boundary_spans(pos)
                .find(|span| span.range.end == pos && span.access.enterable())
        };
        match boundary {
            Some(span) => (pos, Region::Virtual(span.id)),
            None => (pos, Region::Real),
        }
    }

    pub fn move_graphemes_display(&mut self, delta: isize) -> CharPos {
        if delta == 0 {
            return self.point;
        }
        let forward = delta >= 0;
        let mut pos = self.point;
        for _ in 0..delta.unsigned_abs() {
            pos = if forward {
                self.next_boundary(pos)
            } else {
                self.prev_boundary(pos)
            };
        }
        let (pos, region) = self.display_target(pos, forward);
        self.set_point_region(pos, region);
        self.point
    }

    pub fn beginning_of_line(&mut self) -> CharPos {
        let region = self.point_region;
        if let Ok((start, _)) = self.region_line_bounds(self.point, region) {
            self.set_point_region(start, region);
        }
        self.point
    }

    pub fn end_of_line(&mut self) -> CharPos {
        let region = self.point_region;
        if let Ok((_, end)) = self.region_line_bounds(self.point, region) {
            self.set_point_region(end, region);
        }
        self.point
    }

    /// Move `delta` visual lines inside the current region, trying to keep the
    /// display column.
    pub fn move_vertical(&mut self, delta: isize, tab_width: usize) -> CharPos {
        if delta == 0 {
            return self.point;
        }
        let region = self.point_region;
        match region {
            Region::Virtual(id) => {
                let Some(span) = self.spans.get(id) else {
                    return self.point;
                };
                let text: String = self
                    .rope
                    .slice(span.range.start.get()..span.range.end.get())
                    .to_string();
                let offset = self.point - span.range.start;
                let target = vertical_offset(&text, offset, delta, tab_width);
                self.set_point_region(span.range.start + target, region);
            }
            Region::Real => {
                let Some(offset) = self.real_of_display(self.point) else {
                    return self.point;
                };
                let text = self.real_text();
                let target = vertical_offset(&text, offset.get(), delta, tab_width);
                let Some(display) = self
                    .projection()
                    .display_of_real(RealPos::new(target), vertical_bias(delta))
                else {
                    return self.point;
                };
                self.set_point_region(display, region);
            }
        }
        self.point
    }

    pub fn move_vertical_display(&mut self, delta: isize, tab_width: usize) -> CharPos {
        if delta == 0 {
            return self.point;
        }
        let text = self.text();
        let target = vertical_offset(&text, self.point.get(), delta, tab_width);
        let (pos, region) = self.display_target(CharPos::new(target), delta >= 0);
        self.set_point_region(pos, region);
        self.point
    }

    /// Simple word movement: runs of alphanumeric/underscore are one word.
    pub fn move_word(&mut self, direction: isize) -> CharPos {
        let region = self.point_region;
        match region {
            Region::Virtual(id) => {
                let Some(span) = self.spans.get(id) else {
                    return self.point;
                };
                let text: String = self
                    .rope
                    .slice(span.range.start.get()..span.range.end.get())
                    .to_string();
                let offset = self.point - span.range.start;
                let target = word_offset(&text, offset, direction);
                self.set_point_region(span.range.start + target, region);
            }
            Region::Real => {
                let Some(offset) = self.real_of_display(self.point) else {
                    return self.point;
                };
                let text = self.real_text();
                let target = word_offset(&text, offset.get(), direction);
                let Some(display) = self
                    .projection()
                    .display_of_real(RealPos::new(target), vertical_bias(direction))
                else {
                    return self.point;
                };
                self.set_point_region(display, region);
            }
        }
        self.point
    }

    pub fn move_word_display(&mut self, direction: isize) -> CharPos {
        let text = self.text();
        let target = word_offset(&text, self.point.get(), direction);
        let (pos, region) = self.display_target(CharPos::new(target), direction >= 0);
        self.set_point_region(pos, region);
        self.point
    }

    pub fn delete_backward(&mut self) -> Result<Option<String>> {
        let region = self.point_region;
        let start = match region {
            Region::Virtual(id) => {
                let Some(span) = self.spans.get(id) else {
                    return Ok(None);
                };
                let prev = self.prev_boundary(self.point);
                if prev >= self.point || prev < span.range.start {
                    None
                } else {
                    Some(prev)
                }
            }
            Region::Real => self.prev_real_boundary(self.point),
        };
        let Some(start) = start else {
            return Ok(None);
        };
        self.delete_region(start, self.point, region).map(Some)
    }

    pub fn delete_forward(&mut self) -> Result<Option<String>> {
        let region = self.point_region;
        let end = match region {
            Region::Virtual(id) => {
                let Some(span) = self.spans.get(id) else {
                    return Ok(None);
                };
                let next = self.next_boundary(self.point);
                if next <= self.point || next > span.range.end {
                    None
                } else {
                    Some(next)
                }
            }
            Region::Real => self.next_real_boundary(self.point),
        };
        let Some(end) = end else {
            return Ok(None);
        };
        self.delete_region(self.point, end, region).map(Some)
    }

    /// Writes the buffer to its file. A buffer without unsaved edits is left
    /// untouched, so an encoding or EOL style the editor cannot reproduce does
    /// not rewrite the original bytes.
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
        self.ensure_projection_disjoint()?;
        if !force {
            self.ensure_disk_unchanged(&path)?;
        }
        if !self.modified && self.disk.is_some() {
            return Ok(0);
        }
        let (written, fingerprint) =
            encoding::write_file_hashed(&path, &self.source_text(), self.eol, self.encoding)?;
        self.disk = Some(DiskStamp::capture(&path, fingerprint)?);
        self.modified = false;
        self.version = self.version.wrapping_add(1);
        Ok(written)
    }

    fn ensure_projection_disjoint(&self) -> Result<()> {
        match self.spans.first_overlap() {
            Some(start) => Err(VirtualError::Overlap { start: start.get() }.into()),
            None => Ok(()),
        }
    }

    fn ensure_disk_unchanged(&self, path: &Path) -> Result<()> {
        let Some(recorded) = self.disk else {
            return Ok(());
        };
        if !recorded.matches_file(path)? {
            return Err(CoreError::StaleFile(path.to_path_buf()));
        }
        Ok(())
    }

    /// Whether the file on disk differs from the last state this buffer saw.
    pub fn is_stale(&self) -> Result<bool> {
        let (Some(path), Some(recorded)) = (self.file.as_deref(), self.disk) else {
            return Ok(false);
        };
        Ok(!recorded.matches_file(path)?)
    }

    pub fn save_as(&mut self, path: &Path) -> Result<usize> {
        self.ensure_projection_disjoint()?;
        let (written, fingerprint) =
            encoding::write_file_hashed(path, &self.source_text(), self.eol, self.encoding)?;
        self.file = Some(path.to_path_buf());
        self.name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        self.disk = Some(DiskStamp::capture(path, fingerprint)?);
        self.modified = false;
        self.version = self.version.wrapping_add(1);
        Ok(written)
    }

    pub fn insert_file(&mut self, path: &Path) -> Result<usize> {
        self.ensure_source_writable()?;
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

fn vertical_bias(delta: isize) -> Bias {
    if delta >= 0 {
        Bias::After
    } else {
        Bias::Before
    }
}

fn line_bounds_text(text: &str, offset: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let offset = offset.min(chars.len());
    let start = chars[..offset]
        .iter()
        .rposition(|ch| *ch == '\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let end = chars[offset..]
        .iter()
        .position(|ch| *ch == '\n')
        .map(|index| offset + index)
        .unwrap_or(chars.len());
    (start, end)
}

fn vertical_offset(text: &str, offset: usize, delta: isize, tab_width: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let offset = offset.min(len);
    if len == 0 {
        return 0;
    }
    let mut starts = vec![0];
    let mut ends = Vec::new();
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '\n' {
            ends.push(index);
            starts.push(index + 1);
        }
    }
    ends.push(len);
    let line = starts
        .partition_point(|start| *start <= offset)
        .saturating_sub(1);
    let target = (line as isize + delta).clamp(0, starts.len() as isize - 1) as usize;
    if target == line {
        return offset;
    }
    let before: String = chars[starts[line]..offset].iter().collect();
    let column = crate::grapheme::display_width_with_tabs(&before, tab_width);
    let line_text: String = chars[starts[target]..ends[target]].iter().collect();
    let mut pos = starts[target];
    let mut column_now = 0;
    let tab_width = tab_width.max(1);
    for grapheme in line_text.graphemes(true) {
        let width = if grapheme == "\t" {
            tab_width - (column_now % tab_width)
        } else {
            UnicodeWidthStr::width(grapheme)
        };
        if column_now + width > column {
            break;
        }
        column_now += width;
        pos += grapheme.chars().count();
    }
    pos
}

fn word_offset(text: &str, offset: usize, direction: isize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut pos = offset.min(len);
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    if direction >= 0 {
        while pos < len && !is_word(chars[pos]) {
            pos += 1;
        }
        while pos < len && is_word(chars[pos]) {
            pos += 1;
        }
    } else {
        while pos > 0 && !is_word(chars[pos - 1]) {
            pos -= 1;
        }
        while pos > 0 && is_word(chars[pos - 1]) {
            pos -= 1;
        }
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pos::CharRange;
    use crate::virtuals::{SpanSpec, VirtualAccess, VirtualError};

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
        let point = buffer.undo().unwrap().unwrap();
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
    fn unmodified_save_keeps_the_original_bytes() {
        let dir = crate::test_support::dir("buffer-unmodified-save");
        let path = dir.join("mixed.txt");
        let original = b"a\r\nb\r\nc\nd";
        std::fs::write(&path, original).unwrap();

        let mut buffer = Buffer::open(&path).unwrap();
        assert_eq!(buffer.save().unwrap(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn binary_files_open_read_only_and_are_not_rewritten() {
        let dir = crate::test_support::dir("buffer-binary-save");
        let path = dir.join("image.bin");
        let original = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0xff];
        std::fs::write(&path, original).unwrap();

        let mut buffer = Buffer::open(&path).unwrap();
        assert!(buffer.is_read_only());
        assert_eq!(buffer.save().unwrap(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), original);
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
        buffer.undo().unwrap().unwrap();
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

        buffer.set_text("new").unwrap();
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
    fn real_movement_skips_virtual_spans() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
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
        buffer.set_point(p(1));

        assert_eq!(buffer.point_region(), Region::Real);
        assert_eq!(buffer.move_graphemes(1), p(4));
        assert_eq!(buffer.move_graphemes(-1), p(1));
    }

    #[test]
    fn virtual_movement_stays_inside_the_span() {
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
        buffer.set_point_region(p(2), Region::Virtual(span));

        assert_eq!(buffer.move_graphemes(3), p(4));
        assert_eq!(buffer.point_region(), Region::Virtual(span));
        assert_eq!(buffer.move_graphemes(-1), p(3));
    }

    #[test]
    fn cross_region_grapheme_movement_enters_and_leaves() {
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
        buffer.set_point(p(2));

        assert_eq!(buffer.move_graphemes_display(1), p(3));
        assert_eq!(buffer.point_region(), Region::Virtual(span));
        assert_eq!(buffer.move_graphemes_display(1), p(4));
        assert_eq!(buffer.point_region(), Region::Real);
    }

    #[test]
    fn single_character_spans_are_skipped_by_cross_region_grapheme_movement() {
        let mut buffer = Buffer::from_text("t", "abXcd");
        buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(3)),
                    None,
                    VirtualAccess::ReadOnly { enterable: true },
                ),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point(p(2));

        assert_eq!(buffer.move_graphemes_display(1), p(3));
        assert_eq!(buffer.point_region(), Region::Real);
    }

    #[test]
    fn toggle_cycles_between_real_and_enterable_spans() {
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
        buffer.set_point(p(2));

        assert!(buffer.toggle_point_region());
        assert_eq!(buffer.point_region(), Region::Virtual(span));
        assert!(buffer.toggle_point_region());
        assert_eq!(buffer.point_region(), Region::Real);
    }

    #[test]
    fn region_local_delete_skips_other_regions() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(CharRange::new(p(2), p(4)), None, VirtualAccess::Editable),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point(p(4));
        buffer.point_region = Region::Real;

        assert_eq!(buffer.delete_backward().unwrap(), Some("b".to_string()));
        assert_eq!(buffer.text(), "aXYcd");
        assert_eq!(buffer.source_text(), "acd");
        assert!(buffer.spans.get(span).is_some());
    }

    #[test]
    fn virtual_vertical_movement_uses_the_span_text() {
        let mut buffer = Buffer::from_text("t", "abX\nYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(5)),
                    None,
                    VirtualAccess::ReadOnly { enterable: true },
                ),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point_region(p(2), Region::Virtual(span));

        assert_eq!(buffer.move_vertical(1, 8), p(4));
        assert_eq!(buffer.point_region(), Region::Virtual(span));
    }

    #[test]
    fn real_word_movement_skips_virtual_spans() {
        let mut buffer = Buffer::from_text("t", "abXY cd");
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
        buffer.set_point(p(0));

        assert_eq!(buffer.move_word(1), p(4));
        assert_eq!(buffer.point_region(), Region::Real);
    }

    #[test]
    fn selection_region_requires_matching_mark_and_point_regions() {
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
        buffer.set_point(p(1));
        buffer.set_mark(p(1));
        buffer.set_point_region(p(3), Region::Virtual(span));

        assert!(matches!(
            buffer.selection_region(),
            Err(CoreError::RegionMismatch)
        ));

        buffer.set_mark(p(3));
        assert_eq!(
            buffer.selection_region().unwrap(),
            Some(Region::Virtual(span))
        );
        assert_eq!(
            buffer
                .region_substring(p(2), p(4), Region::Virtual(span))
                .unwrap(),
            "XY"
        );
    }

    #[test]
    fn source_version_tracks_source_edits() {
        let mut buffer = Buffer::from_text("t", "a");
        let before = buffer.source_version;
        buffer.insert(p(1), "b").unwrap();
        assert!(buffer.source_version > before);
    }

    #[test]
    fn real_region_delete_skips_virtual_text() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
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
        buffer.set_point(p(1));

        assert_eq!(
            buffer.delete_region(p(1), p(5), Region::Real).unwrap(),
            "bc"
        );
        assert_eq!(buffer.text(), "aXYd");
        assert_eq!(buffer.source_text(), "ad");
        assert_eq!(
            buffer.spans.get(span).unwrap().range,
            CharRange::new(p(1), p(3))
        );

        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "abXYcd");
        assert_eq!(buffer.source_text(), "abcd");
    }

    #[test]
    fn real_region_delete_removes_pure_fold_and_hidden_source() {
        let mut buffer = Buffer::from_text("t", "abcde");
        buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(3),
                "",
                None,
                VirtualAccess::ReadOnly { enterable: true },
            )
            .unwrap();
        assert_eq!(buffer.text(), "ade");
        assert_eq!(buffer.source_text(), "abcde");
        buffer.set_point(p(0));

        buffer.delete_region(p(0), p(3), Region::Real).unwrap();
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.source_text(), "");
        assert_eq!(buffer.spans.len(), 0);
        assert!(buffer.modified);
    }

    #[test]
    fn real_region_delete_removes_fold_at_the_buffer_end() {
        let mut buffer = Buffer::from_text("t", "abc");
        buffer
            .add_replace_span(
                SourcePos::new(2),
                SourcePos::new(3),
                "",
                None,
                VirtualAccess::ReadOnly { enterable: true },
            )
            .unwrap();
        assert_eq!(buffer.text(), "ab");
        buffer.set_point(p(0));

        buffer.delete_region(p(0), p(2), Region::Real).unwrap();
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.source_text(), "");
        assert_eq!(buffer.spans.len(), 0);
    }

    #[test]
    fn real_region_delete_keeps_fold_outside_the_range() {
        let mut buffer = Buffer::from_text("t", "abcde");
        buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(2),
                "",
                None,
                VirtualAccess::ReadOnly { enterable: true },
            )
            .unwrap();
        assert_eq!(buffer.text(), "acde");
        buffer.set_point(p(2));

        buffer.delete_region(p(2), p(4), Region::Real).unwrap();
        assert_eq!(buffer.text(), "ac");
        assert_eq!(buffer.source_text(), "abc");
        assert_eq!(buffer.spans.len(), 1);
    }

    #[test]
    fn virtual_region_edits_are_display_only_and_undoable() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(CharRange::new(p(2), p(4)), None, VirtualAccess::Editable),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point_region(p(2), Region::Virtual(span));
        let source_version = buffer.source_version;

        buffer
            .insert_region(p(3), "Q", Region::Virtual(span))
            .unwrap();
        assert_eq!(buffer.text(), "abXQYcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.source_version, source_version);
        assert!(!buffer.modified);

        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "abXYcd");
        assert_eq!(buffer.point_region(), Region::Virtual(span));
        assert!(!buffer.modified);

        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "abXQYcd");
        assert_eq!(buffer.source_version, source_version);
    }

    #[test]
    fn read_only_virtual_edits_error_without_changes() {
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
        let text = buffer.text();

        assert!(matches!(
            buffer.insert_region(p(3), "Q", Region::Virtual(span)),
            Err(CoreError::VirtualReadOnly(_))
        ));
        assert_eq!(buffer.text(), text);
        assert!(matches!(
            buffer.delete_region(p(3), p(4), Region::Virtual(span)),
            Err(CoreError::VirtualReadOnly(_))
        ));
        assert_eq!(buffer.text(), text);
    }

    #[test]
    fn undo_restores_routed_cursor_after_a_span_shift() {
        let mut buffer = Buffer::from_text("t", "abcd");
        buffer.set_point(p(2));
        buffer.insert(p(2), "X").unwrap();
        assert_eq!(buffer.point(), p(3));

        buffer
            .add_insert_span(
                p(0),
                "ZZ",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        assert_eq!(buffer.text(), "ZZabXcd");
        assert_eq!(buffer.point(), p(5));

        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "ZZabcd");
        assert_eq!(buffer.point(), p(4));
    }

    #[test]
    fn provider_insert_bypasses_undo_and_source_version() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let source_version = buffer.source_version;
        let span = buffer
            .add_insert_span(p(2), "XY", None, VirtualAccess::Editable)
            .unwrap();

        assert_eq!(buffer.text(), "abXYcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.source_version, source_version);
        assert!(!buffer.modified);
        assert!(!buffer.can_undo());
        assert_eq!(buffer.span_text(span).as_deref(), Some("XY"));

        buffer.remove_span(span).unwrap();
        assert_eq!(buffer.text(), "abcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.source_version, source_version);
        assert!(!buffer.modified);
    }

    #[test]
    fn provider_replace_absorbs_insert_spans_and_restores() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let insert = buffer
            .add_insert_span(
                p(1),
                "XY",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        let replace = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(3),
                "R",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();

        assert_eq!(buffer.text(), "aRd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.real_text(), "ad");
        assert!(buffer.span(insert).is_none());
        assert_eq!(buffer.span_text(replace).as_deref(), Some("R"));

        buffer.remove_span(replace).unwrap();
        assert_eq!(buffer.text(), "abcd");
        assert_eq!(buffer.source_text(), "abcd");
    }

    #[test]
    fn provider_access_change_normalizes_the_cursor() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let span = buffer
            .add_insert_span(p(2), "XY", None, VirtualAccess::Editable)
            .unwrap();
        buffer.set_point_region(p(3), Region::Virtual(span));
        buffer
            .set_span_access(span, VirtualAccess::ReadOnly { enterable: false })
            .unwrap();

        assert_eq!(buffer.point_region(), Region::Real);
        assert_eq!(buffer.point(), p(2));
    }

    #[test]
    fn undo_fails_when_the_virtual_span_is_gone() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(CharRange::new(p(2), p(4)), None, VirtualAccess::Editable),
                buffer.len(),
            )
            .unwrap();
        buffer.set_point_region(p(3), Region::Virtual(span));
        buffer
            .insert_region(p(3), "Q", Region::Virtual(span))
            .unwrap();
        buffer.spans.remove(span);
        let text = buffer.text();

        assert!(matches!(buffer.undo(), Err(CoreError::StaleUndoTarget)));
        assert_eq!(buffer.text(), text);
        assert!(buffer.can_undo());
    }

    #[test]
    fn region_operations_report_unknown_spans() {
        let mut buffer = Buffer::from_text("t", "abXYcd");
        let span = buffer
            .spans
            .add(
                SpanSpec::insert(CharRange::new(p(2), p(4)), None, VirtualAccess::Editable),
                buffer.len(),
            )
            .unwrap();
        buffer.spans.remove(span);
        let region = Region::Virtual(span);
        let is_unknown = |error: CoreError| matches!(error, CoreError::Virtual(VirtualError::UnknownSpan(id)) if id == span.get());

        assert!(is_unknown(
            buffer.region_substring(p(2), p(3), region).unwrap_err()
        ));
        assert!(is_unknown(
            buffer.region_line_bounds(p(2), region).unwrap_err()
        ));
        assert!(is_unknown(buffer.region_end(region).unwrap_err()));
        assert!(is_unknown(
            buffer.insert_region(p(2), "Q", region).unwrap_err()
        ));
        assert!(is_unknown(
            buffer.delete_region(p(2), p(3), region).unwrap_err()
        ));
    }

    #[test]
    fn read_only_allows_virtual_edits_but_blocks_source_and_realize() {
        let mut buffer = Buffer::from_text("t", "abc");
        buffer.set_read_only(true);

        assert!(matches!(buffer.insert(p(0), "x"), Err(CoreError::ReadOnly)));
        assert!(matches!(
            buffer.delete(p(0), p(1)),
            Err(CoreError::ReadOnly)
        ));
        assert_eq!(buffer.text(), "abc");

        let span = buffer
            .add_insert_span(p(1), "XY", None, VirtualAccess::Editable)
            .unwrap();
        assert_eq!(buffer.text(), "aXYbc");
        buffer
            .insert_region(p(2), "Q", Region::Virtual(span))
            .unwrap();
        assert_eq!(buffer.text(), "aXQYbc");
        assert_eq!(buffer.source_text(), "abc");

        buffer.undo_boundary();
        buffer
            .delete_region(p(2), p(3), Region::Virtual(span))
            .unwrap();
        assert_eq!(buffer.text(), "aXYbc");
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "aXQYbc");

        assert!(matches!(
            buffer.insert_region(p(0), "z", Region::Real),
            Err(CoreError::ReadOnly)
        ));
        assert!(matches!(
            buffer.delete_region(p(2), p(3), Region::Real),
            Err(CoreError::ReadOnly)
        ));
        assert_eq!(buffer.source_text(), "abc");

        buffer.remove_span(span).unwrap();
        assert_eq!(buffer.text(), "abc");
        assert!(matches!(
            buffer.set_text("rendered"),
            Err(CoreError::ReadOnly)
        ));
        assert_eq!(buffer.text(), "abc");
        assert!(buffer.is_read_only());
    }

    #[test]
    fn read_only_replace_spans_keep_source_until_realized() {
        let mut buffer = Buffer::from_text("t", "hello");
        buffer.set_read_only(true);
        let span = buffer
            .add_replace_span(
                SourcePos::new(0),
                SourcePos::new(5),
                "hi",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();

        assert_eq!(buffer.text(), "hi");
        assert_eq!(buffer.source_text(), "hello");
        assert!(matches!(
            buffer.insert_region(p(0), "x", Region::Real),
            Err(CoreError::ReadOnly)
        ));
        buffer.remove_span(span).unwrap();
        assert_eq!(buffer.text(), "hello");
    }

    #[test]
    fn locked_rejects_virtual_and_source_edits() {
        let mut buffer = Buffer::from_text("t", "abc");
        let span = buffer
            .add_insert_span(p(1), "XY", None, VirtualAccess::Editable)
            .unwrap();
        buffer.set_edit_mode(BufferEditMode::Locked);

        assert!(matches!(
            buffer.insert_region(p(2), "Q", Region::Virtual(span)),
            Err(CoreError::Locked)
        ));
        assert!(matches!(buffer.remove_span(span), Err(CoreError::Locked)));
        assert!(matches!(
            buffer.add_insert_span(p(0), "z", None, VirtualAccess::Editable),
            Err(CoreError::Locked)
        ));
        assert!(matches!(buffer.insert(p(0), "x"), Err(CoreError::Locked)));
        assert!(matches!(buffer.delete(p(0), p(1)), Err(CoreError::Locked)));
        assert_eq!(buffer.source_text(), "abc");
    }

    #[test]
    fn undo_redo_undo_replays_insert_and_delete_once() {
        let mut buffer = Buffer::new("t");
        buffer.insert(p(0), "abc").unwrap();
        assert!(buffer.undo().unwrap().is_some());
        assert_eq!(buffer.text(), "");
        assert!(buffer.redo().unwrap().is_some());
        assert_eq!(buffer.text(), "abc");
        assert!(buffer.undo().unwrap().is_some());
        assert_eq!(buffer.text(), "");

        let mut buffer = Buffer::from_text("t", "ab");
        buffer.delete(p(0), p(1)).unwrap();
        assert_eq!(buffer.text(), "b");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "ab");
        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "b");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "ab");
    }

    #[test]
    fn undo_redo_undo_replays_insert_region_once() {
        let mut buffer = Buffer::from_text("t", "ab");
        buffer.insert_region(p(1), "X", Region::Real).unwrap();
        assert_eq!(buffer.text(), "aXb");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "ab");
        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "aXb");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "ab");

        let span = buffer
            .add_insert_span(p(0), "XX", None, VirtualAccess::Editable)
            .unwrap();
        buffer
            .insert_region(p(1), "Q", Region::Virtual(span))
            .unwrap();
        assert_eq!(buffer.text(), "XQXab");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "XXab");
        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "XQXab");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "XXab");
        assert_eq!(buffer.source_text(), "ab");
    }

    #[test]
    fn editing_inside_insert_span_shifts_later_spans_and_keeps_saved_source() {
        let dir = crate::test_support::dir("buffer-virtual-save");
        let path = dir.join("doc.txt");
        fs::write(&path, "ab").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let insert = buffer
            .add_insert_span(p(0), "XX", None, VirtualAccess::Editable)
            .unwrap();
        let replace = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(2),
                "Z",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        assert_eq!(buffer.text(), "XXaZ");
        assert_eq!(buffer.source_text(), "ab");

        buffer
            .insert_region(p(1), "Q", Region::Virtual(insert))
            .unwrap();
        assert_eq!(buffer.text(), "XQXaZ");
        assert_eq!(buffer.source_text(), "ab");
        assert_eq!(
            buffer.spans.get(replace).unwrap().range,
            CharRange::new(p(4), p(5))
        );

        buffer.modified = true;
        buffer.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "ab");
    }

    #[test]
    fn undoing_deleted_insert_span_shifts_the_following_span() {
        let mut buffer = Buffer::from_text("t", "ab");
        let first = buffer
            .add_insert_span(p(0), "XX", None, VirtualAccess::Editable)
            .unwrap();
        let second = buffer
            .add_insert_span(p(2), "Y", None, VirtualAccess::Editable)
            .unwrap();
        assert_eq!(buffer.text(), "XXYab");
        assert_eq!(buffer.source_text(), "ab");

        assert_eq!(
            buffer
                .delete_region(p(0), p(2), Region::Virtual(first))
                .unwrap(),
            "XX"
        );
        assert_eq!(buffer.text(), "Yab");
        assert_eq!(
            buffer.spans.get(first).unwrap().range,
            CharRange::new(p(0), p(0))
        );
        assert_eq!(
            buffer.spans.get(second).unwrap().range,
            CharRange::new(p(0), p(1))
        );

        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "XXYab");
        assert_eq!(buffer.source_text(), "ab");
        assert_eq!(
            buffer.spans.get(first).unwrap().range,
            CharRange::new(p(0), p(2))
        );
        assert_eq!(
            buffer.spans.get(second).unwrap().range,
            CharRange::new(p(2), p(3))
        );
    }

    #[test]
    fn failed_undo_leaves_point_version_markers_and_stacks_unchanged() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let marker = buffer.add_marker(p(4), InsertionType::Before);
        let span = buffer
            .add_insert_span(p(1), "XY", None, VirtualAccess::Editable)
            .unwrap();
        buffer.set_point_region(p(2), Region::Virtual(span));
        buffer
            .insert_region(p(2), "Q", Region::Virtual(span))
            .unwrap();
        buffer.remove_span(span).unwrap();

        let before = (
            buffer.text(),
            buffer.point(),
            buffer.point_region(),
            buffer.version,
            buffer.source_version,
            buffer.markers.get(marker),
            buffer.modified,
            buffer.can_undo(),
            buffer.can_redo(),
        );
        assert!(matches!(buffer.undo(), Err(CoreError::StaleUndoTarget)));
        assert_eq!(
            (
                buffer.text(),
                buffer.point(),
                buffer.point_region(),
                buffer.version,
                buffer.source_version,
                buffer.markers.get(marker),
                buffer.modified,
                buffer.can_undo(),
                buffer.can_redo(),
            ),
            before
        );
    }

    #[test]
    fn failed_redo_leaves_point_version_markers_and_stacks_unchanged() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let marker = buffer.add_marker(p(4), InsertionType::Before);
        let span = buffer
            .add_insert_span(p(1), "XY", None, VirtualAccess::Editable)
            .unwrap();
        buffer.set_point_region(p(2), Region::Virtual(span));
        buffer
            .insert_region(p(2), "Q", Region::Virtual(span))
            .unwrap();
        buffer.undo().unwrap().unwrap();
        buffer.remove_span(span).unwrap();

        let before = (
            buffer.text(),
            buffer.point(),
            buffer.point_region(),
            buffer.version,
            buffer.source_version,
            buffer.markers.get(marker),
            buffer.modified,
            buffer.can_undo(),
            buffer.can_redo(),
        );
        assert!(matches!(buffer.redo(), Err(CoreError::StaleUndoTarget)));
        assert_eq!(
            (
                buffer.text(),
                buffer.point(),
                buffer.point_region(),
                buffer.version,
                buffer.source_version,
                buffer.markers.get(marker),
                buffer.modified,
                buffer.can_undo(),
                buffer.can_redo(),
            ),
            before
        );
    }

    #[test]
    fn save_refuses_an_overlapping_projection() {
        let dir = crate::test_support::dir("buffer-corrupt-projection");
        let mut buffer = Buffer::from_text("t", "abcd");
        buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(1), p(2)),
                    None,
                    VirtualAccess::ReadOnly { enterable: false },
                ),
                buffer.len(),
            )
            .unwrap();
        let second = buffer
            .spans
            .add(
                SpanSpec::insert(
                    CharRange::new(p(2), p(3)),
                    None,
                    VirtualAccess::ReadOnly { enterable: false },
                ),
                buffer.len(),
            )
            .unwrap();
        buffer
            .spans
            .set_range_for_test(second, CharRange::new(p(1), p(2)));
        buffer.file = Some(dir.join("doc.txt"));
        buffer.modified = true;

        assert!(matches!(
            buffer.save(),
            Err(CoreError::Virtual(VirtualError::Overlap { .. }))
        ));
        assert!(!dir.join("doc.txt").exists());
        let other = dir.join("other.txt");
        assert!(matches!(
            buffer.save_as(&other),
            Err(CoreError::Virtual(VirtualError::Overlap { .. }))
        ));
        assert!(!other.exists());
    }

    #[test]
    fn undo_restores_source_between_two_zero_width_replace_spans() {
        let dir = crate::test_support::dir("buffer-two-zero-width");
        let path = dir.join("doc.txt");
        fs::write(&path, "abcdef").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let first = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(2),
                "",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();
        let second = buffer
            .add_replace_span(
                SourcePos::new(3),
                SourcePos::new(4),
                "",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();
        assert_eq!(buffer.text(), "acef");
        assert_eq!(buffer.source_text(), "abcdef");

        buffer.undo_boundary();
        buffer.delete_region(p(0), p(4), Region::Real).unwrap();
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.source_text(), "");
        assert!(buffer.spans.get(first).is_none());
        assert!(buffer.spans.get(second).is_none());

        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "acef");
        assert_eq!(buffer.source_text(), "abcdef");
        assert_eq!(
            buffer.spans.get(first).unwrap().range,
            CharRange::new(p(1), p(1))
        );
        assert_eq!(
            buffer.spans.get(second).unwrap().range,
            CharRange::new(p(2), p(2))
        );
        buffer.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "abcdef");

        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.source_text(), "");
        assert!(buffer.spans.get(first).is_none());
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "acef");
        assert_eq!(buffer.source_text(), "abcdef");
        assert_eq!(
            buffer.spans.get(first).unwrap().range,
            CharRange::new(p(1), p(1))
        );
        assert_eq!(
            buffer.spans.get(second).unwrap().range,
            CharRange::new(p(2), p(2))
        );
    }

    #[test]
    fn undo_deleted_insert_span_with_zero_width_replace_keeps_spans_ordered() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let insert = buffer
            .add_insert_span(p(1), "XX", None, VirtualAccess::Editable)
            .unwrap();
        buffer.undo_boundary();
        buffer
            .delete_region(p(1), p(3), Region::Virtual(insert))
            .unwrap();
        let replace = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(2),
                "",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();
        assert_eq!(buffer.text(), "acd");

        buffer.undo().unwrap().unwrap();

        assert_eq!(buffer.text(), "aXXcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.spans.first_overlap(), None);
        assert_eq!(
            buffer.spans.get(insert).unwrap().range,
            CharRange::new(p(1), p(3))
        );
        assert_eq!(
            buffer.spans.get(replace).unwrap().range,
            CharRange::new(p(3), p(3))
        );
    }

    #[test]
    fn growing_zero_width_replace_with_tombstone_keeps_spans_ordered() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let replace = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(2),
                "",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();
        let insert = buffer
            .add_insert_span(p(1), "XX", None, VirtualAccess::Editable)
            .unwrap();
        buffer.undo_boundary();
        buffer
            .delete_region(p(1), p(3), Region::Virtual(insert))
            .unwrap();
        buffer
            .insert_region(p(1), "Q", Region::Virtual(replace))
            .unwrap();
        buffer
            .insert_region(p(2), "Z", Region::Virtual(insert))
            .unwrap();

        assert_eq!(buffer.text(), "aQZcd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(buffer.spans.first_overlap(), None);
        assert_eq!(
            buffer.spans.get(replace).unwrap().range,
            CharRange::new(p(1), p(2))
        );
        assert_eq!(
            buffer.spans.get(insert).unwrap().range,
            CharRange::new(p(2), p(3))
        );
    }

    #[test]
    fn undo_and_redo_keep_adjacent_replace_and_insert_anchors() {
        let mut buffer = Buffer::from_text("t", "abcd");
        let replace = buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(3),
                "R",
                None,
                VirtualAccess::Editable,
            )
            .unwrap();
        let insert = buffer
            .add_insert_span(p(2), "VV", None, VirtualAccess::Editable)
            .unwrap();
        assert_eq!(buffer.text(), "aRVVd");
        assert_eq!(buffer.source_text(), "abcd");

        buffer.undo_boundary();
        buffer.delete_region(p(0), p(5), Region::Real).unwrap();
        assert_eq!(buffer.text(), "RVV");
        assert_eq!(buffer.source_text(), "bc");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "aRVVd");
        assert_eq!(buffer.source_text(), "abcd");
        assert_eq!(
            buffer.spans.get(replace).unwrap().range,
            CharRange::new(p(1), p(2))
        );
        assert_eq!(
            buffer.spans.get(insert).unwrap().range,
            CharRange::new(p(2), p(4))
        );

        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "RVV");
        assert_eq!(buffer.source_text(), "bc");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "aRVVd");
        assert_eq!(buffer.source_text(), "abcd");

        buffer.insert_region(p(4), "Q", Region::Real).unwrap();
        assert_eq!(buffer.text(), "aRVVQd");
        assert_eq!(buffer.source_text(), "abcQd");
        buffer.undo().unwrap().unwrap();
        assert_eq!(buffer.text(), "aRVVd");
        assert_eq!(buffer.source_text(), "abcd");
        buffer.redo().unwrap().unwrap();
        assert_eq!(buffer.text(), "aRVVQd");
        assert_eq!(buffer.source_text(), "abcQd");
        assert_eq!(
            buffer.spans.get(replace).unwrap().range,
            CharRange::new(p(1), p(2))
        );
        assert_eq!(
            buffer.spans.get(insert).unwrap().range,
            CharRange::new(p(2), p(4))
        );
    }

    #[test]
    fn streamed_fingerprint_matches_in_memory_fingerprint_across_chunks() {
        let dir = crate::test_support::dir("buffer-fingerprint-chunks");
        let path = dir.join("large.bin");
        let bytes: Vec<u8> = (0..200_000usize).map(|index| (index % 251) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            encoding::fingerprint_file(&path).unwrap(),
            encoding::fingerprint_bytes(&bytes)
        );
    }

    #[cfg(unix)]
    #[test]
    fn permission_change_does_not_mark_file_stale() {
        use std::os::unix::fs::PermissionsExt;

        let dir = crate::test_support::dir("buffer-permission-stale");
        let path = dir.join("doc.txt");
        fs::write(&path, "data").unwrap();
        let buffer = Buffer::open(&path).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(permissions.mode() | 0o100);
        fs::set_permissions(&path, permissions).unwrap();
        assert!(!buffer.is_stale().unwrap());
    }
}
