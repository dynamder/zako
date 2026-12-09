//! Generational handles. Scheme only ever sees the `u64` form.

use serde::{Deserialize, Serialize};

slotmap::new_key_type! {
    pub struct BufferId;
    pub struct WindowId;
    pub struct FrameId;
}

/// Identifies a connected frontend for the lifetime of one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClientId(pub u64);

/// Encode a slotmap key for the Scheme side.
pub fn key_to_u64<K: slotmap::Key>(key: K) -> u64 {
    key.data().as_ffi()
}

pub fn buffer_from_u64(value: u64) -> BufferId {
    slotmap::KeyData::from_ffi(value).into()
}

pub fn window_from_u64(value: u64) -> WindowId {
    slotmap::KeyData::from_ffi(value).into()
}

pub fn frame_from_u64(value: u64) -> FrameId {
    slotmap::KeyData::from_ffi(value).into()
}
