//! zako-render: snapshot types + the owner-side builder.

pub mod display;
pub mod face;
pub mod layout;

pub use display::{
    FaceRun, FrameDisplay, LineDisplay, Rect, RenderSlot, TextLine, WindowDisplay,
};
pub use face::{Color, Face, FaceId, FaceTable};
pub use layout::{Chrome, build_frame};
