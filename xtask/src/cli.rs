use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Build,
    Run {
        args: Vec<String>,
    },
    Test {
        filters: Vec<String>,
        harness: Vec<String>,
    },
    Smoke,
    LspSmoke,
    Check,
    Ci,
    Dist,
    Install,
    Docs {
        check: bool,
    },
    Version,
    Fmt,
    Doctor,
    Help,
}

impl Command {
    fn accepts_release(&self) -> bool {
        matches!(self, Self::Build | Self::Run { .. } | Self::Test { .. })
    }

    fn accepts_locked(&self) -> bool {
        !matches!(self, Self::Fmt | Self::Doctor | Self::Version)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cli {
    pub command: Command,
    pub offline: bool,
    pub locked: bool,
    pub release: bool,
}

impl Cli {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, ParseError> {
        let args: Vec<String> = args.into_iter().collect();
        if args.is_empty() {
            return Ok(Self::help());
        }

        let mut name: Option<String> = None;
        let mut offline = false;
        let mut locked = false;
        let mut release = false;
        let mut help = false;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut in_harness = false;

        for arg in args {
            if in_harness {
                after.push(arg);
                continue;
            }
            match arg.as_str() {
                "--" => in_harness = true,
                "--offline" => offline = true,
                "--locked" => locked = true,
                "--release" => release = true,
                "-h" | "--help" => help = true,
                _ if name.is_none() && !arg.starts_with('-') => name = Some(arg),
                _ => before.push(arg),
            }
        }

        if help {
            return Ok(Self::help());
        }

        let name = name.unwrap_or_else(|| "help".to_string());
        if name == "help" {
            return Ok(Self::help());
        }

        let command = match name.as_str() {
            "build" => {
                reject(&before, "--release 之外的参数")?;
                reject(&after, "`--` 之后的参数")?;
                Command::Build
            }
            "run" => {
                let mut editor_args = before;
                editor_args.extend(after);
                Command::Run { args: editor_args }
            }
            "test" => Command::Test {
                filters: before,
                harness: after,
            },
            "smoke" => bare(Command::Smoke, &before, &after, "smoke")?,
            "lsp-smoke" => bare(Command::LspSmoke, &before, &after, "lsp-smoke")?,
            "check" => bare(Command::Check, &before, &after, "check")?,
            "ci" => bare(Command::Ci, &before, &after, "ci")?,
            "dist" => bare(Command::Dist, &before, &after, "dist")?,
            "install" => bare(Command::Install, &before, &after, "install")?,
            "docs" => {
                reject(&after, "`--` 之后的参数")?;
                let mut check = false;
                for arg in &before {
                    if arg == "--check" {
                        check = true;
                    } else {
                        return Err(ParseError::UnexpectedArgs {
                            args: vec![arg.clone()],
                            context: "docs 只接受 --check".to_string(),
                        });
                    }
                }
                Command::Docs { check }
            }
            "version" => bare(Command::Version, &before, &after, "version")?,
            "fmt" => bare(Command::Fmt, &before, &after, "fmt")?,
            "doctor" => bare(Command::Doctor, &before, &after, "doctor")?,
            other => return Err(ParseError::UnknownCommand(other.to_string())),
        };

        if release && !command.accepts_release() {
            return Err(ParseError::ReleaseNotSupported);
        }

        if locked && !command.accepts_locked() {
            return Err(ParseError::LockedNotSupported);
        }

        Ok(Self {
            command,
            offline,
            locked,
            release,
        })
    }

    fn help() -> Self {
        Self {
            command: Command::Help,
            offline: false,
            locked: false,
            release: false,
        }
    }
}

/// A command that takes no arguments: reject anything on either side of `--`.
fn bare(
    command: Command,
    before: &[String],
    after: &[String],
    name: &str,
) -> Result<Command, ParseError> {
    let mut args = before.to_vec();
    args.extend_from_slice(after);
    reject(&args, &format!("{name} 不接受参数"))?;
    Ok(command)
}

fn reject(args: &[String], context: &str) -> Result<(), ParseError> {
    if args.is_empty() {
        return Ok(());
    }
    Err(ParseError::UnexpectedArgs {
        args: args.to_vec(),
        context: context.to_string(),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum ParseError {
    UnknownCommand(String),
    UnexpectedArgs { args: Vec<String>, context: String },
    ReleaseNotSupported,
    LockedNotSupported,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(name) => write!(f, "未知命令: {name}"),
            Self::UnexpectedArgs { args, context } => {
                write!(f, "多余的参数 {}（{context}）", args.join(" "))
            }
            Self::ReleaseNotSupported => write!(f, "该命令不支持 --release"),
            Self::LockedNotSupported => write!(f, "该命令不支持 --locked"),
        }
    }
}

impl std::error::Error for ParseError {}

pub fn usage() -> &'static str {
    "xtask — zako 工作区构建与测试驱动

用法: cargo xtask <命令> [选项] [-- 参数]

命令:
  build [--release]        构建 zako 可执行文件
  run [--release] [参数]   运行编辑器；编辑器自己的参数放在 -- 之后
  test [--release] [参数]  运行 cargo test --workspace；-- 之后的参数交给测试 harness
  smoke                    运行 headless 端到端测试（zako 集成测试）
  lsp-smoke                用 fake LSP server 跑一遍 LSP 端到端场景
  check                    rustfmt --check + clippy -D warnings
  ci                       check + test + lsp-smoke
  dist                     release 构建并打包发行归档到 dist/
  install                  release 构建并安装到本地用户目录
  docs [--check]           由 docs/*.md 生成 lisp/doc；--check 只校验是否最新
  version                  打印工作区版本
  fmt                      格式化整个工作区
  doctor                   打印工具链与环境诊断

选项:
  --offline                给 cargo 加 --offline
  --locked                 给 cargo 加 --locked
  --release                使用 release profile"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::parse(args.iter().map(|arg| arg.to_string())).expect("parse")
    }

    #[test]
    fn empty_arguments_show_help() {
        assert_eq!(parse(&[]).command, Command::Help);
    }

    #[test]
    fn offline_and_release_apply_to_build() {
        let cli = parse(&["build", "--offline", "--release"]);
        assert!(cli.offline);
        assert!(cli.release);
        assert_eq!(cli.command, Command::Build);
    }

    #[test]
    fn test_args_split_around_the_separator() {
        let cli = parse(&["test", "--release", "buffer", "--", "--nocapture"]);
        assert_eq!(
            cli.command,
            Command::Test {
                filters: vec!["buffer".to_string()],
                harness: vec!["--nocapture".to_string()],
            }
        );
    }

    #[test]
    fn run_merges_both_sides_of_the_separator() {
        let cli = parse(&["run", "--", "--batch", "lisp/tests/core-test.scm"]);
        assert_eq!(
            cli.command,
            Command::Run {
                args: vec![
                    "--batch".to_string(),
                    "lisp/tests/core-test.scm".to_string()
                ],
            }
        );
    }

    #[test]
    fn check_rejects_extra_arguments() {
        assert!(Cli::parse(["check".to_string(), "--all".to_string()]).is_err());
    }

    #[test]
    fn release_is_rejected_for_check() {
        assert_eq!(
            Cli::parse(["check".to_string(), "--release".to_string()]),
            Err(ParseError::ReleaseNotSupported)
        );
    }

    #[test]
    fn unknown_command_is_reported() {
        assert_eq!(
            Cli::parse(["frobnicate".to_string()]),
            Err(ParseError::UnknownCommand("frobnicate".to_string()))
        );
    }

    #[test]
    fn harness_arguments_are_not_parsed_as_global_flags() {
        let cli = parse(&["test", "--", "--release"]);
        assert!(!cli.release);
        assert_eq!(
            cli.command,
            Command::Test {
                filters: Vec::new(),
                harness: vec!["--release".to_string()],
            }
        );
    }

    #[test]
    fn locked_applies_to_ci() {
        let cli = parse(&["ci", "--locked"]);
        assert!(cli.locked);
        assert_eq!(cli.command, Command::Ci);
    }

    #[test]
    fn locked_is_rejected_for_fmt() {
        assert_eq!(
            Cli::parse(["fmt".to_string(), "--locked".to_string()]),
            Err(ParseError::LockedNotSupported)
        );
    }

    #[test]
    fn dist_is_always_release_and_rejects_the_release_flag() {
        assert_eq!(parse(&["dist"]).command, Command::Dist);
        assert_eq!(
            Cli::parse(["dist".to_string(), "--release".to_string()]),
            Err(ParseError::ReleaseNotSupported)
        );
    }

    #[test]
    fn install_is_always_release_and_rejects_arguments() {
        let cli = parse(&["install"]);
        assert_eq!(cli.command, Command::Install);
        assert!(!cli.release);
        assert_eq!(
            Cli::parse(["install".to_string(), "--release".to_string()]),
            Err(ParseError::ReleaseNotSupported)
        );
        assert!(Cli::parse(["install".to_string(), "extra".to_string()]).is_err());
    }

    #[test]
    fn version_prints_the_workspace_version() {
        assert_eq!(parse(&["version"]).command, Command::Version);
    }

    #[test]
    fn docs_accepts_an_optional_check_flag() {
        assert_eq!(parse(&["docs"]).command, Command::Docs { check: false });
        assert_eq!(
            parse(&["docs", "--check"]).command,
            Command::Docs { check: true }
        );
        assert!(Cli::parse(["docs".to_string(), "--bogus".to_string()]).is_err());
    }
}
