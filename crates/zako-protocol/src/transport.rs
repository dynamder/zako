//! Blocking local transport: Unix domain socket or Windows named pipe.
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
mod platform {
    use std::fs;
    use std::io;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};

    pub struct Listener {
        inner: UnixListener,
        path: PathBuf,
    }

    pub struct Connection {
        inner: UnixStream,
    }

    impl Listener {
        pub fn bind(path: &str) -> io::Result<Self> {
            let path = PathBuf::from(path);
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let inner = UnixListener::bind(&path)?;
            Ok(Self { inner, path })
        }

        pub fn accept(&self) -> io::Result<Connection> {
            let (inner, _) = self.inner.accept()?;
            Ok(Connection { inner })
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    pub fn connect(path: &str) -> io::Result<Connection> {
        Ok(Connection {
            inner: UnixStream::connect(Path::new(path))?,
        })
    }

    impl Connection {
        pub fn try_clone(&self) -> io::Result<Self> {
            Ok(Self {
                inner: self.inner.try_clone()?,
            })
        }
    }

    impl std::io::Read for Connection {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl std::io::Write for Connection {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.inner.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED,
        ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    fn wide(value: &str) -> Vec<u16> {
        OsStr::new(value).encode_wide().chain(Some(0)).collect()
    }

    fn last_error() -> io::Error {
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }

    pub struct Listener {
        name: Vec<u16>,
    }

    pub struct Connection {
        handle: HANDLE,
    }

    unsafe impl Send for Connection {}

    impl Listener {
        pub fn bind(name: &str) -> io::Result<Self> {
            Ok(Self { name: wide(name) })
        }

        pub fn accept(&self) -> io::Result<Connection> {
            let handle = unsafe {
                CreateNamedPipeW(
                    self.name.as_ptr(),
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
            Ok(Connection { handle })
        }
    }

    pub fn connect(name: &str) -> io::Result<Connection> {
        let name = wide(name);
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
                return Ok(Connection { handle });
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

    impl Connection {
        pub fn try_clone(&self) -> io::Result<Self> {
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
            Ok(Self { handle: duplicate })
        }
    }

    impl Drop for Connection {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }

    impl std::io::Read for Connection {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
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
    }

    impl std::io::Write for Connection {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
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

        fn flush(&mut self) -> io::Result<()> {
            if unsafe { FlushFileBuffers(self.handle) } == 0 {
                return Err(last_error());
            }
            Ok(())
        }
    }
}

pub use platform::{Connection, Listener, connect};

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
}
