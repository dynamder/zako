use std::env;

use crate::lsp_smoke;
use crate::workspace::{Workspace, find_clang_cl, version_of};

pub fn run(workspace: &Workspace) -> Result<(), String> {
    println!("workspace: {}", workspace.root.display());
    println!("target:    {}", workspace.target_dir().display());
    println!("offline:   {}", workspace.offline);
    println!("cargo:     {}", version_of("cargo"));
    println!("rustc:     {}", version_of("rustc"));
    println!("core:      {}", describe_core(workspace));
    println!("steel:     {}", workspace.steel_home.display());
    println!("CC:        {}", describe_cc());
    println!("clang-cl:  {}", describe_clang_cl());
    println!("python:    {}", describe_python());
    println!(
        "temp:      {}（子进程的 TMP/TEMP）",
        workspace.temp_dir().display()
    );
    println!("zako 进程: {}", describe_running());
    Ok(())
}

fn describe_running() -> String {
    use crate::process::ZakoInstances;

    let instances = crate::process::running_zako();
    let hint = match &instances {
        ZakoInstances::Running(_) => "（运行中的 exe 会锁住 target，构建前请关闭）",
        _ => "",
    };
    format!("{}{hint}", instances.describe())
}

fn describe_core(workspace: &Workspace) -> String {
    let entry = workspace.lisp_core().join("init.scm");
    if entry.is_file() {
        format!("{}", workspace.lisp_core().display())
    } else {
        format!("缺少 {}", entry.display())
    }
}

fn describe_cc() -> String {
    match env::var_os("CC") {
        Some(value) if !value.is_empty() => value.to_string_lossy().into_owned(),
        _ => "未设置".to_string(),
    }
}

fn describe_clang_cl() -> String {
    match find_clang_cl() {
        Some(path) => format!("{}（tree-sitter 首次构建会自动使用）", path.display()),
        None => "未找到（tree-sitter 首次构建可能需要）".to_string(),
    }
}

fn describe_python() -> String {
    lsp_smoke::find_python().unwrap_or_else(|| "未找到（lsp-smoke 不可用）".to_string())
}
