//! Blocking local transport: Unix domain socket, Windows named pipe, or an
//! explicit loopback TCP endpoint for tests and restricted sandboxes.
//!
//! Frames are a little-endian `u32` length followed by JSON. The transport is
//! intentionally tiny; reconnect, authentication and multi-session routing live
//! above it.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Largest frame either direction may declare. Large legitimate replies (a
/// whole-buffer snapshot) need the room, but a reader must not trust the header
/// enough to reserve the body before it arrives.
const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Body bytes copied per `read`. The buffer grows with the bytes that actually
/// arrive, so a peer that sends only a length header costs one chunk.
const READ_CHUNK: usize = 8 * 1024;
const FRAME_TOO_LARGE: &str = "frame too large";
const FRAME_BUDGET_EXCEEDED: &str = "in-flight frame byte budget exceeded";

pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(2);
pub const DEFAULT_MAX_CONNECTIONS: usize = 32;
pub const DEFAULT_INFLIGHT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct FrameBudget {
    limit: usize,
    used: Arc<AtomicUsize>,
}

impl FrameBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            used: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::SeqCst)
    }

    fn try_reserve(&self, bytes: usize) -> bool {
        let mut current = self.used.load(Ordering::SeqCst);
        loop {
            let Some(next) = current.checked_add(bytes) else {
                return false;
            };
            if next > self.limit {
                return false;
            }
            match self
                .used
                .compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }

    fn release(&self, bytes: usize) {
        self.used.fetch_sub(bytes, Ordering::SeqCst);
    }
}

struct BudgetReservation<'a> {
    budget: Option<&'a FrameBudget>,
    bytes: usize,
}

impl<'a> BudgetReservation<'a> {
    fn new(budget: Option<&'a FrameBudget>) -> Self {
        Self { budget, bytes: 0 }
    }

    fn reserve(&mut self, bytes: usize) -> io::Result<()> {
        let Some(budget) = self.budget else {
            return Ok(());
        };
        if !budget.try_reserve(bytes) {
            return Err(io::Error::other(FRAME_BUDGET_EXCEEDED));
        }
        self.bytes += bytes;
        Ok(())
    }
}

impl Drop for BudgetReservation<'_> {
    fn drop(&mut self) {
        if let Some(budget) = self.budget {
            budget.release(self.bytes);
        }
    }
}

#[derive(Debug)]
struct FrameTooLarge;

impl std::fmt::Display for FrameTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(FRAME_TOO_LARGE)
    }
}

impl std::error::Error for FrameTooLarge {}

fn frame_too_large() -> io::Error {
    io::Error::other(FrameTooLarge)
}

/// True when `write_frame` refused a value before touching the stream.
///
/// The caller can still write a smaller replacement frame: no bytes of the
/// rejected frame reached the connection.
pub fn is_frame_too_large(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<FrameTooLarge>())
}

struct LimitedWriter {
    bytes: Vec<u8>,
    overflowed: bool,
}

impl Write for LimitedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.bytes.len().saturating_add(buf.len()) > MAX_FRAME {
            self.overflowed = true;
            return Err(frame_too_large());
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let mut limited = LimitedWriter {
        bytes: Vec::new(),
        overflowed: false,
    };
    if let Err(error) = serde_json::to_writer(&mut limited, value) {
        if limited.overflowed {
            return Err(frame_too_large());
        }
        return Err(io::Error::other(error));
    }
    let bytes = limited.bytes;
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Read one frame, growing the body buffer only as bytes arrive.
///
/// The declared length is untrusted: reserving it up front would let a peer
/// allocate `MAX_FRAME` per connection with a four-byte header and no body.
/// A body that ends early is reported as `UnexpectedEof`.
pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<T> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    read_frame_body(reader, header, None)
}

pub trait FrameRead: Read {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;
}

/// Read one frame with a partial-frame read timeout and shared body budget.
///
/// Waiting for the first byte of a new frame is an idle connection and may
/// block indefinitely; once a frame starts, every read must make progress
/// within `timeout` or the connection is closed.
pub fn read_frame_with_timeout<R: FrameRead, T: DeserializeOwned>(
    reader: &mut R,
    timeout: Option<Duration>,
    budget: Option<&FrameBudget>,
) -> io::Result<T> {
    reader.set_read_timeout(None)?;
    let mut first = [0u8; 1];
    reader.read_exact(&mut first)?;
    reader.set_read_timeout(timeout)?;
    let mut header = [0u8; 4];
    header[0] = first[0];
    reader.read_exact(&mut header[1..])?;
    read_frame_body(reader, header, budget)
}

