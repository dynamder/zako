//! Headless integration tests: CLI, daemon, Scheme behavior scripts, files, LSP.
//!
//! Each module covers one feature area; the Scheme script runner lives in
//! `scheme.rs`. Shared process/daemon helpers live in `harness.rs`; the
//! workspace locators in `support` are shared with the TUI tests.

#[path = "../support.rs"]
mod support;

mod harness;

mod cli;
mod core;
mod daemon;
mod display;
mod files;
mod lsp;
mod scheme;
mod session;
