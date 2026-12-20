use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn home_dir() -> PathBuf {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Per-user writable data directory.
pub fn data_dir() -> PathBuf {
    if cfg!(windows)
        && let Some(local) = env::var_os("LOCALAPPDATA")
    {
        return PathBuf::from(local).join("zako");
    }
    if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("zako");
    }
    home_dir().join(".local").join("share").join("zako")
}

pub fn config_dir() -> PathBuf {
    if cfg!(windows)
        && let Some(appdata) = env::var_os("APPDATA")
    {
        return PathBuf::from(appdata).join("zako");
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("zako");
    }
    home_dir().join(".config").join("zako")
}

pub fn steel_home() -> PathBuf {
    steel_home_from(
        env::var_os("STEEL_HOME"),
        env::var_os("ZAKO_STEEL_HOME"),
        data_dir(),
    )
}

fn steel_home_from(steel: Option<OsString>, zako: Option<OsString>, data: PathBuf) -> PathBuf {
    if let Some(value) = steel.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Some(value) = zako.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    data.join("steel")
}

pub fn init_file() -> PathBuf {
    config_dir().join("init.scm")
}

/// The directory zako treats as the workspace root: `cwd` or its nearest
/// ancestor containing `.git` (which may be a file for worktrees and
/// submodules).
pub fn workspace_root(cwd: &Path) -> PathBuf {
    let mut dir = cwd;
    loop {
        if dir.join(".git").exists() {
            return dir.to_path_buf();
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => return cwd.to_path_buf(),
        }
    }
}

/// Default local endpoint for the session daemon.
///
/// Windows uses a per-user named pipe; Unix uses a socket in the per-user data
/// directory. The session id is not part of the name yet because v1 has one
/// session.
pub fn endpoint() -> String {
    if let Some(value) = env::var_os("ZAKO_ENDPOINT").filter(|value| !value.is_empty()) {
        return value.to_string_lossy().into_owned();
    }
    #[cfg(windows)]
    {
        let user = env::var("USERNAME")
            .or_else(|_| env::var("USER"))
            .unwrap_or_else(|_| "user".to_string());
        let user: String = user
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
            .collect();
        format!(r"\\.\pipe\zako-{user}")
    }
    #[cfg(unix)]
    {
        data_dir().join("zako.sock").to_string_lossy().into_owned()
    }
}

/// Create the endpoint's parent directory when it has one.
pub fn prepare_endpoint() -> io::Result<String> {
    let endpoint = endpoint();
    #[cfg(unix)]
    if let Some(parent) = Path::new(&endpoint).parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(endpoint)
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

/// Create and return a writable Steel package directory.
///
/// This does not mutate the environment. Call [`init_steel_home`] once from
/// the process entry point, before any thread can read `STEEL_HOME`.
pub fn prepare_steel_home() -> io::Result<PathBuf> {
    let mut candidates = vec![steel_home()];
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("target").join("steel-home"));
        candidates.push(cwd.join(".zako").join("steel"));
    }
    let mut last_error = None;
    for home in candidates {
        if home.as_os_str().is_empty() {
            continue;
        }
        match std::fs::create_dir_all(&home) {
            Ok(()) => return Ok(home),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("no writable STEEL_HOME")))
}

static PREPARED: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Create the Steel home and publish it as `STEEL_HOME` exactly once.
///
/// Must run before any thread that may call `getenv` (the Steel engine reads
/// `STEEL_HOME` lazily). The binary calls this from `main`; xtask passes
/// `STEEL_HOME` to child processes, so this function then only verifies it.
pub fn init_steel_home() -> io::Result<PathBuf> {
    let prepared = PREPARED.get_or_init(|| {
        let home = prepare_steel_home().map_err(|error| error.to_string())?;
        let current = env::var_os("STEEL_HOME").map(PathBuf::from);
        if current.as_deref() != Some(home.as_path()) {
            // SAFETY: the function contract requires the process to be
            // single-threaded here; the binary calls it from main before
            // spawning the owner/UI threads.
            unsafe {
                env::set_var("STEEL_HOME", &home);
            }
        }
        Ok(home)
    });
    match prepared {
        Ok(home) => Ok(home.clone()),
        Err(message) => Err(io::Error::other(message.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_home_vars_are_ignored() {
        let data = PathBuf::from("data");
        assert_eq!(
            steel_home_from(Some(OsString::new()), Some(OsString::new()), data.clone()),
            data.join("steel")
        );
    }

    #[test]
    fn steel_home_wins_over_zako_steel_home() {
        assert_eq!(
            steel_home_from(
                Some(OsString::from("from-steel")),
                Some(OsString::from("from-zako")),
                PathBuf::from("data")
            ),
            PathBuf::from("from-steel")
        );
    }

    #[test]
    fn workspace_root_uses_the_git_ancestor() {
        let base = std::env::temp_dir().join(format!("zako-workspace-{}", std::process::id()));
        let repo = base.join("repo");
        let sub = repo.join("src/nested");
        std::fs::create_dir_all(&sub).expect("create tree");
        std::fs::write(repo.join(".git"), "gitdir: elsewhere").expect("write .git file");

        assert_eq!(workspace_root(&sub), repo);
        let _ = std::fs::remove_dir_all(base);
    }
}
