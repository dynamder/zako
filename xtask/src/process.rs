//! 运行中实例检测。
//!
//! Windows 拒绝删除或覆盖正在执行的镜像：cargo 覆盖 `target/<profile>/zako.exe`
//! 时会以 `os error 5` 失败。`tasklist` 在很多受限环境里直接返回 Access denied，
//! 所以这里用 PowerShell 的 `Get-Process`；探测失败时返回 `Unknown`，调用方必须
//! 如实显示"未知"，不能当成"没有运行"。

use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub enum ZakoInstances {
    None,
    Running(Vec<u32>),
    Unknown,
}

pub fn running_zako() -> ZakoInstances {
    match enumerate() {
        Some(pids) if pids.is_empty() => ZakoInstances::None,
        Some(pids) => ZakoInstances::Running(pids),
        None => ZakoInstances::Unknown,
    }
}

impl ZakoInstances {
    pub fn describe(&self) -> String {
        match self {
            Self::None => "无".to_string(),
            Self::Running(pids) => pids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            Self::Unknown => "未知（无法枚举进程）".to_string(),
        }
    }

    pub fn pids(&self) -> Option<String> {
        match self {
            Self::Running(pids) => Some(
                pids.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => None,
        }
    }
}

fn enumerate() -> Option<Vec<u32>> {
    #[cfg(windows)]
    {
        powershell_pids()
    }
    #[cfg(not(windows))]
    {
        pgrep_pids()
    }
}

#[cfg(windows)]
fn powershell_pids() -> Option<Vec<u32>> {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-Process zako -ErrorAction SilentlyContinue).Id",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_pids(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(not(windows))]
fn pgrep_pids() -> Option<Vec<u32>> {
    let output = Command::new("pgrep").args(["-x", "zako"]).output().ok()?;
    output
        .status
        .success()
        .then(|| parse_pids(&String::from_utf8_lossy(&output.stdout)))
}

fn parse_pids(text: &str) -> Vec<u32> {
    text.lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_pid_per_line() {
        assert_eq!(parse_pids("47740\r\n"), vec![47740]);
        assert_eq!(parse_pids("12\n34\n"), vec![12, 34]);
    }

    #[test]
    fn empty_output_means_no_process() {
        assert!(parse_pids("").is_empty());
        assert!(parse_pids("\r\n").is_empty());
    }

    #[test]
    fn unknown_is_not_reported_as_none() {
        assert_eq!(ZakoInstances::Unknown.describe(), "未知（无法枚举进程）");
        assert_eq!(ZakoInstances::None.describe(), "无");
        assert_eq!(
            ZakoInstances::Running(vec![1, 2]).describe(),
            "1, 2".to_string()
        );
    }
}
