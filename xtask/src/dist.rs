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
    let binary = stage.join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    stage_bundle(workspace, &stage, &binary)?;

    let archive = dist_dir.join(archive_name(&name));
    if archive.is_file() {
        fs::remove_file(&archive)
            .map_err(|error| format!("无法删除旧归档 {}: {error}", archive.display()))?;
    }
    create_archive(&stage, &archive)?;
    smoke_test(&stage, &archive, &name)?;

    println!("==> 发行包: {}", archive.display());
    Ok(())
}

pub(crate) fn stage_bundle(
    workspace: &Workspace,
    stage: &Path,
    binary: &Path,
) -> Result<(), String> {
    if let Some(parent) = binary.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建 {}: {error}", parent.display()))?;
    }
    copy_file(&workspace.zako_binary(true), binary)?;
    copy_tree(
        &workspace.root.join("lisp"),
        &stage.join("lisp"),
        &["tests"],
    )?;
    copy_tree(
        &workspace.root.join("docs"),
        &stage.join("docs"),
        &["tmp", "assets"],
    )?;
    for file in ["README.md", "README.zh-CN.md", "LICENSE"] {
        copy_file(&workspace.root.join(file), &stage.join(file))?;
    }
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

fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("无法创建 {}: {error}", to.display()))?;
    let entries =
        fs::read_dir(from).map_err(|error| format!("无法读取目录 {}: {error}", from.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("无法读取 {} 的条目: {error}", from.display()))?;
        let name = entry.file_name();
        if skip.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let source = entry.path();
        let destination = to.join(&name);
        if source.is_dir() {
            copy_tree(&source, &destination, &[])?;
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
fn powershell(script: &str) -> Command {
    let shell = if Command::new("pwsh")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        "pwsh"
    } else {
        "powershell.exe"
    };
    let mut command = Command::new(shell);
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    command
}

#[cfg(windows)]
fn create_archive(stage: &Path, archive: &Path) -> Result<(), String> {
    let script = format!(
        "Compress-Archive -Force -LiteralPath '{}' -DestinationPath '{}'",
        escape_powershell(stage),
        escape_powershell(archive)
    );
    let mut command = powershell(&script);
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

/// Unpack the archive somewhere else and run the binary from there, so a
/// missing `lisp/`/docs entry or a broken relative path fails the release job.
fn smoke_test(stage: &Path, archive: &Path, name: &str) -> Result<(), String> {
    let smoke = stage
        .parent()
        .ok_or_else(|| format!("{} 没有父目录", stage.display()))?
        .join("smoke");
    if smoke.exists() {
        fs::remove_dir_all(&smoke)
            .map_err(|error| format!("无法清理 {}: {error}", smoke.display()))?;
    }
    fs::create_dir_all(&smoke).map_err(|error| format!("无法创建 {}: {error}", smoke.display()))?;
    extract_archive(archive, &smoke)?;

    let binary = smoke
        .join(name)
        .join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    smoke_binary(&binary, &smoke, &smoke.join("steel-home"))?;
    fs::remove_dir_all(&smoke).map_err(|error| format!("无法清理 {}: {error}", smoke.display()))?;
    Ok(())
}

pub(crate) fn smoke_binary(
    binary: &Path,
    working_dir: &Path,
    steel_home: &Path,
) -> Result<(), String> {
    let output = Command::new(binary)
        .args(["--eval", "(+ 1 2)"])
        .current_dir(working_dir)
        .env_remove("ZAKO_CORE_DIR")
        .env("STEEL_HOME", steel_home)
        .output()
        .map_err(|error| format!("无法运行 {}: {error}", binary.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || stdout.trim() != "3" {
        return Err(format!(
            "zako 冒烟测试失败（{}）：stdout={:?} stderr={:?}",
            output.status, stdout, stderr
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn extract_archive(archive: &Path, to: &Path) -> Result<(), String> {
    let script = format!(
        "Expand-Archive -Force -LiteralPath '{}' -DestinationPath '{}'",
        escape_powershell(archive),
        escape_powershell(to)
    );
    let mut command = powershell(&script);
    run_archiver(&mut command, "Expand-Archive")
}

#[cfg(not(windows))]
fn extract_archive(archive: &Path, to: &Path) -> Result<(), String> {
    let mut command = Command::new("tar");
    command.arg("-xzf").arg(archive).arg("-C").arg(to);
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

    #[test]
    fn copy_tree_skips_named_children() {
        let root = Workspace::discover(false, false)
            .expect("workspace")
            .root
            .join("target")
            .join("dist-copy-tree-test");
        let from = root.join("from");
        let to = root.join("to");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(from.join("keep")).unwrap();
        fs::create_dir_all(from.join("tests")).unwrap();
        fs::write(from.join("keep").join("a.txt"), "a").unwrap();
        fs::write(from.join("tests").join("b.txt"), "b").unwrap();

        copy_tree(&from, &to, &["tests"]).unwrap();

        assert!(to.join("keep").join("a.txt").is_file());
        assert!(!to.join("tests").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
