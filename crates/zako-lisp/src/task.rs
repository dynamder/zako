//! Asynchronous task handles.
//!
//! A task runs on its own Rust thread and owns no Scheme values. Completion is
//! stored on the handle and signalled to the owner thread, which either awaits
//! it (Emacs `accept-process-output` style: input stays queued) or reacts to a
//! `zako-task/done` event.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionTarget {
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskValue {
    Text(String),
    Int(i64),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskResult {
    Done,
    Text(String),
    Definition(Option<DefinitionTarget>),
    Rows(Vec<Vec<TaskValue>>),
    Process {
        exit_code: i64,
        stdout: String,
        stderr: String,
    },
    Error(String),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Running,
    Done,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug)]
pub enum WaitOutcome {
    Done(TaskResult),
    Interrupted,
}

struct TaskState {
    status: TaskStatus,
    result: Option<TaskResult>,
}

/// One running or finished task. The owner thread holds `Arc<Task>`; worker
/// threads only call `finish`.
pub struct Task {
    pub kind: String,
    state: Mutex<TaskState>,
    done: Condvar,
    cancelled: AtomicBool,
}

impl Task {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            state: Mutex::new(TaskState {
                status: TaskStatus::Running,
                result: None,
            }),
            done: Condvar::new(),
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn status(&self) -> TaskStatus {
        self.state.lock().status
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let mut state = self.state.lock();
        if state.status == TaskStatus::Running {
            state.status = TaskStatus::Cancelled;
            state.result = Some(TaskResult::Cancelled);
        }
        self.done.notify_all();
    }

    /// Store the result. Returns false when the task was cancelled, so the
    /// caller does not post a completion event nobody wants.
    pub fn finish(&self, result: TaskResult) -> bool {
        if self.cancelled.load(Ordering::SeqCst) {
            return false;
        }
        let mut state = self.state.lock();
        state.status = TaskStatus::Done;
        state.result = Some(result);
        self.done.notify_all();
        true
    }

    /// Block until the task finishes or `interrupt` is set. Does not consume
    /// input events, mirroring `accept-process-output`.
    pub fn wait(&self, interrupt: &AtomicBool) -> WaitOutcome {
        loop {
            if interrupt.load(Ordering::SeqCst) {
                self.cancel();
                return WaitOutcome::Interrupted;
            }
            let mut state = self.state.lock();
            if let Some(result) = state.result.take() {
                return WaitOutcome::Done(result);
            }
            if state.status == TaskStatus::Cancelled {
                return WaitOutcome::Done(TaskResult::Cancelled);
            }
            self.done.wait_for(&mut state, Duration::from_millis(10));
        }
    }

    /// Take a finished result without blocking. Returns `None` while running.
    pub fn take(&self) -> Option<TaskResult> {
        let mut state = self.state.lock();
        if state.status == TaskStatus::Running {
            return None;
        }
        state.result.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_is_interruptible() {
        let task = Task::new("sleep");
        let interrupt = AtomicBool::new(true);
        assert!(matches!(task.wait(&interrupt), WaitOutcome::Interrupted));
        assert_eq!(task.status(), TaskStatus::Cancelled);
    }

    #[test]
    fn take_returns_none_while_running() {
        let task = Task::new("sleep");
        assert!(task.take().is_none());
        assert!(task.finish(TaskResult::Done));
        assert_eq!(task.take(), Some(TaskResult::Done));
    }

    #[test]
    fn cancelled_tasks_do_not_report_a_result() {
        let task = Task::new("sleep");
        task.cancel();
        assert!(!task.finish(TaskResult::Done));
        assert_eq!(task.take(), Some(TaskResult::Cancelled));
    }

    #[test]
    fn cancelling_a_finished_task_keeps_its_result() {
        let task = Task::new("sleep");
        assert!(task.finish(TaskResult::Done));
        task.cancel();
        task.cancel();
        assert_eq!(task.status(), TaskStatus::Done);
        assert_eq!(task.take(), Some(TaskResult::Done));
    }
}
