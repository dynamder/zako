//! zako-core: editor state that lives entirely on the owner thread.
//!
//! There is deliberately no dependency on Steel here. Rust only stores plain
//! data: text, ids, paths, ranges. Scheme values never cross this boundary.

pub mod buffer;
pub mod editor;
pub mod diagnostics;
pub mod encoding;
pub mod error;
pub mod event;
pub mod face;
pub mod frame;
pub mod grapheme;
pub mod highlight;
pub mod ids;
pub mod key;
pub mod marker;
pub mod options;
pub mod overlay;
pub mod rect;
pub mod syntax;
pub mod undo;
pub mod window;

pub use buffer::Buffer;
pub use diagnostics::Diagnostic;
pub use editor::Editor;
pub use error::{CoreError, Result};
pub use event::{InputEvent, KeyInput, KeyKind};
pub use face::{Color, Face, FaceId, FaceTable};
pub use highlight::{HighlightLayer, HighlightRun};
pub use frame::{Frame, Layout};
pub use ids::{
    BufferId, FrameId, WindowId, buffer_from_u64, frame_from_u64, key_to_u64, window_from_u64,
};
pub use options::DisplayOptions;
pub use rect::Rect;
pub use window::Window;
