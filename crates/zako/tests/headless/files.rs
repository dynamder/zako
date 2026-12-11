use crate::harness::zako;
use crate::support::root;

fn write_encoding_fixtures() {
    std::fs::write(root().join("target/encoding-crlf.txt"), b"one\r\ntwo\r\n")
        .expect("write crlf fixture");
    std::fs::write(
        root().join("target/encoding-gbk.txt"),
        [0xD6, 0xD0, 0xCE, 0xC4, b'\n'],
    )
    .expect("write gbk fixture");
    std::fs::write(
        root().join("target/encoding-utf16.txt"),
        [0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x0A, 0x00],
    )
    .expect("write utf16 fixture");
}

fn run_encoding_roundtrip() {
    write_encoding_fixtures();
    let output = zako()
        .args([
            "--load",
            "lisp/tests/integration/harness.scm",
            "--load",
            "lisp/tests/integration/files/encoding-roundtrip.scm",
        ])
        .output()
        .expect("run encoding script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn encoding_roundtrips_keep_bytes() {
    run_encoding_roundtrip();
    assert_eq!(
        std::fs::read(root().join("target/encoding-crlf.txt")).expect("read saved file"),
        b"one!\r\ntwo\r\n"
    );
    assert_eq!(
        std::fs::read(root().join("target/encoding-gbk.txt")).expect("read saved file"),
        [0xD6, 0xD0, 0xCE, 0xC4, b'!', b'\n']
    );
    assert_eq!(
        std::fs::read(root().join("target/encoding-utf16.txt")).expect("read saved file"),
        [0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x21, 0x00, 0x0A, 0x00]
    );
    for file in [
        "target/encoding-crlf.txt",
        "target/encoding-gbk.txt",
        "target/encoding-utf16.txt",
    ] {
        let _ = std::fs::remove_file(root().join(file));
    }
}
