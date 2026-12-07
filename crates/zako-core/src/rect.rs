/// Screen rectangle in cell coordinates, origin top-left.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const ZERO: Rect = Rect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> u16 {
        self.x.saturating_add(self.w)
    }

    pub fn bottom(&self) -> u16 {
        self.y.saturating_add(self.h)
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// Shrink by one row at the bottom (used for the window modeline).
    pub fn without_modeline(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h.saturating_sub(1),
        }
    }

    pub fn modeline(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y.saturating_add(self.h.saturating_sub(1)),
            w: self.w,
            h: self.h.min(1),
        }
    }
}
