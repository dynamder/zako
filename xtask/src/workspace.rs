use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub struct Workspace {
    pub root: PathBuf,
    pub offline: bool,
}

impl Workspace {
    pub fn discover(offline: bool) -> Result<Self, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("xtask 必须位于工作区根目录的 xtask/ 下")?
            .to_path_buf();
        if !root.join("Cargo.toml").is_file() {
            return Err(format!("{} 不是工作区根目录", root.display()));
        }
        Ok(Self { root, offline })
    }

    pub fn target_dir(&self) -> PathBuf {
        env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .map(|path| {
                if path.is_absolute() {
                    path
                } else {
                    self.root.join(path)
                }
            })
            .unwrap_or_else(|| self.root.join("target"))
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
        if self.offline {
            command.arg("--offline");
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
    pub fn pin_temp(&self, command: &mut Command) {
        let dir = self.temp_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            command.env("TMP", &dir).env("TEMP", &dir);
        }
    }

    pub fn lisp_core(&self) -> PathBuf {
        self.root.join("lisp").join("core")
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
