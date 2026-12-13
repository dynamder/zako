//! Regression tests for file state that Scheme cannot observe directly.

use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};

use zako_core::Buffer;
use zako_core::CoreError;

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("target/issues-files");
    fs::create_dir_all(&dir).expect("create issues fixture dir");
    dir.join(name)
}

#[test]
fn issue_65_stale_detection_sees_same_size_mtime_preserved_rewrite() {
    let path = fixture("65-same-size-stale.txt");
    fs::write(&path, "original\n").expect("write fixture");
    let recorded = fs::metadata(&path)
        .expect("fixture metadata")
        .modified()
        .expect("fixture mtime");

    let buffer = Buffer::open(&path).expect("open fixture");

    let external = "EXTERNAL\n";
    fs::write(&path, external).expect("rewrite externally");
    OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open for timestamps")
        .set_times(FileTimes::new().set_modified(recorded))
        .expect("restore the recorded mtime");
    assert_eq!(
        fs::metadata(&path).expect("metadata").len(),
        external.len() as u64,
        "the external rewrite must keep the file size"
    );
    assert_eq!(
        fs::metadata(&path)
            .expect("metadata")
            .modified()
            .expect("restored mtime"),
        recorded,
        "the fixture must keep the recorded mtime so only the content differs"
    );

    assert!(
        buffer.is_stale().expect("stale check"),
        "a same-size rewrite with the mtime restored must be stale"
    );

    let mut buffer = buffer;
    assert!(
        matches!(buffer.save(), Err(CoreError::StaleFile(_))),
        "save must refuse to overwrite the external content"
    );
    assert_eq!(
        fs::read_to_string(&path).expect("read file"),
        external,
        "the external content must survive the refused save"
    );
}
