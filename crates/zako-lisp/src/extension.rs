//! Optional host extensions.
//!
//! The runtime ships editor primitives only. Features that own an external
//! process or another protocol implement [`Extension`]: they register their own
//! natives, get polled at event boundaries, and can report status without the
//! runtime knowing what they are.

use std::path::Path;
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use zako_core::Editor;

use crate::runtime::Runtime;

pub trait Extension: Send + Sync {
    fn name(&self) -> &'static str;

    fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>);

    /// Load the extension's Scheme layer after the core is available. Errors
    /// are reported through the echo area and do not stop the session.
    fn load(&self, _engine: &mut Engine, _core_dir: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Called at the event boundary, before the next blocking read. I/O and
    /// model updates belong here, never in the view. Returns true when the
    /// editor-visible model changed and a fresh frame should be committed.
    fn poll(&self, _editor: &mut Editor) -> bool {
        false
    }

    /// `None` when the extension has no status to report.
    fn status(&self) -> Option<String> {
        None
    }
}

pub type Extensions = Arc<[Arc<dyn Extension>]>;
