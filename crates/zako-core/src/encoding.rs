//! File encoding / EOL detection and round-tripping.
//!
//! Internally every buffer is UTF-8. CRLF line endings become `\n`; bare CR
//! line endings are kept verbatim so classic-Mac files round-trip unchanged.
//! Reading detects UTF-8 (with or without BOM), UTF-16LE/BE (BOM) and falls
//! back to chardetng, which usually finds GBK for Chinese legacy files; a file
//! whose decoded text GBK cannot re-encode is promoted to GB18030. Saving
//! converts back to the original encoding, EOL style and BOM.

use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, OpenOptions};
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use encoding_rs::{Encoding, GB18030, GBK, UTF_8, UTF_16BE, UTF_16LE};

use crate::error::{CoreError, Result};

const BOM_UTF8: &[u8] = &[0xEF, 0xBB, 0xBF];
const BOM_UTF16LE: &[u8] = &[0xFF, 0xFE];
const BOM_UTF16BE: &[u8] = &[0xFE, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    Lf,
    CrLf,
    /// Bare CR line endings (classic Mac). The buffer keeps the CRs verbatim.
    Cr,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "lf",
            Eol::CrLf => "crlf",
            Eol::Cr => "cr",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "lf" | "unix" | "\n" => Some(Eol::Lf),
            "crlf" | "dos" | "\r\n" => Some(Eol::CrLf),
            "cr" | "mac" | "\r" => Some(Eol::Cr),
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
            return Some(Self { encoding: GBK, bom });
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
    /// The decoded text contains a NUL, so the file is not safely editable as
    /// text and its bytes must not be rewritten on a no-op save.
    pub binary: bool,
    /// Fingerprint of the original file bytes.
    pub fingerprint: u64,
}

const FINGERPRINT_CHUNK: usize = 64 * 1024;

pub(crate) fn fingerprint_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.write_u64(bytes.len() as u64);
    hasher.finish()
}

pub(crate) fn fingerprint_file(path: &Path) -> std::io::Result<u64> {
    let mut file = fs::File::open(path)?;
    let mut hasher = DefaultHasher::new();
    let mut buffer = [0u8; FINGERPRINT_CHUNK];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.write(&buffer[..read]);
        total += read as u64;
    }
    hasher.write_u64(total);
    Ok(hasher.finish())
}

pub fn read_file(path: &Path) -> Result<FileData> {
    read_file_with_limit(path, max_file_bytes())
}

fn read_file_with_limit(path: &Path, limit: u64) -> Result<FileData> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > limit {
        return Err(CoreError::FileTooLarge {
            path: path.to_path_buf(),
            size: file_size(metadata.len()),
            limit: file_size(limit),
        });
    }
    let bytes = fs::read(path)?;
    match decode(&bytes) {
        Ok(data) => Ok(data),
        Err(CoreError::Encoding(message)) => Err(CoreError::Encoding(format!(
            "{}: {message}",
            path.display()
        ))),
        Err(other) => Err(other),
    }
}

fn max_file_bytes() -> u64 {
    const DEFAULT_MB: u64 = 128;
    match std::env::var("ZAKO_MAX_FILE_MB") {
        Ok(value) => match value.trim().parse::<u64>() {
            Ok(0) => u64::MAX,
            Ok(mb) => mb.saturating_mul(1024 * 1024),
            Err(_) => DEFAULT_MB * 1024 * 1024,
        },
        Err(_) => DEFAULT_MB * 1024 * 1024,
    }
}

fn file_size(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes >= MB && bytes.is_multiple_of(MB) {
        format!("{} MB", bytes / MB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} bytes")
    }
}

/// Decode raw file bytes, converting CRLF newlines to `\n`.
///
/// Bare CRs are preserved: a classic-Mac file must round-trip unchanged, and a
/// stray CR inside an LF/CRLF file must not silently become another newline.
///
/// Invalid byte sequences are an error: opening the file with replacement
/// characters would let the next save silently rewrite the damaged bytes.
pub fn decode(bytes: &[u8]) -> Result<FileData> {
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
        const SAMPLE: usize = 64 * 1024;
        let mut detector = chardetng::EncodingDetector::new();
        detector.feed(&bytes[..bytes.len().min(SAMPLE)], true);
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
    let (decoded, had_errors) = encoding.encoding.decode_without_bom_handling(body);
    if had_errors {
        return Err(CoreError::Encoding(format!(
            "file contains byte sequences that are not valid {}",
            encoding.encoding.name()
        )));
    }
    let encoding = lossless_encoding(encoding, &decoded);
    let eol = detect_eol(&decoded);
    let binary = decoded.contains('\0');
    let text = normalise_newlines(&decoded);
    Ok(FileData {
        text,
        eol,
        encoding,
        binary,
        fingerprint: fingerprint_bytes(bytes),
    })
}

