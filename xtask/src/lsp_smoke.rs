use std::env;
use std::fs;
use std::process::Command;

use crate::tasks;
use crate::workspace::Workspace;

pub fn run(workspace: &Workspace) -> Result<(), String> {
    let python =
        find_python().ok_or("找不到 Python；安装 Python 或设置 ZAKO_LSP_COMMAND 后再试")?;
    let binary = workspace.zako_binary(false);
    if !binary.is_file() {
        tasks::build(workspace, false)?;
    }

    let scratch = workspace.target_dir();
    for dir in ["lsp-work", "lsp-home"] {
        let _ = fs::remove_dir_all(scratch.join(dir));
    }
    fs::create_dir_all(scratch.join("lsp-work"))
        .map_err(|error| format!("无法创建 {}: {error}", scratch.join("lsp-work").display()))?;

    let fixture = workspace
        .root
        .join("lisp")
        .join("tests")
        .join("fixtures")
        .join("fake-lsp.py");
    if !fixture.is_file() {
        return Err(format!("缺少 fake LSP server: {}", fixture.display()));
    }

    println!("==> LSP 端到端测试（{python}）");
    let mut command = Command::new(&binary);
    command
        .current_dir(&workspace.root)
        .args(["--batch", "lisp/tests/lsp-smoke.scm"])
        .env("ZAKO_LSP_HOME", scratch.join("lsp-home"))
        .env("ZAKO_LSP_COMMAND", &python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fixtures/fake-lsp.py")
        .env("STEEL_HOME", &workspace.steel_home);
    workspace.pin_temp(&mut command);

    let output = command
        .output()
        .map_err(|error| format!("无法启动 {}: {error}", binary.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        return Err(format!(
            "LSP smoke 失败（{}）\nstdout:\n{stdout}\nstderr:\n{stderr}",
            output.status
        ));
    }

    for expected in ["diagnostics 3", "definition-point 15", "fake hover"] {
        if !stdout.contains(expected) {
            return Err(format!(
                "LSP smoke 输出缺少 {expected:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            ));
        }
    }

    println!("==> LSP 端到端测试通过");
    Ok(())
}

pub fn find_python() -> Option<String> {
    if let Some(command) = env::var_os("ZAKO_LSP_COMMAND") {
        let command = command.to_string_lossy().into_owned();
        if !command.trim().is_empty() {
            return Some(command);
        }
    }
    ["python", "python3"]
        .into_iter()
        .find(|candidate| {
            Command::new(candidate)
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        })
        .map(str::to_string)
}
