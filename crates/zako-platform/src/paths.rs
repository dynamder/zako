use std::env;
use std::io;
use std::path::PathBuf;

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

/// Development checkout core directory, if it exists.
pub fn core_dev_dir() -> Option<PathBuf> {
    if let Some(value) = env::var_os("ZAKO_CORE_DIR") {
        return Some(PathBuf::from(value));
    }
    let local = env::current_dir().ok()?.join("lisp").join("core");
    if local.is_dir() {
        Some(local)
    } else {
        None
    }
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
