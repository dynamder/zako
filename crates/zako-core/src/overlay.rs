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
const ORDER_CHUNK_TARGET: usize = 256;
const ORDER_CHUNK_MAX: usize = ORDER_CHUNK_TARGET * 2;

#[derive(Clone, Default)]
pub struct OverlaySet {
    items: Vec<Overlay>,
    next_id: u32,
    sorted: SortedOrder,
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

/// Sorted-by-start item indices kept in small chunks so new overlays do not
/// require a full re-sort. Paint order remains `items` order.
#[derive(Clone, Default)]
struct SortedOrder {
    chunks: Vec<Vec<u32>>,
}

impl SortedOrder {
    fn insert(&mut self, index: u32, start: CharPos, items: &[Overlay]) {
        let chunk_index = self.chunks.partition_point(|chunk| {
            let Some(&last) = chunk.last() else {
                return true;
            };
            items[last as usize].start <= start
        });
        let target = if chunk_index == self.chunks.len() {
            if let Some(chunk) = self.chunks.last_mut() {
                chunk.push(index);
                self.chunks.len() - 1
            } else {
                self.chunks.push(vec![index]);
                0
            }
        } else {
            let chunk = &mut self.chunks[chunk_index];
            let offset = chunk.partition_point(|&item| items[item as usize].start <= start);
            chunk.insert(offset, index);
            chunk_index
        };
        if self.chunks[target].len() > ORDER_CHUNK_MAX {
            let midpoint = self.chunks[target].len() / 2;
            let tail = self.chunks[target].split_off(midpoint);
            self.chunks.insert(target + 1, tail);
        }
    }

    fn remove_item(&mut self, removed: u32) {
        let mut chunk_index = 0;
        while chunk_index < self.chunks.len() {
            let chunk = &mut self.chunks[chunk_index];
            let mut write = 0;
            for read in 0..chunk.len() {
                let value = chunk[read];
                if value == removed {
                    continue;
                }
                chunk[write] = if value > removed { value - 1 } else { value };
                write += 1;
            }
            chunk.truncate(write);
            if chunk.is_empty() {
                self.chunks.remove(chunk_index);
            } else {
                chunk_index += 1;
            }
        }
    }

    fn flatten(&self) -> Vec<u32> {
        let total: usize = self.chunks.iter().map(Vec::len).sum();
        let mut order = Vec::with_capacity(total);
        for chunk in &self.chunks {
            order.extend_from_slice(chunk);
        }
        order
    }

    fn clear(&mut self) {
        self.chunks.clear();
    }
}

/// Static interval index over an immutable `OverlaySet`: overlays sorted by
/// start, plus a max-end segment tree for range queries.
struct OverlayIndex {
    order: Vec<u32>,
    max_end: std::sync::OnceLock<Vec<usize>>,
    leaf_count: usize,
    min_end: usize,
    max_start: usize,
}

impl OverlayIndex {
    fn build(sorted: &SortedOrder, items: &[Overlay]) -> Self {
        let order = sorted.flatten();
        let leaf_count = items.len().next_power_of_two().max(1);
        let min_end = items
            .iter()
            .map(|overlay| overlay.end.get())
            .min()
            .unwrap_or(0);
        let max_start = items
            .iter()
            .map(|overlay| overlay.start.get())
            .max()
            .unwrap_or(0);
        Self {
            order,
            max_end: std::sync::OnceLock::new(),
            leaf_count,
            min_end,
            max_start,
        }
    }

    fn max_end(&self, items: &[Overlay]) -> &[usize] {
        self.max_end.get_or_init(|| {
            let mut max_end = vec![0; self.leaf_count * 2];
            for (leaf, &index) in self.order.iter().enumerate() {
                max_end[self.leaf_count + leaf] = items[index as usize].end.get();
            }
            for node in (1..self.leaf_count).rev() {
                max_end[node] = max_end[node * 2].max(max_end[node * 2 + 1]);
            }
            max_end
        })
    }

    fn upper(&self, items: &[Overlay], end: CharPos) -> usize {
        self.order
            .partition_point(|&index| items[index as usize].start < end)
    }

    fn overlapping_indices(&self, items: &[Overlay], start: CharPos, end: CharPos) -> Vec<u32> {
        let upper = self.upper(items, end);
        let max_end = self.max_end(items);
        let mut scan = OverlayScan {
            upper,
            start: start.get(),
            found: Vec::new(),
        };
        self.collect(max_end, 1, 0, self.leaf_count, &mut scan);
        scan.found
    }

