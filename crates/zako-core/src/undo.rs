//! Inverse-operation undo log with explicit boundaries.
//!
//! Each command loop iteration closes a boundary except when it is part of a
//! run of self-insert commands; within a boundary consecutive inserts at the
//! same position are merged into one edit.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub pos: usize,
    pub inserted: String,
    pub removed: String,
}

impl Edit {
    pub fn inserted_len(&self) -> usize {
        self.inserted.chars().count()
    }
}

#[derive(Debug, Clone, Default)]
pub struct UndoGroup {
    pub edits: Vec<Edit>,
    pub point_before: usize,
    pub point_after: usize,
}

#[derive(Debug, Default)]
pub struct UndoLog {
    undo: Vec<UndoGroup>,
    redo: Vec<UndoGroup>,
    open: bool,
}

impl UndoLog {
    pub fn record_insert(&mut self, pos: usize, text: &str, point_before: usize) {
        if text.is_empty() {
            return;
        }
        if self.open {
            if let Some(group) = self.undo.last_mut() {
                if let Some(last) = group.edits.last_mut() {
                    if last.removed.is_empty() && last.pos + last.inserted_len() == pos {
                        last.inserted.push_str(text);
                        group.point_after = pos + text.chars().count();
                        self.redo.clear();
                        return;
                    }
                }
            }
        }
        self.push(
            Edit {
                pos,
                inserted: text.to_string(),
                removed: String::new(),
            },
            point_before,
        );
        if let Some(group) = self.undo.last_mut() {
            group.point_after = pos + text.chars().count();
        }
    }

    pub fn record_delete(&mut self, pos: usize, removed: &str, point_before: usize) {
        if removed.is_empty() {
            return;
        }
        self.push(
            Edit {
                pos,
                inserted: String::new(),
                removed: removed.to_string(),
            },
            point_before,
        );
        if let Some(group) = self.undo.last_mut() {
            group.point_after = pos;
        }
    }

    fn push(&mut self, edit: Edit, point_before: usize) {
        if !self.open || self.undo.is_empty() {
            self.undo.push(UndoGroup {
                edits: Vec::new(),
                point_before,
                point_after: point_before,
            });
            self.open = true;
        }
        let group = self.undo.last_mut().expect("group just pushed");
        group.point_after = edit.pos + edit.inserted_len();
        group.edits.push(edit);
        self.redo.clear();
    }

    pub fn boundary(&mut self) {
        self.open = false;
    }

    /// Close the group and hand it to the caller for inversion. The group is
    /// kept on the redo side.
    pub fn undo(&mut self) -> Option<UndoGroup> {
        self.boundary();
        let group = self.undo.pop()?;
        self.redo.push(group.clone());
        Some(group)
    }

    pub fn redo(&mut self) -> Option<UndoGroup> {
        let group = self.redo.pop()?;
        self.open = false;
        self.undo.push(group.clone());
        Some(group)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_contiguous_inserts() {
        let mut log = UndoLog::default();
        log.record_insert(0, "a", 0);
        log.record_insert(1, "b", 1);
        log.record_insert(2, "c", 2);
        let group = log.undo().unwrap();
        assert_eq!(group.edits.len(), 1);
        assert_eq!(group.edits[0].inserted, "abc");
    }

    #[test]
    fn boundary_splits_groups() {
        let mut log = UndoLog::default();
        log.record_insert(0, "a", 0);
        log.boundary();
        log.record_insert(1, "b", 1);
        assert!(log.can_undo());
        let second = log.undo().unwrap();
        assert_eq!(second.edits[0].inserted, "b");
        let first = log.undo().unwrap();
        assert_eq!(first.edits[0].inserted, "a");
        assert!(!log.can_undo());
    }
}
