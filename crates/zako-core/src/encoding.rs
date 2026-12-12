//! File encoding / EOL detection and round-tripping.
//!
//! Internally every buffer is UTF-8. CRLF line endings become `\n`; bare CR
//! line endings are kept verbatim so classic-Mac files round-trip unchanged.
//! Reading detects UTF-8 (with or without BOM), UTF-16LE/BE (BOM) and falls
//! back to chardetng, which usually finds GBK for Chinese legacy files. Saving
//! converts back to the original encoding, EOL style and BOM.

use std::borrow::Cow;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use encoding_rs::{Encoding, GBK, UTF_8, UTF_16BE, UTF_16LE};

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
    let eol = detect_eol(&decoded);
    let text = normalise_newlines(&decoded);
    Ok(FileData {
        text,
        eol,
        encoding,
    })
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
/// rename, so a failure never leaves a truncated target behind. Symlinks are
/// resolved first and the link is left in place, and the original permissions
/// are applied to the replacement before it takes over.
pub fn write_file(path: &Path, text: &str, eol: Eol, encoding: TextEncoding) -> Result<usize> {
    let body = match eol {
        Eol::Lf => Cow::Borrowed(text),
        Eol::CrLf => Cow::Owned(text.replace('\n', "\r\n")),
        // The buffer text already holds the bare CRs; rewriting them would
        // corrupt the file.
        Eol::Cr => Cow::Borrowed(text),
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
    write_atomic(path, &bytes)?;
    Ok(bytes.len())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let target = resolve_write_target(path)?;
    let name = target.file_name().ok_or_else(|| {
        CoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("cannot write to {}: not a file path", target.display()),
        ))
    })?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let permissions = match fs::metadata(&target) {
        Ok(metadata) => Some(metadata.permissions()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(CoreError::Io(error)),
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{}.zako-{}-{stamp}-{counter}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let result = write_temp(&temp, bytes)
        .and_then(|()| match permissions {
            Some(permissions) => fs::set_permissions(&temp, permissions),
            None => Ok(()),
        })
        .and_then(|()| replace_temp(&temp, &target));
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(CoreError::Io(error));
    }
    Ok(())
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
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};

    let wide = |path: &Path| -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let target_wide = wide(target);
    let temp_wide = wide(temp);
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
