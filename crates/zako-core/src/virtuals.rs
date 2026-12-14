//! Virtual content attached to a buffer's display text.
//!
//! The buffer stores one display rope; a `VirtualSet` annotates ranges of it.
//! An `Insert` span is display-only text; a `Replace` span is a display
//! stand-in for a hidden source string. The source and real projections are
//! derived on demand, never stored. Positions in this module are display char
//! indices unless the type says `SourcePos` or `RealPos`.

use ropey::Rope;
use thiserror::Error;

use crate::face::FaceId;
use crate::pos::{CharPos, CharRange, RealPos, SourcePos};

/// Stable handle for one virtual span. Ids are never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpanId(u32);

impl SpanId {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Read/write policy for a span. `Editable` implies the cursor may enter;
/// `ReadOnly` can still be enterable or skipped entirely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualAccess {
    Editable,
    ReadOnly { enterable: bool },
}

impl VirtualAccess {
    pub const fn editable(self) -> bool {
        matches!(self, Self::Editable)
    }

    pub const fn enterable(self) -> bool {
        match self {
            Self::Editable => true,
            Self::ReadOnly { enterable } => enterable,
        }
    }
}

/// What the display text in a span means for the source projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// The display text is not part of source.
    Insert,
    /// The display text replaces `hidden`; source keeps `hidden` at this spot.
    Replace { hidden: String },
}

impl SpanKind {
    pub fn is_insert(&self) -> bool {
        matches!(self, Self::Insert)
    }

    pub fn hidden(&self) -> Option<&str> {
        match self {
            Self::Insert => None,
            Self::Replace { hidden } => Some(hidden),
        }
    }
}

/// One annotated display range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualSpan {
    pub id: SpanId,
    pub kind: SpanKind,
    /// Display chars covered by the virtual content; may be empty for a pure fold.
    pub range: CharRange,
    pub face: Option<FaceId>,
    pub access: VirtualAccess,
}

impl VirtualSpan {
    pub fn is_insert(&self) -> bool {
        self.kind.is_insert()
    }

    pub fn source_len(&self) -> usize {
        self.kind
            .hidden()
            .map(|hidden| hidden.chars().count())
            .unwrap_or(0)
    }
}

/// Input for [`VirtualSet::add`].
#[derive(Clone, Debug)]
pub struct SpanSpec {
    pub kind: SpanKind,
    pub range: CharRange,
    pub face: Option<FaceId>,
    pub access: VirtualAccess,
}

impl SpanSpec {
    pub fn insert(range: CharRange, face: Option<FaceId>, access: VirtualAccess) -> Self {
        Self {
            kind: SpanKind::Insert,
            range,
            face,
            access,
        }
    }

