//! Task primitives. Scheme gets opaque ids; results come back as vectors.

use std::sync::Arc;
use std::time::Duration;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;

use super::register::prim;
use super::{core_err, err, n, s, vector};
use crate::lsp::{char_at, uri_to_path};
use crate::runtime::Runtime;
use crate::task::{TaskResult, WaitOutcome};

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%task-spawn-sleep", |rt| {
        move |ms: usize| -> usize {
            let (id, _task) = rt.start_task("sleep");
            let runtime = rt.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms as u64));
                runtime.finish_task(id, TaskResult::Done);
            });
            id as usize
        }
    });
    prim(engine, &rt, "%task-await", |rt| {
        move |id: usize| -> Result<SteelVal, SteelErr> {
            match rt.await_task(id as u64) {
                Some((_, WaitOutcome::Interrupted)) => Err(err("Interrupted by user")),
                Some((kind, WaitOutcome::Done(result))) => task_value(&rt, &kind, result),
                None => Err(err(format!("no such task: {id}"))),
            }
        }
    });
    prim(engine, &rt, "%task-take-result", |rt| {
        move |id: usize| -> Result<SteelVal, SteelErr> {
            match rt.take_task(id as u64) {
                Some((kind, result)) => task_value(&rt, &kind, result),
                None => Ok(vector(vec![])),
            }
        }
    });
    prim(engine, &rt, "%task-cancel", |rt| {
        move |id: usize| {
            rt.cancel_task(id as u64);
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
            let path = uri_to_path(&target.uri)
                .ok_or_else(|| err(format!("unsupported URI: {}", target.uri)))?;
            let mut editor = rt.editor.lock();
            let buffer_id = editor.open_file(&path).map_err(core_err)?;
            let buffer = editor
                .buffers
                .get(buffer_id)
                .ok_or_else(|| err("opened buffer vanished"))?;
            let start = char_at(buffer, target.start.0, target.start.1);
            let end = char_at(buffer, target.end.0, target.end.1);
            Ok(vector(vec![
                s(kind),
                s("ok"),
                n(key_to_u64(buffer_id) as usize),
                n(start),
                n(end),
            ]))
        }
        TaskResult::Error(message) => Ok(vector(vec![s(kind), s("error"), s(message)])),
    }
}