/// chardetng only reports GBK, but the GBK decoder accepts GB18030 four-byte
/// sequences that the GBK encoder cannot produce. A file whose text GBK cannot
/// re-encode must therefore be GB18030, and must be saved with its encoder.
fn lossless_encoding(encoding: TextEncoding, text: &str) -> TextEncoding {
    if encoding.encoding != GBK || !encoding.encoding.encode(text).2 {
        return encoding;
    }
    TextEncoding {
        encoding: GB18030,
        bom: encoding.bom,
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
    if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    }
}

pub fn detect_eol(text: &str) -> Eol {
    let crlf = text.matches("\r\n").count();
    let lone_cr = text.matches('\r').count().saturating_sub(crlf);
    let lone_lf = text.matches('\n').count().saturating_sub(crlf);
    if crlf > lone_lf && crlf >= lone_cr {
        Eol::CrLf
    } else if lone_cr > lone_lf {
        Eol::Cr
    } else {
        Eol::Lf
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Encode `text` and write it to `path`, returning the byte count written.
///
/// Returns an error instead of writing if the target encoding cannot represent
/// every character; `encoding_rs` would otherwise substitute character
/// references and corrupt the file on the next save.
///
/// The write goes through a temporary file in the same directory followed by a
/// rename, so a failure never leaves a truncated target behind. A file with
/// more than one hard link is rewritten in place instead, keeping every link on
/// the same inode. Symlinks are resolved first and the link is left in place,
/// and the original permissions are applied to the replacement before it takes
/// over.
pub fn write_file(path: &Path, text: &str, eol: Eol, encoding: TextEncoding) -> Result<usize> {
    write_file_hashed(path, text, eol, encoding).map(|(written, _)| written)
}

pub(crate) fn write_file_hashed(
    path: &Path,
    text: &str,
    eol: Eol,
    encoding: TextEncoding,
) -> Result<(usize, u64)> {
    let body = match eol {
        Eol::Lf => Cow::Borrowed(text),
        Eol::CrLf => Cow::Owned(text.replace('\n', "\r\n")),
        // Editing inserts `\n`, so a CR-only file needs them converted back to
        // bare CRs; the original CRs are already in the text.
        Eol::Cr => Cow::Owned(text.replace("\r\n", "\n").replace('\n', "\r")),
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
            let (encoded, _actual, had_errors) = encoding.encoding.encode(&body);
            if had_errors {
                return Err(CoreError::Encoding(format!(
                    "{} cannot represent every character; save as UTF-8",
                    encoding.encoding.name()
                )));
            }
            bytes.extend_from_slice(&encoded);
        }
    }
    let fingerprint = fingerprint_bytes(&bytes);
    write_atomic(path, &bytes)?;
    Ok((bytes.len(), fingerprint))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let target = resolve_write_target(path)?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let existing = match fs::metadata(&target) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(CoreError::Io(error)),
    };
    if existing
        .as_ref()
        .is_some_and(|metadata| metadata.is_file() && has_multiple_links(&target, metadata))
    {
        return write_in_place(&target, bytes).map_err(|error| io_context(&target, error));
    }
    let permissions = existing.map(|metadata| metadata.permissions());
    let temp = temp_path(parent);
    let result = write_temp(&temp, bytes)
        .and_then(|()| match permissions {
            Some(permissions) => fs::set_permissions(&temp, permissions),
            None => Ok(()),
        })
        .and_then(|()| replace_temp(&temp, &target));
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(io_context(&target, error));
    }
    Ok(())
}

fn temp_path(parent: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".zako-{}-{stamp}-{counter}.tmp",
        std::process::id()
    ))
}

fn io_context(path: &Path, error: std::io::Error) -> CoreError {
    CoreError::Io(std::io::Error::new(
        error.kind(),
        format!("{}: {error}", path.display()),
    ))
}

#[cfg(unix)]
fn has_multiple_links(_: &Path, metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(windows)]
fn has_multiple_links(path: &Path, _: &fs::Metadata) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut info = unsafe { std::mem::zeroed::<BY_HANDLE_FILE_INFORMATION>() };
    let succeeded = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    succeeded != 0 && info.nNumberOfLinks > 1
}

#[cfg(not(any(unix, windows)))]
fn has_multiple_links(_: &Path, _: &fs::Metadata) -> bool {
    false
}

