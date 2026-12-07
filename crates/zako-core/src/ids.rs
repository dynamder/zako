//! Generational handles. Scheme only ever sees the `u64` form.

slotmap::new_key_type! {
    pub struct BufferId;
    pub struct WindowId;
    pub struct FrameId;
}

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
