//! Blocking local transport: Unix domain socket, Windows named pipe, or an
//! explicit loopback TCP endpoint for tests and restricted sandboxes.
//!
//! Frames are a little-endian `u32` length followed by JSON. The transport is
//! intentionally tiny; reconnect, authentication and multi-session routing live
//! above it.

use std::io::{self, Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

const MAX_FRAME: usize = 64 * 1024 * 1024;

pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::other("frame too large"));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<T> {
    let mut length = [0u8; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_FRAME {
        return Err(io::Error::other("frame too large"));
    }
    let mut bytes = vec![0u8; length];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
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
            if path.exists() {
                let _ = std::fs::remove_file(&path);
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            Ok(Self::Unix {
                listener: UnixListener::bind(&path)?,
                path,
            })
        }
        #[cfg(windows)]
        {
            Ok(Self::Pipe {
                name: pipe_name(endpoint),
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
            Self::Pipe { name } => Ok(Connection::Pipe(PipeHandle::accept(name)?)),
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
pub struct PipeHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for PipeHandle {}

#[cfg(windows)]
mod windows_pipe {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED,
        ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
        GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::PipeHandle;

    fn last_error() -> io::Error {
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }

    impl PipeHandle {
        pub(super) fn accept(name: &[u16]) -> io::Result<Self> {
            let handle = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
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
            if unsafe { ConnectNamedPipe(handle, ptr::null_mut()) } == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_PIPE_CONNECTED {
                    unsafe { CloseHandle(handle) };
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
            }
            Ok(Self(handle))
        }

        pub(super) fn connect(name: &str) -> io::Result<Self> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            let name: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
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
                    return Ok(Self(handle));
                }
                let error = unsafe { GetLastError() };
                if error == ERROR_FILE_NOT_FOUND || error == ERROR_ACCESS_DENIED {
                    if std::time::Instant::now() >= deadline {
                        return Err(io::Error::from_raw_os_error(error as i32));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                if error != ERROR_PIPE_BUSY {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
                if unsafe { WaitNamedPipeW(name.as_ptr(), 5_000) } == 0 {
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
                    self.0,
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
            Ok(Self(duplicate))
        }

        pub(super) fn read_bytes(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.0,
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
                    self.0,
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
            if unsafe { FlushFileBuffers(self.0) } == 0 {
                return Err(last_error());
            }
            Ok(())
        }
    }

    impl Drop for PipeHandle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &"hello".to_string()).expect("write");
        let mut cursor = std::io::Cursor::new(bytes);
        let value: String = read_frame(&mut cursor).expect("read");
        assert_eq!(value, "hello");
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
