//! Syntax primitives. The scanner lives in `zako-core::syntax`; these wrappers
//! only move text across the Steel boundary. No parser state is stored here.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;
use zako_core::syntax;

use super::{b, core_err, i, n, s, vector};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn(
            "%parse-partial-sexp",
            move |id: usize, to: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let to = to.min(buffer.len());
                let text = buffer.rope.slice(0..to).to_string();
                let state = syntax::parse_partial(&text, to);
                Ok(vector(vec![
                    n(state.depth.max(0) as usize),
                    state.open.map(|pos| n(pos)).unwrap_or_else(|| i(-1)),
                    b(state.in_string),
                    b(state.in_comment),
                    n(state.arg_index),
                    state.first_arg.map(|pos| n(pos)).unwrap_or_else(|| i(-1)),
                    s(state.head.unwrap_or_default()),
                    b(state.head_is_list),
                ]))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%scan-sexps",
            move |id: usize, from: usize, count: isize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let text = buffer.rope.to_string();
                Ok(match syntax::scan_sexps(&text, from, count) {
                    Some(pos) => n(pos),
                    None => i(-1),
                })
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%matching-paren",
            move |id: usize, pos: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let text = buffer.rope.to_string();
                Ok(match syntax::matching_paren(&text, pos) {
                    Some(pos) => n(pos),
                    None => i(-1),
                })
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%defun-bounds",
            move |id: usize, pos: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let text = buffer.rope.to_string();
                Ok(match syntax::defun_bounds(&text, pos) {
                    Some((start, end)) => vector(vec![n(start), n(end)]),
                    None => vector(Vec::new()),
                })
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%check-parens",
            move |id: usize| -> Result<SteelVal, SteelErr> {
                let editor = rt.editor.lock();
                let buffer = editor.buffer(id_of(id)).map_err(core_err)?;
                let text = buffer.rope.to_string();
                match syntax::check_parens(&text) {
                    Ok(()) => Ok(vector(vec![b(true), i(-1)])),
                    Err(pos) => Ok(vector(vec![b(false), n(pos)])),
                }
            },
        );
    }
}
