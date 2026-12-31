//! Language server support as a `zako-lisp` extension.
//!
//! The editor runtime knows nothing about LSP: this crate registers the
//! `%lsp-*` primitives, owns the session and pumps it at event boundaries.

mod extension;
mod facts;
mod native;
mod session;
mod workspace_edit;

pub use extension::LspExtension;
