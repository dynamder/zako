//! zako-core: editor state that lives entirely on the owner thread.
//!
//! There is deliberately no dependency on Steel here. Rust only stores plain
//! data: text, ids, paths, ranges. Scheme values never cross this boundary.

pub mod buffer;
pub mod chrome;
pub mod diagnostics;
pub mod edit;
pub mod editor;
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
pub mod pos;
pub mod rect;
pub mod undo;
pub mod virtuals;
pub mod window;

#[cfg(test)]
mod test_support;

pub use buffer::{Buffer, BufferEditMode, BufferVisibility};
pub use chrome::Chrome;
pub use diagnostics::Diagnostic;
pub use edit::TextEdit;
pub use editor::Editor;
pub use error::{CoreError, Result};
pub use event::{InputEvent, KeyInput, KeyKind};
pub use face::{Color, Face, FaceId, FaceTable};
pub use frame::{Frame, Layout};
pub use highlight::{HighlightLayer, HighlightRun};
pub use ids::{
    BufferId, ClientId, FrameId, WindowId, buffer_from_u64, key_to_u64, window_from_u64,
};
pub use options::DisplayOptions;
pub use pos::{
    BytePos, ByteRange, CellPos, CellRange, CharPos, CharRange, RealPos, SourcePos, SourceRange,
};
pub use rect::Rect;
pub use virtuals::{
    Bias, Region, SpanId, SpanKind, SpanSpec, TextProjection, VirtualAccess, VirtualError,
    VirtualSet, VirtualSpan,
};
pub use window::Window;
