//! Buffer text edits. LSP and other callers convert their positions to char
//! indices first; this module only knows zako ranges.

use crate::pos::CharRange;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: CharRange,
    pub text: String,
}
