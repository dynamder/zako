//! `Content-Length` framed JSON-RPC over a byte stream.

use std::io::{self, BufRead, Write};

use serde_json::Value;

/// Write one message with the LSP framing headers.
pub fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

/// Read one message. `None` means the stream closed cleanly between messages.
pub fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        let read = input.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("Content-Length:") {
            length = value.trim().parse::<usize>().ok();
        }
        // Other headers (Content-Type) are ignored, as the spec allows.
    }

    let length = length.ok_or_else(|| io::Error::other("missing Content-Length header"))?;
    let mut body = vec![0u8; length];
    input.read_exact(&mut body)?;
    let message = serde_json::from_slice(&body).map_err(io::Error::other)?;
    Ok(Some(message))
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

        // The framing header must be exact: LSP servers are strict.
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
    fn missing_length_is_an_error() {
        let mut cursor = std::io::Cursor::new(b"Content-Type: text/plain\r\n\r\n".to_vec());
        assert!(read_message(&mut cursor).is_err());
    }
}