/// Rewrite a multi-link file through its existing inode so every hard link
/// sees the new content. A same-directory backup restores the file if the
/// in-place write fails; if even the restore fails, the backup is kept.
fn write_in_place(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let backup = temp_path(parent);
    fs::copy(path, &backup)?;
    match rewrite_in_place(path, bytes) {
        Ok(()) => {
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(error) => {
            if fs::copy(&backup, path).is_ok() {
                let _ = fs::remove_file(&backup);
            }
            Err(error)
        }
    }
}

fn rewrite_in_place(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).truncate(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Write through a symlink instead of replacing the link itself.
fn resolve_write_target(path: &Path) -> Result<PathBuf> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(path.to_path_buf());
        }
        Err(error) => return Err(CoreError::Io(error)),
    };
    if !metadata.file_type().is_symlink() {
        return Ok(path.to_path_buf());
    }
    fs::canonicalize(path).map_err(CoreError::Io)
}

#[cfg(windows)]
fn replace_temp(temp: &Path, target: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};

    let target_wide = wide_path(target);
    let temp_wide = wide_path(temp);
    // ReplaceFile keeps the replaced file's ACLs and attributes. It needs an
    // existing target, so a brand-new file falls back to a plain rename.
    let replaced = unsafe {
        ReplaceFileW(
            target_wide.as_ptr(),
            temp_wide.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if replaced != 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if target.exists() {
        Err(error)
    } else {
        fs::rename(temp, target)
    }
}

/// `ReplaceFileW` does not add the extended-length prefix that the standard
/// library adds to its own file calls, so a long target would fail with a
/// misleading "path not found".
#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    let mut out = Vec::with_capacity(wide.len() + 8);
    if wide.starts_with(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16]) {
        out.extend_from_slice(&wide);
    } else if wide.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        out.extend("\\\\?\\UNC\\".encode_utf16());
        out.extend_from_slice(&wide[2..]);
    } else {
        out.extend("\\\\?\\".encode_utf16());
        out.extend_from_slice(&wide);
    }
    out.push(0);
    out
}

#[cfg(not(windows))]
fn replace_temp(temp: &Path, target: &Path) -> std::io::Result<()> {
    fs::rename(temp, target)
}

