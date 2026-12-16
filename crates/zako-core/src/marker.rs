//! Markers keep their position across edits and remember which side they
//! stick to, Emacs style.

use crate::pos::CharPos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertionType {
    /// Text inserted exactly at the marker leaves it before the new text.
    Before,
    /// Text inserted exactly at the marker pushes it after the new text.
    After,
}

#[derive(Clone, Copy, Debug)]
pub struct Marker {
    pub id: u32,
    pub pos: CharPos,
    pub insertion: InsertionType,
}

#[derive(Clone, Debug, Default)]
pub struct MarkerSet {
    items: Vec<Marker>,
    next_id: u32,
}

impl MarkerSet {
    pub fn add(&mut self, pos: CharPos, insertion: InsertionType) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Marker { id, pos, insertion });
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|marker| marker.id != id);
        self.items.len() != before
    }

    pub fn get(&self, id: u32) -> Option<CharPos> {
        self.items.iter().find(|m| m.id == id).map(|m| m.pos)
    }

    /// Move a marker, clamping it to `limit` (normally the buffer end).
    pub fn set(&mut self, id: u32, pos: CharPos, limit: CharPos) {
        if let Some(marker) = self.items.iter_mut().find(|m| m.id == id) {
            marker.pos = pos.min(limit);
        }
    }

    pub fn items(&self) -> &[Marker] {
        &self.items
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn after_insert(&mut self, pos: CharPos, len: usize) {
        for marker in &mut self.items {
            if marker.pos > pos || (marker.pos == pos && marker.insertion == InsertionType::After) {
                marker.pos = marker.pos.saturating_add(len);
            }
        }
    }

    pub fn after_delete(&mut self, start: CharPos, end: CharPos) {
        let removed = end.get().saturating_sub(start.get());
        for marker in &mut self.items {
            if marker.pos >= end {
                marker.pos = marker.pos.saturating_sub(removed);
            } else if marker.pos > start {
                marker.pos = start;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_types() {
        let mut set = MarkerSet::default();
        let before = set.add(CharPos::new(2), InsertionType::Before);
        let after = set.add(CharPos::new(2), InsertionType::After);
        set.after_insert(CharPos::new(2), 3);
        assert_eq!(set.get(before), Some(CharPos::new(2)));
        assert_eq!(set.get(after), Some(CharPos::new(5)));
    }

    #[test]
    fn deletion_clamps() {
        let mut set = MarkerSet::default();
        let inside = set.add(CharPos::new(4), InsertionType::After);
        let after = set.add(CharPos::new(9), InsertionType::After);
        set.after_delete(CharPos::new(3), CharPos::new(6));
        assert_eq!(set.get(inside), Some(CharPos::new(3)));
        assert_eq!(set.get(after), Some(CharPos::new(6)));
    }

    #[test]
    fn set_clamps_to_the_buffer_end() {
        let mut set = MarkerSet::default();
        let id = set.add(CharPos::new(2), InsertionType::After);
        set.set(id, CharPos::new(usize::MAX), CharPos::new(4));
        assert_eq!(set.get(id), Some(CharPos::new(4)));
    }

    #[test]
    fn arithmetic_saturates() {
        let mut set = MarkerSet::default();
        let id = set.add(CharPos::new(usize::MAX - 1), InsertionType::After);
        set.after_insert(CharPos::ZERO, 8);
        assert_eq!(set.get(id), Some(CharPos::new(usize::MAX)));
        set.after_delete(CharPos::ZERO, CharPos::new(usize::MAX));
        assert_eq!(set.get(id), Some(CharPos::ZERO));
    }
}
