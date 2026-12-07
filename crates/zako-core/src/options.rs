/// Rust-side display knobs. Scheme owns the policy; these are the values it
/// pushes down through native functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayOptions {
    pub tab_width: usize,
    /// v1 has no soft wrap: long lines are truncated and scrolled
    /// horizontally. Kept as an option so Scheme can expose it later.
    pub truncate_lines: bool,
}

impl DisplayOptions {
    pub fn new() -> Self {
        Self {
            tab_width: 8,
            truncate_lines: true,
        }
    }
}

impl Default for DisplayOptions {
    fn default() -> Self {
        Self::new()
    }
}
