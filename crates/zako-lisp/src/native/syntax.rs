//! Syntax primitives backed by the tree-sitter parse of the buffer.
//!
//! The old hand-written scanner is gone; these wrappers only move positions
//! and plain data across the Steel boundary.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_lang::sexp;

use super::register::prim;
use super::tree::with_tree;
use super::{b, i, n, s, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%parse-partial-sexp", |rt| {
        move |id: usize, to: usize| -> Result<SteelVal, SteelErr> {
            let state = with_tree(&rt, id, |tree, text, _| sexp::parse_state(tree, text, to))?
                .unwrap_or_default();
            Ok(vector(vec![
                n(state.depth),
                state.open.map(n).unwrap_or_else(|| i(-1)),
                b(state.in_string),
                b(state.in_comment),
                n(state.arg_index),
                state.first_arg.map(n).unwrap_or_else(|| i(-1)),
                s(state.head.unwrap_or_default()),
                b(state.head_is_list),
            ]))
        }
    });
    prim(engine, &rt, "%scan-sexps", |rt| {
        move |id: usize, from: usize, count: isize| -> Result<SteelVal, SteelErr> {
            let position = with_tree(&rt, id, |tree, text, _| {
                sexp::scan_sexps(tree, text, from, count)
            })?;
            Ok(match position.flatten() {
                Some(pos) => n(pos),
                None => i(-1),
            })
        }
    });
    prim(engine, &rt, "%matching-paren", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let matched = with_tree(&rt, id, |tree, text, _| {
                sexp::matching_paren(tree, text, position)
            })?;
            Ok(match matched.flatten() {
                Some(pos) => n(pos),
                None => i(-1),
            })
        }
    });
    prim(engine, &rt, "%defun-bounds", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let bounds = with_tree(&rt, id, |tree, text, _| {
                sexp::defun_bounds(tree, text, position)
            })?;
            Ok(match bounds.flatten() {
                Some((start, end)) => vector(vec![n(start), n(end)]),
                None => vector(Vec::new()),
            })
        }
    });
    prim(engine, &rt, "%buffer-sexp-before", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let found = with_tree(&rt, id, |tree, text, _| {
                sexp::sexp_before(tree, text, position)
                    .map(|(start, end)| (start, char_slice(text, start, end)))
            })?;
            Ok(match found.flatten() {
                Some((start, text)) => vector(vec![b(true), s(text), n(start)]),
                None => vector(vec![b(false)]),
            })
        }
    });
    prim(engine, &rt, "%check-parens", |rt| {
        move |id: usize| -> Result<SteelVal, SteelErr> {
            let result = with_tree(&rt, id, |tree, text, _| sexp::check_parens(tree, text))?;
            match result {
                Some(Err(pos)) => Ok(vector(vec![b(false), n(pos)])),
                Some(Ok(())) | None => Ok(vector(vec![b(true), i(-1)])),
            }
        }
    });
}

fn char_slice(text: &str, start: usize, end: usize) -> String {
    text.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}
