//! Diagnostics attached to a buffer (currently from LSP).
//!
//! Plain data: the LSP extension fills it, the renderer paints underlines. The
//! message is kept for `describe-node`-style commands and future diagnostic
//! listings.

use crate::pos::SourcePos;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Source range (tree-sitter/LSP coordinates).
    pub start: SourcePos,
    pub end: SourcePos,
    /// LSP severity: 1 = error, 2 = warning, 3 = information, 4 = hint.
    pub severity: u8,
    pub message: String,
    /// Producer, so diagnostics from several servers (and tree-sitter) can be
    /// merged without one replacing another.
    pub source: Option<String>,
    pub code: Option<String>,
}
