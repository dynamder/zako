//! Inverse-operation undo log with explicit boundaries.
//!
//! Edits are stored as routed targets: source offsets or `(span, offset)` pairs.
//! Provider-created virtual spans therefore never shift undo positions. Each
//! command loop iteration closes a boundary except when it is part of a run of
//! self-insert commands; within a boundary consecutive inserts at the same
//! target are merged into one edit.

use crate::face::FaceId;
use crate::virtuals::{Region, SourceAnchor, SpanId, VirtualAccess};

/// Routed edit/cursor target. Source offsets survive provider span refreshes;
/// virtual targets address one span's own text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoTarget {
    /// Exact gap in the source projection, including its position among
    /// zero-source-length spans sharing the same offset.
    Source(SourceAnchor),
    /// Offset inside one virtual span's display text.
    Virtual { span: SpanId, offset: usize },
}

/// A pure fold removed by a real deletion; undo restores it and redo drops it
/// again as part of the same group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldRecord {
    pub id: SpanId,
    pub hidden: String,
    pub face: Option<FaceId>,
    pub access: VirtualAccess,
    pub source_start: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub target: UndoTarget,
    pub inserted: String,
    pub removed: String,
}

impl Edit {
    pub fn inserted_len(&self) -> usize {
        self.inserted.chars().count()
    }

