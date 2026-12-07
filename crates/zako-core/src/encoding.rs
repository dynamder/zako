//! File encoding / EOL detection and round-tripping.
//!
//! Internally every buffer is UTF-8 with `\n`. Reading detects UTF-8 (with or
//! without BOM), UTF-16LE/BE (BOM) and falls back to chardetng, which usually
//! finds GBK for Chinese legacy files. Saving converts back to the original
//! encoding, EOL style and BOM.

use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::Path;

use encoding_rs::{Encoding, GBK, UTF_16BE, UTF_16LE, UTF_8};

const BOM_UTF8: &[u8] = &[0xEF, 0xBB, 0xBF];
const BOM_UTF16LE: &[u8] = &[0xFF, 0xFE];
const BOM_UTF16BE: &[u8] = &[0xFE, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    Lf,
    CrLf,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "lf",
            Eol::CrLf => "crlf",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "lf" | "unix" | "\n" => Some(Eol::Lf),
            "crlf" | "dos" | "\r\n" => Some(Eol::CrLf),
            _ => None,
        }
    }
}

/// The encoding actually used on disk plus whether a BOM was present.
#[derive(Clone, Copy, Debug)]
pub struct TextEncoding {
    pub encoding: &'static Encoding,
    pub bom: bool,
}

impl PartialEq for TextEncoding {
    fn eq(&self, other: &Self) -> bool {
        self.encoding.name() == other.encoding.name() && self.bom == other.bom
    }
}

impl Eq for TextEncoding {}

impl TextEncoding {
    pub fn utf8() -> Self {
        Self {
            encoding: UTF_8,
            bom: false,
        }
    }

    pub fn label(&self) -> &'static str {
        self.encoding.name()
    }

    pub fn from_label(label: &str) -> Option<Self> {
        let mut normalised = label.trim().to_ascii_lowercase();
        let mut bom = false;
        if let Some(stripped) = normalised.strip_suffix("-bom") {
            bom = true;
            normalised = stripped.to_string();
        }
        if normalised == "gbk" {
            return Some(Self {
                encoding: GBK,
                bom,
            });
        }
        if normalised == "utf-16le" || normalised == "utf16le" {
            return Some(Self {
                encoding: UTF_16LE,
                bom,
            });
        }
        if normalised == "utf-16be" || normalised == "utf16be" {
            return Some(Self {
                encoding: UTF_16BE,
                bom,
            });
        }
        let label_bytes = normalised.as_bytes();
        Encoding::for_label(label_bytes).map(|encoding| Self { encoding, bom })
    }
}

#[derive(Debug)]
pub struct FileData {
    pub text: String,
    pub eol: Eol,
    pub encoding: TextEncoding,
}

pub fn read_file(path: &Path) -> io::Result<FileData> {
    let bytes = fs::read(path)?;
    Ok(decode(&bytes))
}

/// Decode raw file bytes, normalising newlines to `\n`.
pub fn decode(bytes: &[u8]) -> FileData {
    let (encoding, bom_len) = if bytes.starts_with(BOM_UTF8) {
        (
            TextEncoding {
                encoding: UTF_8,
                bom: true,
            },
            BOM_UTF8.len(),
        )
    } else if bytes.starts_with(BOM_UTF16LE) {
        (
            TextEncoding {
                encoding: UTF_16LE,
                bom: true,
            },
            BOM_UTF16LE.len(),
        )
    } else if bytes.starts_with(BOM_UTF16BE) {
        (
            TextEncoding {
                encoding: UTF_16BE,
                bom: true,
            },
            BOM_UTF16BE.len(),
        )
    } else if std::str::from_utf8(bytes).is_ok() {
        (TextEncoding::utf8(), 0)
    } else {
        let mut detector = chardetng::EncodingDetector::new();
        detector.feed(bytes, true);
        let encoding = detector.guess(None, true);
        (
            TextEncoding {
                encoding,
                bom: false,
            },
            0,
        )
    };

    let body = &bytes[bom_len..];
    let (decoded, _had_errors) = encoding.encoding.decode_without_bom_handling(body);
    let eol = detect_eol(&decoded);
    let text = normalise_newlines(&decoded);
    FileData {
        text,
        eol,
        encoding,
    }
}

