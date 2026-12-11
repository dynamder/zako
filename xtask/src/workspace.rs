use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub struct Workspace {
    pub root: PathBuf,
    pub offline: bool,
    pub locked: bool,
    pub steel_home: PathBuf,
}

impl Workspace {
    pub fn discover(offline: bool, locked: bool) -> Result<Self, String> {
        let root = discover_root()?;
        let steel_home = target_dir(&root).join("steel-home");
        std::fs::create_dir_all(&steel_home)
            .map_err(|error| format!("无法创建 {}: {error}", steel_home.display()))?;
        Ok(Self {
            root,
            offline,
            locked,
            steel_home,
        })
    }

    pub fn target_dir(&self) -> PathBuf {
        target_dir(&self.root)
    }

    pub fn zako_binary(&self, release: bool) -> PathBuf {
        let profile = if release { "release" } else { "debug" };
        self.target_dir()
            .join(profile)
            .join(format!("zako{}", env::consts::EXE_SUFFIX))
    }

    pub fn cargo(&self, subcommand: &str) -> Command {
        let mut command = Command::new("cargo");
        command.current_dir(&self.root).arg(subcommand);
        command.env("STEEL_HOME", &self.steel_home);
        if self.offline {
            command.arg("--offline");
        }
        if self.locked {
            command.arg("--locked");
        }
        self.pin_temp(&mut command);
        use_clang_cl_if_available(&mut command);
        command
    }

    pub fn fmt_cargo(&self) -> Command {
        let mut command = Command::new("cargo");
        command.current_dir(&self.root).arg("fmt");
        self.pin_temp(&mut command);
        command
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.target_dir().join("tmp")
    }

    /// 把子进程的 `TMP`/`TEMP` 钉在工作区内。
    ///
    /// 受限的 Windows 会话可能拒绝写系统临时目录（`os error 5`），而 rustdoc 的
    /// doctest 临时目录、rustc 的中间文件都走 `TMP`/`TEMP`。工作区内可写，
    /// 也方便一起清理；建不出来就退回继承的环境。
    ///
    /// 钉住的目录在 workspace 内，所以原始临时目录另记进 `ZAKO_HOST_TEMP`，
    /// 给需要 workspace 外文件的集成测试用。
    pub fn pin_temp(&self, command: &mut Command) {
        let dir = self.temp_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            command
                .env("ZAKO_HOST_TEMP", std::env::temp_dir())
                .env("TMP", &dir)
                .env("TEMP", &dir);
        }
    }

    pub fn lisp_core(&self) -> PathBuf {
        self.root.join("lisp").join("core")
    }

    pub fn dist_dir(&self) -> PathBuf {
        self.root.join("dist")
    }

    pub fn run(&self, mut command: Command, label: &str) -> Result<(), String> {
        let status = command
            .status()
            .map_err(|error| format!("无法执行 {label}: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{label} 失败（{status}）"))
        }
    }
}

fn target_dir(root: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        })
        .unwrap_or_else(|| root.join("target"))
}

/// 运行时定位工作区根目录。
///
/// 不能用 `env!("CARGO_MANIFEST_DIR")`：它在编译期把绝对路径写死，整个 checkout
/// 被移动后 cargo 未必重编 xtask，于是每条命令都会拿着旧路径报"不是工作区根目录"。
/// 这里从当前目录和可执行文件位置向上找带 `[workspace]` 的 `Cargo.toml`。
fn discover_root() -> Result<PathBuf, String> {
    let mut starts = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            starts.push(dir.to_path_buf());
        }
    }
    starts
        .iter()
        .flat_map(|start| start.ancestors())
        .find(|dir| is_workspace_root(dir))
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            let searched: Vec<String> =
                starts.iter().map(|dir| dir.display().to_string()).collect();
            format!(
                "找不到工作区根目录；已从 {} 向上查找带 [workspace] 的 Cargo.toml",
                searched.join("、")
            )
        })
}

fn is_workspace_root(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("Cargo.toml"))
        .is_ok_and(|manifest| manifest.lines().any(|line| line.trim() == "[workspace]"))
}

pub fn find_clang_cl() -> Option<PathBuf> {
    static CLANG_CL: OnceLock<Option<PathBuf>> = OnceLock::new();
    CLANG_CL.get_or_init(discover_clang_cl).clone()
}

fn discover_clang_cl() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    if Command::new("clang-cl")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return Some(PathBuf::from("clang-cl"));
    }
    [
        r"C:\Program Files\LLVM\bin\clang-cl.exe",
        r"C:\Program Files (x86)\LLVM\bin\clang-cl.exe",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
}

fn use_clang_cl_if_available(command: &mut Command) {
    if env::var_os("CC").is_some_and(|value| !value.is_empty()) {
        return;
    }
    if let Some(clang_cl) = find_clang_cl() {
        command.env("CC", clang_cl);
    }
}

pub fn version_of(program: &str) -> String {
    match Command::new(program).arg("--version").output() {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_string(),
        Ok(_) => format!("{program}: 无法获取版本"),
        Err(error) => format!("{program}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_the_workspace_root_at_runtime() {
        let root = discover_root().expect("workspace root");
        assert!(is_workspace_root(&root));
        assert!(root.join("xtask").join("Cargo.toml").is_file());
        assert!(root.join("lisp").join("core").join("init.scm").is_file());
    }

    #[test]
    fn crate_manifests_are_not_workspace_roots() {
        let root = discover_root().expect("workspace root");
        assert!(!is_workspace_root(&root.join("xtask")));
        assert!(!is_workspace_root(&root.join("crates").join("zako")));
    }
}
