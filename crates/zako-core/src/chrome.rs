//! Observable projection of the echo area and frame title.
//!
//! The minibuffer itself is a real window showing a real buffer; only the
//! echo area and title remain editor-level projection state.

#[derive(Clone, Debug, Default)]
pub struct Chrome {
    pub echo: Option<String>,
    pub echo_error: bool,
    pub title: Option<String>,
}
