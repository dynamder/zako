use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use crate::dist;
use crate::tasks;
use crate::workspace::Workspace;

pub fn run(workspace: &Workspace) -> Result<(), String> {
    tasks::build(workspace, true)?;

    let data_dir = zako_platform::data_dir();
    let app_dir = data_dir.join("app");
    let stage = data_dir.join(format!(".app-staging-{}", process::id()));
    let binary_name = format!("zako{}", env::consts::EXE_SUFFIX);
    let staged_binary = stage.join("bin").join(binary_name);

    if let Err(error) = prepare_stage(workspace, &stage, &staged_binary) {
        remove_best_effort(&stage);
        return Err(error);
    }
    if let Err(error) =
        dist::smoke_binary(&staged_binary, &stage.join("bin"), &workspace.steel_home)
    {
        remove_best_effort(&stage);
        return Err(error);
    }
    replace_dir(&app_dir, &stage)?;

    let bin_dir = local_bin_dir()?;
    let installed_binary = app_dir
        .join("bin")
        .join(format!("zako{}", env::consts::EXE_SUFFIX));
    let shims = write_shims(&bin_dir, &installed_binary)?;

    println!("==> 已安装: {}", app_dir.display());
    for shim in &shims {
        println!("==> 命令入口: {}", shim.display());
    }
    if !path_contains(&bin_dir) {
        println!(
            "提示: {} 不在 PATH 中，请把它加入 PATH 后重开终端",
            bin_dir.display()
        );
    }
    Ok(())
}

fn prepare_stage(workspace: &Workspace, stage: &Path, binary: &Path) -> Result<(), String> {
    if let Some(parent) = stage.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建 {}: {error}", parent.display()))?;
    }
    if stage.exists() {
        fs::remove_dir_all(stage)
            .map_err(|error| format!("无法清理 {}: {error}", stage.display()))?;
    }
    fs::create_dir_all(stage).map_err(|error| format!("无法创建 {}: {error}", stage.display()))?;
    dist::stage_bundle(workspace, stage, binary)
}

fn replace_dir(target: &Path, stage: &Path) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("{} 没有父目录", target.display()))?;
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} 没有目录名", target.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("无法创建 {}: {error}", parent.display()))?;

    let backup = parent.join(format!(
        ".{}-backup-{}",
        name.to_string_lossy(),
        process::id()
    ));
    if backup.exists() {
        fs::remove_dir_all(&backup)
            .map_err(|error| format!("无法清理旧备份 {}: {error}", backup.display()))?;
    }
    let had_existing = target.exists();
    if had_existing {
        fs::rename(target, &backup)
            .map_err(|error| format!("无法替换旧安装 {}（{error}）", target.display()))?;
    }
    if let Err(error) = fs::rename(stage, target) {
        let restored = !had_existing || fs::rename(&backup, target).is_ok();
        let hint = if restored {
            String::new()
        } else {
            format!("；旧安装保留在 {}", backup.display())
        };
        remove_best_effort(stage);
        return Err(format!("无法安装到 {}（{error}）{hint}", target.display()));
    }
    if had_existing && let Err(error) = fs::remove_dir_all(&backup) {
        println!("警告: 无法删除旧安装备份 {}: {error}", backup.display());
    }
    Ok(())
}

fn remove_best_effort(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

fn local_bin_dir() -> Result<PathBuf, String> {
    let home = env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .or_else(|| env::var_os("HOME").filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .ok_or_else(|| "无法确定用户主目录（USERPROFILE/HOME 均未设置）".to_string())?;
    Ok(home.join(".local").join("bin"))
}

struct Shim {
    name: &'static str,
    content: String,
    executable: bool,
}

fn shim_entries(binary: &Path) -> Vec<Shim> {
    let shell = format!("#!/bin/sh\nexec {} \"$@\"\n", shell_quote(binary));
    #[cfg(windows)]
    {
        let cmd = format!("@echo off\r\n{} %*\r\n", cmd_quote(binary));
        vec![
            Shim {
                name: "zako.cmd",
                content: cmd,
                executable: false,
            },
            Shim {
                name: "zako",
                content: shell,
                executable: true,
            },
        ]
    }
    #[cfg(not(windows))]
    {
        vec![Shim {
            name: "zako",
            content: shell,
            executable: true,
        }]
    }
}

fn shell_quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(windows)]
fn cmd_quote(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('"', "\"\""))
}

