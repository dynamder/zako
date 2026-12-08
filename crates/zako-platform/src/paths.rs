use std::env;
use std::io;
use std::path::{Path, PathBuf};

fn home_dir() -> PathBuf {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Per-user writable data directory.
pub fn data_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("zako");
        }
    }
    if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("zako");
    }
    home_dir().join(".local").join("share").join("zako")
}

pub fn config_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("zako");
        }
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("zako");
    }
    home_dir().join(".config").join("zako")
}

pub fn steel_home() -> PathBuf {
    if let Some(value) = env::var_os("ZAKO_STEEL_HOME") {
        return PathBuf::from(value);
    }
    data_dir().join("steel")
}

pub fn init_file() -> PathBuf {
    config_dir().join("init.scm")
}

/// Directory holding the Scheme core (`init.scm` plus its modules).
///
/// The core always comes from disk; there is no embedded copy. Search order:
/// `ZAKO_CORE_DIR`, the checkout under the current directory, then `lisp/core`
/// beside the executable and at each parent (which covers both `target/debug`
/// and a packaged install that ships `lisp/` next to the binary).
pub fn core_dir() -> Option<PathBuf> {
    if let Some(value) = env::var_os("ZAKO_CORE_DIR") {
        return Some(PathBuf::from(value));
    }
    if let Ok(cwd) = env::current_dir() {
        let local = cwd.join("lisp").join("core");
        if is_core(&local) {
            return Some(local);
        }
    }
    let mut dir = env::current_exe().ok()?.parent()?.to_path_buf();
    // Test binaries live several levels deep (target/debug/build/<crate>/<hash>/out).
    for _ in 0..8 {
        let candidate = dir.join("lisp").join("core");
        if is_core(&candidate) {
            return Some(candidate);
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

fn is_core(dir: &Path) -> bool {
    dir.join("init.scm").is_file()
}

/// Create the Steel package directory and point `STEEL_HOME` at it.
/// Must run before `Engine::new()` and before any Steel thread starts.
pub fn prepare_steel_home() -> io::Result<PathBuf> {
    let mut candidates = vec![steel_home()];
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("target").join("steel-home"));
        candidates.push(cwd.join(".zako").join("steel"));
    }
    let mut last_error = None;
    for home in candidates {
        match std::fs::create_dir_all(&home) {
            Ok(()) => {
                // SAFETY: called once from the owner thread before the engine exists.
                unsafe {
                    env::set_var("STEEL_HOME", &home);
                }
                return Ok(home);
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("no writable STEEL_HOME")))
}