    pub fn replace(
        range: CharRange,
        hidden: impl Into<String>,
        face: Option<FaceId>,
        access: VirtualAccess,
    ) -> Self {
        Self {
            kind: SpanKind::Replace {
                hidden: hidden.into(),
            },
            range,
            face,
            access,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VirtualError {
    #[error("virtual span range {start}..{end} is out of bounds (len {len})")]
    BadRange {
        start: usize,
        end: usize,
        len: usize,
    },
    #[error("virtual span overlaps an existing span at {start}")]
    Overlap { start: usize },
    #[error("insert virtual text is empty")]
    EmptyInsert,
    #[error("replace span hides and shows nothing")]
    EmptyReplace,
    #[error("no such virtual span: {0}")]
    UnknownSpan(u32),
    #[error("virtual span ids are exhausted")]
    IdExhausted,
}

/// Sorted, non-overlapping spans. Adjacent ranges are allowed.
#[derive(Clone, Debug, Default)]
pub struct VirtualSet {
    spans: Vec<VirtualSpan>,
    next_id: u32,
}

impl VirtualSet {
    pub fn validate_add(&self, spec: &SpanSpec, display_len: usize) -> Result<(), VirtualError> {
        let start = spec.range.start.get();
        let end = spec.range.end.get();
        if start > end || end > display_len {
            return Err(VirtualError::BadRange {
                start,
                end,
                len: display_len,
            });
        }
        if spec.kind.is_insert() && start == end {
            return Err(VirtualError::EmptyInsert);
        }
        if let SpanKind::Replace { hidden } = &spec.kind
            && start == end
            && hidden.is_empty()
        {
            return Err(VirtualError::EmptyReplace);
        }
        if self.conflicting_span(spec.range).is_some() {
            return Err(VirtualError::Overlap { start });
        }
        Ok(())
    }

    fn first_starting_at_or_after(&self, pos: CharPos) -> usize {
        self.spans.partition_point(|span| span.range.start < pos)
    }

    fn last_visible_starting_before(&self, pos: CharPos) -> Option<&VirtualSpan> {
        self.spans[..self.first_starting_at_or_after(pos)]
            .iter()
            .rev()
            .find(|span| !is_tombstone(span))
    }

    /// The single visible span that would conflict with `range`, found by
    /// binary search. Visible spans are sorted and disjoint, so at most the
    /// neighbour around `range` can conflict.
    fn conflicting_span(&self, range: CharRange) -> Option<&VirtualSpan> {
        if range.is_empty() {
            if let Some(span) = self.strictly_containing(range.start) {
                return Some(span);
            }
            let next = self.spans[self.first_starting_at_or_after(range.start)..]
                .iter()
                .find(|span| !is_tombstone(span))?;
            (next.range.is_empty() && next.range.start == range.start).then_some(next)
        } else {
            let candidate = self.spans[..self.first_starting_at_or_after(range.end)]
                .iter()
                .rev()
                .find(|span| !is_tombstone(span))?;
            ranges_conflict(candidate.range, range).then_some(candidate)
        }
    }

    pub fn add(&mut self, spec: SpanSpec, display_len: usize) -> Result<SpanId, VirtualError> {
        self.validate_add(&spec, display_len)?;
        let id = self.reserve_id()?;
        self.insert_span(id, spec);
        Ok(id)
    }

    /// Allocate the next id without inserting a span. Callers validate first and
    /// use this to make multi-step provider operations atomic.
    pub(crate) fn reserve_id(&mut self) -> Result<SpanId, VirtualError> {
        let id = SpanId::new(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(VirtualError::IdExhausted)?;
        Ok(id)
    }

    /// Insert a span that already passed [`Self::validate_add`]. Ids are not
    /// checked here so a caller can reserve one before mutating display text.
    pub(crate) fn insert_span(&mut self, id: SpanId, spec: SpanSpec) {
        let order = (spec.range.start, u8::from(!spec.range.is_empty()));
        let index = self.spans.partition_point(|span| span_order(span) < order);
        self.spans.insert(
            index,
            VirtualSpan {
                id,
                kind: spec.kind,
                range: spec.range,
                face: spec.face,
                access: spec.access,
            },
        );
    }

    pub fn remove(&mut self, id: SpanId) -> Option<VirtualSpan> {
        let index = self.spans.iter().position(|span| span.id == id)?;
        Some(self.spans.remove(index))
    }

    pub fn clear(&mut self) {
        self.spans.clear();
    }

    pub fn get(&self, id: SpanId) -> Option<&VirtualSpan> {
        self.spans.iter().find(|span| span.id == id)
    }

    pub fn set_access(&mut self, id: SpanId, access: VirtualAccess) -> Result<(), VirtualError> {
        let span = self
            .spans
            .iter_mut()
            .find(|span| span.id == id)
            .ok_or(VirtualError::UnknownSpan(id.get()))?;
        span.access = access;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_range_for_test(&mut self, id: SpanId, range: CharRange) {
        if let Some(span) = self.spans.iter_mut().find(|span| span.id == id) {
            span.range = range;
        }
    }

    /// Visible spans. An emptied `Insert` span is kept in the set as an undo
    /// tombstone, but it no longer participates in projection, navigation or
    /// provider conflict checks.
    pub fn iter(&self) -> impl Iterator<Item = &VirtualSpan> {
        self.spans.iter().filter(|span| !is_tombstone(span))
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    /// First display position where the visible spans are no longer sorted and
    /// disjoint. The projections assume this invariant.
    pub fn first_overlap(&self) -> Option<CharPos> {
        let mut previous: Option<&VirtualSpan> = None;
        for span in self.iter() {
            if let Some(previous) = previous
                && previous.range.end > span.range.start
            {
                return Some(span.range.start);
            }
            previous = Some(span);
        }
        None
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_disjoint(&self) {
        if let Some(start) = self.first_overlap() {
            panic!("virtual spans overlap at {start:?}");
        }
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn debug_assert_disjoint(&self) {}

    /// Half-open containment; a boundary belongs to the span starting there.
    pub fn span_at(&self, pos: CharPos) -> Option<&VirtualSpan> {
        self.iter()
            .find(|span| span.range.start <= pos && pos < span.range.end)
    }

    /// Spans that start or end at `pos`, in display order.
    pub fn boundary_spans(&self, pos: CharPos) -> impl Iterator<Item = &VirtualSpan> {
        self.iter()
            .filter(move |span| span.range.start == pos || span.range.end == pos)
    }

    pub fn overlapping(&self, start: CharPos, end: CharPos) -> impl Iterator<Item = &VirtualSpan> {
        self.iter()
            .filter(move |span| span.range.start < end && span.range.end > start)
    }

    /// The span whose text strictly contains `pos`; boundaries are not inside.
    pub fn strictly_containing(&self, pos: CharPos) -> Option<&VirtualSpan> {
        let span = self.last_visible_starting_before(pos)?;
        (span.range.start < pos && pos < span.range.end).then_some(span)
    }

    /// Force a cursor position back into the invariant described by `Region`.
    /// A removed or non-enterable virtual region falls back to Real; a Real
    /// position strictly inside a span snaps to the nearest boundary.
    pub fn normalize_region(
        &self,
        pos: CharPos,
        region: Region,
        display_len: usize,
    ) -> (CharPos, Region) {
        let limit = CharPos::new(display_len);
        let pos = pos.min(limit);
        match region {
            Region::Virtual(id) => match self.get(id) {
                Some(span) if span.access.enterable() => {
                    if pos < span.range.start {
                        (span.range.start, Region::Virtual(id))
                    } else if pos > span.range.end {
                        (span.range.end, Region::Virtual(id))
                    } else {
                        (pos, Region::Virtual(id))
                    }
                }
                _ => (self.snap_real(pos), Region::Real),
            },
            Region::Real => (self.snap_real(pos), Region::Real),
        }
    }

    fn snap_real(&self, pos: CharPos) -> CharPos {
        match self.strictly_containing(pos) {
            Some(span) => {
                let to_start = pos - span.range.start;
                let to_end = span.range.end - pos;
                if to_start <= to_end {
                    span.range.start
                } else {
                    span.range.end
                }
            }
            None => pos,
        }
    }

    /// Real/display insertion at a display gap. Non-empty spans starting at or
    /// after the gap shift; a non-empty span strictly containing the gap grows.
    /// An empty span at the gap stays on `Bias::After` (the text goes after its
    /// hidden source) and shifts on `Bias::Before`.
    pub fn after_insert_gap(&mut self, pos: CharPos, len: usize, bias: Bias) {
        if len == 0 {
            return;
        }
        let boundary = self.first_starting_at_or_after(pos);
        if let Some(index) = self.spans[..boundary]
            .iter()
            .rposition(|span| !is_tombstone(span))
            && pos < self.spans[index].range.end
        {
            self.spans[index].range.end += len;
        }
        for span in &mut self.spans[boundary..] {
            if span.range.is_empty() && span.range.start == pos && bias == Bias::After {
                continue;
            }
            span.range.start += len;
            span.range.end += len;
        }
    }

    /// Insertion into a span's own text grows the span at its end and shifts
    /// every span starting at or after its old end, including tombstones.
    pub fn after_insert_virtual(&mut self, id: SpanId, len: usize) -> Result<(), VirtualError> {
        if len == 0 {
            return Ok(());
        }
        let (start, old_end) = {
            let span = self
                .spans
                .iter()
                .find(|span| span.id == id)
                .ok_or(VirtualError::UnknownSpan(id.get()))?;
            (span.range.start, span.range.end)
        };
        let new_end = old_end + len;
        let grown = CharRange::new(start, new_end);
        if let Some(conflict) = self.iter().find(|span| {
            span.id != id && span.range.start < old_end && ranges_conflict(span.range, grown)
        }) {
            return Err(VirtualError::Overlap {
                start: conflict.range.start.get(),
            });
        }
        for span in &mut self.spans {
            if span.id == id {
                span.range.end = new_end;
            } else if span.range.start >= old_end {
                span.range.start += len;
                span.range.end += len;
            }
        }
        Ok(())
    }

    /// Adjust ranges after deleting display chars `[start, end)`. Insert spans
    /// that become empty are kept for undo; provider removal is explicit.
    pub fn after_delete(&mut self, start: CharPos, end: CharPos) {
        if start >= end {
            return;
        }
        let removed = end - start;
        for span in &mut self.spans {
            if span.range.end <= start {
                continue;
            }
            if span.range.start >= end {
                span.range.start -= removed;
                span.range.end -= removed;
                continue;
            }
            let new_start = if span.range.start < start {
                span.range.start
            } else {
                start
            };
            let new_end = if span.range.end > end {
                span.range.end - removed
            } else {
                start
            };
            span.range = CharRange::new(new_start, new_end.max(new_start));
        }
    }
}

/// How to resolve a real offset that sits on a span boundary: map it before or
/// after the virtual block. Movement uses its direction; editing uses the
/// display point directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bias {
    Before,
    After,
}

/// Cursor region. `Virtual` must refer to an existing enterable span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Real,
    Virtual(SpanId),
}

/// Read-only view that derives source and real text from display text + spans.
pub struct TextProjection<'a> {
    display: &'a Rope,
    spans: &'a VirtualSet,
}

impl<'a> TextProjection<'a> {
    pub fn new(display: &'a Rope, spans: &'a VirtualSet) -> Self {
        spans.debug_assert_disjoint();
        Self { display, spans }
    }

    pub fn display_len(&self) -> usize {
        self.display.len_chars()
    }

    pub fn source_len(&self) -> usize {
        let mut total = 0;
        let mut cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            if start > cursor {
                total += start - cursor;
            }
            total += span.source_len();
            cursor = span.range.end.get().max(cursor);
        }
        total + self.display_len().saturating_sub(cursor)
    }

    pub fn real_len(&self) -> usize {
        let mut total = 0;
        let mut cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            if start > cursor {
                total += start - cursor;
            }
            cursor = span.range.end.get().max(cursor);
        }
        total + self.display_len().saturating_sub(cursor)
    }

    pub fn source_text(&self) -> String {
        let mut out = String::new();
        let mut cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            if start > cursor {
                out.push_str(&self.display.slice(cursor..start).to_string());
            }
            if let Some(hidden) = span.kind.hidden() {
                out.push_str(hidden);
            }
            cursor = span.range.end.get().max(cursor);
        }
        out.push_str(&self.display.slice(cursor..self.display_len()).to_string());
        out
    }

    pub fn real_text(&self) -> String {
        let mut out = String::new();
        let mut cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            if start > cursor {
                out.push_str(&self.display.slice(cursor..start).to_string());
            }
            cursor = span.range.end.get().max(cursor);
        }
        out.push_str(&self.display.slice(cursor..self.display_len()).to_string());
        out
    }

    /// Source offset for a display position. A position strictly inside virtual
    /// text has no source position; boundaries map before/after the span.
    pub fn source_of_display(&self, pos: CharPos) -> Option<SourcePos> {
        if pos.get() > self.display_len() {
            return None;
        }
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            let gap = start - display_cursor;
            if pos.get() <= start {
                return Some(SourcePos::new(source_cursor + (pos.get() - display_cursor)));
            }
            if pos.get() < end {
                return None;
            }
            source_cursor += gap + span.source_len();
            display_cursor = end;
            if pos.get() == end {
                return Some(SourcePos::new(source_cursor));
            }
        }
        Some(SourcePos::new(source_cursor + (pos.get() - display_cursor)))
    }

