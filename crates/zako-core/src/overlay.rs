//! Range overlays. v1 has no syntax highlighting (tree-sitter comes later),
//! but the geometry/adjustment rules are here already so modes can use them.

#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub id: u32,
    pub start: usize,
    pub end: usize,
    pub face: u16,
    pub priority: i32,
}

#[derive(Debug, Default)]
pub struct OverlaySet {
    items: Vec<Overlay>,
    next_id: u32,
}

impl OverlaySet {
    pub fn add(&mut self, start: usize, end: usize, face: u16) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Overlay {
            id,
            start,
            end,
            face,
            priority: 0,
        });
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|overlay| overlay.id != id);
        self.items.len() != before
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn items(&self) -> &[Overlay] {
        &self.items
    }

    /// Overlays overlapping `[start, end)`, in paint order.
    pub fn overlapping(&self, start: usize, end: usize) -> Vec<Overlay> {
        let mut result: Vec<Overlay> = self
            .items
            .iter()
            .copied()
            .filter(|overlay| overlay.start < end && overlay.end > start)
            .collect();
        result.sort_by_key(|overlay| overlay.priority);
        result
    }

    pub fn after_insert(&mut self, pos: usize, len: usize) {
        for overlay in &mut self.items {
            if overlay.start >= pos {
                overlay.start += len;
                overlay.end += len;
            } else if overlay.end > pos {
                overlay.end += len;
            }
        }
    }

    pub fn after_delete(&mut self, start: usize, end: usize) {
        let removed = end - start;
        for overlay in &mut self.items {
            overlay.start = if overlay.start >= end {
                overlay.start - removed
            } else {
                overlay.start.min(start)
            };
            overlay.end = if overlay.end >= end {
                overlay.end - removed
            } else {
                overlay.end.min(start)
            };
            if overlay.start > overlay.end {
                overlay.start = overlay.end;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_around_edits() {
        let mut set = OverlaySet::default();
        let id = set.add(2, 6, 1);
        set.after_insert(4, 2);
        assert_eq!(set.items()[0].start, 2);
        assert_eq!(set.items()[0].end, 8);
        set.after_delete(1, 3);
        let overlay = set.items().iter().find(|o| o.id == id).unwrap();
        assert_eq!(overlay.start, 1);
        assert_eq!(overlay.end, 6);
    }
}
