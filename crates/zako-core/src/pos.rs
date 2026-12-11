//! Typed positions. Char, byte and display-cell offsets are not
//! interchangeable; keeping them distinct makes conversions explicit at the
//! tree-sitter, encoding and rendering boundaries.

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! position {
    ($name:ident, $unit:literal) => {
        #[derive(
            Clone,
            Copy,
            Debug,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
        )]
        #[repr(transparent)]
        pub struct $name(usize);

        impl $name {
            pub const ZERO: Self = Self(0);

            pub const fn new(value: usize) -> Self {
                Self(value)
            }

            pub const fn get(self) -> usize {
                self.0
            }

            pub const fn saturating_add(self, amount: usize) -> Self {
                Self(self.0.saturating_add(amount))
            }

            pub const fn saturating_sub(self, amount: usize) -> Self {
                Self(self.0.saturating_sub(amount))
            }

            pub const fn min(self, other: Self) -> Self {
                Self(if self.0 < other.0 { self.0 } else { other.0 })
            }

            pub const fn max(self, other: Self) -> Self {
                Self(if self.0 > other.0 { self.0 } else { other.0 })
            }
        }

        impl From<usize> for $name {
            fn from(value: usize) -> Self {
                Self(value)
            }
        }

        impl From<$name> for usize {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl std::ops::Add<usize> for $name {
            type Output = Self;

            fn add(self, amount: usize) -> Self {
                Self(self.0 + amount)
            }
        }

        impl std::ops::AddAssign<usize> for $name {
            fn add_assign(&mut self, amount: usize) {
                self.0 += amount;
            }
        }

        impl std::ops::Sub<usize> for $name {
            type Output = Self;

            fn sub(self, amount: usize) -> Self {
                Self(self.0 - amount)
            }
        }

        impl std::ops::SubAssign<usize> for $name {
            fn sub_assign(&mut self, amount: usize) {
                self.0 -= amount;
            }
        }

        impl std::ops::Sub<$name> for $name {
            type Output = usize;

            fn sub(self, other: Self) -> usize {
                self.0 - other.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}{}", self.0, $unit)
            }
        }
    };
}

position!(CharPos, "ch");
position!(BytePos, "B");
position!(CellPos, "col");
// Char index in the persisted source projection, not in the display buffer.
position!(SourcePos, "src");
// Char index in the real projection (display text with every virtual span removed).
position!(RealPos, "real");

/// Half-open char range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CharRange {
    pub start: CharPos,
    pub end: CharPos,
}

impl CharRange {
    pub const fn new(start: CharPos, end: CharPos) -> Self {
        Self { start, end }
    }

    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    pub fn contains(self, pos: CharPos) -> bool {
        self.start <= pos && pos < self.end
    }

    pub fn overlaps(self, start: CharPos, end: CharPos) -> bool {
        self.start < end && self.end > start
    }
}

impl From<std::ops::Range<CharPos>> for CharRange {
    fn from(range: std::ops::Range<CharPos>) -> Self {
        Self::new(range.start, range.end)
    }
}

/// Half-open source range, used by tree-sitter/LSP data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRange {
    pub start: SourcePos,
    pub end: SourcePos,
}

impl SourceRange {
    pub const fn new(start: SourcePos, end: SourcePos) -> Self {
        Self { start, end }
    }

    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    pub fn contains(self, pos: SourcePos) -> bool {
        self.start <= pos && pos < self.end
    }

    pub fn overlaps(self, start: SourcePos, end: SourcePos) -> bool {
        self.start < end && self.end > start
    }
}

impl From<std::ops::Range<SourcePos>> for SourceRange {
    fn from(range: std::ops::Range<SourcePos>) -> Self {
        Self::new(range.start, range.end)
    }
}

/// Half-open byte range inside one rendered line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByteRange {
    pub start: BytePos,
    pub end: BytePos,
}

impl ByteRange {
    pub const fn new(start: BytePos, end: BytePos) -> Self {
        Self { start, end }
    }

    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }
}

/// Half-open display-cell range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellRange {
    pub start: CellPos,
    pub end: CellPos,
}

impl CellRange {
    pub const fn new(start: CellPos, end: CellPos) -> Self {
        Self { start, end }
    }

    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    pub fn contains(self, cell: CellPos) -> bool {
        self.start <= cell && cell < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_order_and_measure_distance() {
        let start = CharPos::new(3);
        let end = start + 4;
        assert_eq!(end.get(), 7);
        assert_eq!(end - start, 4);
        assert_eq!(start.min(end), start);
        assert_eq!(start.max(end), end);
        assert_eq!(CharPos::default(), CharPos::ZERO);
    }

    #[test]
    fn ranges_report_containment() {
        let range = CharRange::new(CharPos::new(2), CharPos::new(5));
        assert!(range.contains(CharPos::new(2)));
        assert!(!range.contains(CharPos::new(5)));
        assert!(range.overlaps(CharPos::new(4), CharPos::new(6)));
        assert_eq!(range.len(), 3);

        let cells = CellRange::new(CellPos::new(1), CellPos::new(3));
        assert!(cells.contains(CellPos::new(2)));
        assert!(!cells.contains(CellPos::new(3)));
    }
}
