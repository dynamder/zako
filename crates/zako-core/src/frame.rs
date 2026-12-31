//! Frame = one screen worth of windows, arranged by a binary split tree.

use slotmap::SlotMap;

use crate::ids::WindowId;
use crate::rect::Rect;
use crate::window::Window;

const SPLIT_RATIO: u16 = 50;

#[derive(Debug, Clone)]
pub enum Layout {
    Leaf(WindowId),
    Split {
        side_by_side: bool,
        ratio: u16,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

impl Layout {
    pub fn leaf(id: WindowId) -> Self {
        Layout::Leaf(id)
    }

    pub fn leaves(&self) -> Vec<WindowId> {
        let mut out = Vec::new();
        self.collect_leaves(&mut out);
        out
    }

    fn collect_leaves(&self, out: &mut Vec<WindowId>) {
        match self {
            Layout::Leaf(id) => out.push(*id),
            Layout::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    pub fn split(&mut self, target: WindowId, new: WindowId, side_by_side: bool) -> bool {
        match self {
            Layout::Leaf(id) => {
                if *id != target {
                    return false;
                }
                let leaf = *id;
                *self = Layout::Split {
                    side_by_side,
                    ratio: SPLIT_RATIO,
                    first: Box::new(Layout::Leaf(leaf)),
                    second: Box::new(Layout::Leaf(new)),
                };
                true
            }
            Layout::Split { first, second, .. } => {
                first.split(target, new, side_by_side) || second.split(target, new, side_by_side)
            }
        }
    }

    /// Remove `target`, replacing its parent split with the sibling subtree.
    pub fn remove(&mut self, target: WindowId) -> bool {
        if let Some(replacement) = remove_rec(self, target) {
            *self = replacement;
            true
        } else {
            false
        }
    }

    pub fn assign_rects(&self, rect: Rect, windows: &mut SlotMap<WindowId, Window>) {
        match self {
            Layout::Leaf(id) => {
                if let Some(window) = windows.get_mut(*id) {
                    window.set_rect(rect);
                }
            }
            Layout::Split {
                side_by_side,
                ratio,
                first,
                second,
            } => {
                let (first_rect, second_rect) = split_rect(rect, *side_by_side, *ratio);
                first.assign_rects(first_rect, windows);
                second.assign_rects(second_rect, windows);
            }
        }
    }
}

fn split_rect(rect: Rect, side_by_side: bool, ratio: u16) -> (Rect, Rect) {
    let ratio = ratio.clamp(10, 90) as u32;
    if side_by_side {
        let width = rect.w as u32;
        let mut first_w = (width * ratio / 100) as u16;
        first_w = first_w.max(1).min(rect.w.saturating_sub(1).max(1));
        if rect.w < 2 {
            first_w = rect.w;
        }
        let second_w = rect.w.saturating_sub(first_w);
        (
            Rect::new(rect.x, rect.y, first_w, rect.h),
            Rect::new(rect.x + first_w, rect.y, second_w, rect.h),
        )
    } else {
        let height = rect.h as u32;
        let mut first_h = (height * ratio / 100) as u16;
        first_h = first_h.max(1).min(rect.h.saturating_sub(1).max(1));
        if rect.h < 2 {
            first_h = rect.h;
        }
        let second_h = rect.h.saturating_sub(first_h);
        (
            Rect::new(rect.x, rect.y, rect.w, first_h),
            Rect::new(rect.x, rect.y + first_h, rect.w, second_h),
        )
    }
}

fn remove_rec(node: &Layout, target: WindowId) -> Option<Layout> {
    let Layout::Split {
        side_by_side,
        ratio,
        first,
        second,
    } = node
    else {
        return None;
    };

    match (&**first, &**second) {
        (Layout::Leaf(id), _) if *id == target => return Some((**second).clone()),
        (_, Layout::Leaf(id)) if *id == target => return Some((**first).clone()),
        _ => {}
    }

    if let Some(new_first) = remove_rec(first, target) {
        return Some(Layout::Split {
            side_by_side: *side_by_side,
            ratio: *ratio,
            first: Box::new(new_first),
            second: second.clone(),
        });
    }
    if let Some(new_second) = remove_rec(second, target) {
        return Some(Layout::Split {
            side_by_side: *side_by_side,
            ratio: *ratio,
            first: first.clone(),
            second: Box::new(new_second),
        });
    }
    None
}

#[derive(Debug)]
pub struct Frame {
    pub(crate) root: Layout,
    pub(crate) selected: WindowId,
    pub(crate) floating: Vec<WindowId>,
    pub(crate) minibuffer: Option<WindowId>,
}

impl Frame {
    pub fn new(window: WindowId) -> Self {
        Self {
            root: Layout::leaf(window),
            selected: window,
            floating: Vec::new(),
            minibuffer: None,
        }
    }

    pub fn floating(&self) -> &[WindowId] {
        &self.floating
    }

    pub fn minibuffer(&self) -> Option<WindowId> {
        self.minibuffer
    }

    pub(crate) fn set_minibuffer(&mut self, window: WindowId) {
        self.minibuffer = Some(window);
    }

    pub fn leaves(&self) -> Vec<WindowId> {
        self.root.leaves()
    }

    pub fn contains(&self, window: WindowId) -> bool {
        self.leaves().contains(&window)
    }

    pub fn next_window(&self) -> WindowId {
        let leaves = self.leaves();
        if leaves.is_empty() {
            return self.selected;
        }
        let index = leaves
            .iter()
            .position(|id| *id == self.selected)
            .map(|index| (index + 1) % leaves.len())
            .unwrap_or(0);
        leaves[index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::BufferId;

    #[test]
    fn split_and_remove() {
        let mut map: SlotMap<WindowId, Window> = SlotMap::with_key();
        let buffer = BufferId::default();
        let a = map.insert(Window::new(buffer, Rect::ZERO));
        let b = map.insert(Window::new(buffer, Rect::ZERO));
        let c = map.insert(Window::new(buffer, Rect::ZERO));
        let mut frame = Frame::new(a);
        assert!(frame.root.split(a, b, false));
        assert_eq!(frame.leaves(), vec![a, b]);
        assert!(frame.root.split(b, c, true));
        assert_eq!(frame.leaves(), vec![a, b, c]);
        frame.root.assign_rects(Rect::new(0, 0, 80, 24), &mut map);
        assert_eq!(map[a].rect().h, 12);
        assert_eq!(map[b].rect().w, 40);
        assert!(frame.root.remove(c));
        assert_eq!(frame.leaves(), vec![a, b]);
    }
}
