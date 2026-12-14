//! Range overlays: face runs layered over syntax highlighting. Modes add
//! overlays; the paint order is insertion order.

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::pos::CharPos;

#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub id: u32,
    pub start: CharPos,
    pub end: CharPos,
    pub face: u16,
}

/// Below this size a linear scan is cheaper than building the interval index.
const INDEX_THRESHOLD: usize = 64;

#[derive(Clone, Default)]
pub struct OverlaySet {
    items: Vec<Overlay>,
    next_id: u32,
    index: OnceLock<Arc<OverlayIndex>>,
}

impl fmt::Debug for OverlaySet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OverlaySet")
            .field("items", &self.items)
            .field("next_id", &self.next_id)
            .finish()
    }
}

/// Static interval index over an immutable `OverlaySet`: overlays sorted by
/// start, plus a max-end segment tree for range queries.
struct OverlayIndex {
    order: Vec<u32>,
    max_end: Vec<usize>,
    leaf_count: usize,
}

impl OverlayIndex {
    fn build(items: &[Overlay]) -> Self {
        let mut order: Vec<u32> = (0..items.len() as u32).collect();
        order.sort_by_key(|&index| (items[index as usize].start, index));
        let leaf_count = items.len().next_power_of_two().max(1);
        let mut max_end = vec![0; leaf_count * 2];
        for (leaf, &index) in order.iter().enumerate() {
            max_end[leaf_count + leaf] = items[index as usize].end.get();
        }
        for node in (1..leaf_count).rev() {
            max_end[node] = max_end[node * 2].max(max_end[node * 2 + 1]);
        }
        Self {
            order,
            max_end,
            leaf_count,
        }
    }

    fn overlapping(&self, items: &[Overlay], start: CharPos, end: CharPos) -> Vec<Overlay> {
        let upper = self
            .order
            .partition_point(|&index| items[index as usize].start < end);
        let mut scan = OverlayScan {
            items,
            upper,
            start: start.get(),
            found: Vec::new(),
        };
        self.collect(1, 0, self.leaf_count, &mut scan);
        scan.found
    }

    fn collect(&self, node: usize, low: usize, high: usize, scan: &mut OverlayScan<'_>) {
        if low >= scan.upper || self.max_end[node] <= scan.start {
            return;
        }
        if high - low == 1 {
            scan.found.push(scan.items[self.order[low] as usize]);
            return;
        }
        let middle = low + (high - low) / 2;
        self.collect(node * 2, low, middle, scan);
        self.collect(node * 2 + 1, middle, high, scan);
    }
}

struct OverlayScan<'a> {
    items: &'a [Overlay],
    upper: usize,
    start: usize,
    found: Vec<Overlay>,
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
        self.invalidate_index();
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|overlay| overlay.id != id);
        let removed = self.items.len() != before;
        if removed {
            self.invalidate_index();
        }
        removed
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.invalidate_index();
    }

    pub fn items(&self) -> &[Overlay] {
        &self.items
    }

    /// Overlays overlapping `[start, end)`, in paint order.
    pub fn overlapping(&self, start: CharPos, end: CharPos) -> Vec<Overlay> {
        if self.items.len() < INDEX_THRESHOLD {
            return self
                .items
                .iter()
                .copied()
                .filter(|overlay| overlay.start < end && overlay.end > start)
                .collect();
        }
        let index = self.ensure_index();
        let mut found = index.overlapping(&self.items, start, end);
        found.sort_unstable_by_key(|overlay| overlay.id);
        found
    }

    fn ensure_index(&self) -> &OverlayIndex {
        self.index
            .get_or_init(|| Arc::new(OverlayIndex::build(&self.items)))
    }

    fn invalidate_index(&mut self) {
        self.index = OnceLock::new();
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
        self.invalidate_index();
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
        self.invalidate_index();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *seed >> 33
    }

    fn assert_queries_match_linear(set: &OverlaySet) {
        let mut seed = 0x5EED;
        for _ in 0..200 {
            let start = CharPos::new((next(&mut seed) % 400) as usize);
            let end = CharPos::new(start.get() + (next(&mut seed) % 80) as usize);
            let expected: Vec<u32> = set
                .items()
                .iter()
                .filter(|overlay| overlay.start < end && overlay.end > start)
                .map(|overlay| overlay.id)
                .collect();
            let actual: Vec<u32> = set
                .overlapping(start, end)
                .iter()
                .map(|overlay| overlay.id)
                .collect();
            assert_eq!(actual, expected, "query {start:?}..{end:?}");
        }
    }

    fn indexed_set(count: usize) -> OverlaySet {
        let mut set = OverlaySet::default();
        let mut seed = 0xC0FFEE;
        for _ in 0..count {
            let start = (next(&mut seed) % 400) as usize;
            let len = (next(&mut seed) % 20) as usize;
            set.add(
                CharPos::new(start),
                CharPos::new(start + len),
                (next(&mut seed) % 7) as u16,
            );
        }
        set
    }

    #[test]
    fn indexed_queries_match_a_linear_scan_and_keep_paint_order() {
        let set = indexed_set(400);
        assert_queries_match_linear(&set);
    }

    #[test]
    fn index_tracks_mutations() {
        let mut set = indexed_set(400);
        let removed = set.items()[3].id;
        assert!(set.remove(removed));
        let inserted = set.add(CharPos::new(100), CharPos::new(260), 9);
        set.after_insert(CharPos::new(50), 5);
        assert_queries_match_linear(&set);

        set.after_delete(CharPos::new(40), CharPos::new(120));
        assert_queries_match_linear(&set);

        set.clear();
        assert!(set.overlapping(CharPos::ZERO, CharPos::new(400)).is_empty());
        assert_eq!(set.add(CharPos::new(1), CharPos::new(3), 2), inserted + 1);
        assert_eq!(set.overlapping(CharPos::ZERO, CharPos::new(2)).len(), 1);
    }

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

    #[test]
    fn cold_and_warm_queries_after_mutation_match_linear_scan() {
        let mut set = indexed_set(400);
        let start = CharPos::new(10);
        let end = CharPos::new(30);
        let ids = |overlays: Vec<Overlay>| -> Vec<u32> {
            overlays.into_iter().map(|overlay| overlay.id).collect()
        };
        let cold = ids(set.overlapping(start, end));
        let warm = ids(set.overlapping(start, end));
        assert_eq!(cold, warm);

        set.add(CharPos::new(12), CharPos::new(25), 5);
        let removed = set.items()[0].id;
        set.remove(removed);
        let mut seed = 0xBEEF;
        for _ in 0..32 {
            let start = CharPos::new((next(&mut seed) % 400) as usize);
            let end = CharPos::new(start.get() + (next(&mut seed) % 80) as usize);
            let expected: Vec<u32> = set
                .items()
                .iter()
                .filter(|overlay| overlay.start < end && overlay.end > start)
                .map(|overlay| overlay.id)
                .collect();
            let cold: Vec<u32> = set
                .overlapping(start, end)
                .iter()
                .map(|overlay| overlay.id)
                .collect();
            let warm: Vec<u32> = set
                .overlapping(start, end)
                .iter()
                .map(|overlay| overlay.id)
                .collect();
            assert_eq!(cold, expected);
            assert_eq!(warm, expected);
        }
    }

    #[test]
    fn overlay_set_is_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<OverlaySet>();
    }
}
