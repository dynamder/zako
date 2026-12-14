//! Regression tests for file encoding issues (#28, #35, #36, #40, #66).

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::fs;
use std::path::PathBuf;

use issues_support::{root, run_script};

const FIXTURES: &str = "target/issues-files";

fn fixture_dir() -> PathBuf {
    let dir = root().join(FIXTURES);
    fs::create_dir_all(&dir).expect("create issues fixture dir");
    dir
}

fn write_fixture(name: &str, bytes: &[u8]) {
    let path = fixture_dir().join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture parent");
    }
    fs::write(&path, bytes).expect("write fixture");
}

fn read_fixture(name: &str) -> Vec<u8> {
    fs::read(fixture_dir().join(name)).expect("read saved fixture")
}

#[test]
fn issue_28_gb18030_four_byte_save() {
    let bytes = [0x94, 0x39, 0xfc, 0x36, 0xd6, 0xd0, 0xce, 0xc4, 0x0a];
    write_fixture("28-gb18030.txt", &bytes);
    run_script("lisp/tests/issues/28-gb18030-four-byte-save.scm");
    assert_eq!(
        read_fixture("28-gb18030.txt"),
        bytes,
        "a GB18030 file with a four-byte character must save unchanged"
    );
}

#[test]
fn issue_35_unmodified_save_keeps_bytes() {
    let binary = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x01, 0x02, 0x0d, 0x0a, 0x03, 0x00,
        0xff,
    ];
    let mixed = b"a\r\nb\r\nc\nd";
    write_fixture("35-binary.bin", &binary);
    write_fixture("35-mixed-eol.txt", mixed);

    run_script("lisp/tests/issues/35-unmodified-save-keeps-bytes.scm");

    assert_eq!(
        read_fixture("35-binary.bin"),
        binary,
        "saving an unmodified binary file must leave its bytes identical"
    );
    assert_eq!(
        read_fixture("35-mixed-eol.txt").as_slice(),
        mixed.as_slice(),
        "saving an unmodified mixed-EOL file must leave its bytes identical"
    );
}

#[cfg(windows)]
#[test]
fn issue_36_long_path_saves() {
    use std::path::Path;

    use issues_support::{run_command, script_command};

    let plain_root = root()
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let mut relative = PathBuf::from(FIXTURES).join("36-long");
    while plain_root.chars().count()
        + 1
        + relative
            .join("abcdefgh.txt")
            .to_string_lossy()
            .chars()
            .count()
        < 230
    {
        relative.push("0123456789abcdef");
    }
    let deep_root = root().join(&relative);
    let _ = fs::remove_dir_all(&deep_root);
    fs::create_dir_all(&deep_root).expect("create deep fixture dir");
    let file = deep_root.join("abcdefgh.txt");
    fs::write(&file, "before").expect("write long-path fixture");
    let zako_path = Path::new(&plain_root).join(&relative).join("abcdefgh.txt");
    let length = zako_path.to_string_lossy().chars().count();
    assert!(
        length > 220,
        "the fixture path must be long, got {length} characters"
    );

    let mut command = script_command("lisp/tests/issues/36-long-path-save.scm");
    command.env("ZAKO_ISSUE_36_PATH", &zako_path);
    let output = run_command(command, "issue-36-long-path");
    assert!(
        output.status.success(),
        "a {length}-character path must save:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(&file).expect("read saved long-path file"),
        "before!",
        "a {length}-character path must save successfully"
    );
}

#[test]
fn issue_40_cr_only_edit_keeps_cr() {
    write_fixture("40-cr-only.txt", b"a\rb");
    run_script("lisp/tests/issues/40-cr-only-edit-keeps-cr.scm");
    assert_eq!(
        read_fixture("40-cr-only.txt").as_slice(),
        b"a\rb\r",
        "editing a CR-only file must save CR line endings only"
    );
}

#[test]
fn issue_66_save_keeps_hard_link() {
    let first = fixture_dir().join("66-hardlink-a.txt");
    let link = fixture_dir().join("66-hardlink-b.txt");
    let _ = fs::remove_file(&link);
    let _ = fs::remove_file(&first);
    fs::write(&first, "before\n").expect("write hard-link fixture");
    fs::hard_link(&first, &link).expect("create hard link");

    run_script("lisp/tests/issues/66-save-keeps-hard-link.scm");

    assert_eq!(
        fs::read_to_string(&first).expect("read saved file"),
        "before\n!"
    );
    assert_eq!(
        fs::read_to_string(&link).expect("read hard link"),
        "before\n!",
        "the other hard link must see the saved content"
    );
}