    pub fn removed_len(&self) -> usize {
        self.removed.chars().count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoGroup {
    pub edits: Vec<Edit>,
    /// Cursor before/after as routed targets, so provider spans can shift the
    /// display without moving the restored cursor.
    pub point_before: UndoTarget,
    pub point_after: UndoTarget,
    pub region_before: Region,
    pub region_after: Region,
    /// Any edit in this group changed persisted source text.
    pub source_touched: bool,
    pub removed_folds: Vec<FoldRecord>,
}

#[derive(Clone, Debug, Default)]
pub struct UndoLog {
    undo: Vec<UndoGroup>,
    redo: Vec<UndoGroup>,
    open: bool,
}

impl UndoLog {
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        target: UndoTarget,
        inserted: &str,
        removed: &str,
        point_before: UndoTarget,
        point_after: UndoTarget,
        region_before: Region,
        region_after: Region,
    ) {
        if inserted.is_empty() && removed.is_empty() {
            return;
        }
        let source_touched = matches!(target, UndoTarget::Source(_));
        if self.open
            && let Some(group) = self.undo.last_mut()
            && let Some(last) = group.edits.last_mut()
            && last.removed.is_empty()
            && removed.is_empty()
            && contiguous(&last.target, target, last.inserted_len())
        {
            last.inserted.push_str(inserted);
            group.point_after = point_after;
            group.region_after = region_after;
            group.source_touched |= source_touched;
            self.redo.clear();
            return;
        }
        if self.open && self.reenters_last_insert(target) {
            self.boundary();
        }
        if !self.open || self.undo.is_empty() {
            self.undo.push(UndoGroup {
                edits: Vec::new(),
                point_before,
                point_after,
                region_before,
                region_after,
                source_touched,
                removed_folds: Vec::new(),
            });
            self.open = true;
        }
        let group = self.undo.last_mut().expect("group just pushed");
        group.point_after = point_after;
        group.region_after = region_after;
        group.source_touched |= source_touched;
        group.edits.push(Edit {
            target,
            inserted: inserted.to_string(),
            removed: removed.to_string(),
        });
        self.redo.clear();
    }

    /// Attach pure folds removed by the edit group being recorded. Undo
    /// restores them after replaying the source edits; redo removes them before
    /// replaying the source edits.
    pub fn record_folds(
        &mut self,
        folds: Vec<FoldRecord>,
        point_after: UndoTarget,
        region_after: Region,
    ) {
        if folds.is_empty() {
            return;
        }
        if !self.open || self.undo.is_empty() {
            self.undo.push(UndoGroup {
                edits: Vec::new(),
                point_before: point_after,
                point_after,
                region_before: region_after,
                region_after,
                source_touched: false,
                removed_folds: folds,
            });
            self.open = true;
            self.redo.clear();
            return;
        }
        let group = self.undo.last_mut().expect("checked above");
        group.point_after = point_after;
        group.region_after = region_after;
        group.removed_folds.extend(folds);
        self.redo.clear();
    }

    /// Editing strictly inside text inserted earlier in the open group starts a
    /// new group: the user went back to replace part of that run.
    fn reenters_last_insert(&self, target: UndoTarget) -> bool {
        let Some(last) = self.undo.last().and_then(|group| group.edits.last()) else {
            return false;
        };
        if !last.removed.is_empty() {
            return false;
        }
        let (UndoTarget::Source(previous), UndoTarget::Source(next)) = (last.target, target) else {
            return false;
        };
        next.offset > previous.offset && next.offset < previous.offset + last.inserted_len()
    }

    pub fn boundary(&mut self) {
        self.open = false;
    }

    /// Close the group and hand it to the caller for inversion. The group is
    /// kept on the redo side. Call `restore_undo` if applying fails, or
    /// `set_redo_edits` with the replay recipe if it succeeds.
    pub fn undo(&mut self) -> Option<UndoGroup> {
        self.boundary();
        let group = self.undo.pop()?;
        self.redo.push(group.clone());
        Some(group)
    }

    /// Pop the group from the redo side and keep it on the undo side. Call
    /// `restore_redo` if applying fails.
    pub fn redo(&mut self) -> Option<UndoGroup> {
        let group = self.redo.pop()?;
        self.open = false;
        self.undo.push(group.clone());
        Some(group)
    }

    pub fn restore_undo(&mut self, group: UndoGroup) {
        if self.redo.last() == Some(&group) {
            self.redo.pop();
        }
        self.undo.push(group);
        self.open = false;
    }

    pub fn restore_redo(&mut self, group: UndoGroup) {
        if self.undo.last() == Some(&group) {
            self.undo.pop();
        }
        self.redo.push(group);
        self.open = false;
    }

    /// Replace the edits of the group on the redo stack with the recipe that
    /// actually replays the last undo. Point and region fields stay put.
    pub fn set_redo_edits(&mut self, edits: Vec<Edit>) {
        if let Some(group) = self.redo.last_mut() {
            group.edits = edits;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = false;
    }
}

fn contiguous(previous: &UndoTarget, next: UndoTarget, previous_len: usize) -> bool {
    match (previous, next) {
        (UndoTarget::Source(previous), UndoTarget::Source(next)) => {
            previous.offset + previous_len == next.offset
        }
        (
            UndoTarget::Virtual {
                span: previous_span,
                offset: previous_offset,
            },
            UndoTarget::Virtual {
                span: next_span,
                offset: next_offset,
            },
        ) => previous_span == &next_span && previous_offset + previous_len == next_offset,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(pos: usize) -> UndoTarget {
        UndoTarget::Source(SourceAnchor {
            offset: pos,
            zero_spans_before: 0,
        })
    }

    fn group() -> (UndoTarget, UndoTarget, Region, Region) {
        (source(0), source(1), Region::Real, Region::Real)
    }

    #[test]
    fn merges_contiguous_source_inserts() {
        let mut log = UndoLog::default();
        let (before, after, region, region_after) = group();
        log.record(source(0), "a", "", before, after, region, region_after);
        log.record(source(1), "b", "", before, after, region, region_after);
        log.record(source(2), "c", "", before, after, region, region_after);
        let group = log.undo().unwrap();
        assert_eq!(group.edits.len(), 1);
        assert_eq!(group.edits[0].inserted, "abc");
        assert!(group.source_touched);
    }

    #[test]
    fn merges_contiguous_virtual_inserts_but_not_across_spans() {
        let mut log = UndoLog::default();
        let (before, after, region, region_after) = group();
        let first = UndoTarget::Virtual {
            span: SpanId::new(1),
            offset: 0,
        };
        let second = UndoTarget::Virtual {
            span: SpanId::new(1),
            offset: 1,
        };
        let other = UndoTarget::Virtual {
            span: SpanId::new(2),
            offset: 1,
        };
        log.record(first, "a", "", before, after, region, region_after);
        log.record(second, "b", "", before, after, region, region_after);
        log.record(other, "c", "", before, after, region, region_after);
        let group = log.undo().unwrap();
        assert_eq!(group.edits.len(), 2);
        assert_eq!(group.edits[0].inserted, "ab");
        assert!(!group.source_touched);
    }

    #[test]
    fn boundary_splits_groups() {
        let mut log = UndoLog::default();
        let (before, after, region, region_after) = group();
        log.record(source(0), "a", "", before, after, region, region_after);
        log.boundary();
        log.record(source(1), "b", "", before, after, region, region_after);
        assert!(log.can_undo());
        let second = log.undo().unwrap();
        assert_eq!(second.edits[0].inserted, "b");
        let first = log.undo().unwrap();
        assert_eq!(first.edits[0].inserted, "a");
        assert!(!log.can_undo());
    }

    #[test]
    fn editing_inside_the_last_insert_starts_a_new_group() {
        let mut log = UndoLog::default();
        let (before, after, region, region_after) = group();
        log.record(source(0), "abcd", "", before, after, region, region_after);
        log.record(source(1), "", "b", before, after, region, region_after);

        let replacement = log.undo().unwrap();
        assert_eq!(replacement.edits.len(), 1);
        assert_eq!(replacement.edits[0].removed, "b");
        let insertion = log.undo().unwrap();
        assert_eq!(insertion.edits[0].inserted, "abcd");
    }

    #[test]
    fn restore_after_failed_validation_keeps_stacks() {
        let mut log = UndoLog::default();
        let (before, after, region, region_after) = group();
        log.record(source(0), "a", "", before, after, region, region_after);
        let group = log.undo().unwrap();
        log.restore_undo(group);
        assert!(log.can_undo());
        assert!(!log.can_redo());
    }
}
