use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("no such buffer: {0}")]
    NoSuchBuffer(u64),
    #[error("no such window: {0}")]
    NoSuchWindow(u64),
    #[error("cannot kill the last buffer")]
    LastBuffer,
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
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("encoding: {0}")]
    Encoding(String),
    #[error("file changed on disk: {0}")]
    StaleFile(PathBuf),
}

pub type Result<T> = std::result::Result<T, CoreError>;
