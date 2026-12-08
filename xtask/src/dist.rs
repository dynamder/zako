use std::fs;
use std::path::Path;
use std::process::Command;

use crate::tasks;
use crate::workspace::Workspace;

pub fn run(workspace: &Workspace) -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    let target = host_target()?;
    let name = format!("zako-v{version}-{target}");
    tasks::build(workspace, true)?;

    let dist_dir = workspace.dist_dir();
    let stage = dist_dir.join(&name);
    if stage.exists() {
        fs::remove_dir_all(&stage)
            .map_err(|error| format!("无法清理 {}: {error}", stage.display()))?;
    }
    fs::create_dir_all(&stage).map_err(|error| format!("无法创建 {}: {error}", stage.display()))?;

    copy_file(
        &workspace.zako_binary(true),
        &stage.join(format!("zako{}", std::env::consts::EXE_SUFFIX)),
    )?;
    copy_tree(&workspace.root.join("lisp"), &stage.join("lisp"))?;
    for file in ["README.md", "LICENSE"] {
        copy_file(&workspace.root.join(file), &stage.join(file))?;
    }

    let archive = dist_dir.join(archive_name(&name));
    if archive.is_file() {
        fs::remove_file(&archive)
            .map_err(|error| format!("无法删除旧归档 {}: {error}", archive.display()))?;
    }
    create_archive(&stage, &archive)?;

    println!("==> 发行包: {}", archive.display());
    Ok(())
}

fn host_target() -> Result<String, String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|error| format!("无法运行 rustc: {error}"))?;
    if !output.status.success() {
        return Err(format!("rustc -vV 失败（{}）", output.status));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .ok_or_else(|| "rustc -vV 的输出里没有 host".to_string())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("无法复制 {} 到 {}: {error}", from.display(), to.display()))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("无法创建 {}: {error}", to.display()))?;
    let entries =
        fs::read_dir(from).map_err(|error| format!("无法读取目录 {}: {error}", from.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("无法读取 {} 的条目: {error}", from.display()))?;
        let source = entry.path();
        let destination = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &destination)?;
        } else {
            copy_file(&source, &destination)?;
        }
    }
    Ok(())
}

fn run_archiver(command: &mut Command, label: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("无法运行 {label}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{label} 打包失败（{status}）"))
    }
}

#[cfg(windows)]
fn archive_name(name: &str) -> String {
    format!("{name}.zip")
}

#[cfg(not(windows))]
fn archive_name(name: &str) -> String {
    format!("{name}.tar.gz")
}

#[cfg(windows)]
fn create_archive(stage: &Path, archive: &Path) -> Result<(), String> {
    let script = format!(
        "Compress-Archive -Force -LiteralPath '{}' -DestinationPath '{}'",
        escape_powershell(stage),
        escape_powershell(archive)
    );
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    run_archiver(&mut command, "Compress-Archive")
}

#[cfg(windows)]
fn escape_powershell(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

#[cfg(not(windows))]
fn create_archive(stage: &Path, archive: &Path) -> Result<(), String> {
    let parent = stage
        .parent()
        .ok_or_else(|| format!("{} 没有父目录", stage.display()))?;
    let name = stage
        .file_name()
        .ok_or_else(|| format!("{} 没有目录名", stage.display()))?;
    let mut command = Command::new("tar");
    command
        .args(["-czf"])
        .arg(archive)
        .arg("-C")
        .arg(parent)
        .arg(name);
    run_archiver(&mut command, "tar")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_target_looks_like_a_rust_triple() {
        let target = host_target().expect("rustc -vV host");
        assert!(target.split('-').count() >= 3);
    }
}
