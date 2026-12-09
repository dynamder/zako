use std::path::PathBuf;

pub fn root() -> PathBuf {
    std::env::current_dir()
        .expect("cwd")
        .ancestors()
        .find(|dir| dir.join("lisp").join("core").join("init.scm").is_file())
        .expect("workspace root with lisp/core")
        .to_path_buf()
}

pub fn zako_binary() -> PathBuf {
    let name = format!("zako{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .expect("current exe")
        .ancestors()
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .expect("zako binary next to the test artifacts")
}