fn read_frame_body<R: Read, T: DeserializeOwned>(
    reader: &mut R,
    header: [u8; 4],
    budget: Option<&FrameBudget>,
) -> io::Result<T> {
    let length = u32::from_le_bytes(header) as usize;
    if length > MAX_FRAME {
        return Err(frame_too_large());
    }
    let mut reservation = BudgetReservation::new(budget);
    let mut bytes = Vec::with_capacity(length.min(READ_CHUNK));
    let mut remaining = length;
    let mut chunk = [0u8; READ_CHUNK];
    while remaining > 0 {
        let take = remaining.min(READ_CHUNK);
        reservation.reserve(take)?;
        reader.read_exact(&mut chunk[..take])?;
        bytes.extend_from_slice(&chunk[..take]);
        remaining -= take;
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// `Listener::bind` failed because another process already serves the endpoint.
fn already_running() -> io::Error {
    io::Error::new(
        io::ErrorKind::AddrInUse,
        "another process is serving this endpoint",
    )
}

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::path::PathBuf;

pub enum Listener {
    Tcp(std::net::TcpListener),
    #[cfg(unix)]
    Unix {
        listener: UnixListener,
        path: PathBuf,
    },
    #[cfg(windows)]
    Pipe {
        name: Vec<u16>,
        /// The bind-time instance, created exclusively so a second daemon
        /// cannot own the same name.
        pending: parking_lot::Mutex<Option<PipeHandle>>,
    },
}

pub enum Connection {
    Tcp(std::net::TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
    #[cfg(windows)]
    Pipe(PipeHandle),
}

impl Listener {
    pub fn bind(endpoint: &str) -> io::Result<Self> {
        if let Some(address) = endpoint.strip_prefix("tcp://") {
            return Ok(Self::Tcp(std::net::TcpListener::bind(address)?));
        }
        #[cfg(unix)]
        {
            let path = PathBuf::from(endpoint);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match UnixStream::connect(&path) {
                // A live socket already accepts connections: refuse to steal it.
                Ok(_) => return Err(already_running()),
                Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                    let _ = std::fs::remove_file(&path);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            Ok(Self::Unix {
                listener: UnixListener::bind(&path)?,
                path,
            })
        }
        #[cfg(windows)]
        {
            let name = pipe_name(endpoint);
            let pending = PipeHandle::create_exclusive(&name)?;
            Ok(Self::Pipe {
                name,
                pending: parking_lot::Mutex::new(Some(pending)),
            })
        }
    }

    pub fn accept(&self) -> io::Result<Connection> {
        match self {
            Self::Tcp(listener) => {
                let (stream, _) = listener.accept()?;
                Ok(Connection::Tcp(stream))
            }
            #[cfg(unix)]
            Self::Unix { listener, .. } => {
                let (stream, _) = listener.accept()?;
                Ok(Connection::Unix(stream))
            }
            #[cfg(windows)]
            Self::Pipe { name, pending } => {
                let instance = pending
                    .lock()
                    .take()
                    .map_or_else(|| PipeHandle::create(name, false), Ok)?;
                instance.wait_for_client()?;
                Ok(Connection::Pipe(instance))
            }
        }
    }

    /// The endpoint this listener is actually bound to.
    ///
    /// A TCP endpoint may ask for port 0; this reports the assigned port. Unix
    /// sockets and named pipes return `None` because their endpoint is already
    /// explicit.
    pub fn local_endpoint(&self) -> Option<String> {
        match self {
            Self::Tcp(listener) => listener
                .local_addr()
                .ok()
                .map(|address| format!("tcp://{address}")),
            #[cfg(unix)]
            Self::Unix { .. } => None,
            #[cfg(windows)]
            Self::Pipe { .. } => None,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Self::Unix { path, .. } = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn connect(endpoint: &str) -> io::Result<Connection> {
    if let Some(address) = endpoint.strip_prefix("tcp://") {
        return Ok(Connection::Tcp(std::net::TcpStream::connect(address)?));
    }
    #[cfg(unix)]
    {
        Ok(Connection::Unix(UnixStream::connect(endpoint)?))
    }
    #[cfg(windows)]
    {
        Ok(Connection::Pipe(PipeHandle::connect(endpoint)?))
    }
}

impl Connection {
    pub fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(stream) => Ok(Self::Tcp(stream.try_clone()?)),
            #[cfg(unix)]
            Self::Unix(stream) => Ok(Self::Unix(stream.try_clone()?)),
            #[cfg(windows)]
            Self::Pipe(pipe) => Ok(Self::Pipe(pipe.try_clone()?)),
        }
    }

    /// Wake the peer and any thread blocked reading this connection.
    pub fn shutdown(&self) {
        match self {
            Self::Tcp(stream) => {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            #[cfg(unix)]
            Self::Unix(stream) => {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            #[cfg(windows)]
            Self::Pipe(pipe) => pipe.disconnect(),
        }
    }

    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.set_read_timeout(timeout),
            #[cfg(unix)]
            Self::Unix(stream) => stream.set_read_timeout(timeout),
            #[cfg(windows)]
            Self::Pipe(pipe) => {
                pipe.set_read_timeout(timeout);
                Ok(())
            }
        }
    }
}

impl FrameRead for Connection {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_read_timeout(self, timeout)
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buf),
            #[cfg(unix)]
            Self::Unix(stream) => stream.read(buf),
            #[cfg(windows)]
            Self::Pipe(pipe) => pipe.read_bytes(buf),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buf),
            #[cfg(unix)]
            Self::Unix(stream) => stream.write(buf),
            #[cfg(windows)]
            Self::Pipe(pipe) => pipe.write_bytes(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            #[cfg(unix)]
            Self::Unix(stream) => stream.flush(),
            #[cfg(windows)]
            Self::Pipe(pipe) => pipe.flush_handle(),
        }
    }
}

#[cfg(windows)]
fn pipe_name(name: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(name).encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
pub struct PipeHandle {
    handle: windows_sys::Win32::Foundation::HANDLE,
    read_timeout: Option<Duration>,
}

#[cfg(windows)]
unsafe impl Send for PipeHandle {}

#[cfg(windows)]
mod windows_pipe {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe, WaitNamedPipeW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::{PipeHandle, already_running};

    fn last_error() -> io::Error {
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }

    impl PipeHandle {
        /// Create a server instance. Only the bind-time instance passes
        /// `exclusive`, which makes Windows refuse to create it when another
        /// process already owns the name.
        pub(super) fn create(name: &[u16], exclusive: bool) -> io::Result<Self> {
            let flags = PIPE_ACCESS_DUPLEX
                | if exclusive {
                    FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    0
                };
            let handle = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    flags,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    64 * 1024,
                    64 * 1024,
                    0,
                    ptr::null(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(last_error());
            }
            Ok(Self {
                handle,
                read_timeout: None,
            })
        }

        pub(super) fn create_exclusive(name: &[u16]) -> io::Result<Self> {
            Self::create(name, true).map_err(|error| {
                if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                    already_running()
                } else {
                    error
                }
            })
        }

        pub(super) fn wait_for_client(&self) -> io::Result<()> {
            if unsafe { ConnectNamedPipe(self.handle, ptr::null_mut()) } == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_PIPE_CONNECTED {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
            }
            Ok(())
        }

        pub(super) fn connect(name: &str) -> io::Result<Self> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use std::time::{Duration, Instant};

            let name: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let handle = unsafe {
                    CreateFileW(
                        name.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        ptr::null(),
                        OPEN_EXISTING,
                        0,
                        ptr::null_mut(),
                    )
                };
                if handle != INVALID_HANDLE_VALUE {
                    return Ok(Self {
                        handle,
                        read_timeout: None,
                    });
                }
                let error = unsafe { GetLastError() };
                let now = Instant::now();
                if error != ERROR_PIPE_BUSY || now >= deadline {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
                let wait = (deadline - now).as_millis().clamp(1, u32::MAX as u128) as u32;
                if unsafe { WaitNamedPipeW(name.as_ptr(), wait) } == 0 {
                    return Err(last_error());
                }
            }
        }

        pub(super) fn try_clone(&self) -> io::Result<Self> {
            let process = unsafe { GetCurrentProcess() };
            let mut duplicate = INVALID_HANDLE_VALUE;
            let ok = unsafe {
                DuplicateHandle(
                    process,
                    self.handle,
                    process,
                    &mut duplicate,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok == 0 {
                return Err(last_error());
            }
            Ok(Self {
                handle: duplicate,
                read_timeout: self.read_timeout,
            })
        }

        /// Disconnect the client end of this pipe instance. A server-side
        /// `CloseHandle` alone leaves the other end connected, so shutdown
        /// must go through `DisconnectNamedPipe`.
        pub(super) fn disconnect(&self) {
            unsafe { DisconnectNamedPipe(self.handle) };
        }

        pub(super) fn set_read_timeout(&mut self, timeout: Option<std::time::Duration>) {
            self.read_timeout = timeout;
        }

        pub(super) fn read_bytes(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(timeout) = self.read_timeout {
                let deadline = std::time::Instant::now() + timeout;
                loop {
                    let mut available = 0u32;
                    let ok = unsafe {
                        PeekNamedPipe(
                            self.handle,
                            ptr::null_mut(),
                            0,
                            ptr::null_mut(),
                            &mut available,
                            ptr::null_mut(),
                        )
                    };
                    if ok == 0 {
                        return Err(last_error());
                    }
                    if available > 0 {
                        break;
                    }
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "pipe read timed out",
                        ));
                    }
                    std::thread::sleep((deadline - now).min(std::time::Duration::from_millis(5)));
                }
            }
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(last_error());
            }
            Ok(read as usize)
        }

        pub(super) fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr(),
                    buf.len() as u32,
                    &mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(last_error());
            }
            Ok(written as usize)
        }

        pub(super) fn flush_handle(&mut self) -> io::Result<()> {
            if unsafe { FlushFileBuffers(self.handle) } == 0 {
                return Err(last_error());
            }
            Ok(())
        }
    }

    impl Drop for PipeHandle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CursorStream(std::io::Cursor<Vec<u8>>);

    impl Read for CursorStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl FrameRead for CursorStream {
        fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn frame_budget_rejects_and_releases_inflight_bytes() {
        let payload = "x".repeat(1024);
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &payload).expect("write");

        let tight = FrameBudget::new(512);
        let mut reader = CursorStream(std::io::Cursor::new(bytes.clone()));
        let error = read_frame_with_timeout::<_, String>(&mut reader, None, Some(&tight))
            .expect_err("frame over budget must fail");
        assert!(error.to_string().contains(FRAME_BUDGET_EXCEEDED), "{error}");
        assert_eq!(tight.used(), 0);

        let roomy = FrameBudget::new(4096);
        let mut reader = CursorStream(std::io::Cursor::new(bytes));
        let value: String =
            read_frame_with_timeout(&mut reader, None, Some(&roomy)).expect("frame within budget");
        assert_eq!(value, payload);
        assert_eq!(roomy.used(), 0);

        let truncated = FrameBudget::new(4096);
        let mut partial = Vec::new();
        write_frame(&mut partial, &payload).expect("write");
        partial.truncate(4 + 10);
        let mut reader = CursorStream(std::io::Cursor::new(partial));
        assert!(read_frame_with_timeout::<_, String>(&mut reader, None, Some(&truncated)).is_err());
        assert_eq!(truncated.used(), 0);
    }

    #[test]
    fn frame_round_trip() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &"hello".to_string()).expect("write");
        let mut cursor = std::io::Cursor::new(bytes);
        let value: String = read_frame(&mut cursor).expect("read");
        assert_eq!(value, "hello");
    }

    #[test]
    fn oversized_write_stops_before_serializing_the_whole_value() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Chunk<'a>(&'a str);
        impl Serialize for Chunk<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.0)
            }
        }
        struct Oversized {
            chunk: String,
            count: usize,
            serialized: Arc<AtomicUsize>,
        }
        impl Serialize for Oversized {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeSeq;
                let mut seq = serializer.serialize_seq(Some(self.count))?;
                for _ in 0..self.count {
                    self.serialized.fetch_add(1, Ordering::SeqCst);
                    seq.serialize_element(&Chunk(&self.chunk))?;
                }
                seq.end()
            }
        }

        let serialized = Arc::new(AtomicUsize::new(0));
        let count = 80;
        let value = Oversized {
            chunk: "x".repeat(1024 * 1024),
            count,
            serialized: serialized.clone(),
        };
        let mut sink = Vec::new();
        let error = write_frame(&mut sink, &value).expect_err("oversized frame must fail");
        assert!(is_frame_too_large(&error), "unexpected error: {error}");
        assert!(sink.is_empty(), "rejected frame wrote bytes to the stream");
        assert!(
            serialized.load(Ordering::SeqCst) < count,
            "write_frame serialized all {count} chunks before rejecting"
        );
    }

    #[test]
    fn frame_too_large_detection_is_type_based() {
        assert!(!is_frame_too_large(&io::Error::other("frame too large")));
        assert!(is_frame_too_large(&frame_too_large()));
    }

    #[test]
    fn oversized_read_is_rejected_before_reading_the_payload() {
        let mut reader = std::io::Cursor::new(((MAX_FRAME + 1) as u32).to_le_bytes().to_vec());
        let error = read_frame::<_, String>(&mut reader).expect_err("oversized frame must fail");
        assert!(is_frame_too_large(&error), "unexpected error: {error}");
    }

    struct HeaderThenEof {
        header: [u8; 4],
        offset: usize,
        max_request: usize,
    }

    impl Read for HeaderThenEof {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.max_request = self.max_request.max(buf.len());
            if self.offset >= self.header.len() {
                return Ok(0);
            }
            let available = &self.header[self.offset..];
            let count = available.len().min(buf.len());
            buf[..count].copy_from_slice(&available[..count]);
            self.offset += count;
            Ok(count)
        }
    }

    #[test]
    fn truncated_large_frame_does_not_preallocate_in_one_read() {
        let mut reader = HeaderThenEof {
            header: (MAX_FRAME as u32).to_le_bytes(),
            offset: 0,
            max_request: 0,
        };
        let error = read_frame::<_, String>(&mut reader).expect_err("truncated frame must fail");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert!(
            reader.max_request <= READ_CHUNK,
            "read_frame requested {} bytes at once",
            reader.max_request
        );
    }

    struct TrackingReader {
        inner: std::io::Cursor<Vec<u8>>,
        max_request: usize,
    }

    impl Read for TrackingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.max_request = self.max_request.max(buf.len());
            self.inner.read(buf)
        }
    }

    #[test]
    fn read_frame_reads_incrementally() {
        let payload = "x".repeat(READ_CHUNK * 2);
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &payload).expect("write");
        let mut reader = TrackingReader {
            inner: std::io::Cursor::new(bytes),
            max_request: 0,
        };
        let value: String = read_frame(&mut reader).expect("read");
        assert_eq!(value, payload);
        assert!(
            reader.max_request <= READ_CHUNK,
            "read_frame requested {} bytes at once",
            reader.max_request
        );
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "the DSH sandbox denies CreateFileW on named pipes; run this test outside the sandbox"
    )]
    fn local_transport_round_trip() {
        #[cfg(windows)]
        let endpoint = format!(
            r"\\.\pipe\zako-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        #[cfg(unix)]
        let endpoint = std::env::temp_dir()
            .join(format!(
                "zako-test-{}-{}.sock",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .to_string_lossy()
            .into_owned();

        let listener = Listener::bind(&endpoint).expect("bind");
        let server = std::thread::spawn(move || {
            let mut connection = listener.accept().expect("accept");
            let value: String = read_frame(&mut connection).expect("read");
            write_frame(&mut connection, &value).expect("write");
        });

        let mut client = connect(&endpoint).expect("connect");
        write_frame(&mut client, &"ping".to_string()).expect("write");
        let value: String = read_frame(&mut client).expect("read");
        assert_eq!(value, "ping");
        server.join().expect("server");
    }

    #[test]
    #[cfg(unix)]
    fn a_live_socket_is_not_stolen() {
        let endpoint = std::env::temp_dir()
            .join(format!(
                "zako-live-{}-{}.sock",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .to_string_lossy()
            .into_owned();
        let _owner = Listener::bind(&endpoint).expect("first bind");
        let error = Listener::bind(&endpoint)
            .err()
            .expect("second bind must refuse");
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }

    #[test]
    #[cfg(unix)]
    fn a_stale_socket_is_replaced() {
        let endpoint = std::env::temp_dir()
            .join(format!(
                "zako-stale-{}-{}.sock",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .to_string_lossy()
            .into_owned();
        let listener = UnixListener::bind(&endpoint).expect("bind");
        // Dropping the listener closes the socket but leaves the path behind,
        // which is what a crashed daemon looks like. `mem::forget` would keep
        // the fd open, and the bind's liveness probe would see it as live.
        drop(listener);
        let _replacement = Listener::bind(&endpoint).expect("stale socket must be replaced");
    }

    #[test]
    fn tcp_transport_round_trip() {
        let listener = Listener::bind("tcp://127.0.0.1:0").expect("bind");
        let endpoint = listener.local_endpoint().expect("tcp endpoint");
        let server = std::thread::spawn(move || {
            let mut connection = listener.accept().expect("accept");
            let value: String = read_frame(&mut connection).expect("read");
            write_frame(&mut connection, &value).expect("write");
        });
        let mut client = connect(&endpoint).expect("connect");
        write_frame(&mut client, &"ping".to_string()).expect("write");
        let value: String = read_frame(&mut client).expect("read");
        assert_eq!(value, "ping");
        server.join().expect("server");
    }
}
