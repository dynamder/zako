//! Syntax-tree primitives for indentation and structural navigation.
//!
//! Everything here is grammar-agnostic: the natives expose context computed
//! from named nodes, and the major mode decides what it means. Nothing in this
//! file mentions Scheme forms.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;
use zako_core::pos::CharPos;
use zako_lang::Tree;
use zako_lang::{indent, nav};

use super::register::prim;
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
    let Some(handle) = editor.buffer(id).ok() else {
        return Err(err("no such buffer"));
    };
    rt.lang
        .lock()
        .with_tree(id, handle, |tree, text| f(tree, text, tab_width))
        .map_err(|error| err(error.to_string()))
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%tree-indent-context", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let context = with_tree(&rt, buffer, |tree, text, tab_width| {
                indent::context(tree, text, CharPos::new(position), tab_width)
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
        }
    });
    prim(engine, &rt, "%tree-node-range", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let range = with_tree(&rt, buffer, |tree, text, _| {
                nav::node_at(tree, text, CharPos::new(position))
            })?;
            Ok(match range.flatten() {
                Some(range) => vector(vec![n(range.start.get()), n(range.end.get())]),
                None => vector(vec![]),
            })
        }
    });
    prim(engine, &rt, "%tree-node-parent", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let range = with_tree(&rt, buffer, |tree, text, _| {
                nav::parent(tree, text, CharPos::new(position))
            })?;
            Ok(match range.flatten() {
                Some(range) => vector(vec![n(range.start.get()), n(range.end.get())]),
                None => vector(vec![]),
            })
        }
    });
    prim(engine, &rt, "%tree-node-kind", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let kind = with_tree(&rt, buffer, |tree, text, _| {
                nav::kind_at(tree, text, CharPos::new(position))
            })?;
            Ok(s(kind.flatten().unwrap_or_default()))
        }
    });
    prim(engine, &rt, "%tree-forward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, |tree, text, _| {
                nav::forward(tree, text, CharPos::new(position))
            })?;
            Ok(moved.flatten().map(CharPos::get).unwrap_or(position))
        }
    });
    prim(engine, &rt, "%tree-backward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, |tree, text, _| {
                nav::backward(tree, text, CharPos::new(position))
            })?;
            Ok(moved.flatten().map(CharPos::get).unwrap_or(position))
        }
    });
}
