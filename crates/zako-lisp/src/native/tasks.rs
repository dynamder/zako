//! Task primitives. Scheme gets opaque ids; results come back as vectors.

use std::sync::Arc;
use std::time::Duration;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;

use super::register::prim;
use super::{b, core_err, err, i, missing_id, n, s, usize_arg, vector};
use crate::runtime::Runtime;
use crate::task::{TaskResult, TaskValue, WaitOutcome};

fn task_key(id: i64) -> Result<u64, SteelErr> {
    u64::try_from(id).map_err(|_| missing_id("task", id))
}

fn task_exists(rt: &Runtime, id: u64) -> bool {
    rt.task_list().iter().any(|(task_id, ..)| *task_id == id)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%task-spawn-sleep", |rt| {
        move |ms: i64| -> Result<usize, SteelErr> {
            let ms = usize_arg("sleep duration", ms)?;
            let (id, _task) = rt.start_task("sleep");
            let runtime = rt.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms as u64));
                runtime.finish_task(id, TaskResult::Done);
            });
            Ok(id as usize)
        }
    });
    prim(engine, &rt, "%task-await", |rt| {
        move |id: i64| -> Result<SteelVal, SteelErr> {
            let key = task_key(id)?;
            match rt.await_task(key) {
                Some((_, WaitOutcome::Interrupted)) => Err(err("Interrupted by user")),
                Some((kind, WaitOutcome::Done(result))) => task_value(&rt, &kind, result),
                None => Err(missing_id("task", id)),
            }
        }
    });
    prim(engine, &rt, "%task-take-result", |rt| {
        move |id: i64| -> Result<SteelVal, SteelErr> {
            let key = task_key(id)?;
            if let Some((kind, result)) = rt.take_task(key) {
                return task_value(&rt, &kind, result);
            }
            if task_exists(&rt, key) {
                return Ok(vector(Vec::new()));
            }
            Err(missing_id("task", id))
        }
    });
    prim(engine, &rt, "%task-cancel", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let key = task_key(id)?;
            if !task_exists(&rt, key) {
                return Err(missing_id("task", id));
            }
            rt.cancel_task(key);
            Ok(())
        }
    });
    prim(engine, &rt, "%task-list", |rt| {
        move || -> SteelVal {
            let rows: Vec<SteelVal> = rt
                .task_list()
                .into_iter()
                .map(|(id, kind, status)| vector(vec![n(id as usize), s(kind), s(status.as_str())]))
                .collect();
            vector(rows)
        }
    });
}

/// Result vector: `#(kind status payload...)`.
pub(crate) fn task_value(
    rt: &Runtime,
    kind: &str,
    result: TaskResult,
) -> Result<SteelVal, SteelErr> {
    match result {
        TaskResult::Done => Ok(vector(vec![s(kind), s("ok")])),
        TaskResult::Cancelled => Ok(vector(vec![s(kind), s("cancelled")])),
        TaskResult::Text(text) => Ok(vector(vec![s(kind), s("ok"), s(text)])),
        TaskResult::Definition(None) => Ok(vector(vec![s(kind), s("none")])),
        TaskResult::Definition(Some(target)) => {
            let mut editor = rt.editor.lock();
            let buffer_id = editor.open_file(&target.path).map_err(core_err)?;
            Ok(vector(vec![
                s(kind),
                s("ok"),
                n(key_to_u64(buffer_id) as usize),
                n(target.start),
                n(target.end),
            ]))
        }
        TaskResult::Rows(rows) => Ok(vector(vec![
            s(kind),
            s("ok"),
            vector(
                rows.into_iter()
                    .map(|row| {
                        vector(
                            row.into_iter()
                                .map(|cell| match cell {
                                    TaskValue::Text(text) => s(text),
                                    TaskValue::Int(value) => i(value as isize),
                                    TaskValue::Bool(value) => b(value),
                                })
                                .collect(),
                        )
                    })
                    .collect(),
            ),
        ])),
        TaskResult::Process {
            exit_code,
            stdout,
            stderr,
        } => Ok(vector(vec![
            s(kind),
            s("ok"),
            i(exit_code as isize),
            s(stdout),
            s(stderr),
        ])),
        TaskResult::Error(message) => Ok(vector(vec![s(kind), s("error"), s(message)])),
    }
}
