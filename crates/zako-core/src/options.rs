use crate::face::FaceId;

/// Rust-side display knobs. Scheme owns the policy; these are the values it
/// pushes down through native functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayOptions {
    pub tab_width: usize,
    pub insert_spaces: bool,
    /// Severity → face table filled by Scheme. Index 0 is unused.
    pub diagnostic_faces: [Option<FaceId>; 4],
    /// v1 has no soft wrap: long lines are truncated and scrolled
    /// horizontally. Kept as an option so Scheme can expose it later.
    pub truncate_lines: bool,
}

impl DisplayOptions {
    pub fn new() -> Self {
        Self {
            tab_width: 8,
            insert_spaces: true,
            truncate_lines: true,
            diagnostic_faces: [None; 4],
        }
    }
}

impl Default for DisplayOptions {
    fn default() -> Self {
        Self::new()
    }
}
