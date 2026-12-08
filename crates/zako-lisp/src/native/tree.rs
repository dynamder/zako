//! Syntax-tree primitives for indentation and structural navigation.
//!
//! Everything here is grammar-agnostic: the natives expose context computed
//! from named nodes, and the major mode decides what it means. Nothing in this
//! file mentions Scheme forms.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;
use zako_lang::Tree;
use zako_lang::{indent, nav};

use super::{b, err, i, n, s, vector};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

/// Run `f` with a tree that matches the buffer's current version.
pub(crate) fn with_tree<T>(
    rt: &Arc<Runtime>,
    buffer: usize,
    f: impl FnOnce(&Tree, &str, usize) -> T,
) -> Result<Option<T>, SteelErr> {
    let editor = rt.editor.lock();
    let id = id_of(buffer);
    let tab_width = editor.options.tab_width;
    let Some(handle) = editor.buffers.get(id) else {
        return Err(err("no such buffer"));
    };
    Ok(rt
        .lang
        .lock()
        .with_tree(id, handle, |tree, text| f(tree, text, tab_width)))
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-indent-context",
            move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
                let context = with_tree(&rt, buffer, |tree, text, tab_width| {
                    indent::context(tree, text, position, tab_width)
                })?;
                let Some(context) = context else {
                    return Ok(vector(vec![]));
                };
                Ok(vector(vec![
                    i(context
                        .open_column
                        .map(|column| column as isize)
                        .unwrap_or(-1)),
                    i(context
                        .first_arg_column
                        .map(|column| column as isize)
                        .unwrap_or(-1)),
                    s(context.head),
                    n(context.completed_after_head),
                    b(context.head_is_branch),
                    b(context.in_multiline_token),
                ]))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-node-range",
            move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
                let range = with_tree(&rt, buffer, |tree, text, _| {
                    nav::node_at(tree, text, position)
                })?;
                Ok(match range.flatten() {
                    Some(range) => vector(vec![n(range.start), n(range.end)]),
                    None => vector(vec![]),
                })
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-node-parent",
            move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
                let range = with_tree(&rt, buffer, |tree, text, _| {
                    nav::parent(tree, text, position)
                })?;
                Ok(match range.flatten() {
                    Some(range) => vector(vec![n(range.start), n(range.end)]),
                    None => vector(vec![]),
                })
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-node-kind",
            move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
                let kind = with_tree(&rt, buffer, |tree, text, _| {
                    nav::kind_at(tree, text, position)
                })?;
                Ok(s(kind.flatten().unwrap_or_default()))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-forward-node",
            move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
                let moved = with_tree(&rt, buffer, |tree, text, _| {
                    nav::forward(tree, text, position)
                })?;
                Ok(moved.flatten().unwrap_or(position))
            },
        );
    }
    {
        let rt = rt.clone();
        engine.register_fn(
            "%tree-backward-node",
            move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
                let moved = with_tree(&rt, buffer, |tree, text, _| {
                    nav::backward(tree, text, position)
                })?;
                Ok(moved.flatten().unwrap_or(position))
            },
        );
    }
}
