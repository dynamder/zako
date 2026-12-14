//! Frame transport framing contract tests.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{self, Read};
use std::sync::atomic::{AtomicUsize, Ordering};

use zako_protocol::transport::read_frame;

/// Tracks the largest single allocation so a test can prove `read_frame` does
/// not reserve the declared body length before it has received the body.
struct LargestAllocation;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for LargestAllocation {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Ordering::SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: LargestAllocation = LargestAllocation;

/// A peer that sends a length header and then goes silent (EOF for the body).
struct HeaderOnly {
    header: [u8; 4],
    sent: usize,
}

impl Read for HeaderOnly {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let remaining = &self.header[self.sent..];
        if remaining.is_empty() {
            return Ok(0);
        }
        let count = remaining.len().min(out.len());
        out[..count].copy_from_slice(&remaining[..count]);
        self.sent += count;
        Ok(count)
    }
}

#[test]
fn frame_header_does_not_preallocate_the_body() {
    let mut reader = HeaderOnly {
        header: 0x0400_0000u32.to_le_bytes(),
        sent: 0,
    };
    LARGEST.store(0, Ordering::SeqCst);
    let result = read_frame::<_, serde_json::Value>(&mut reader);
    let largest = LARGEST.load(Ordering::SeqCst);
    let error = result.expect_err("a frame header without a body must be an error");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert!(
        largest <= 64 * 1024,
        "read_frame allocated {largest} bytes for a 4-byte header declaring a 64 MiB body before \
         reading any body byte; expected incremental reads bounded by a small buffer"
    );
}
