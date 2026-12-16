//! Virtual content attached to a buffer's display text.
//!
//! The buffer stores one display rope; a `VirtualSet` annotates ranges of it.
//! An `Insert` span is display-only text; a `Replace` span is a display
//! stand-in for a hidden source string. The source and real projections are
//! derived on demand, never stored. Positions in this module are display char
//! indices unless the type says `SourcePos` or `RealPos`.

use std::sync::{Arc, OnceLock};

use ropey::Rope;
use thiserror::Error;

use crate::face::FaceId;
use crate::pos::{CharPos, CharRange, RealPos, SourcePos, SourceRange};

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
    #[error("{}", crate::error::missing_id("virtual span", .0))]
    UnknownSpan(u32),
    #[error("virtual span ids are exhausted")]
    IdExhausted,
}

/// Sorted, non-overlapping visible spans plus emptied `Insert` tombstones.
/// Adjacent ranges are allowed; multiple zero-width `Replace` spans may share
/// a gap in source order. Visible spans live in ordered chunks with lazy
/// coordinate shifts, so inserting at either end or shifting a suffix does not
/// rewrite every span. Public queries read a lazily built absolute snapshot.
#[derive(Clone, Debug)]
pub struct VirtualSet {
    chunks: Vec<SpanChunk>,
    global_shift: isize,
    len: usize,
    tombstones: Vec<VirtualSpan>,
    snapshot: OnceLock<Arc<SpanSnapshot>>,
    next_id: u32,
}

impl Default for VirtualSet {
    fn default() -> Self {
        Self {
            chunks: Vec::new(),
            global_shift: 0,
            len: 0,
            tombstones: Vec::new(),
            snapshot: OnceLock::new(),
            next_id: 0,
        }
    }
}

#[cfg(not(test))]
const SPAN_CHUNK_TARGET: usize = 256;
#[cfg(test)]
const SPAN_CHUNK_TARGET: usize = 4;
const SPAN_CHUNK_MAX: usize = SPAN_CHUNK_TARGET * 2;

#[derive(Clone, Debug)]
struct StoredSpan {
    id: SpanId,
    kind: SpanKind,
    start: isize,
    end: isize,
    face: Option<FaceId>,
    access: VirtualAccess,
}

impl StoredSpan {
    fn source_len(&self) -> usize {
        self.kind
            .hidden()
            .map(|hidden| hidden.chars().count())
            .unwrap_or(0)
    }

    fn delta(&self) -> isize {
        (self.end - self.start) - self.source_len() as isize
    }

    fn is_empty(&self) -> bool {
        self.start == self.end
    }

    fn is_insert(&self) -> bool {
        self.kind.is_insert()
    }

    fn effective_range(&self, base: isize) -> CharRange {
        CharRange::new(
            CharPos::new((self.start + base) as usize),
            CharPos::new((self.end + base) as usize),
        )
    }

    fn effective_order(&self, base: isize) -> (isize, u8) {
        (self.start + base, u8::from(self.end > self.start))
    }

    fn to_virtual(&self, base: isize) -> VirtualSpan {
        VirtualSpan {
            id: self.id,
            kind: self.kind.clone(),
            range: self.effective_range(base),
            face: self.face,
            access: self.access,
        }
    }
}

#[derive(Clone, Debug)]
struct SpanChunk {
    spans: Vec<StoredSpan>,
    shift: isize,
    prefix: Vec<isize>,
}

impl SpanChunk {
    fn rebuild(&mut self) {
        self.prefix.clear();
        self.prefix.reserve(self.spans.len() + 1);
        self.prefix.push(0);
        let mut delta = 0isize;
        for span in &self.spans {
            delta += span.delta();
            self.prefix.push(delta);
        }
    }

