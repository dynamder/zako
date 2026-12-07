//! Clipboard access. Windows uses PowerShell (slow but dependency-free);
//! anywhere else returns an error until a real backend is added.

use std::io;
use std::process::Command;

pub fn get_clipboard() -> io::Result<String> {
    if cfg!(windows) {
        let output = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-Clipboard -Raw",
            ])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("Get-Clipboard failed"));
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "clipboard backend not implemented for this platform",
        ))
    }
}

pub fn set_clipboard(text: &str) -> io::Result<()> {
    if cfg!(windows) {
        let mut child = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Set-Clipboard -Value $input",
            ])
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        if let Some(stdin) = child.stdin.as_mut() {
            use std::io::Write;
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other("Set-Clipboard failed"))
        }
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "clipboard backend not implemented for this platform",
        ))
    }
}
