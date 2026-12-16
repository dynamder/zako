//! Range overlays: face runs layered over syntax highlighting. Modes add
//! overlays; the paint order is insertion order.

use crate::pos::CharPos;

#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub id: u32,
    pub start: CharPos,
    pub end: CharPos,
    pub face: u16,
}

#[derive(Clone, Debug, Default)]
pub struct OverlaySet {
    items: Vec<Overlay>,
    next_id: u32,
}

impl OverlaySet {
    pub fn add(&mut self, start: CharPos, end: CharPos, face: u16) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Overlay {
            id,
            start,
            end,
            face,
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
    pub fn overlapping(&self, start: CharPos, end: CharPos) -> Vec<Overlay> {
        self.items
            .iter()
            .copied()
            .filter(|overlay| overlay.start < end && overlay.end > start)
            .collect()
    }

    pub fn after_insert(&mut self, pos: CharPos, len: usize) {
        for overlay in &mut self.items {
            if overlay.start >= pos {
                overlay.start += len;
                overlay.end += len;
            } else if overlay.end > pos {
                overlay.end += len;
            }
        }
    }

    pub fn after_delete(&mut self, start: CharPos, end: CharPos) {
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
        let id = set.add(CharPos::new(2), CharPos::new(6), 1);
        set.after_insert(CharPos::new(4), 2);
        assert_eq!(set.items()[0].start, CharPos::new(2));
        assert_eq!(set.items()[0].end, CharPos::new(8));
        set.after_delete(CharPos::new(1), CharPos::new(3));
        let overlay = set.items().iter().find(|o| o.id == id).unwrap();
        assert_eq!(overlay.start, CharPos::new(1));
        assert_eq!(overlay.end, CharPos::new(6));
    }
}