    /// Clamp a display position to the nearest source position. Used for
    /// diagnostics/highlights that fall inside virtual text.
    pub fn source_of_display_clamped(&self, pos: CharPos) -> SourcePos {
        let display_len = self.display_len();
        if pos.get() <= display_len
            && let Some(source) = self.source_of_display(pos)
        {
            return source;
        }
        let pos = pos.min(CharPos::new(display_len));
        for span in self.spans.iter() {
            if span.range.start < pos && pos < span.range.end {
                return self
                    .source_of_display(span.range.start)
                    .unwrap_or(SourcePos::ZERO);
            }
        }
        SourcePos::new(self.source_len())
    }

    /// Display gap for a source position, using the `Before` boundary
    /// convention. Positions inside a replacement's hidden text return `None`.
    pub fn display_of_source(&self, pos: SourcePos) -> Option<CharPos> {
        self.display_of_source_biased(pos, Bias::Before)
    }

    /// Display gap for a source position. At the start of an `Insert` span the
    /// same source offset has two display gaps; `bias` picks the side.
    pub fn display_of_source_biased(&self, pos: SourcePos, bias: Bias) -> Option<CharPos> {
        if pos.get() > self.source_len() {
            return None;
        }
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            let gap = start - display_cursor;
            let gap_end = source_cursor + gap;
            if pos.get() < gap_end {
                return Some(CharPos::new(display_cursor + (pos.get() - source_cursor)));
            }
            if pos.get() == gap_end {
                match (&span.kind, bias) {
                    (SpanKind::Insert, Bias::After) => {
                        source_cursor = gap_end;
                        display_cursor = end;
                        continue;
                    }
                    _ => return Some(CharPos::new(start)),
                }
            }
            source_cursor = gap_end;
            match &span.kind {
                SpanKind::Insert => {
                    display_cursor = end;
                }
                SpanKind::Replace { hidden } => {
                    let hidden_end = source_cursor + hidden.chars().count();
                    if pos.get() < hidden_end {
                        return None;
                    }
                    if pos.get() == hidden_end {
                        return Some(CharPos::new(end));
                    }
                    source_cursor = hidden_end;
                    display_cursor = end;
                }
            }
        }
        Some(CharPos::new(display_cursor + (pos.get() - source_cursor)))
    }

    /// Real offset for a display position; positions inside a span have none.
    pub fn real_of_display(&self, pos: CharPos) -> Option<RealPos> {
        if pos.get() > self.display_len() {
            return None;
        }
        let mut display_cursor = 0;
        let mut real_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            let gap = start - display_cursor;
            if pos.get() <= start {
                return Some(RealPos::new(real_cursor + (pos.get() - display_cursor)));
            }
            if pos.get() < end {
                return None;
            }
            real_cursor += gap;
            display_cursor = end;
            if pos.get() == end {
                return Some(RealPos::new(real_cursor));
            }
        }
        Some(RealPos::new(real_cursor + (pos.get() - display_cursor)))
    }

    /// Display gap for a real offset. Real offsets adjacent to a span can map
    /// before or after the virtual block; `bias` picks the side. `After` skips
    /// every span touching the same real gap, so adjacent spans map as one
    /// block instead of landing between them.
    pub fn display_of_real(&self, pos: RealPos, bias: Bias) -> Option<CharPos> {
        if pos.get() > self.real_len() {
            return None;
        }
        let mut display_cursor = 0;
        let mut real_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            let gap = start - display_cursor;
            let gap_end = real_cursor + gap;
            if pos.get() < gap_end {
                return Some(CharPos::new(display_cursor + (pos.get() - real_cursor)));
            }
            if pos.get() == gap_end {
                match bias {
                    Bias::Before => return Some(span.range.start),
                    Bias::After => {
                        display_cursor = end;
                        real_cursor = gap_end;
                        continue;
                    }
                }
            }
            real_cursor = gap_end;
            display_cursor = end;
        }
        Some(CharPos::new(display_cursor + (pos.get() - real_cursor)))
    }
}

