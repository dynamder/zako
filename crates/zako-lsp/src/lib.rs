//! LSP client: stdio transport, JSON-RPC framing, request correlation.
//!
//! Deliberately small: the editor only needs a handful of requests, so messages
//! are plain `serde_json::Value` instead of generated protocol structs. The
//! transport thread owns reading; request callers correlate by numeric id and
//! wait on a condvar, so the owner thread never blocks on a socket parser.

pub mod client;
pub mod id;
pub mod jsonrpc;

pub use client::{Client, Event, SpawnOptions};
pub use id::ServerRequestId;