    fn collect(
        &self,
        max_end: &[usize],
        node: usize,
        low: usize,
        high: usize,
        scan: &mut OverlayScan,
    ) {
        if low >= scan.upper || max_end[node] <= scan.start {
            return;
        }
        if high - low == 1 {
            scan.found.push(self.order[low]);
            return;
        }
        let middle = low + (high - low) / 2;
        self.collect(max_end, node * 2, low, middle, scan);
        self.collect(max_end, node * 2 + 1, middle, high, scan);
    }
}

struct OverlayScan {
    upper: usize,
    start: usize,
    found: Vec<u32>,
}

impl OverlaySet {
    pub fn add(&mut self, start: CharPos, end: CharPos, face: u16) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let index = self.items.len() as u32;
        self.items.push(Overlay {
            id,
            start,
            end,
            face,
        });
        self.sorted.insert(index, start, &self.items);
        self.invalidate_index();
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let Some(position) = self.items.iter().position(|overlay| overlay.id == id) else {
            return false;
        };
        self.items.remove(position);
        self.sorted.remove_item(position as u32);
        self.invalidate_index();
        true
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.sorted.clear();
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
        if start.get() < index.min_end && end.get() > index.max_start {
            return self.items.clone();
        }
        if start.get() < index.min_end {
            let upper = index.upper(&self.items, end);
            if upper > 1 && upper.saturating_mul(8) >= self.items.len() {
                return self
                    .items
                    .iter()
                    .copied()
                    .filter(|overlay| overlay.start < end)
                    .collect();
            }
        }
        let found = index.overlapping_indices(&self.items, start, end);
        if found.len() > 1 && found.len().saturating_mul(8) >= self.items.len() {
            return self
                .items
                .iter()
                .copied()
                .filter(|overlay| overlay.start < end && overlay.end > start)
                .collect();
        }
        let mut found: Vec<Overlay> = found
            .into_iter()
            .map(|index| self.items[index as usize])
            .collect();
        if found.len() > 1 && !found.windows(2).all(|pair| pair[0].id <= pair[1].id) {
            found.sort_unstable_by_key(|overlay| overlay.id);
        }
        found
    }

    fn ensure_index(&self) -> &OverlayIndex {
        self.index
            .get_or_init(|| Arc::new(OverlayIndex::build(&self.sorted, &self.items)))
            .as_ref()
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
    fn incremental_order_and_dense_queries_keep_paint_order() {
        let mut set = OverlaySet::default();
        for index in 0..400u32 {
            set.add(
                CharPos::new((index % 20) as usize),
                CharPos::new((index % 20) as usize + 1 + (index % 3) as usize),
                (index % 5) as u16,
            );
        }
        let all: Vec<u32> = set
            .overlapping(CharPos::ZERO, CharPos::new(100))
            .iter()
            .map(|overlay| overlay.id)
            .collect();
        assert_eq!(all, (0..400).collect::<Vec<_>>());

        let dense: Vec<u32> = set
            .overlapping(CharPos::ZERO, CharPos::new(10))
            .iter()
            .map(|overlay| overlay.id)
            .collect();
        let expected: Vec<u32> = set
            .items()
            .iter()
            .filter(|overlay| overlay.start < CharPos::new(10) && overlay.end > CharPos::ZERO)
            .map(|overlay| overlay.id)
            .collect();
        assert_eq!(dense, expected);

        for index in 0..300u32 {
            set.add(
                CharPos::new((index % 7) as usize),
                CharPos::new((index % 7) as usize + 2),
                (index % 3) as u16,
            );
        }
        let removed = set.items()[17].id;
        assert!(set.remove(removed));
        set.after_insert(CharPos::new(3), 4);
        set.after_delete(CharPos::new(1), CharPos::new(5));
        assert_queries_match_linear(&set);
        for chunk in &set.sorted.chunks {
            let starts: Vec<usize> = chunk
                .iter()
                .map(|index| set.items[*index as usize].start.get())
                .collect();
            assert!(starts.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        let all_after: Vec<u32> = set
            .overlapping(CharPos::ZERO, CharPos::new(400))
            .iter()
            .map(|overlay| overlay.id)
            .collect();
        let expected_after: Vec<u32> = set.items().iter().map(|overlay| overlay.id).collect();
        assert_eq!(all_after, expected_after);
    }

    #[test]
    fn overlay_set_is_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<OverlaySet>();
    }
}