fn is_tombstone(span: &VirtualSpan) -> bool {
    span.is_insert() && span.range.is_empty()
}

fn span_order(span: &VirtualSpan) -> (CharPos, u8) {
    (span.range.start, u8::from(!span.range.is_empty()))
}

fn ranges_conflict(a: CharRange, b: CharRange) -> bool {
    match (a.is_empty(), b.is_empty()) {
        (false, false) => a.start < b.end && b.start < a.end,
        (true, false) => b.start < a.start && a.start < b.end,
        (false, true) => a.start < b.start && b.start < a.end,
        (true, true) => a.start == b.start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access() -> VirtualAccess {
        VirtualAccess::ReadOnly { enterable: false }
    }

    fn insert(set: &mut VirtualSet, start: usize, end: usize, len: usize) -> SpanId {
        set.add(
            SpanSpec::insert(
                CharRange::new(CharPos::new(start), CharPos::new(end)),
                None,
                access(),
            ),
            len,
        )
        .expect("insert span")
    }

    fn replace(set: &mut VirtualSet, start: usize, end: usize, hidden: &str, len: usize) -> SpanId {
        set.add(
            SpanSpec::replace(
                CharRange::new(CharPos::new(start), CharPos::new(end)),
                hidden,
                None,
                access(),
            ),
            len,
        )
        .expect("replace span")
    }

    #[test]
    fn insert_span_projections_and_mapping() {
        let display = Rope::from_str("abXYcd");
        let mut spans = VirtualSet::default();
        insert(&mut spans, 2, 4, display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(projection.source_text(), "abcd");
        assert_eq!(projection.real_text(), "abcd");
        assert_eq!(projection.source_len(), 4);
        assert_eq!(projection.real_len(), 4);

        assert_eq!(
            projection.source_of_display(CharPos::new(0)),
            Some(SourcePos::new(0))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(2)),
            Some(SourcePos::new(2))
        );
        assert_eq!(projection.source_of_display(CharPos::new(3)), None);
        assert_eq!(
            projection.source_of_display(CharPos::new(4)),
            Some(SourcePos::new(2))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(5)),
            Some(SourcePos::new(3))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(6)),
            Some(SourcePos::new(4))
        );

        assert_eq!(
            projection.display_of_source(SourcePos::new(2)),
            Some(CharPos::new(2))
        );
        assert_eq!(
            projection.display_of_source(SourcePos::new(3)),
            Some(CharPos::new(5))
        );

        assert_eq!(
            projection.real_of_display(CharPos::new(2)),
            Some(RealPos::new(2))
        );
        assert_eq!(projection.real_of_display(CharPos::new(3)), None);
        assert_eq!(
            projection.real_of_display(CharPos::new(4)),
            Some(RealPos::new(2))
        );
        assert_eq!(
            projection.display_of_real(RealPos::new(2), Bias::Before),
            Some(CharPos::new(2))
        );
        assert_eq!(
            projection.display_of_real(RealPos::new(2), Bias::After),
            Some(CharPos::new(4))
        );
    }

    #[test]
    fn replace_span_projections_and_mapping() {
        let display = Rope::from_str("abZcd");
        let mut spans = VirtualSet::default();
        replace(&mut spans, 2, 3, "XY", display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(projection.source_text(), "abXYcd");
        assert_eq!(projection.real_text(), "abcd");
        assert_eq!(projection.source_len(), 6);
        assert_eq!(projection.real_len(), 4);

        assert_eq!(
            projection.source_of_display(CharPos::new(1)),
            Some(SourcePos::new(1))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(2)),
            Some(SourcePos::new(2))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(3)),
            Some(SourcePos::new(4))
        );
        assert_eq!(
            projection.source_of_display(CharPos::new(4)),
            Some(SourcePos::new(5))
        );

        assert_eq!(
            projection.display_of_source(SourcePos::new(2)),
            Some(CharPos::new(2))
        );
        assert_eq!(projection.display_of_source(SourcePos::new(3)), None);
        assert_eq!(
            projection.display_of_source(SourcePos::new(4)),
            Some(CharPos::new(3))
        );
        assert_eq!(
            projection.display_of_source(SourcePos::new(5)),
            Some(CharPos::new(4))
        );

        assert_eq!(
            projection.source_of_display_clamped(CharPos::new(2)),
            SourcePos::new(2)
        );
        assert_eq!(
            projection.source_of_display_clamped(CharPos::new(3)),
            SourcePos::new(4)
        );
    }

    #[test]
    fn clamps_positions_inside_virtual_text() {
        let display = Rope::from_str("abZWcd");
        let mut spans = VirtualSet::default();
        replace(&mut spans, 2, 4, "XY", display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(projection.source_of_display(CharPos::new(3)), None);
        assert_eq!(
            projection.source_of_display_clamped(CharPos::new(3)),
            SourcePos::new(2)
        );
    }

    #[test]
    fn source_bias_selects_the_side_of_an_insert_span() {
        let display = Rope::from_str("abXYcd");
        let mut spans = VirtualSet::default();
        insert(&mut spans, 2, 4, display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(
            projection.display_of_source_biased(SourcePos::new(2), Bias::Before),
            Some(CharPos::new(2))
        );
        assert_eq!(
            projection.display_of_source_biased(SourcePos::new(2), Bias::After),
            Some(CharPos::new(4))
        );
    }

    #[test]
    fn empty_replace_keeps_hidden_source() {
        let display = Rope::from_str("abc");
        let mut spans = VirtualSet::default();
        replace(&mut spans, 1, 1, "XY", display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(projection.source_text(), "aXYbc");
        assert_eq!(projection.real_text(), "abc");
        assert_eq!(projection.source_len(), 5);
        assert_eq!(
            projection.source_of_display(CharPos::new(1)),
            Some(SourcePos::new(1))
        );
        assert_eq!(
            projection.display_of_source(SourcePos::new(1)),
            Some(CharPos::new(1))
        );
        assert_eq!(
            projection.display_of_source(SourcePos::new(3)),
            Some(CharPos::new(1))
        );
    }

    #[test]
    fn rejects_overlap_and_empty_insert() {
        let mut spans = VirtualSet::default();
        insert(&mut spans, 2, 4, 6);
        assert_eq!(
            spans.add(
                SpanSpec::insert(
                    CharRange::new(CharPos::new(3), CharPos::new(5)),
                    None,
                    access()
                ),
                6
            ),
            Err(VirtualError::Overlap { start: 3 })
        );
        insert(&mut spans, 4, 6, 6);
        assert_eq!(
            spans.add(
                SpanSpec::insert(
                    CharRange::new(CharPos::new(5), CharPos::new(5)),
                    None,
                    access()
                ),
                6
            ),
            Err(VirtualError::EmptyInsert)
        );
    }

    #[test]
    fn growing_a_span_shifts_later_spans() {
        let mut spans = VirtualSet::default();
        let first = insert(&mut spans, 1, 2, 4);
        let second = insert(&mut spans, 2, 3, 4);

        spans.after_insert_virtual(first, 1).unwrap();
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(3))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(3), CharPos::new(4))
        );
    }

    #[test]
    fn resurrecting_a_tombstone_shifts_later_spans() {
        let mut spans = VirtualSet::default();
        let first = insert(&mut spans, 1, 2, 4);
        let second = insert(&mut spans, 2, 3, 4);
        spans.after_delete(CharPos::new(1), CharPos::new(2));
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(1))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(2))
        );

        spans.after_insert_virtual(first, 1).unwrap();
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(2))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(2), CharPos::new(3))
        );
    }

    #[test]
    fn adjusts_ranges_on_edits() {
        let mut spans = VirtualSet::default();
        let first = insert(&mut spans, 2, 4, 10);
        let second = replace(&mut spans, 6, 8, "XY", 10);

        spans.after_insert_gap(CharPos::new(0), 2, Bias::Before);
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(4), CharPos::new(6))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(8), CharPos::new(10))
        );

        spans.after_insert_gap(CharPos::new(5), 1, Bias::Before);
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(4), CharPos::new(7))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(9), CharPos::new(11))
        );

        spans.after_insert_virtual(first, 1).unwrap();
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(4), CharPos::new(8))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(10), CharPos::new(12))
        );

        spans.after_delete(CharPos::new(0), CharPos::new(2));
        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(2), CharPos::new(6))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(8), CharPos::new(10))
        );
    }

    #[test]
    fn tombstones_do_not_hide_a_covering_span() {
        let mut spans = VirtualSet::default();
        let tombstone = insert(&mut spans, 1, 2, 10);
        spans.after_delete(CharPos::new(1), CharPos::new(2));
        let covering = insert(&mut spans, 0, 4, 10);

        assert!(spans.get(tombstone).unwrap().range.is_empty());
        assert_eq!(
            spans
                .strictly_containing(CharPos::new(1))
                .map(span_identity),
            Some((covering, CharRange::new(CharPos::new(0), CharPos::new(4))))
        );
    }

    #[test]
    fn insert_gap_moves_the_suffix_and_skips_emptied_spans() {
        let mut spans = VirtualSet::default();
        let emptied = insert(&mut spans, 3, 4, 10);
        spans.after_delete(CharPos::new(3), CharPos::new(4));
        let later = insert(&mut spans, 5, 7, 10);

        spans.after_insert_gap(CharPos::new(3), 1, Bias::After);
        assert_eq!(
            spans.get(emptied).unwrap().range,
            CharRange::new(CharPos::new(3), CharPos::new(3))
        );
        assert_eq!(
            spans.get(later).unwrap().range,
            CharRange::new(CharPos::new(6), CharPos::new(8))
        );

        spans.after_insert_gap(CharPos::new(3), 1, Bias::Before);
        assert_eq!(
            spans.get(emptied).unwrap().range,
            CharRange::new(CharPos::new(4), CharPos::new(4))
        );
        assert_eq!(
            spans.get(later).unwrap().range,
            CharRange::new(CharPos::new(7), CharPos::new(9))
        );
    }

    #[test]
    fn empty_replace_conflicts_only_inside_a_non_empty_span() {
        let mut set = VirtualSet::default();
        insert(&mut set, 2, 5, 10);
        assert_eq!(
            set.validate_add(
                &SpanSpec::replace(
                    CharRange::new(CharPos::new(3), CharPos::new(3)),
                    "XY",
                    None,
                    access()
                ),
                10
            ),
            Err(VirtualError::Overlap { start: 3 })
        );
        assert!(
            set.validate_add(
                &SpanSpec::replace(
                    CharRange::new(CharPos::new(5), CharPos::new(5)),
                    "XY",
                    None,
                    access()
                ),
                10
            )
            .is_ok()
        );
        assert!(
            set.validate_add(
                &SpanSpec::insert(
                    CharRange::new(CharPos::new(5), CharPos::new(6)),
                    None,
                    access()
                ),
                10
            )
            .is_ok()
        );
    }

    #[test]
    fn normalizes_regions_at_boundaries_and_fallbacks() {
        let mut spans = VirtualSet::default();
        let enterable = spans
            .add(
                SpanSpec::insert(
                    CharRange::new(CharPos::new(2), CharPos::new(4)),
                    None,
                    VirtualAccess::ReadOnly { enterable: true },
                ),
                8,
            )
            .unwrap();
        let strict = spans
            .add(
                SpanSpec::insert(
                    CharRange::new(CharPos::new(5), CharPos::new(7)),
                    None,
                    VirtualAccess::ReadOnly { enterable: false },
                ),
                8,
            )
            .unwrap();

        assert_eq!(
            spans.normalize_region(CharPos::new(3), Region::Real, 8),
            (CharPos::new(2), Region::Real)
        );
        assert_eq!(
            spans.normalize_region(CharPos::new(1), Region::Virtual(enterable), 8),
            (CharPos::new(2), Region::Virtual(enterable))
        );
        assert_eq!(
            spans.normalize_region(CharPos::new(6), Region::Virtual(strict), 8),
            (CharPos::new(5), Region::Real)
        );
        spans.remove(enterable);
        assert_eq!(
            spans.normalize_region(CharPos::new(3), Region::Virtual(enterable), 8),
            (CharPos::new(3), Region::Real)
        );
    }

    fn next(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *seed >> 33
    }

    fn span_identity(span: &VirtualSpan) -> (SpanId, CharRange) {
        (span.id, span.range)
    }

    fn reference_texts(display: &Rope, spans: &VirtualSet) -> (String, String) {
        let chars: Vec<char> = display.chars().collect();
        let mut virtual_char = vec![false; chars.len()];
        let mut hidden_at = vec![String::new(); chars.len() + 1];
        for span in spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            virtual_char[start..end].fill(true);
            if let Some(hidden) = span.kind.hidden() {
                hidden_at[span.range.start.get()].push_str(hidden);
            }
        }
        let mut source = String::new();
        let mut real = String::new();
        for (index, ch) in chars.iter().enumerate() {
            source.push_str(&hidden_at[index]);
            if !virtual_char[index] {
                source.push(*ch);
                real.push(*ch);
            }
        }
        source.push_str(&hidden_at[chars.len()]);
        (source, real)
    }

    #[test]
    fn random_projections_match_the_reference_model() {
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        for case in 0..300 {
            let len = 1 + (next(&mut seed) % 40) as usize;
            let text: String = (0..len)
                .map(|index| (b'a' + (index % 26) as u8) as char)
                .collect();
            let display = Rope::from_str(&text);
            let mut spans = VirtualSet::default();
            let mut pos = (next(&mut seed) % 3) as usize;
            while pos < len {
                let span_len = 1 + (next(&mut seed) % 4) as usize;
                if pos + span_len > len {
                    break;
                }
                let range = CharRange::new(CharPos::new(pos), CharPos::new(pos + span_len));
                let spec = if next(&mut seed).is_multiple_of(2) {
                    SpanSpec::insert(range, None, access())
                } else {
                    let hidden_len = 1 + (next(&mut seed) % 3) as usize;
                    let hidden: String = (0..hidden_len)
                        .map(|_| (b'A' + (next(&mut seed) % 26) as u8) as char)
                        .collect();
                    SpanSpec::replace(range, hidden, None, access())
                };
                if spans.add(spec, len).is_err() {
                    break;
                }
                pos += span_len + (next(&mut seed) % 3) as usize;
            }

            let projection = TextProjection::new(&display, &spans);
            let (source, real) = reference_texts(&display, &spans);
            assert_eq!(projection.source_text(), source, "case {case}");
            assert_eq!(projection.real_text(), real, "case {case}");
            assert_eq!(
                projection.source_len(),
                source.chars().count(),
                "case {case}"
            );
            assert_eq!(projection.real_len(), real.chars().count(), "case {case}");

            for gap in 0..=len {
                let display_pos = CharPos::new(gap);
                assert_eq!(
                    spans.strictly_containing(display_pos).map(span_identity),
                    spans
                        .spans
                        .iter()
                        .filter(|span| !is_tombstone(span))
                        .find(|span| span.range.start < display_pos && display_pos < span.range.end)
                        .map(span_identity),
                    "case {case}: strictly_containing at display {gap}"
                );
                if let Some(source_pos) = projection.source_of_display(display_pos) {
                    let back = projection.display_of_source(source_pos).unwrap_or_else(|| {
                        panic!("case {case}: source {source_pos} has no display")
                    });
                    assert_eq!(
                        projection.source_of_display(back),
                        Some(source_pos),
                        "case {case}: source round trip at display {gap}"
                    );
                }
                if let Some(real_pos) = projection.real_of_display(display_pos) {
                    for bias in [Bias::Before, Bias::After] {
                        let back =
                            projection
                                .display_of_real(real_pos, bias)
                                .unwrap_or_else(|| {
                                    panic!("case {case}: real {real_pos} has no display")
                                });
                        assert_eq!(
                            projection.real_of_display(back),
                            Some(real_pos),
                            "case {case}: real round trip at display {gap}, {bias:?}"
                        );
                    }
                }
            }

            for source_pos in 0..=projection.source_len() {
                if let Some(display_pos) = projection.display_of_source(SourcePos::new(source_pos))
                {
                    assert_eq!(
                        projection.source_of_display(display_pos),
                        Some(SourcePos::new(source_pos)),
                        "case {case}: source {source_pos}"
                    );
                }
            }

            for real_pos in 0..=projection.real_len() {
                for bias in [Bias::Before, Bias::After] {
                    let display_pos = projection
                        .display_of_real(RealPos::new(real_pos), bias)
                        .unwrap_or_else(|| panic!("case {case}: real {real_pos} has no display"));
                    assert_eq!(
                        projection.real_of_display(display_pos),
                        Some(RealPos::new(real_pos)),
                        "case {case}: real {real_pos}, {bias:?}"
                    );
                }
            }
        }
    }

    fn reference_validate(
        spans: &VirtualSet,
        spec: &SpanSpec,
        display_len: usize,
    ) -> Result<(), VirtualError> {
        let start = spec.range.start.get();
        let end = spec.range.end.get();
        if start > end || end > display_len {
            return Err(VirtualError::BadRange {
                start,
                end,
                len: display_len,
            });
        }
        if spec.kind.is_insert() && start == end {
            return Err(VirtualError::EmptyInsert);
        }
        if let SpanKind::Replace { hidden } = &spec.kind
            && start == end
            && hidden.is_empty()
        {
            return Err(VirtualError::EmptyReplace);
        }
        if spans
            .iter()
            .any(|span| ranges_conflict(span.range, spec.range))
        {
            return Err(VirtualError::Overlap { start });
        }
        Ok(())
    }

    fn reference_gap(spans: &VirtualSet, pos: CharPos, len: usize, bias: Bias) -> Vec<CharRange> {
        spans
            .spans
            .iter()
            .map(|span| {
                let mut range = span.range;
                if range.is_empty() {
                    if range.start > pos || (range.start == pos && bias == Bias::Before) {
                        range.start += len;
                        range.end += len;
                    }
                } else if pos <= range.start {
                    range.start += len;
                    range.end += len;
                } else if pos < range.end {
                    range.end += len;
                }
                range
            })
            .collect()
    }

    #[test]
    fn random_conflict_and_gap_results_match_the_reference() {
        let mut seed = 0x1234_5678_9ABC_DEF0;
        for case in 0..300 {
            let mut spans = VirtualSet::default();
            let mut display_len = 40 + (next(&mut seed) % 40) as usize;
            for _ in 0..12 {
                match next(&mut seed) % 4 {
                    0 => {
                        let start = (next(&mut seed) % display_len as u64) as usize;
                        let end = (start + 1 + (next(&mut seed) % 4) as usize).min(display_len);
                        let _ = spans.add(
                            SpanSpec::insert(
                                CharRange::new(CharPos::new(start), CharPos::new(end)),
                                None,
                                access(),
                            ),
                            display_len,
                        );
                    }
                    1 => {
                        let start = (next(&mut seed) % display_len as u64) as usize;
                        let end = if next(&mut seed).is_multiple_of(3) {
                            start
                        } else {
                            (start + 1 + (next(&mut seed) % 3) as usize).min(display_len)
                        };
                        let hidden = if start == end { "H" } else { "h" };
                        let _ = spans.add(
                            SpanSpec::replace(
                                CharRange::new(CharPos::new(start), CharPos::new(end)),
                                hidden,
                                None,
                                access(),
                            ),
                            display_len,
                        );
                    }
                    2 => {
                        let start = (next(&mut seed) % display_len as u64) as usize;
                        let end = (start + (next(&mut seed) % 5) as usize).min(display_len);
                        spans.after_delete(CharPos::new(start), CharPos::new(end));
                        display_len -= end - start;
                    }
                    _ => {
                        let pos = (next(&mut seed) % display_len as u64) as usize;
                        let len = (next(&mut seed) % 4) as usize;
                        let bias = if next(&mut seed).is_multiple_of(2) {
                            Bias::Before
                        } else {
                            Bias::After
                        };
                        let expected = reference_gap(&spans, CharPos::new(pos), len, bias);
                        spans.after_insert_gap(CharPos::new(pos), len, bias);
                        let actual: Vec<CharRange> =
                            spans.spans.iter().map(|span| span.range).collect();
                        assert_eq!(
                            actual, expected,
                            "case {case}: gap at {pos} len {len} {bias:?}"
                        );
                        display_len += len;
                    }
                }
            }

            for _ in 0..40 {
                let start = (next(&mut seed) % (display_len + 2) as u64) as usize;
                let end = if next(&mut seed).is_multiple_of(3) {
                    start
                } else {
                    (start + (next(&mut seed) % 5) as usize).min(display_len + 2)
                };
                let range = CharRange::new(CharPos::new(start), CharPos::new(end));
                let spec = match next(&mut seed) % 4 {
                    0 => SpanSpec::insert(range, None, access()),
                    1 => SpanSpec::replace(range, "", None, access()),
                    2 => SpanSpec::replace(range, "X", None, access()),
                    _ => SpanSpec::insert(range, None, VirtualAccess::Editable),
                };
                assert_eq!(
                    spans.validate_add(&spec, display_len),
                    reference_validate(&spans, &spec, display_len),
                    "case {case}: spec {:?}",
                    spec.range
                );
            }
        }
    }
}
