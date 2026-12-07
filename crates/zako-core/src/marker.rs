//! Markers keep their position across edits and remember which side they
//! stick to, Emacs style.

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
    pub pos: usize,
    pub insertion: InsertionType,
}

#[derive(Debug, Default)]
pub struct MarkerSet {
    items: Vec<Marker>,
    next_id: u32,
}

impl MarkerSet {
    pub fn add(&mut self, pos: usize, insertion: InsertionType) -> u32 {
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

    pub fn get(&self, id: u32) -> Option<usize> {
        self.items.iter().find(|m| m.id == id).map(|m| m.pos)
    }

    pub fn set(&mut self, id: u32, pos: usize) {
        if let Some(marker) = self.items.iter_mut().find(|m| m.id == id) {
            marker.pos = pos;
        }
    }

    pub fn items(&self) -> &[Marker] {
        &self.items
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn after_insert(&mut self, pos: usize, len: usize) {
        for marker in &mut self.items {
            if marker.pos > pos
                || (marker.pos == pos && marker.insertion == InsertionType::After)
            {
                marker.pos = marker.pos.saturating_add(len);
            }
        }
    }

    pub fn after_delete(&mut self, start: usize, end: usize) {
        let removed = end.saturating_sub(start);
        for marker in &mut self.items {
            if marker.pos >= end {
                marker.pos -= removed;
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
        let before = set.add(2, InsertionType::Before);
        let after = set.add(2, InsertionType::After);
        set.after_insert(2, 3);
        assert_eq!(set.get(before), Some(2));
        assert_eq!(set.get(after), Some(5));
    }

    #[test]
    fn deletion_clamps() {
        let mut set = MarkerSet::default();
        let inside = set.add(4, InsertionType::After);
        let after = set.add(9, InsertionType::After);
        set.after_delete(3, 6);
        assert_eq!(set.get(inside), Some(3));
        assert_eq!(set.get(after), Some(6));
    }
}