    fn delta(&self) -> isize {
        self.prefix.last().copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
struct SpanSnapshot {
    spans: Vec<VirtualSpan>,
    prefix: Vec<isize>,
}

impl SpanSnapshot {
    fn source_start_at(&self, index: usize) -> isize {
        self.spans[index].range.start.get() as isize - self.prefix[index]
    }

    fn first_source_start_at_or_after(&self, offset: isize) -> usize {
        let mut low = 0;
        let mut high = self.spans.len();
        while low < high {
            let middle = low + (high - low) / 2;
            if self.source_start_at(middle) < offset {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    fn contains_hidden_offset(&self, offset: isize) -> bool {
        let first = self.first_source_start_at_or_after(offset);
        let Some(previous) = first.checked_sub(1) else {
            return false;
        };
        let start = self.source_start_at(previous);
        let end = start + self.spans[previous].source_len() as isize;
        start < offset && offset < end
    }
}

/// Exact position in the source projection when a display gap sits inside a
/// chain of zero-source-length spans (such as adjacent `Insert` spans).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceAnchor {
    pub offset: usize,
    pub zero_spans_before: usize,
}

impl VirtualSet {
    fn invalidate(&mut self) {
        self.snapshot = OnceLock::new();
    }

    fn build_snapshot(&self) -> SpanSnapshot {
        let mut spans = Vec::with_capacity(self.len);
        let mut prefix = Vec::with_capacity(self.len + 1);
        prefix.push(0);
        let mut running = 0isize;
        for chunk in &self.chunks {
            let base = self.global_shift + chunk.shift;
            for span in &chunk.spans {
                spans.push(span.to_virtual(base));
                running += span.delta();
                prefix.push(running);
            }
        }
        SpanSnapshot { spans, prefix }
    }

    fn snapshot(&self) -> &SpanSnapshot {
        self.snapshot
            .get_or_init(|| Arc::new(self.build_snapshot()))
            .as_ref()
    }

    fn chunk_base(&self, chunk: usize) -> isize {
        self.global_shift + self.chunks[chunk].shift
    }

    fn first_starting_at_or_after(&self, pos: CharPos) -> (usize, usize) {
        let target = pos.get() as isize;
        let chunk = self.chunks.partition_point(|chunk| {
            let base = self.global_shift + chunk.shift;
            chunk
                .spans
                .last()
                .is_some_and(|span| span.start + base < target)
        });
        if chunk == self.chunks.len() {
            return (chunk, 0);
        }
        let base = self.chunk_base(chunk);
        let offset = self.chunks[chunk]
            .spans
            .partition_point(|span| span.start + base < target);
        (chunk, offset)
    }

    fn prev_cursor(&self, (chunk, offset): (usize, usize)) -> Option<(usize, usize)> {
        if chunk >= self.chunks.len() {
            let last = self.chunks.len().checked_sub(1)?;
            let offset = self.chunks[last].spans.len().checked_sub(1)?;
            return Some((last, offset));
        }
        if offset > 0 {
            return Some((chunk, offset - 1));
        }
        let previous = chunk.checked_sub(1)?;
        let offset = self.chunks[previous].spans.len().checked_sub(1)?;
        Some((previous, offset))
    }

    fn for_each_effective_from(
        &self,
        (mut chunk, mut offset): (usize, usize),
        mut visit: impl FnMut(CharRange, &StoredSpan, isize) -> bool,
    ) {
        while chunk < self.chunks.len() {
            let base = self.chunk_base(chunk);
            while offset < self.chunks[chunk].spans.len() {
                let span = &self.chunks[chunk].spans[offset];
                if !visit(span.effective_range(base), span, base) {
                    return;
                }
                offset += 1;
            }
            chunk += 1;
            offset = 0;
        }
    }

    fn strictly_containing_range(&self, pos: CharPos) -> Option<CharRange> {
        let cursor = self.first_starting_at_or_after(pos);
        let (chunk, offset) = self.prev_cursor(cursor)?;
        let range = self.chunks[chunk].spans[offset].effective_range(self.chunk_base(chunk));
        (range.start < pos && pos < range.end).then_some(range)
    }

    fn live_span_info(&self, id: SpanId) -> Option<(CharRange, VirtualAccess)> {
        for (chunk, data) in self.chunks.iter().enumerate() {
            let base = self.chunk_base(chunk);
            if let Some(span) = data.spans.iter().find(|span| span.id == id) {
                return Some((span.effective_range(base), span.access));
            }
        }
        None
    }

    fn collect_effective_spans(&self) -> Vec<VirtualSpan> {
        self.build_snapshot().spans
    }

    fn set_effective_spans(&mut self, spans: Vec<VirtualSpan>) {
        self.chunks.clear();
        self.global_shift = 0;
        self.len = spans.len();
        let mut spans = spans.into_iter();
        loop {
            let mut chunk = SpanChunk {
                spans: Vec::with_capacity(SPAN_CHUNK_TARGET),
                shift: 0,
                prefix: Vec::new(),
            };
            for span in spans.by_ref().take(SPAN_CHUNK_TARGET) {
                chunk.spans.push(StoredSpan {
                    id: span.id,
                    kind: span.kind,
                    start: span.range.start.get() as isize,
                    end: span.range.end.get() as isize,
                    face: span.face,
                    access: span.access,
                });
            }
            if chunk.spans.is_empty() {
                break;
            }
            chunk.rebuild();
            self.chunks.push(chunk);
        }
        self.invalidate();
    }

    fn insert_stored(&mut self, id: SpanId, spec: SpanSpec) {
        let start = spec.range.start.get() as isize;
        let end = spec.range.end.get() as isize;
        let order = (start, u8::from(end > start));
        let chunk_index = self.chunks.partition_point(|chunk| {
            let base = self.global_shift + chunk.shift;
            chunk
                .spans
                .last()
                .is_some_and(|span| span.effective_order(base) <= order)
        });
        if chunk_index == self.chunks.len() {
            if let Some(chunk) = self.chunks.last_mut() {
                let base = self.global_shift + chunk.shift;
                chunk.spans.push(StoredSpan {
                    id,
                    kind: spec.kind,
                    start: start - base,
                    end: end - base,
                    face: spec.face,
                    access: spec.access,
                });
                chunk.rebuild();
                if chunk.spans.len() > SPAN_CHUNK_MAX {
                    let new_spans = chunk.spans.split_off(chunk.spans.len() / 2);
                    let shift = chunk.shift;
                    chunk.rebuild();
                    let mut new_chunk = SpanChunk {
                        spans: new_spans,
                        shift,
                        prefix: Vec::new(),
                    };
                    new_chunk.rebuild();
                    self.chunks.push(new_chunk);
                }
            } else {
                let base = self.global_shift;
                let mut chunk = SpanChunk {
                    spans: vec![StoredSpan {
                        id,
                        kind: spec.kind,
                        start: start - base,
                        end: end - base,
                        face: spec.face,
                        access: spec.access,
                    }],
                    shift: 0,
                    prefix: Vec::new(),
                };
                chunk.rebuild();
                self.chunks.push(chunk);
            }
        } else {
            let base = self.global_shift + self.chunks[chunk_index].shift;
            let mut split = None;
            {
                let chunk = &mut self.chunks[chunk_index];
                let offset = chunk
                    .spans
                    .partition_point(|span| span.effective_order(base) <= order);
                chunk.spans.insert(
                    offset,
                    StoredSpan {
                        id,
                        kind: spec.kind,
                        start: start - base,
                        end: end - base,
                        face: spec.face,
                        access: spec.access,
                    },
                );
                chunk.rebuild();
                if chunk.spans.len() > SPAN_CHUNK_MAX {
                    let new_spans = chunk.spans.split_off(chunk.spans.len() / 2);
                    let shift = chunk.shift;
                    chunk.rebuild();
                    let mut new_chunk = SpanChunk {
                        spans: new_spans,
                        shift,
                        prefix: Vec::new(),
                    };
                    new_chunk.rebuild();
                    split = Some(new_chunk);
                }
            }
            if let Some(new_chunk) = split {
                self.chunks.insert(chunk_index + 1, new_chunk);
            }
        }
        self.len += 1;
        self.invalidate();
    }

    fn remove_visible_id(&mut self, id: SpanId) -> Option<VirtualSpan> {
        for chunk_index in 0..self.chunks.len() {
            let Some(offset) = self.chunks[chunk_index]
                .spans
                .iter()
                .position(|span| span.id == id)
            else {
                continue;
            };
            let base = self.chunk_base(chunk_index);
            let stored = self.chunks[chunk_index].spans.remove(offset);
            if self.chunks[chunk_index].spans.is_empty() {
                self.chunks.remove(chunk_index);
            } else {
                self.chunks[chunk_index].rebuild();
            }
            self.len -= 1;
            self.invalidate();
            return Some(stored.to_virtual(base));
        }
        None
    }

    fn shift_suffix(&mut self, (chunk, offset): (usize, usize), len: isize) {
        if chunk >= self.chunks.len() {
            return;
        }
        if chunk == 0 && offset == 0 {
            self.global_shift += len;
            return;
        }
        if offset == 0 {
            for data in &mut self.chunks[chunk..] {
                data.shift += len;
            }
            return;
        }
        let data = &mut self.chunks[chunk];
        for span in &mut data.spans[offset..] {
            span.start += len;
            span.end += len;
        }
        for later in &mut self.chunks[chunk + 1..] {
            later.shift += len;
        }
    }

    pub fn validate_add(&self, spec: &SpanSpec, display_len: usize) -> Result<(), VirtualError> {
        self.validate_spec(spec, display_len)?;
        if self.conflicting_span_start(spec.range).is_some() {
            return Err(VirtualError::Overlap {
                start: spec.range.start.get(),
            });
        }
        Ok(())
    }

    pub(crate) fn validate_replace(
        &self,
        spec: &SpanSpec,
        display_len: usize,
        start: CharPos,
    ) -> Result<(), VirtualError> {
        self.validate_spec(spec, display_len)?;
        if self.strictly_containing_range(start).is_some() {
            return Err(VirtualError::Overlap {
                start: spec.range.start.get(),
            });
        }
        Ok(())
    }

    fn validate_spec(&self, spec: &SpanSpec, display_len: usize) -> Result<(), VirtualError> {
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
        Ok(())
    }

    fn conflicting_span_start(&self, range: CharRange) -> Option<CharPos> {
        if range.is_empty() {
            return self
                .strictly_containing_range(range.start)
                .map(|span| span.start);
        }
        let cursor = self.first_starting_at_or_after(range.end);
        let (chunk, offset) = self.prev_cursor(cursor)?;
        let candidate = self.chunks[chunk].spans[offset].effective_range(self.chunk_base(chunk));
        ranges_conflict(candidate, range).then_some(candidate.start)
    }

    pub(crate) fn has_empty_span_in(&self, start: CharPos, end: CharPos) -> bool {
        let cursor = self.first_starting_at_or_after(start);
        let mut found = false;
        self.for_each_effective_from(cursor, |span_range, _, _| {
            if span_range.start > end {
                return false;
            }
            if span_range.is_empty() {
                found = true;
                return false;
            }
            true
        });
        found
    }

    pub(crate) fn contains_strictly(&self, pos: CharPos) -> bool {
        self.strictly_containing_range(pos).is_some()
    }

    pub(crate) fn overlapping_live(&self, start: CharPos, end: CharPos) -> Vec<VirtualSpan> {
        let mut found = Vec::new();
        if start >= end {
            return found;
        }
        let mut cursor = self.first_starting_at_or_after(start);
        if let Some(previous) = self.prev_cursor(cursor) {
            let range = self.chunks[previous.0].spans[previous.1]
                .effective_range(self.chunk_base(previous.0));
            if range.end > start {
                cursor = previous;
            }
        }
        self.for_each_effective_from(cursor, |range, stored, base| {
            if range.start >= end {
                return false;
            }
            if range.start < end && range.end > start {
                found.push(stored.to_virtual(base));
            }
            true
        });
        found
    }

    #[cfg(debug_assertions)]
    fn span_delta_span(span: &VirtualSpan) -> isize {
        span.range.len() as isize - span.source_len() as isize
    }

    pub(crate) fn source_len_for(&self, display_len: usize) -> usize {
        let total_delta = self.chunks.iter().map(SpanChunk::delta).sum::<isize>();
        let source_len = display_len as isize - total_delta;
        debug_assert!(source_len >= 0);
        source_len.max(0) as usize
    }

    pub(crate) fn display_of_source_biased_for(
        &self,
        pos: SourcePos,
        bias: Bias,
        display_len: usize,
    ) -> Option<CharPos> {
        let snapshot = self.snapshot();
        if pos.get() > self.source_len_for(display_len) {
            return None;
        }
        let p = pos.get() as isize;
        let total_delta = snapshot.prefix.last().copied().unwrap_or(0);
        let source_start_of = |index: usize| -> isize {
            snapshot.spans[index].range.start.get() as isize - snapshot.prefix[index]
        };
        let source_end_of = |index: usize| -> isize {
            source_start_of(index) + snapshot.spans[index].source_len() as isize
        };
        let mut low = 0;
        let mut high = snapshot.spans.len();
        while low < high {
            let middle = low + (high - low) / 2;
            if source_end_of(middle) < p {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let mut index = low;
        while index < snapshot.spans.len() {
            let span = &snapshot.spans[index];
            let source_start = source_start_of(index);
            if p < source_start {
                return Some(CharPos::new((p + snapshot.prefix[index]) as usize));
            }
            let source_end = source_start + span.source_len() as isize;
            if p == source_start {
                if (span.is_insert() || span.source_len() == 0) && bias == Bias::After {
                    index += 1;
                    continue;
                }
                return Some(span.range.start);
            }
            if p < source_end {
                return None;
            }
            index += 1;
        }
        Some(CharPos::new((p + total_delta) as usize))
    }

    pub(crate) fn display_of_source_biased_live(
        &self,
        pos: SourcePos,
        bias: Bias,
        display_len: usize,
    ) -> Option<CharPos> {
        if pos.get() > self.source_len_for(display_len) {
            return None;
        }
        let p = pos.get() as isize;
        let total_delta: isize = self.chunks.iter().map(SpanChunk::delta).sum();
        let mut running = 0isize;
        let mut found = None;
        for (chunk_index, chunk) in self.chunks.iter().enumerate() {
            let base = self.global_shift + chunk.shift;
            let Some(last) = chunk.spans.last() else {
                continue;
            };
            let last_prefix = chunk.prefix[chunk.spans.len() - 1];
            let last_source_end =
                last.start + base - (running + last_prefix) + last.source_len() as isize;
            if last_source_end >= p {
                let mut low = 0;
                let mut high = chunk.spans.len();
                while low < high {
                    let middle = low + (high - low) / 2;
                    let span = &chunk.spans[middle];
                    let source_start = span.start + base - (running + chunk.prefix[middle]);
                    let source_end = source_start + span.source_len() as isize;
                    if source_end < p {
                        low = middle + 1;
                    } else {
                        high = middle;
                    }
                }
                found = Some((chunk_index, low, running));
                break;
            }
            running += chunk.delta();
        }
        let Some((mut chunk_index, mut offset, mut running)) = found else {
            return Some(CharPos::new((p + total_delta) as usize));
        };
        loop {
            if chunk_index >= self.chunks.len() {
                return Some(CharPos::new((p + total_delta) as usize));
            }
            let chunk = &self.chunks[chunk_index];
            if offset >= chunk.spans.len() {
                running += chunk.delta();
                chunk_index += 1;
                offset = 0;
                continue;
            }
            let base = self.global_shift + chunk.shift;
            let span = &chunk.spans[offset];
            let source_start = span.start + base - (running + chunk.prefix[offset]);
            let source_end = source_start + span.source_len() as isize;
            if p < source_start {
                return Some(CharPos::new((p + running + chunk.prefix[offset]) as usize));
            }
            if p == source_start {
                if (span.is_insert() || span.source_len() == 0) && bias == Bias::After {
                    offset += 1;
                    continue;
                }
                return Some(CharPos::new((span.start + base) as usize));
            }
            if p < source_end {
                return None;
            }
            offset += 1;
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
        if is_tombstone_spec(&spec) {
            self.tombstones.push(VirtualSpan {
                id,
                kind: spec.kind,
                range: spec.range,
                face: spec.face,
                access: spec.access,
            });
            self.invalidate();
            return;
        }
        self.insert_stored(id, spec);
    }

    pub fn remove(&mut self, id: SpanId) -> Option<VirtualSpan> {
        if let Some(span) = self.remove_visible_id(id) {
            return Some(span);
        }
        let index = self.tombstones.iter().position(|span| span.id == id)?;
        self.invalidate();
        Some(self.tombstones.remove(index))
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.global_shift = 0;
        self.len = 0;
        self.tombstones.clear();
        self.invalidate();
    }

    pub fn get(&self, id: SpanId) -> Option<&VirtualSpan> {
        let snapshot = self.snapshot();
        snapshot
            .spans
            .iter()
            .find(|span| span.id == id)
            .or_else(|| self.tombstones.iter().find(|span| span.id == id))
    }

    pub fn set_access(&mut self, id: SpanId, access: VirtualAccess) -> Result<(), VirtualError> {
        let mut found = false;
        for data in &mut self.chunks {
            if let Some(span) = data.spans.iter_mut().find(|span| span.id == id) {
                span.access = access;
                found = true;
                break;
            }
        }
        if found {
            self.invalidate();
            return Ok(());
        }
        if let Some(span) = self.tombstones.iter_mut().find(|span| span.id == id) {
            span.access = access;
            self.invalidate();
            return Ok(());
        }
        Err(VirtualError::UnknownSpan(id.get()))
    }

    #[cfg(test)]
    pub(crate) fn set_range_for_test(&mut self, id: SpanId, range: CharRange) {
        for chunk_index in 0..self.chunks.len() {
            let base = self.chunk_base(chunk_index);
            let found = self.chunks[chunk_index]
                .spans
                .iter()
                .position(|span| span.id == id);
            if let Some(offset) = found {
                {
                    let span = &mut self.chunks[chunk_index].spans[offset];
                    span.start = range.start.get() as isize - base;
                    span.end = range.end.get() as isize - base;
                }
                self.chunks[chunk_index].rebuild();
                self.invalidate();
                return;
            }
        }
        if let Some(span) = self.tombstones.iter_mut().find(|span| span.id == id) {
            span.range = range;
            self.invalidate();
        }
    }

    /// Visible spans. An emptied `Insert` span is kept in the set as an undo
    /// tombstone, but it no longer participates in projection, navigation or
    /// provider conflict checks.
    pub fn iter(&self) -> impl Iterator<Item = &VirtualSpan> {
        self.snapshot().spans.iter()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// First display position where the visible spans are no longer sorted and
    /// disjoint. Ordered zero-width spans at the same gap are allowed.
    pub fn first_overlap(&self) -> Option<CharPos> {
        let snapshot = self.snapshot();
        let mut previous: Option<&VirtualSpan> = None;
        for span in &snapshot.spans {
            if let Some(previous) = previous
                && (ranges_conflict(previous.range, span.range)
                    || previous.range.end > span.range.start)
            {
                return Some(span.range.start);
            }
            previous = Some(span);
        }
        None
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_disjoint(&self) {
        let snapshot = self.snapshot();
        debug_assert_eq!(snapshot.prefix.len(), snapshot.spans.len() + 1);
        let mut running = 0isize;
        let mut previous: Option<&VirtualSpan> = None;
        for (index, span) in snapshot.spans.iter().enumerate() {
            debug_assert_eq!(snapshot.prefix[index], running);
            debug_assert!(!is_tombstone(span), "tombstone stored as a visible span");
            if let Some(previous) = previous {
                assert!(
                    span_order(previous) <= span_order(span),
                    "virtual spans are out of order at {:?}",
                    span.range
                );
                assert!(
                    previous.range.end <= span.range.start,
                    "virtual spans overlap at {:?}",
                    span.range.start
                );
            }
            running += Self::span_delta_span(span);
            previous = Some(span);
        }
        debug_assert_eq!(snapshot.prefix.last().copied().unwrap_or(0), running);
        debug_assert!(self.tombstones.iter().all(is_tombstone));
        let mut total = 0isize;
        for chunk in &self.chunks {
            total += chunk.delta();
        }
        debug_assert_eq!(running, total);
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn debug_assert_disjoint(&self) {}

    /// Half-open containment; a boundary belongs to the span starting there.
    pub fn span_at(&self, pos: CharPos) -> Option<&VirtualSpan> {
        let snapshot = self.snapshot();
        let end = snapshot
            .spans
            .partition_point(|span| span.range.start <= pos);
        let span = snapshot.spans[..end].last()?;
        span.range.contains(pos).then_some(span)
    }

    /// Spans that start or end at `pos`, in display order.
    pub fn boundary_spans(&self, pos: CharPos) -> impl Iterator<Item = &VirtualSpan> {
        let snapshot = self.snapshot();
        let spans = &snapshot.spans;
        let first_starting = spans.partition_point(|span| span.range.start < pos);
        let ending = first_starting.checked_sub(1).and_then(|index| {
            let span = &spans[index];
            (span.range.end == pos).then_some(span)
        });
        let last_starting = first_starting
            + spans[first_starting..].partition_point(|span| span.range.start == pos);
        ending
            .into_iter()
            .chain(spans[first_starting..last_starting].iter())
    }

    pub fn overlapping(&self, start: CharPos, end: CharPos) -> impl Iterator<Item = &VirtualSpan> {
        let snapshot = self.snapshot();
        let spans = &snapshot.spans;
        let mut lower = spans.partition_point(|span| span.range.start < start);
        if lower > 0 && spans[lower - 1].range.end > start {
            lower -= 1;
        }
        let upper = spans
            .partition_point(|span| span.range.start < end)
            .max(lower);
        spans[lower..upper]
            .iter()
            .filter(move |span| span.range.start < end && span.range.end > start)
    }

    /// The span whose text strictly contains `pos`; boundaries are not inside.
    pub fn strictly_containing(&self, pos: CharPos) -> Option<&VirtualSpan> {
        let snapshot = self.snapshot();
        let end = snapshot
            .spans
            .partition_point(|span| span.range.start < pos);
        let span = snapshot.spans[..end].last()?;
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
            Region::Virtual(id) => match self.live_span_info(id) {
                Some((range, access)) if access.enterable() => {
                    if pos < range.start {
                        (range.start, Region::Virtual(id))
                    } else if pos > range.end {
                        (range.end, Region::Virtual(id))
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
        match self.strictly_containing_range(pos) {
            Some(range) => {
                let to_start = pos - range.start;
                let to_end = range.end - pos;
                if to_start <= to_end {
                    range.start
                } else {
                    range.end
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
        let len = len as isize;
        let boundary = self.first_starting_at_or_after(pos);
        if let Some((chunk, offset)) = self.prev_cursor(boundary) {
            let base = self.chunk_base(chunk);
            let end = self.chunks[chunk].spans[offset].end + base;
            if (pos.get() as isize) < end {
                self.chunks[chunk].spans[offset].end += len;
                self.chunks[chunk].rebuild();
            }
        }
        let mut shift_cursor = boundary;
        if bias == Bias::After {
            while let Some((chunk, offset)) = self.cursor_at(shift_cursor) {
                let base = self.chunk_base(chunk);
                let span = &self.chunks[chunk].spans[offset];
                if span.start + base == pos.get() as isize && span.is_empty() {
                    shift_cursor = self.next_cursor((chunk, offset));
                } else {
                    break;
                }
            }
        }
        self.shift_suffix(shift_cursor, len);
        for span in &mut self.tombstones {
            if span.range.start < pos {
                continue;
            }
            if span.range.is_empty() && span.range.start == pos && bias == Bias::After {
                continue;
            }
            span.range.start += len as usize;
            span.range.end += len as usize;
        }
        self.invalidate();
    }

    fn cursor_at(&self, (chunk, offset): (usize, usize)) -> Option<(usize, usize)> {
        if chunk < self.chunks.len() && offset < self.chunks[chunk].spans.len() {
            Some((chunk, offset))
        } else {
            None
        }
    }

    fn next_cursor(&self, (chunk, offset): (usize, usize)) -> (usize, usize) {
        if chunk < self.chunks.len() && offset + 1 < self.chunks[chunk].spans.len() {
            (chunk, offset + 1)
        } else {
            (chunk + 1, 0)
        }
    }

    /// Insertion at a display gap whose slot is known from a source offset.
    /// Zero-width `Replace` spans before the source offset stay put; the chain
    /// from the offset onward shifts right, so real text lands between hidden
    /// strings.
    pub(crate) fn after_insert_gap_split(
        &mut self,
        pos: CharPos,
        len: usize,
        source_at_pos: usize,
        source_offset: usize,
        bias: Bias,
    ) {
        if len == 0 {
            return;
        }
        let mut spans = self.collect_effective_spans();
        let mut source_cursor = source_at_pos;
        for span in &mut spans {
            if span.range.is_empty() {
                if !span.is_insert() && span.range.start == pos {
                    let shift = source_offset <= source_cursor;
                    source_cursor += span.source_len();
                    if shift {
                        span.range.start += len;
                        span.range.end += len;
                    }
                } else if span.range.start > pos
                    || (span.range.start == pos && bias == Bias::Before)
                {
                    span.range.start += len;
                    span.range.end += len;
                }
            } else if pos <= span.range.start {
                span.range.start += len;
                span.range.end += len;
            } else if pos < span.range.end {
                span.range.end += len;
            }
        }
        for span in &mut self.tombstones {
            if span.range.is_empty() {
                if span.range.start > pos || (span.range.start == pos && bias == Bias::Before) {
                    span.range.start += len;
                    span.range.end += len;
                }
            } else if pos <= span.range.start {
                span.range.start += len;
                span.range.end += len;
            } else if pos < span.range.end {
                span.range.end += len;
            }
        }
        spans.sort_by_key(span_order);
        self.set_effective_spans(spans);
    }

    /// Insertion into a span's own text grows the span at its end and shifts
    /// every span starting at or after its old end, including tombstones.
    pub fn after_insert_virtual(&mut self, id: SpanId, len: usize) -> Result<(), VirtualError> {
        if len == 0 {
            return Ok(());
        }
        let visible = self.collect_effective_spans();
        let visible_index = visible.iter().position(|span| span.id == id);
        if let Some(index) = visible_index {
            let target = visible[index].clone();
            let start = target.range.start;
            let old_end = target.range.end;
            let new_end = old_end + len;
            let grown = CharRange::new(start, new_end);
            if let Some(conflict) = visible.iter().find(|span| {
                span.id != id && span.range.start < old_end && ranges_conflict(span.range, grown)
            }) {
                return Err(VirtualError::Overlap {
                    start: conflict.range.start.get(),
                });
            }
            let mut next = Vec::with_capacity(visible.len());
            for (span_index, mut span) in visible.into_iter().enumerate() {
                if span_index == index {
                    continue;
                }
                if span.range.start > old_end || (span.range.start == old_end && span_index > index)
                {
                    span.range.start += len;
                    span.range.end += len;
                }
                next.push(span);
            }
            for span in &mut self.tombstones {
                if span.range.start >= old_end {
                    span.range.start += len;
                    span.range.end += len;
                }
            }
            let mut updated = target;
            updated.range = grown;
            next.push(updated);
            next.sort_by_key(span_order);
            self.set_effective_spans(next);
            return Ok(());
        }
        let tombstone_index = self
            .tombstones
            .iter()
            .position(|span| span.id == id)
            .ok_or(VirtualError::UnknownSpan(id.get()))?;
        let target = self.tombstones[tombstone_index].clone();
        let start = target.range.start;
        let old_end = target.range.end;
        let new_end = old_end + len;
        let grown = CharRange::new(start, new_end);
        if let Some(conflict) = visible.iter().find(|span| {
            span.id != id && span.range.start < old_end && ranges_conflict(span.range, grown)
        }) {
            return Err(VirtualError::Overlap {
                start: conflict.range.start.get(),
            });
        }
        let mut next = visible;
        for span in &mut next {
            if span.range.start >= old_end {
                span.range.start += len;
                span.range.end += len;
            }
        }
        for span in &mut self.tombstones {
            if span.id != id && span.range.start >= old_end {
                span.range.start += len;
                span.range.end += len;
            }
        }
        self.tombstones.remove(tombstone_index);
        let mut updated = target;
        updated.range = grown;
        next.push(updated);
        next.sort_by_key(span_order);
        self.set_effective_spans(next);
        Ok(())
    }

    /// Adjust ranges after deleting display chars `[start, end)`. Insert spans
    /// that become empty are kept for undo; provider removal is explicit.
    pub fn after_delete(&mut self, start: CharPos, end: CharPos) {
        if start >= end {
            return;
        }
        let removed = end - start;
        let last_visible_end = self.chunks.last().and_then(|chunk| {
            let base = self.global_shift + chunk.shift;
            chunk.spans.last().map(|span| span.end + base)
        });
        if last_visible_end.is_none_or(|last_end| last_end <= start.get() as isize) {
            for span in &mut self.tombstones {
                if span.range.end <= start {
                    continue;
                }
                if span.range.start >= end {
                    span.range.start -= removed;
                    span.range.end -= removed;
                } else {
                    span.range.start = start;
                    span.range.end = start;
                }
            }
            self.invalidate();
            return;
        }
        let cursor = self.first_starting_at_or_after(start);
        let first_after = self.cursor_at(cursor).map(|(chunk, offset)| {
            let base = self.chunk_base(chunk);
            self.chunks[chunk].spans[offset].effective_range(base)
        });
        let previous_end = self.prev_cursor(cursor).map(|(chunk, offset)| {
            let base = self.chunk_base(chunk);
            let span = &self.chunks[chunk].spans[offset];
            span.end + base
        });
        if first_after.is_some_and(|range| range.start >= end)
            && previous_end.is_none_or(|previous_end| previous_end <= start.get() as isize)
        {
            self.shift_suffix(cursor, -(removed as isize));
            for span in &mut self.tombstones {
                if span.range.end <= start {
                    continue;
                }
                if span.range.start >= end {
                    span.range.start -= removed;
                    span.range.end -= removed;
                } else {
                    span.range.start = start;
                    span.range.end = start;
                }
            }
            self.invalidate();
            return;
        }
        for span in &mut self.tombstones {
            if span.range.end <= start {
                continue;
            }
            if span.range.start >= end {
                span.range.start -= removed;
                span.range.end -= removed;
            } else {
                span.range.start = start;
                span.range.end = start;
            }
        }
        let mut spans = self.collect_effective_spans();
        for span in &mut spans {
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
        let mut visible = Vec::with_capacity(spans.len());
        for span in spans {
            if is_tombstone(&span) {
                self.tombstones.push(span);
            } else {
                visible.push(span);
            }
        }
        visible.sort_by_key(span_order);
        self.set_effective_spans(visible);
    }
}

fn is_tombstone_spec(spec: &SpanSpec) -> bool {
    spec.kind.is_insert() && spec.range.is_empty()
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
        self.spans.source_len_for(self.display_len())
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

    /// Source text for `range`, without materializing the whole projection.
    ///
    /// Used by language consumers that parse a bounded window of a large
    /// buffer: extracting the window must not cost a full copy.
    pub fn source_slice(&self, range: CharRange) -> String {
        let mut out = String::new();
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in self.spans.iter() {
            let gap = span.range.start.get().saturating_sub(display_cursor);
            if gap > 0 {
                push_display_overlap(
                    &mut out,
                    self.display,
                    display_cursor,
                    source_cursor,
                    gap,
                    range,
                );
                source_cursor += gap;
            }
            if let Some(hidden) = span.kind.hidden() {
                push_text_overlap(&mut out, hidden, source_cursor, range);
                source_cursor += hidden.chars().count();
            }
            display_cursor = span.range.end.get().max(display_cursor);
        }
        let tail = self.display_len().saturating_sub(display_cursor);
        if tail > 0 {
            push_display_overlap(
                &mut out,
                self.display,
                display_cursor,
                source_cursor,
                tail,
                range,
            );
        }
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
        let snapshot = self.spans.snapshot();
        let index = snapshot
            .spans
            .partition_point(|span| span.range.start < pos);
        if index > 0 && snapshot.spans[index - 1].range.end > pos {
            return None;
        }
        let source = pos.get() as isize - snapshot.prefix[index];
        debug_assert!(source >= 0);
        Some(SourcePos::new(source as usize))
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
        if let Some(span) = self.spans.strictly_containing(pos) {
            return self
                .source_range_of_span(span.id)
                .map(|range| range.start)
                .unwrap_or(SourcePos::ZERO);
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
        self.spans
            .display_of_source_biased_for(pos, bias, self.display_len())
    }

    /// Exact source anchor for a display gap at `pos` using `offset` as the
    /// source offset before any pure folds at the gap. Returns `None` when the
    /// gap is inside virtual text or does not correspond to the offset.
    pub fn source_anchor_at(&self, pos: CharPos, offset: usize) -> Option<SourceAnchor> {
        let display_len = self.display_len();
        let source_len = self.source_len();
        if pos.get() > display_len || offset > source_len {
            return None;
        }
        self.source_of_display(pos)?;
        let snapshot = self.spans.snapshot();
        let source_offset = offset as isize;
        if snapshot.contains_hidden_offset(source_offset) {
            return None;
        }
        let first = snapshot.first_source_start_at_or_after(source_offset);
        let mut zero_spans_before = 0;
        let mut index = first;
        while index < snapshot.spans.len() {
            let span = &snapshot.spans[index];
            if snapshot.source_start_at(index) != source_offset || span.source_len() != 0 {
                break;
            }
            if span.range.end.get() <= pos.get() {
                zero_spans_before += 1;
                index += 1;
            } else {
                break;
            }
        }
        let anchor = SourceAnchor {
            offset,
            zero_spans_before,
        };
        (self.display_of_source_anchor_inner(snapshot, anchor, display_len) == Some(pos))
            .then_some(anchor)
    }

    /// Display gap for an exact source anchor. A zero-source-length span chain
    /// at `offset` splits into `len + 1` gaps; `zero_spans_before` selects one.
    pub fn display_of_source_anchor(&self, anchor: SourceAnchor) -> Option<CharPos> {
        let snapshot = self.spans.snapshot();
        self.display_of_source_anchor_inner(snapshot, anchor, self.display_len())
    }

    fn display_of_source_anchor_inner(
        &self,
        snapshot: &SpanSnapshot,
        anchor: SourceAnchor,
        display_len: usize,
    ) -> Option<CharPos> {
        let source_len = self.spans.source_len_for(display_len);
        if anchor.offset > source_len {
            return None;
        }
        let offset = anchor.offset as isize;
        if snapshot.contains_hidden_offset(offset) {
            return None;
        }
        let base = self.spans.display_of_source_biased_for(
            SourcePos::new(anchor.offset),
            Bias::Before,
            display_len,
        )?;
        if anchor.zero_spans_before == 0 {
            return Some(base);
        }
        let first = snapshot.first_source_start_at_or_after(offset);
        let mut count = 0;
        let mut index = first;
        while index < snapshot.spans.len() {
            let span = &snapshot.spans[index];
            if snapshot.source_start_at(index) != offset || span.source_len() != 0 {
                break;
            }
            count += 1;
            if count == anchor.zero_spans_before {
                return Some(span.range.end);
            }
            index += 1;
        }
        None
    }

    /// Source range a visible span covers: `Replace` hidden text, or an empty
    /// range at the span's source boundary for `Insert`.
    pub fn source_range_of_span(&self, id: SpanId) -> Option<SourceRange> {
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in self.spans.iter() {
            let start = span.range.start.get();
            let end = span.range.end.get();
            source_cursor += start - display_cursor;
            let source_end = match &span.kind {
                SpanKind::Insert => source_cursor,
                SpanKind::Replace { hidden } => source_cursor + hidden.chars().count(),
            };
            if span.id == id {
                return Some(SourceRange::new(
                    SourcePos::new(source_cursor),
                    SourcePos::new(source_end),
                ));
            }
            source_cursor = source_end;
            display_cursor = end;
        }
        None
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

fn push_display_overlap(
    out: &mut String,
    display: &Rope,
    display_start: usize,
    source_start: usize,
    len: usize,
    range: CharRange,
) {
    let from = range.start.get().max(source_start);
    let to = range.end.get().min(source_start + len);
    if from >= to {
        return;
    }
    let offset = display_start + (from - source_start);
    out.push_str(&display.slice(offset..offset + (to - from)).to_string());
}

fn push_text_overlap(out: &mut String, text: &str, source_start: usize, range: CharRange) {
    let len = text.chars().count();
    let from = range.start.get().max(source_start);
    let to = range.end.get().min(source_start + len);
    if from >= to {
        return;
    }
    out.extend(text.chars().skip(from - source_start).take(to - from));
}

fn is_tombstone(span: &VirtualSpan) -> bool {
    span.is_insert() && span.range.is_empty()
}

fn span_order(span: &VirtualSpan) -> (CharPos, u8) {
    span_order_for(span.range)
}

fn span_order_for(range: CharRange) -> (CharPos, u8) {
    (range.start, u8::from(!range.is_empty()))
}

fn ranges_conflict(a: CharRange, b: CharRange) -> bool {
    match (a.is_empty(), b.is_empty()) {
        (false, false) => a.start < b.end && b.start < a.end,
        (true, false) => b.start < a.start && a.start < b.end,
        (false, true) => a.start < b.start && b.start < a.end,
        (true, true) => false,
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
    fn source_slices_match_the_source_text() {
        let display = Rope::from_str("abZcd");
        let mut spans = VirtualSet::default();
        replace(&mut spans, 2, 3, "XY", display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        let display = Rope::from_str("abZWcd");
        let mut inserted = VirtualSet::default();
        insert(&mut inserted, 2, 4, display.len_chars());
        let inserted = TextProjection::new(&display, &inserted);

        for projection in [&projection, &inserted] {
            let source = projection.source_text();
            let chars = source.chars().count();
            for start in 0..=chars {
                for end in start..=chars {
                    let expected: String = source.chars().skip(start).take(end - start).collect();
                    assert_eq!(
                        projection
                            .source_slice(CharRange::new(CharPos::new(start), CharPos::new(end))),
                        expected,
                        "{start}..{end} of {source:?}"
                    );
                }
            }
        }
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
    fn empty_replaces_share_a_gap_in_source_order() {
        let mut set = VirtualSet::default();
        let first = replace(&mut set, 2, 2, "XY", 10);
        let second = set
            .add(
                SpanSpec::replace(
                    CharRange::new(CharPos::new(2), CharPos::new(2)),
                    "ZW",
                    None,
                    access(),
                ),
                10,
            )
            .expect("zero-width replaces may share a gap");
        assert_eq!(
            set.iter().map(span_identity).collect::<Vec<_>>(),
            vec![
                (first, CharRange::new(CharPos::new(2), CharPos::new(2))),
                (second, CharRange::new(CharPos::new(2), CharPos::new(2))),
            ]
        );
        let display = Rope::from_str("ab");
        assert_eq!(TextProjection::new(&display, &set).source_text(), "abXYZW");
        assert_eq!(set.first_overlap(), None);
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
    fn a_replace_end_bias_skips_following_insert_spans() {
        let display = Rope::from_str("aRVVd");
        let mut spans = VirtualSet::default();
        replace(&mut spans, 1, 2, "bc", display.len_chars());
        insert(&mut spans, 2, 4, display.len_chars());
        let projection = TextProjection::new(&display, &spans);

        assert_eq!(projection.source_text(), "abcd");
        assert_eq!(
            projection.display_of_source_biased(SourcePos::new(3), Bias::Before),
            Some(CharPos::new(2))
        );
        assert_eq!(
            projection.display_of_source_biased(SourcePos::new(3), Bias::After),
            Some(CharPos::new(4))
        );
    }

    #[test]
    fn growing_an_insert_span_keeps_a_zero_width_replace_after_it() {
        let mut spans = VirtualSet::default();
        let insert = insert(&mut spans, 1, 2, 4);
        spans.after_delete(CharPos::new(1), CharPos::new(2));
        let replace = replace(&mut spans, 1, 1, "b", 4);

        spans.after_insert_virtual(insert, 2).unwrap();

        assert_eq!(
            spans.get(insert).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(3))
        );
        assert_eq!(
            spans.get(replace).unwrap().range,
            CharRange::new(CharPos::new(3), CharPos::new(3))
        );
        assert_eq!(spans.first_overlap(), None);
        let display = Rope::from_str("aXXcd");
        assert_eq!(TextProjection::new(&display, &spans).source_text(), "abcd");
    }

    #[test]
    fn zero_width_replaces_share_a_gap_in_source_order_and_split_on_insert() {
        let mut spans = VirtualSet::default();
        let first = replace(&mut spans, 1, 1, "b", 1);
        let second = replace(&mut spans, 1, 1, "d", 1);
        let folded = Rope::from_str("a");
        let projection = TextProjection::new(&folded, &spans);
        assert_eq!(spans.first_overlap(), None);
        assert_eq!(projection.source_text(), "abd");
        assert_eq!(projection.real_text(), "a");

        spans.after_insert_gap_split(CharPos::new(1), 1, 1, 2, Bias::After);

        assert_eq!(
            spans.get(first).unwrap().range,
            CharRange::new(CharPos::new(1), CharPos::new(1))
        );
        assert_eq!(
            spans.get(second).unwrap().range,
            CharRange::new(CharPos::new(2), CharPos::new(2))
        );
        let restored = Rope::from_str("ac");
        assert_eq!(TextProjection::new(&restored, &spans).source_text(), "abcd");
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
                        let actual: Vec<CharRange> = spans.iter().map(|span| span.range).collect();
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

    #[test]
    fn growing_the_second_of_two_empty_spans_keeps_order() {
        let mut spans = VirtualSet::default();
        let first = replace(&mut spans, 2, 3, "x", 4);
        let second = replace(&mut spans, 3, 4, "y", 4);
        spans.after_delete(CharPos::new(2), CharPos::new(4));
        assert_eq!(spans.len(), 2);

        spans.after_insert_virtual(second, 1).unwrap();

        assert_eq!(
            spans.iter().map(span_identity).collect::<Vec<_>>(),
            vec![
                (first, CharRange::new(CharPos::new(2), CharPos::new(2))),
                (second, CharRange::new(CharPos::new(2), CharPos::new(3))),
            ]
        );
        let display = Rope::from_str("abQ");
        let projection = TextProjection::new(&display, &spans);
        assert_eq!(projection.source_text(), "abxy");
        assert_eq!(projection.real_text(), "ab");
        spans.debug_assert_disjoint();
    }

    fn linear_source_len(spans: &VirtualSet, display_len: usize) -> usize {
        let mut total = 0;
        let mut cursor = 0;
        for span in spans.iter() {
            let start = span.range.start.get();
            if start > cursor {
                total += start - cursor;
            }
            total += span.source_len();
            cursor = span.range.end.get().max(cursor);
        }
        total + display_len.saturating_sub(cursor)
    }

    fn linear_source_of_display(
        spans: &VirtualSet,
        display_len: usize,
        pos: CharPos,
    ) -> Option<SourcePos> {
        if pos.get() > display_len {
            return None;
        }
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in spans.iter() {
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

    fn linear_display_of_source(
        spans: &VirtualSet,
        display_len: usize,
        pos: SourcePos,
        bias: Bias,
    ) -> Option<CharPos> {
        if pos.get() > linear_source_len(spans, display_len) {
            return None;
        }
        let mut display_cursor = 0;
        let mut source_cursor = 0;
        for span in spans.iter() {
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
                    (SpanKind::Replace { hidden }, Bias::After) if hidden.is_empty() => {
                        source_cursor = gap_end;
                        display_cursor = end;
                        continue;
                    }
                    _ => return Some(CharPos::new(start)),
                }
            }
            source_cursor = gap_end;
            match &span.kind {
                SpanKind::Insert => display_cursor = end,
                SpanKind::Replace { hidden } => {
                    let hidden_end = source_cursor + hidden.chars().count();
                    if pos.get() < hidden_end {
                        return None;
                    }
                    source_cursor = hidden_end;
                    display_cursor = end;
                }
            }
        }
        Some(CharPos::new(display_cursor + (pos.get() - source_cursor)))
    }

    fn assert_valid_set(spans: &VirtualSet) {
        let snapshot = spans.snapshot();
        assert_eq!(snapshot.prefix.len(), snapshot.spans.len() + 1);
        let mut prefix = 0isize;
        let mut previous: Option<&VirtualSpan> = None;
        for (index, span) in snapshot.spans.iter().enumerate() {
            assert_eq!(snapshot.prefix[index], prefix);
            assert!(!is_tombstone(span));
            if let Some(previous) = previous {
                assert!(
                    span_order(previous) <= span_order(span),
                    "spans out of order: {previous:?} then {span:?}"
                );
                assert!(
                    previous.range.end <= span.range.start,
                    "spans overlap: {previous:?} then {span:?}"
                );
            }
            prefix += span.range.len() as isize - span.source_len() as isize;
            previous = Some(span);
        }
        assert_eq!(snapshot.prefix.last().copied(), Some(prefix));
        assert!(spans.tombstones.iter().all(is_tombstone));
        assert!(spans.first_overlap().is_none());
    }

    fn all_ranges(spans: &VirtualSet) -> Vec<(SpanId, CharRange)> {
        let mut ranges: Vec<_> = spans
            .iter()
            .chain(spans.tombstones.iter())
            .map(|span| (span.id, span.range))
            .collect();
        ranges.sort_by_key(|(id, _)| *id);
        ranges
    }

    #[test]
    fn random_mutations_preserve_order_index_and_mappings() {
        let mut seed = 0xD00D_1D1E_5EED;
        let mut saw_tombstone = false;
        for case in 0..120 {
            let mut spans = VirtualSet::default();
            let mut display_len = 20 + (next(&mut seed) % 20) as usize;
            for step in 0..50 {
                match next(&mut seed) % 6 {
                    0 => {
                        let start = (next(&mut seed) % display_len as u64) as usize;
                        let end = (start + 1 + (next(&mut seed) % 4) as usize).min(display_len);
                        if start < end {
                            let _ = spans.add(
                                SpanSpec::insert(
                                    CharRange::new(CharPos::new(start), CharPos::new(end)),
                                    None,
                                    access(),
                                ),
                                display_len,
                            );
                        }
                    }
                    1 => {
                        let start = (next(&mut seed) % display_len as u64) as usize;
                        let end = if next(&mut seed).is_multiple_of(3) {
                            start
                        } else {
                            (start + 1 + (next(&mut seed) % 4) as usize).min(display_len)
                        };
                        let hidden = if start == end { "H" } else { "" };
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
                        saw_tombstone |= !spans.tombstones.is_empty();
                    }
                    3 => {
                        let pos = (next(&mut seed) % display_len as u64) as usize;
                        let len = (next(&mut seed) % 4) as usize;
                        let bias = if next(&mut seed).is_multiple_of(2) {
                            Bias::Before
                        } else {
                            Bias::After
                        };
                        spans.after_insert_gap(CharPos::new(pos), len, bias);
                        display_len += len;
                    }
                    4 if !spans.is_empty() || !spans.tombstones.is_empty() => {
                        let ids: Vec<SpanId> = spans
                            .iter()
                            .chain(spans.tombstones.iter())
                            .map(|span| span.id)
                            .collect();
                        let id = ids[(next(&mut seed) as usize) % ids.len()];
                        let len = 1 + (next(&mut seed) % 3) as usize;
                        let target = spans.get(id).unwrap().clone();
                        let start = target.range.start;
                        let old_end = target.range.end;
                        let grown = CharRange::new(start, old_end + len);
                        let conflict = spans.iter().any(|span| {
                            span.id != id
                                && span.range.start < old_end
                                && ranges_conflict(span.range, grown)
                        });
                        let visible_order: Vec<SpanId> = spans.iter().map(|span| span.id).collect();
                        let visible_target = visible_order.iter().position(|span| *span == id);
                        let before = all_ranges(&spans);
                        let result = spans.after_insert_virtual(id, len);
                        if conflict {
                            assert_eq!(
                                result,
                                Err(VirtualError::Overlap {
                                    start: spans
                                        .iter()
                                        .find(|span| {
                                            span.id != id
                                                && span.range.start < old_end
                                                && ranges_conflict(span.range, grown)
                                        })
                                        .map(|span| span.range.start.get())
                                        .unwrap()
                                }),
                                "case {case} step {step}"
                            );
                            assert_eq!(all_ranges(&spans), before);
                        } else {
                            assert_eq!(result, Ok(()), "case {case} step {step}");
                            display_len += len;
                            let mut expected = before;
                            for (span_id, range) in &mut expected {
                                if *span_id == id {
                                    range.end = old_end + len;
                                } else if let Some(target_index) = visible_target {
                                    let span_index =
                                        visible_order.iter().position(|visible| visible == span_id);
                                    if range.start > old_end
                                        || (range.start == old_end
                                            && span_index.is_none_or(|index| index > target_index))
                                    {
                                        range.start += len;
                                        range.end += len;
                                    }
                                } else if range.start >= old_end {
                                    range.start += len;
                                    range.end += len;
                                }
                            }
                            assert_eq!(all_ranges(&spans), expected, "case {case} step {step}");
                        }
                    }
                    5 if !spans.is_empty() || !spans.tombstones.is_empty() => {
                        let ids: Vec<SpanId> = spans
                            .iter()
                            .chain(spans.tombstones.iter())
                            .map(|span| span.id)
                            .collect();
                        let id = ids[(next(&mut seed) as usize) % ids.len()];
                        spans.remove(id);
                    }
                    _ => {}
                }
                assert_valid_set(&spans);
                let display = Rope::from_str(&"x".repeat(display_len));
                let projection = TextProjection::new(&display, &spans);
                assert_eq!(
                    projection.source_len(),
                    linear_source_len(&spans, display_len),
                    "case {case} step {step}"
                );
                for position in 0..=display_len {
                    let pos = CharPos::new(position);
                    assert_eq!(
                        projection.source_of_display(pos),
                        linear_source_of_display(&spans, display_len, pos),
                        "case {case} step {step} display {position}"
                    );
                    let expected_boundary: Vec<_> = spans
                        .iter()
                        .filter(|span| span.range.start == pos || span.range.end == pos)
                        .map(span_identity)
                        .collect();
                    assert_eq!(
                        spans
                            .boundary_spans(pos)
                            .map(span_identity)
                            .collect::<Vec<_>>(),
                        expected_boundary,
                        "case {case} step {step} boundary at {position}"
                    );
                    let expected_span_at = spans
                        .iter()
                        .filter(|span| span.range.start <= pos && pos < span.range.end)
                        .last()
                        .map(span_identity);
                    assert_eq!(
                        spans.span_at(pos).map(span_identity),
                        expected_span_at,
                        "case {case} step {step} span_at {position}"
                    );
                    if let Some(source_pos) = projection.source_of_display(pos) {
                        let anchor = projection
                            .source_anchor_at(pos, source_pos.get())
                            .unwrap_or_else(|| {
                                panic!(
                                    "case {case} step {step} missing anchor at display {position}"
                                )
                            });
                        assert_eq!(
                            projection.display_of_source_anchor(anchor),
                            Some(pos),
                            "case {case} step {step} anchor round trip at {position}"
                        );
                    }
                }
                for start in 0..=display_len {
                    for end in start..=display_len {
                        let start = CharPos::new(start);
                        let end = CharPos::new(end);
                        let expected: Vec<_> = spans
                            .iter()
                            .filter(|span| span.range.start < end && span.range.end > start)
                            .map(span_identity)
                            .collect();
                        assert_eq!(
                            spans
                                .overlapping(start, end)
                                .map(span_identity)
                                .collect::<Vec<_>>(),
                            expected,
                            "case {case} step {step} overlapping {start:?}..{end:?}"
                        );
                    }
                }
                for position in 0..=projection.source_len() {
                    let pos = SourcePos::new(position);
                    for bias in [Bias::Before, Bias::After] {
                        let expected = linear_display_of_source(&spans, display_len, pos, bias);
                        assert_eq!(
                            projection.display_of_source_biased(pos, bias),
                            expected,
                            "case {case} step {step} source {position} {bias:?}"
                        );
                        assert_eq!(
                            spans.display_of_source_biased_live(pos, bias, display_len),
                            expected,
                            "case {case} step {step} live source {position} {bias:?}"
                        );
                    }
                }
            }
        }
        assert!(saw_tombstone);
    }

    #[test]
    fn source_range_of_span_ignores_a_leading_zero_width_fold() {
        let display = Rope::from_str("…");
        let mut spans = VirtualSet::default();
        let fold = replace(&mut spans, 0, 0, "X", display.len_chars());
        let replaced = replace(&mut spans, 0, 1, "(b c)", display.len_chars());
        let projection = TextProjection::new(&display, &spans);
        assert_eq!(projection.source_text(), "X(b c)");
        assert_eq!(
            projection.source_range_of_span(fold),
            Some(SourceRange::new(SourcePos::new(0), SourcePos::new(1)))
        );
        assert_eq!(
            projection.source_range_of_span(replaced),
            Some(SourceRange::new(SourcePos::new(1), SourcePos::new(6)))
        );
    }

    fn reference_split_ranges(
        spans: &VirtualSet,
        pos: CharPos,
        len: usize,
        source_at_pos: usize,
        source_offset: usize,
        bias: Bias,
    ) -> Vec<(SpanId, CharRange)> {
        let mut visible: Vec<VirtualSpan> = spans.iter().cloned().collect();
        let mut source_cursor = source_at_pos;
        for span in &mut visible {
            if span.range.is_empty() {
                if !span.is_insert() && span.range.start == pos {
                    let shift = source_offset <= source_cursor;
                    source_cursor += span.source_len();
                    if shift {
                        span.range.start += len;
                        span.range.end += len;
                    }
                } else if span.range.start > pos
                    || (span.range.start == pos && bias == Bias::Before)
                {
                    span.range.start += len;
                    span.range.end += len;
                }
            } else if pos <= span.range.start {
                span.range.start += len;
                span.range.end += len;
            } else if pos < span.range.end {
                span.range.end += len;
            }
        }
        let mut tombstones = spans.tombstones.clone();
        for span in &mut tombstones {
            if span.range.is_empty() {
                if span.range.start > pos || (span.range.start == pos && bias == Bias::Before) {
                    span.range.start += len;
                    span.range.end += len;
                }
            } else if pos <= span.range.start {
                span.range.start += len;
                span.range.end += len;
            } else if pos < span.range.end {
                span.range.end += len;
            }
        }
        visible.sort_by_key(span_order);
        let mut all: Vec<(SpanId, CharRange)> = visible
            .into_iter()
            .map(|span| (span.id, span.range))
            .chain(tombstones.into_iter().map(|span| (span.id, span.range)))
            .collect();
        all.sort_by_key(|(id, _)| *id);
        all
    }

    #[test]
    fn multi_chunk_split_gap_and_queries_match_reference() {
        let mut seed = 0x51E7_6A9D_0C44_1B2E;
        for case in 0..20 {
            let mut spans = VirtualSet::default();
            let mut display_len = 160;
            for index in 0..70 {
                let start = index * 2;
                spans
                    .add(
                        SpanSpec::insert(
                            CharRange::new(CharPos::new(start), CharPos::new(start + 1)),
                            None,
                            access(),
                        ),
                        display_len,
                    )
                    .unwrap();
            }
            for gap in [0usize, 4, 12, 30, 60, 100, 140, 150] {
                let hidden = format!("H{gap}");
                spans
                    .add(
                        SpanSpec::replace(
                            CharRange::new(CharPos::new(gap), CharPos::new(gap)),
                            hidden.clone(),
                            None,
                            access(),
                        ),
                        display_len,
                    )
                    .unwrap();
                spans
                    .add(
                        SpanSpec::replace(
                            CharRange::new(CharPos::new(gap), CharPos::new(gap)),
                            hidden,
                            None,
                            access(),
                        ),
                        display_len,
                    )
                    .unwrap();
            }
            assert!(spans.chunks.len() > 1, "case {case} did not span chunks");
            assert_valid_set(&spans);

            for step in 0..12 {
                let display = Rope::from_str(&"x".repeat(display_len));
                let projection = TextProjection::new(&display, &spans);
                let original_source_len = projection.source_len();
                let pos = CharPos::new((next(&mut seed) as usize) % (display_len + 1));
                let source_at_pos = projection
                    .source_of_display(pos)
                    .map(|p| p.get())
                    .unwrap_or(0);
                let source_offset = if next(&mut seed).is_multiple_of(2) {
                    source_at_pos
                } else {
                    (source_at_pos + (next(&mut seed) % 3) as usize).min(original_source_len)
                };
                let bias = if next(&mut seed).is_multiple_of(2) {
                    Bias::Before
                } else {
                    Bias::After
                };
                let len = 1 + (next(&mut seed) % 3) as usize;
                let expected =
                    reference_split_ranges(&spans, pos, len, source_at_pos, source_offset, bias);
                spans.after_insert_gap_split(pos, len, source_at_pos, source_offset, bias);
                display_len += len;
                assert_eq!(
                    all_ranges(&spans),
                    expected,
                    "case {case} step {step} split at {pos:?}"
                );
                assert_valid_set(&spans);
                let display = Rope::from_str(&"x".repeat(display_len));
                let projection = TextProjection::new(&display, &spans);
                assert_eq!(
                    projection.source_len(),
                    linear_source_len(&spans, display_len),
                    "case {case} step {step}"
                );
                for position in 0..=display_len {
                    let p = CharPos::new(position);
                    assert_eq!(
                        projection.source_of_display(p),
                        linear_source_of_display(&spans, display_len, p),
                        "case {case} step {step} display {position}"
                    );
                    let expected_boundary: Vec<_> = spans
                        .iter()
                        .filter(|span| span.range.start == p || span.range.end == p)
                        .map(span_identity)
                        .collect();
                    assert_eq!(
                        spans
                            .boundary_spans(p)
                            .map(span_identity)
                            .collect::<Vec<_>>(),
                        expected_boundary,
                        "case {case} step {step} boundary {position}"
                    );
                }
                for position in 0..=projection.source_len() {
                    let p = SourcePos::new(position);
                    for bias in [Bias::Before, Bias::After] {
                        let expected = linear_display_of_source(&spans, display_len, p, bias);
                        assert_eq!(
                            projection.display_of_source_biased(p, bias),
                            expected,
                            "case {case} step {step} source {position} {bias:?}"
                        );
                        assert_eq!(
                            spans.display_of_source_biased_live(p, bias, display_len),
                            expected,
                            "case {case} step {step} live source {position} {bias:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn boundary_spans_finds_chains_and_adjacent_ends_across_chunks() {
        let mut spans = VirtualSet::default();
        let mut ids = Vec::new();
        for index in 0..30 {
            let start = index * 2;
            ids.push(insert(&mut spans, start, start + 1, 100));
        }
        let fold_a = replace(&mut spans, 10, 10, "a", 100);
        let fold_b = replace(&mut spans, 10, 10, "b", 100);
        assert!(spans.chunks.len() > 1);
        let at_start: Vec<_> = spans
            .boundary_spans(CharPos::new(10))
            .map(|span| span.id)
            .collect();
        assert_eq!(at_start, vec![fold_a, fold_b, ids[5]]);
        let ending: Vec<_> = spans
            .boundary_spans(CharPos::new(11))
            .map(|span| span.id)
            .collect();
        assert_eq!(ending, vec![ids[5]]);
        let trailing_end: Vec<_> = spans
            .boundary_spans(CharPos::new(59))
            .map(|span| span.id)
            .collect();
        assert_eq!(trailing_end, vec![ids[29]]);
        assert_eq!(
            spans
                .boundary_spans(CharPos::new(2))
                .map(|span| span.id)
                .collect::<Vec<_>>(),
            vec![ids[1]]
        );
    }
}
