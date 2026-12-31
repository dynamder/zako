use std::path::PathBuf;

use thiserror::Error;

use crate::virtuals::VirtualError;

pub fn missing_id(kind: &str, id: impl std::fmt::Display) -> String {
    format!("no such {kind}: {id}")
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("{}", missing_id("buffer", .0))]
    NoSuchBuffer(u64),
    #[error("{}", missing_id("window", .0))]
    NoSuchWindow(u64),
    #[error("a shared window can only show a shared buffer")]
    PrivateBuffer,
    #[error("floating windows cannot be selected")]
    FloatingNotSelectable,
    #[error("the minibuffer window cannot be selected")]
    MinibufferNotSelectable,
    #[error("the minibuffer window cannot be deleted")]
    MinibufferNotDeletable,
    #[error("the minibuffer window cannot change buffers")]
    MinibufferBufferFixed,
    #[error("internal buffers cannot be killed")]
    InternalBuffer,
    #[error("minibuffer height out of range: {height} (frame height {frame_height})")]
    MinibufferHeight { height: u16, frame_height: u16 },
    #[error("window is not floating")]
    WindowNotFloating,
    #[error("floating window rectangle must not be empty")]
    EmptyFloatingRect,
    #[error("floating window rectangle {x}:{y} {w}x{h} does not fit the frame {frame_w}x{frame_h}")]
    FloatingRectOutsideFrame {
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        frame_w: u16,
        frame_h: u16,
    },
    #[error("position {pos} out of range (len {len})")]
    OutOfRange { pos: usize, len: usize },
    #[error("invalid range {start}..{end} (len {len})")]
    BadRange {
        start: usize,
        end: usize,
        len: usize,
    },
    #[error("text edits overlap at {start}")]
    OverlappingEdits { start: usize },
    #[error("cannot delete the last window")]
    LastWindow,
    #[error("window is too small to split")]
    WindowTooSmall,
    #[error("virtual content: {0}")]
    Virtual(#[from] VirtualError),
    #[error("virtual span {0} is read-only")]
    VirtualReadOnly(u32),
    #[error("buffer is read-only")]
    ReadOnly,
    #[error("buffer is locked")]
    Locked,
    #[error("edit does not belong to the requested region")]
    RegionMismatch,
    #[error("undo target is no longer valid")]
    StaleUndoTarget,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("encoding: {0}")]
    Encoding(String),
    #[error(
        "refusing to open {path}: {size} (limit {limit}; set ZAKO_MAX_FILE_MB to override, 0 disables)"
    )]
    FileTooLarge {
        path: PathBuf,
        size: String,
        limit: String,
    },
    #[error("file changed on disk: {0}")]
    StaleFile(PathBuf),
}

pub type Result<T> = std::result::Result<T, CoreError>;
