//! Diagnostics attached to a buffer (currently from LSP).
//!
//! Plain data: `zako-lsp` fills it, the renderer paints underlines. The message
//! is kept for `describe-node`-style commands and future diagnostic listings.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Char range in the buffer.
    pub start: usize,
    pub end: usize,
    /// LSP severity: 1 = error, 2 = warning, 3 = information, 4 = hint.
    pub severity: u8,
    pub message: String,
}