fn write_shims(bin_dir: &Path, binary: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(bin_dir)
        .map_err(|error| format!("无法创建命令目录 {}: {error}", bin_dir.display()))?;
    let mut written = Vec::new();
    for shim in shim_entries(binary) {
        let destination = bin_dir.join(shim.name);
        let temp = bin_dir.join(format!(".{}.tmp-{}", shim.name, process::id()));
        fs::write(&temp, shim.content)
            .map_err(|error| format!("无法写入 {}: {error}", temp.display()))?;
        if shim.executable
            && let Err(error) = set_executable(&temp)
        {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temp, &destination) {
            let _ = fs::remove_file(&temp);
            return Err(format!("无法更新 {}: {error}", destination.display()));
        }
        written.push(destination);
    }
    Ok(written)
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)
        .map_err(|error| format!("无法读取 {}: {error}", path.display()))?
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
        .map_err(|error| format!("无法设置可执行权限 {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn path_contains(dir: &Path) -> bool {
    let Some(paths) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&paths).any(|entry| same_dir(&entry, dir))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let clean = |path: &Path| {
        let text = path.to_string_lossy();
        #[cfg(windows)]
        let text = text.replace('\\', "/");
        text.trim_end_matches('/').to_string()
    };
    if cfg!(windows) {
        clean(a).eq_ignore_ascii_case(&clean(b))
    } else {
        clean(a) == clean(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        Workspace::discover(false, false)
            .expect("workspace")
            .root
            .join("target")
            .join(format!("install-{name}-{}", process::id()))
    }

    #[test]
    fn shell_quote_handles_spaces_and_quotes() {
        assert_eq!(
            shell_quote(Path::new("/tmp/zako dir/zako")),
            "'/tmp/zako dir/zako'"
        );
        assert_eq!(
            shell_quote(Path::new("/tmp/it's/zako")),
            "'/tmp/it'\\''s/zako'"
        );
    }

    #[cfg(windows)]
    #[test]
    fn cmd_shim_quotes_the_binary_path() {
        assert_eq!(
            cmd_quote(Path::new(r"C:\Users\a b\zako.exe")),
            r#""C:\Users\a b\zako.exe""#
        );
        let entries = shim_entries(Path::new(r"C:\Users\a b\zako.exe"));
        let cmd = entries.iter().find(|shim| shim.name == "zako.cmd").unwrap();
        assert!(cmd.content.contains(r#""C:\Users\a b\zako.exe" %*"#));
    }

    #[test]
    fn shims_expose_a_executable_entry() {
        let entries = shim_entries(Path::new("/opt/zako/bin/zako"));
        let shell = entries.iter().find(|shim| shim.name == "zako").unwrap();
        assert!(shell.executable);
        assert_eq!(
            shell.content,
            "#!/bin/sh\nexec '/opt/zako/bin/zako' \"$@\"\n"
        );
    }

    #[test]
    fn same_dir_ignores_trailing_separators() {
        assert!(same_dir(Path::new("/tmp/bin/"), Path::new("/tmp/bin")));
    }

    #[cfg(windows)]
    #[test]
    fn same_dir_normalizes_windows_separators_and_case() {
        assert!(same_dir(
            Path::new(r"C:\Users\Me\.local\bin\"),
            Path::new("c:/users/me/.local/bin")
        ));
    }

    #[test]
    fn replace_dir_swaps_in_a_fresh_tree() {
        let root = scratch("replace-fresh");
        let _ = fs::remove_dir_all(&root);
        let target = root.join("app");
        let stage = root.join("stage");
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("new.txt"), "new").unwrap();

        replace_dir(&target, &stage).unwrap();

        assert_eq!(fs::read_to_string(target.join("new.txt")).unwrap(), "new");
        assert!(!stage.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_dir_replaces_an_existing_tree() {
        let root = scratch("replace-existing");
        let _ = fs::remove_dir_all(&root);
        let target = root.join("app");
        let stage = root.join("stage");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("old.txt"), "old").unwrap();
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("new.txt"), "new").unwrap();

        replace_dir(&target, &stage).unwrap();

        assert!(!target.join("old.txt").exists());
        assert_eq!(fs::read_to_string(target.join("new.txt")).unwrap(), "new");
        assert!(!stage.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
