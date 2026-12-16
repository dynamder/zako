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

/// Decode a handle received from Scheme, accepting only the canonical encoding
/// produced by [`key_to_u64`]. Slotmap's `from_ffi` silently normalizes the
/// version bits, which would alias small or malformed integers onto live
/// objects.
fn decode_key<K: slotmap::Key>(value: u64) -> Option<K> {
    if value & 0xffff_ffff == u32::MAX as u64 {
        return None;
    }
    let key: K = slotmap::KeyData::from_ffi(value).into();
    (key_to_u64(key) == value).then_some(key)
}

pub fn buffer_from_u64(value: u64) -> Option<BufferId> {
    decode_key(value)
}

pub fn window_from_u64(value: u64) -> Option<WindowId> {
    decode_key(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slotmap::SlotMap;

    #[test]
    fn decodes_only_canonical_handles() {
        let mut buffers: SlotMap<BufferId, ()> = SlotMap::with_key();
        let first = buffers.insert(());
        let raw = key_to_u64(first);
        assert_eq!(buffer_from_u64(raw), Some(first));

        let low = raw & 0xffff_ffff;
        for invalid in [0, low, raw ^ (1 << 32), raw + (1 << 32), u64::MAX] {
            assert_eq!(buffer_from_u64(invalid), None, "raw {invalid:#x}");
        }
    }

    #[test]
    fn rejects_even_and_null_windows() {
        let mut windows: SlotMap<WindowId, ()> = SlotMap::with_key();
        let first = windows.insert(());
        let raw = key_to_u64(first);
        assert_eq!(window_from_u64(raw), Some(first));
        assert_eq!(window_from_u64(raw + (1 << 32)), None);
        assert_eq!(window_from_u64(key_to_u64(WindowId::default())), None);
    }
}
