use crate::cli::Command;
use crate::dist;
use crate::doctor;
use crate::lsp_smoke;
use crate::process;
use crate::workspace::Workspace;

pub fn execute(command: Command, offline: bool, locked: bool, release: bool) -> Result<(), String> {
    if matches!(command, Command::Help) {
        println!("{}", crate::cli::usage());
        return Ok(());
    }

    let workspace = Workspace::discover(offline, locked)?;
    let builds = builds_the_binary(&command);
    if builds {
        warn_running_instances();
    }
    let result = match command {
        Command::Help => Ok(()),
        Command::Build => build(&workspace, release),
        Command::Run { args } => run(&workspace, release, &args),
        Command::Test { filters, harness } => test(&workspace, release, &filters, &harness),
        Command::Smoke => smoke(&workspace),
        Command::Bugs => bugs(&workspace),
        Command::LspSmoke => lsp_smoke::run(&workspace),
        Command::Check => check(&workspace),
        Command::Ci => ci(&workspace),
        Command::Dist => dist::run(&workspace),
        Command::Version => version(),
        Command::Fmt => fmt(&workspace),
        Command::Doctor => doctor::run(&workspace),
    };
    if builds {
        result.map_err(explain_locked_binary)
    } else {
        result
    }
}

fn builds_the_binary(command: &Command) -> bool {
    matches!(
        command,
        Command::Build
            | Command::Run { .. }
            | Command::Test { .. }
            | Command::Smoke
            | Command::Ci
            | Command::Dist
    )
}

fn warn_running_instances() {
    if let Some(pids) = process::running_zako().pids() {
        println!("==> 注意: zako 正在运行 (PID {pids})，target 里的 exe 会被锁住");
    }
}

fn explain_locked_binary(error: String) -> String {
    match process::running_zako().pids() {
        Some(pids) => format!(
            "{error}\n提示: 有 zako 实例在运行 (PID {pids})。若上面是 os error 5/32（拒绝访问/文件被占用），\n      那是 Windows 不能删除或覆盖运行中的 exe；关闭编辑器后重试。"
        ),
        None => error,
    }
}

fn version() -> Result<(), String> {
    println!("{}", env!("CARGO_PKG_VERSION"));
    Ok(())
}

pub fn build(workspace: &Workspace, release: bool) -> Result<(), String> {
    println!("==> 构建 zako ({})", profile(release));
    let mut command = workspace.cargo("build");
    command.args(["-p", "zako"]);
    if release {
        command.arg("--release");
    }
    workspace.run(command, "cargo build")?;
    println!("==> 产物: {}", workspace.zako_binary(release).display());
    Ok(())
}

pub fn test(
    workspace: &Workspace,
    release: bool,
    filters: &[String],
    harness: &[String],
) -> Result<(), String> {
    println!("==> cargo test ({})", profile(release));
    let mut command = workspace.cargo("test");
    if !selects_package(filters) {
        command.arg("--workspace");
    }
    if release {
        command.arg("--release");
    }
    command.args(filters);
    if !harness.is_empty() {
        command.arg("--");
        command.args(harness);
    }
    workspace.run(command, "cargo test")
}

fn selects_package(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "-p" || arg == "--package")
}

pub fn smoke(workspace: &Workspace) -> Result<(), String> {
    println!("==> headless 端到端测试");
    let mut command = workspace.cargo("test");
    command.args(["-p", "zako", "--test", "headless"]);
    workspace.run(command, "cargo test --test headless")?;
    println!("==> headless 测试通过");
    Ok(())
}

pub fn bugs(workspace: &Workspace) -> Result<(), String> {
    println!("==> 已知故障用例面板（lisp/tests/bugs）");
    let mut command = workspace.cargo("test");
    command.args(["-p", "zako", "--test", "bugs", "--", "--nocapture"]);
    workspace.run(command, "cargo test --test bugs")
}

pub fn check(workspace: &Workspace) -> Result<(), String> {
    println!("==> rustfmt --check");
    let mut fmt = workspace.fmt_cargo();
    fmt.args(["--all", "--", "--check"]);
    workspace.run(fmt, "cargo fmt --check")?;

    println!("==> clippy -D warnings");
    let mut clippy = workspace.cargo("clippy");
    clippy.args(["--workspace", "--all-targets", "--", "-D", "warnings"]);
    workspace.run(clippy, "cargo clippy")
}

pub fn ci(workspace: &Workspace) -> Result<(), String> {
    check(workspace)?;
    test(workspace, false, &[], &[])?;
    lsp_smoke::run(workspace)?;
    println!("==> CI 全部通过");
    Ok(())
}

fn fmt(workspace: &Workspace) -> Result<(), String> {
    println!("==> cargo fmt --all");
    let mut fmt = workspace.fmt_cargo();
    fmt.arg("--all");
    workspace.run(fmt, "cargo fmt")
}

fn run(workspace: &Workspace, release: bool, args: &[String]) -> Result<(), String> {
    let mut command = workspace.cargo("run");
    command.args(["-p", "zako"]);
    if release {
        command.arg("--release");
    }
    command.arg("--");
    command.args(args);
    workspace.run(command, "cargo run")
}

fn profile(release: bool) -> &'static str {
    if release { "release" } else { "debug" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_selection_replaces_the_workspace_flag() {
        assert!(selects_package(&["-p".to_string(), "zako".to_string()]));
        assert!(selects_package(&[
            "--package".to_string(),
            "zako".to_string()
        ]));
        assert!(!selects_package(&["buffer".to_string()]));
        assert!(!selects_package(&["--lib".to_string()]));
    }
}
