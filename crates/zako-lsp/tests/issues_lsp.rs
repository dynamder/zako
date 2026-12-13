//! Regression tests for open LSP client issues that the protocol layer can
//! reproduce without an editor.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Write, pipe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use zako_lsp::client::Client;
use zako_lsp::jsonrpc::{read_message, write_message};

struct CountingAllocator;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: the wrappers only adjust a counter around the system allocator.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// Memory deltas are only meaningful when the other test in this binary is not
// allocating at the same time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[test]
fn issue_67_lowercase_content_length_header_is_accepted() {
    let _serial = serial();
    let body = br#"{"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}}"#;
    let mut framed = format!("content-length: {}\r\n\r\n", body.len()).into_bytes();
    framed.extend_from_slice(body);

    let mut stream = std::io::Cursor::new(framed);
    let message = read_message(&mut stream).expect("lowercase header must be accepted");
    assert_eq!(message.expect("one message")["id"], 1);
}

#[test]
fn issue_50_unsolicited_responses_are_dropped_and_bounded() {
    let _serial = serial();
    let (client_read, server_write) = pipe().expect("client read pipe");
    let (server_read, client_write) = pipe().expect("client write pipe");
    let client = Client::from_io(Box::new(client_read), Box::new(client_write));

    let baseline = LIVE_BYTES.load(Ordering::Relaxed);
    let spam = thread::spawn(move || {
        let mut server_write = server_write;
        write_message(
            &mut server_write,
            &json!({"jsonrpc": "2.0", "id": 2, "result": {"contents": "attacker"}}),
        )
        .expect("write forged response");
        for id in 1_000..201_000 {
            write_message(
                &mut server_write,
                &json!({"jsonrpc": "2.0", "id": id, "result": "x"}),
            )
            .expect("write unsolicited response");
        }
        write_message(
            &mut server_write,
            &json!({"jsonrpc": "2.0", "method": "test/marker", "params": {}}),
        )
        .expect("write marker");
        server_write.flush().expect("flush spam");
        server_write
    });

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match client.wait_event(remaining) {
            Some(zako_lsp::Event::Notification { method, .. }) if method == "test/marker" => break,
            Some(_) => continue,
            None => panic!("marker notification was never delivered"),
        }
    }
    let _server_write = spam.join().expect("spam thread");
    let retained = LIVE_BYTES.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(
        retained < 4 * 1024 * 1024,
        "200k unsolicited responses retained {retained} bytes; unmatched ids must be dropped"
    );

    let _server_read = server_read;
    let _initialize = client
        .request("initialize", json!({}))
        .expect("initialize request");
    let hover = client
        .request("textDocument/hover", json!({}))
        .expect("hover request");
    assert!(
        client
            .wait_response(hover, Duration::from_millis(300))
            .is_none(),
        "a forged response was accepted for the next request id"
    );
}
