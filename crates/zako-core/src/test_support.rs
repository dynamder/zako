//! 单元测试用的临时目录。
//!
//! 不依赖 OS 临时目录：受限的 Windows 会话可能拒绝写 `%TEMP%`（`os error 5`），
//! 而测试只需要一个可写、可重复清理的目录。

use std::path::{Path, PathBuf};

pub(crate) fn dir(name: &str) -> PathBuf {
    let path = base().join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("创建测试临时目录");
    path
}

fn base() -> PathBuf {
    std::env::current_exe()
        .expect("current exe")
        .parent()
        .and_then(Path::parent)
        .expect("target profile dir")
        .join("test-tmp")
}
