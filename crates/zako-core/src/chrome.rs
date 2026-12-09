//! Observable projection of the minibuffer, echo area and frame title.
//!
//! Scheme owns the semantics: the minibuffer loop writes this state through
//! `%set-minibuffer!` and `%set-echo!`. Storing it on the editor keeps the
//! model single-valued, so a frame is built from one consistent snapshot.

#[derive(Clone, Debug, Default)]
pub struct Chrome {
    /// `(prompt, current input)` while a minibuffer loop is active.
    pub minibuffer: Option<(String, String)>,
    pub echo: Option<String>,
    pub echo_error: bool,
    pub title: Option<String>,
}