fn encode_utf16(text: &str, little_endian: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        let bytes = if little_endian {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        };
        out.extend_from_slice(&bytes);
    }
    out
}

pub fn normalise_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn detect_eol(text: &str) -> Eol {
    let crlf = text.matches("\r\n").count();
    let total_lf = text.matches('\n').count();
    let lone_lf = total_lf.saturating_sub(crlf);
    if crlf > lone_lf { Eol::CrLf } else { Eol::Lf }
}

/// Encode `text` and write it to `path`, returning the byte count written.
pub fn write_file(
    path: &Path,
    text: &str,
    eol: Eol,
    encoding: TextEncoding,
) -> io::Result<usize> {
    let body = match eol {
        Eol::Lf => Cow::Borrowed(text),
        Eol::CrLf => Cow::Owned(text.replace('\n', "\r\n")),
    };
    let mut bytes = Vec::with_capacity(body.len() * 2 + 3);
    if encoding.bom {
        match encoding.encoding.name() {
            "UTF-8" => bytes.extend_from_slice(BOM_UTF8),
            "UTF-16LE" => bytes.extend_from_slice(BOM_UTF16LE),
            "UTF-16BE" => bytes.extend_from_slice(BOM_UTF16BE),
            _ => {}
        }
    }
    match encoding.encoding.name() {
        // encoding_rs can decode UTF-16 but its `encode` only produces
        // legacy single-byte / UTF-8 output, so UTF-16 is done by hand.
        "UTF-16LE" => bytes.extend_from_slice(&encode_utf16(&body, true)),
        "UTF-16BE" => bytes.extend_from_slice(&encode_utf16(&body, false)),
        _ => {
            let (encoded, _actual, _had_errors) = encoding.encoding.encode(&body);
            bytes.extend_from_slice(&encoded);
        }
    }
    fs::write(path, &bytes)?;
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn utf8_roundtrip_preserves_crlf_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        write_file(&path, "a\nb\n", Eol::CrLf, TextEncoding::utf8()).unwrap();
        let raw = fs::read(&path).unwrap();
        assert_eq!(raw, b"a\r\nb\r\n");
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "a\nb\n");
        assert_eq!(data.eol, Eol::CrLf);
    }

    #[test]
    fn utf8_bom_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bom.txt");
        let encoding = TextEncoding {
            encoding: UTF_8,
            bom: true,
        };
        write_file(&path, "hi\n", Eol::Lf, encoding).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(BOM_UTF8));
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "hi\n");
        assert!(data.encoding.bom);
    }

    #[test]
    fn utf16le_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("u16.txt");
        let encoding = TextEncoding {
            encoding: UTF_16LE,
            bom: true,
        };
        write_file(&path, "你好\n", Eol::Lf, encoding).unwrap();
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "你好\n");
        assert_eq!(data.encoding.encoding.name(), "UTF-16LE");
    }

    #[test]
    fn gbk_detected_and_roundtripped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gbk.txt");
        let (bytes, _, _) = GBK.encode("中文测试\n");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(&bytes).unwrap();
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "中文测试\n");
        assert_eq!(data.encoding.encoding.name(), "GBK");
        write_file(&path, &data.text, Eol::Lf, data.encoding).unwrap();
        assert_eq!(read_file(&path).unwrap().text, "中文测试\n");
    }

    #[test]
    fn eol_dominance() {
        assert_eq!(detect_eol("a\r\nb\r\nc\n"), Eol::CrLf);
        assert_eq!(detect_eol("a\nb\nc"), Eol::Lf);
        assert_eq!(detect_eol("no newline"), Eol::Lf);
    }

    #[test]
    fn encoding_labels() {
        assert!(TextEncoding::from_label("utf-8").is_some());
        assert!(TextEncoding::from_label("utf-8-bom").unwrap().bom);
        assert_eq!(
            TextEncoding::from_label("gb18030").unwrap().encoding.name(),
            "gb18030"
        );
    }
}
