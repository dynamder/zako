//! Syntax primitives backed by the tree-sitter parse of the buffer.
//!
//! The old hand-written scanner is gone; these wrappers only move positions
//! and plain data across the Steel boundary. Positions are display-space on
//! the Scheme side and source-space inside the grammar, so every primitive
//! converts at the boundary.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::pos::CharPos;
use zako_lang::sexp;

use super::register::prim;
use super::tree::{display_end_of, display_start_of, tree_position, with_tree};
use super::{b, i, n, s, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%parse-partial-sexp", |rt| {
        move |id: usize, to: usize| -> Result<SteelVal, SteelErr> {
            let state = with_tree(&rt, id, Some(to), |tree, source, _, handle| {
                let to = tree_position(source, handle, to)?;
                let state = sexp::parse_state(tree, source.text(), to);
                Ok::<_, SteelErr>((
                    state.depth,
                    state.open.map(|pos| display_start_of(source, handle, pos)),
                    state.in_string,
                    state.in_comment,
                    state.arg_index,
                    state
                        .first_arg
                        .map(|pos| display_start_of(source, handle, pos)),
                    state.head.unwrap_or_default(),
                    state.head_is_list,
                ))
            })?
            .transpose()?;
            let (depth, open, in_string, in_comment, arg_index, first_arg, head, head_is_list) =
                state.unwrap_or((0, None, false, false, 0, None, String::new(), false));
            Ok(vector(vec![
                n(depth),
                open.map(n).unwrap_or_else(|| i(-1)),
                b(in_string),
                b(in_comment),
                n(arg_index),
                first_arg.map(n).unwrap_or_else(|| i(-1)),
                s(head),
                b(head_is_list),
            ]))
        }
    });
    prim(engine, &rt, "%scan-sexps", |rt| {
        move |id: usize, from: usize, count: isize| -> Result<SteelVal, SteelErr> {
            let position = with_tree(&rt, id, Some(from), |tree, source, _, handle| {
                let from = tree_position(source, handle, from)?;
                Ok::<_, SteelErr>(
                    sexp::scan_sexps(tree, source.text(), from, count).map(|pos| {
                        if count < 0 {
                            display_start_of(source, handle, pos)
                        } else {
                            display_end_of(source, handle, pos)
                        }
                    }),
                )
            })?
            .transpose()?
            .flatten();
            Ok(match position {
                Some(pos) => n(pos),
                None => i(-1),
            })
        }
    });
    prim(engine, &rt, "%matching-paren", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let matched = with_tree(&rt, id, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(
                    sexp::matching_paren(tree, source.text(), position)
                        .map(|pos| display_start_of(source, handle, pos)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(match matched {
                Some(pos) => n(pos),
                None => i(-1),
            })
        }
    });
    prim(engine, &rt, "%defun-bounds", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let bounds = with_tree(&rt, id, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(sexp::defun_bounds(tree, source.text(), position).map(
                    |(start, end)| {
                        (
                            display_start_of(source, handle, start),
                            display_end_of(source, handle, end),
                        )
                    },
                ))
            })?
            .transpose()?
            .flatten();
            Ok(match bounds {
                Some((start, end)) => vector(vec![n(start), n(end)]),
                None => vector(Vec::new()),
            })
        }
    });
    prim(engine, &rt, "%buffer-sexp-before", |rt| {
        move |id: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let found = with_tree(&rt, id, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(sexp::sexp_before(tree, source.text(), position).map(
                    |(start, end)| {
                        (
                            display_start_of(source, handle, start),
                            char_slice(source.text(), start, end),
                        )
                    },
                ))
            })?
            .transpose()?
            .flatten();
            Ok(match found {
                Some((start, text)) => vector(vec![b(true), s(text), n(start)]),
                None => vector(vec![b(false)]),
            })
        }
    });
    prim(engine, &rt, "%check-parens", |rt| {
        move |id: usize| -> Result<SteelVal, SteelErr> {
            let result = with_tree(&rt, id, None, |tree, source, _, handle| {
                sexp::check_parens(tree, source.text())
                    .map_err(|pos| display_start_of(source, handle, pos))
            })?;
            match result {
                Some(Err(pos)) => Ok(vector(vec![b(false), n(pos)])),
                Some(Ok(())) | None => Ok(vector(vec![b(true), i(-1)])),
            }
        }
    });
}

fn char_slice(text: &str, start: CharPos, end: CharPos) -> String {
    text.chars()
        .skip(start.get())
        .take(end.get().saturating_sub(start.get()))
        .collect()
}