fn write_temp(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn utf8_roundtrip_preserves_crlf_choice() {
        let dir = crate::test_support::dir("encoding-utf8-crlf");
        let path = dir.join("a.txt");
        write_file(&path, "a\nb\n", Eol::CrLf, TextEncoding::utf8()).unwrap();
        let raw = fs::read(&path).unwrap();
        assert_eq!(raw, b"a\r\nb\r\n");
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "a\nb\n");
        assert_eq!(data.eol, Eol::CrLf);
    }

    #[test]
    fn utf8_bom_roundtrip() {
        let dir = crate::test_support::dir("encoding-utf8-bom");
        let path = dir.join("bom.txt");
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
        let dir = crate::test_support::dir("encoding-utf16le");
        let path = dir.join("u16.txt");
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
        let dir = crate::test_support::dir("encoding-gbk");
        let path = dir.join("gbk.txt");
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
    fn gb18030_four_byte_files_roundtrip() {
        let dir = crate::test_support::dir("encoding-gb18030");
        let path = dir.join("emoji.txt");
        let bytes = [0x94, 0x39, 0xfc, 0x36, 0xd6, 0xd0, 0xce, 0xc4, 0x0a];
        fs::write(&path, bytes).unwrap();

        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "😀中文\n");
        assert_eq!(data.encoding.encoding.name(), "gb18030");

        write_file(&path, &data.text, data.eol, data.encoding).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn cr_only_files_write_inserted_newlines_as_cr() {
        let dir = crate::test_support::dir("encoding-cr-edit");
        let path = dir.join("mac.txt");
        fs::write(&path, b"a\rb").unwrap();

        let data = read_file(&path).unwrap();
        assert_eq!(data.eol, Eol::Cr);
        let edited = format!("{}\n", data.text);
        write_file(&path, &edited, data.eol, data.encoding).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\rb\r");
    }

    #[test]
    fn nul_bytes_mark_a_file_binary() {
        assert!(decode(b"text\0more").unwrap().binary);
        assert!(!decode(b"plain text").unwrap().binary);

        let mut utf16 = BOM_UTF16LE.to_vec();
        utf16.extend_from_slice(&encode_utf16("hi", true));
        let data = decode(&utf16).unwrap();
        assert_eq!(data.text, "hi");
        assert!(!data.binary);
    }

    #[test]
    fn hard_links_keep_seeing_the_new_content() {
        let dir = crate::test_support::dir("encoding-hardlink");
        let first = dir.join("a.txt");
        let link = dir.join("b.txt");
        fs::write(&first, "before\n").unwrap();
        fs::hard_link(&first, &link).unwrap();

        write_file(&first, "before\n!\n", Eol::Lf, TextEncoding::utf8()).unwrap();

        assert_eq!(fs::read_to_string(&first).unwrap(), "before\n!\n");
        assert_eq!(fs::read_to_string(&link).unwrap(), "before\n!\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(fs::metadata(&first).unwrap().nlink(), 2);
        }
    }

    #[test]
    fn eol_dominance() {
        assert_eq!(detect_eol("a\r\nb\r\nc\n"), Eol::CrLf);
        assert_eq!(detect_eol("a\nb\nc"), Eol::Lf);
        assert_eq!(detect_eol("no newline"), Eol::Lf);
        assert_eq!(detect_eol("a\rb\rc"), Eol::Cr);
    }

    #[test]
    fn bare_cr_files_roundtrip_verbatim() {
        let dir = crate::test_support::dir("encoding-cr");
        let path = dir.join("mac.txt");
        fs::write(&path, b"a\rb\rc").unwrap();
        let data = read_file(&path).unwrap();
        assert_eq!(data.text, "a\rb\rc");
        assert_eq!(data.eol, Eol::Cr);
        assert_eq!(Eol::from_name("mac"), Some(Eol::Cr));
        assert_eq!(Eol::Cr.as_str(), "cr");
        write_file(&path, &data.text, data.eol, data.encoding).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\rb\rc");
    }

    #[test]
    fn crlf_is_normalised_but_lone_cr_survives() {
        assert_eq!(normalise_newlines("a\r\nb\rc"), "a\nb\rc");
    }

    #[test]
    fn invalid_utf16_is_an_error() {
        let bytes = [0xFF, 0xFE, 0x00, 0xD8];
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn unrepresentable_characters_do_not_write() {
        let dir = crate::test_support::dir("encoding-lossy");
        let path = dir.join("emoji-gbk.txt");
        let encoding = TextEncoding {
            encoding: GBK,
            bom: false,
        };
        assert!(write_file(&path, "😀\n", Eol::Lf, encoding).is_err());
        assert!(!path.exists(), "a failed encode must not create the file");
    }

    #[test]
    fn failed_atomic_write_keeps_target_and_removes_temp() {
        let dir = crate::test_support::dir("encoding-atomic-fail");
        let target = dir.join("target-dir");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.txt"), "keep").unwrap();

        assert!(write_file(&target, "bad", Eol::Lf, TextEncoding::utf8()).is_err());
        assert!(target.is_dir(), "the target must be untouched");
        assert_eq!(fs::read_to_string(target.join("keep.txt")).unwrap(), "keep");
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".zako-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temporary files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = crate::test_support::dir("encoding-atomic-replace");
        let path = dir.join("doc.txt");
        fs::write(&path, "old contents").unwrap();
        write_file(&path, "new", Eol::Lf, TextEncoding::utf8()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .any(|entry| entry.file_name().to_string_lossy().contains(".zako-"));
        assert!(!leftovers, "temporary file left after a successful write");
    }

    #[cfg(unix)]
    #[test]
    fn save_through_a_symlink_keeps_the_link_and_mode() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = crate::test_support::dir("encoding-symlink");
        let real = dir.join("real.scm");
        fs::write(&real, "old\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
        let link = dir.join("link.scm");
        symlink("real.scm", &link).unwrap();

        write_file(&link, "new\n", Eol::Lf, TextEncoding::utf8()).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link must survive the save"
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "new\n");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[cfg(windows)]
    #[test]
    fn save_through_a_symlink_keeps_the_link() {
        use std::os::windows::fs::symlink_file;

        let dir = crate::test_support::dir("encoding-symlink");
        let real = dir.join("real.scm");
        fs::write(&real, "old\n").unwrap();
        let link = dir.join("link.scm");
        if symlink_file(&real, &link).is_err() {
            return;
        }

        write_file(&link, "new\n", Eol::Lf, TextEncoding::utf8()).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link must survive the save"
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "new\n");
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

    #[test]
    fn refuses_files_over_the_limit() {
        let dir = crate::test_support::dir("encoding-limit");
        let path = dir.join("big.txt");
        fs::write(&path, b"hello").unwrap();

        let message = read_file_with_limit(&path, 4).unwrap_err().to_string();
        assert!(message.contains("refusing to open"), "{message}");
        assert!(message.contains("5 bytes"), "{message}");
        assert!(message.contains("4 bytes"), "{message}");
        assert!(message.contains("ZAKO_MAX_FILE_MB"), "{message}");

        assert!(read_file_with_limit(&path, 5).is_ok());
    }
}
