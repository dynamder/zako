//! `Content-Length` framed JSON-RPC over a byte stream.

use std::fmt;
use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

/// Upper bound on one JSON-RPC body, matching the daemon transport's frame cap.
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;
/// Upper bound on one header line, including its terminator.
pub const MAX_HEADER_LINE: usize = 8 * 1024;

/// A framing error is fatal; a malformed body is not, because the frame has
/// already been consumed and the stream stays in sync.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Malformed(serde_json::Error),
}

impl fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Malformed(error) => write!(formatter, "malformed JSON body: {error}"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Malformed(error) => Some(error),
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Serialize one message with its LSP framing headers.
pub fn encode_message(message: &Value) -> io::Result<Vec<u8>> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    let mut framed = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    framed.extend_from_slice(&body);
    Ok(framed)
}

/// Write one message with the LSP framing headers.
pub fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    out.write_all(&encode_message(message)?)?;
    out.flush()
}

/// Read one message. `None` means the stream closed cleanly between messages.
pub fn read_message(input: &mut impl BufRead) -> Result<Option<Value>, ReadError> {
    let mut length = None;
    loop {
        let mut line = Vec::new();
        let Some(read) = read_header_line(input, &mut line)? else {
            return Ok(None);
        };
        if read == 0 {
            return Ok(None);
        }
        let header = std::str::from_utf8(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let value = value.trim();
            let parsed = value.parse::<usize>().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Content-Length `{value}`"),
                )
            })?;
            if parsed > MAX_MESSAGE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Content-Length {parsed} exceeds the {MAX_MESSAGE} byte limit"),
                )
                .into());
            }
            length = Some(parsed);
        }
        // Other headers (Content-Type) are ignored, as the spec allows.
    }

    let length = length.ok_or_else(|| io::Error::other("missing Content-Length header"))?;
    let mut body = vec![0u8; length];
    input.read_exact(&mut body)?;
    let message = serde_json::from_slice(&body).map_err(ReadError::Malformed)?;
    Ok(Some(message))
}

/// Read one header line without letting an unterminated line grow unbounded.
fn read_header_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<usize>> {
    let read = input
        .by_ref()
        .take((MAX_HEADER_LINE + 1) as u64)
        .read_until(b'\n', line)?;
    if read > MAX_HEADER_LINE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("LSP header line exceeds the {MAX_HEADER_LINE} byte limit"),
        ));
    }
    Ok(Some(read))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_a_message() {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"});
        let mut buffer = Vec::new();
        write_message(&mut buffer, &message).unwrap();

        let text = String::from_utf8_lossy(&buffer);
        let body_len = serde_json::to_vec(&message).unwrap().len();
        assert!(text.starts_with(&format!("Content-Length: {body_len}\r\n\r\n")));

        let mut cursor = std::io::Cursor::new(buffer);
        let parsed = read_message(&mut cursor).unwrap().expect("message");
        assert_eq!(parsed, message);
    }

    #[test]
    fn reads_two_messages_back_to_back() {
        let mut buffer = Vec::new();
        write_message(&mut buffer, &json!({"id": 1})).unwrap();
        write_message(&mut buffer, &json!({"id": 2})).unwrap();

        let mut cursor = std::io::Cursor::new(buffer);
        assert_eq!(read_message(&mut cursor).unwrap(), Some(json!({"id": 1})));
        assert_eq!(read_message(&mut cursor).unwrap(), Some(json!({"id": 2})));
        assert_eq!(read_message(&mut cursor).unwrap(), None);
    }

    #[test]
    fn tolerates_extra_headers_and_lf_only_separators() {
        let body = br#"{"jsonrpc":"2.0","method":"x"}"#;
        let raw = format!(
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut data = raw.into_bytes();
        data.extend_from_slice(body);

        let mut cursor = std::io::Cursor::new(data);
        let parsed = read_message(&mut cursor).unwrap().expect("message");
        assert_eq!(parsed["method"], "x");
    }

    #[test]
    fn matches_the_length_header_case_insensitively() {
        let body = br#"{"jsonrpc":"2.0","method":"x"}"#;
        let raw = format!("content-length : {}\r\n\r\n", body.len());
        let mut data = raw.into_bytes();
        data.extend_from_slice(body);

        let mut cursor = std::io::Cursor::new(data);
        let parsed = read_message(&mut cursor).unwrap().expect("message");
        assert_eq!(parsed["method"], "x");
    }

    #[test]
    fn missing_length_is_an_error() {
        let mut cursor = std::io::Cursor::new(b"Content-Type: text/plain\r\n\r\n".to_vec());
        assert!(read_message(&mut cursor).is_err());
    }

    #[test]
    fn rejects_an_oversized_content_length_before_allocating() {
        let mut cursor = std::io::Cursor::new(
            format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1).into_bytes(),
        );
        assert!(matches!(
            read_message(&mut cursor),
            Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::InvalidData
        ));
    }

    #[test]
    fn rejects_an_oversized_header_line() {
        let mut data = vec![b'a'; MAX_HEADER_LINE + 1];
        data.push(b'\n');
        let mut cursor = std::io::Cursor::new(data);
        assert!(matches!(
            read_message(&mut cursor),
            Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::InvalidData
        ));
    }

    #[test]
    fn reports_a_malformed_body_after_consuming_its_frame() {
        let mut data = b"Content-Length: 5\r\n\r\n{bad}".to_vec();
        write_message(&mut data, &json!({"id": 1})).unwrap();
        let mut cursor = std::io::Cursor::new(data);

        assert!(matches!(
            read_message(&mut cursor),
            Err(ReadError::Malformed(_))
        ));
        assert_eq!(read_message(&mut cursor).unwrap(), Some(json!({"id": 1})));
    }
}
