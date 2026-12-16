//! Regression tests for language performance issues (#26, #27, #37, #54).

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::process::Stdio;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use issues_support::{run_script, script_command};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[test]
fn issue_26_check_parens_is_not_quadratic() {
    let _serial = serial();
    run_script("lisp/tests/issues/26-check-parens-quadratic.scm");
}

#[test]
fn issue_27_large_file_edit_is_fast() {
    let _serial = serial();
    run_script("lisp/tests/issues/27-large-file-edit-reparses.scm");
}

#[test]
fn issue_37_language_ranges_use_display_space() {
    let _serial = serial();
    run_script("lisp/tests/issues/37-language-ranges-use-display-space.scm");
}

#[test]
fn issue_54_syntax_tree_memory_tracks_the_viewport() {
    let _serial = serial();
    if !cfg!(any(windows, target_os = "linux")) {
        return;
    }
    let baseline = peak_working_set(1_000);
    let large = peak_working_set(21_739);
    let retained = large.saturating_sub(baseline);
    assert!(
        retained < 24 * 1024 * 1024,
        "a 500000-char buffer's point query peaked at {retained} bytes over a 23000-char \
         baseline (baseline {baseline}, large {large}); point queries and highlighting \
         must track the viewport (whole-buffer queries parse transiently)"
    );
}

fn peak_working_set(forms: usize) -> u64 {
    let mut command = script_command("lisp/tests/issues/54-tree-memory-follows-viewport.scm");
    command
        .env("ZAKO_ISSUE54_FORMS", forms.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().expect("spawn zako for issue 54");
    let pid = child.id();
    let stdout = child.stdout.take().expect("issue 54 child stdout");
    let (parsed_tx, parsed_rx) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        use std::io::BufRead;
        let mut announced = false;
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if !announced && line == "PARSED" {
                let _ = parsed_tx.send(());
                announced = true;
            }
        }
    });
    parsed_rx
        .recv_timeout(Duration::from_secs(20))
        .expect("issue 54 fixture did not report the parsed tree");

    let mut peak = 0;
    let sample_until = Instant::now() + Duration::from_millis(800);
    while Instant::now() < sample_until {
        if let Some(working_set) = process_working_set(pid) {
            peak = peak.max(working_set);
        }
        thread::sleep(Duration::from_millis(10));
    }

    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for issue 54 child") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "issue 54 fixture with {forms} forms did not finish"
        );
        thread::sleep(Duration::from_millis(10));
    };
    reader.join().expect("issue 54 stdout reader");
    assert!(
        status.success(),
        "issue 54 fixture with {forms} forms exited with {status}"
    );
    assert!(peak > 0, "could not read the zako process working set");
    peak
}

#[cfg(windows)]
fn process_working_set(pid: u32) -> Option<u64> {
    use std::ffi::c_void;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_VM_READ: u32 = 0x0010;

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters: ProcessMemoryCounters = std::mem::zeroed();
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let ok = K32GetProcessMemoryInfo(handle, &mut counters, counters.cb);
        CloseHandle(handle);
        (ok != 0).then_some(counters.working_set_size as u64)
    }
}

#[cfg(target_os = "linux")]
fn process_working_set(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kilobytes = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kilobytes * 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_working_set(_pid: u32) -> Option<u64> {
    None
}
