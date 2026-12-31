//! Cross-platform child-process spawning and termination helpers.

use std::io;
use std::process::{Child, Command};

/// Put a child in its own process group so [`kill_tree`] can terminate the
/// whole tree it starts.
pub fn configure(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = command;
    }
}

/// Terminate a child and the descendants it started.
pub fn kill_tree(child: &mut Child) -> io::Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: kill is async-signal-safe and the pid/pgid pair comes from
        // the live child configured with `process_group(0)`.
        let result = unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(error)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Stdio;

        let pid = child.id().to_string();
        let killed = Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if killed { Ok(()) } else { child.kill() }
    }
    #[cfg(not(any(unix, windows)))]
    {
        child.kill()
    }
}
