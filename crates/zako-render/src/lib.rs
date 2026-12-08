//! zako-render: snapshot types + the owner-side builder.

pub mod display;
pub mod layout;

pub use display::{FaceRun, FrameDisplay, LineDisplay, Rect, RenderSlot, TextLine, WindowDisplay};
pub use layout::{Chrome, build_frame};
pub use zako_core::face::{Color, Face, FaceId, FaceTable};
