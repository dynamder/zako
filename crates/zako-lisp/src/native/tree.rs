//! Syntax-tree primitives for indentation and structural navigation.
//!
//! Everything here is grammar-agnostic: the natives expose context computed
//! from named nodes, and the major mode decides what it means. Nothing in this
//! file mentions Scheme forms.
//!
//! Positions cross the Steel boundary in display space. The grammar parses the
//! source projection, so each primitive converts on the way in and back on the
//! way out. A display position inside virtual text has no source counterpart
//! and is reported as an error instead of silently reading the wrong node.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::Buffer;
use zako_core::ids::buffer_from_u64;
use zako_core::pos::{CharPos, SourcePos};
use zako_core::virtuals::Bias;
use zako_lang::Tree;
use zako_lang::nav::NodeRange;
use zako_lang::parse::TreeSource;
use zako_lang::{indent, nav};

use super::register::prim;
use super::{b, err, i, n, s, vector};
use crate::runtime::Runtime;

fn id_of(value: usize) -> zako_core::BufferId {
    buffer_from_u64(value as u64)
}

/// Run `f` with a tree that matches the buffer's current version.
///
/// `focus` is a display position. A large buffer is parsed around its source
/// counterpart, and the closure gets a [`TreeSource`] whose positions are
/// relative to the parsed window.
pub(crate) fn with_tree<T>(
    rt: &Arc<Runtime>,
    buffer: usize,
    focus: Option<usize>,
    f: impl FnOnce(&Tree, &TreeSource<'_>, usize, &Buffer) -> T,
) -> Result<Option<T>, SteelErr> {
    let editor = rt.editor.lock();
    let id = id_of(buffer);
    let tab_width = editor.options.tab_width;
    let Some(handle) = editor.buffer(id).ok() else {
        return Err(err("no such buffer"));
    };
    let focus = focus.map(|display| {
        let display = CharPos::new(display.min(handle.len()));
        CharPos::new(handle.projection().source_of_display_clamped(display).get())
    });
    rt.lang
        .lock()
        .with_tree(id, handle, focus, tab_width, |tree, source| {
            f(tree, &source, tab_width, handle)
        })
        .map_err(|error| err(error.to_string()))
}

/// Convert a display position from Scheme into a position local to `source`.
pub(crate) fn tree_position(
    source: &TreeSource<'_>,
    buffer: &Buffer,
    display: usize,
) -> Result<CharPos, SteelErr> {
    source_position(buffer, display).map(|position| source.to_local(position))
}

pub(crate) fn display_start_of(source: &TreeSource<'_>, buffer: &Buffer, local: CharPos) -> usize {
    display_start(buffer, source.to_source(local))
}

pub(crate) fn display_end_of(source: &TreeSource<'_>, buffer: &Buffer, local: CharPos) -> usize {
    display_end(buffer, source.to_source(local))
}

/// Convert a display position from Scheme into a source position for the tree.
pub(crate) fn source_position(buffer: &Buffer, display: usize) -> Result<CharPos, SteelErr> {
    if display > buffer.len() {
        return Err(err("position is out of range"));
    }
    buffer
        .source_of_display(CharPos::new(display))
        .map(|pos| CharPos::new(pos.get()))
        .ok_or_else(|| err("position is not in real text"))
}

/// Convert a source position returned by the tree back to display space.
pub(crate) fn display_position(buffer: &Buffer, source: CharPos) -> usize {
    buffer
        .display_of_source_clamped(SourcePos::new(source.get()))
        .get()
}

/// Display position where a source range starts. `After` skips `Insert` text
/// sitting exactly on the boundary, so a leading hint is not part of the node.
pub(crate) fn display_start(buffer: &Buffer, source: CharPos) -> usize {
    buffer
        .display_of_source_biased(SourcePos::new(source.get()), Bias::After)
        .map(|pos| pos.get())
        .unwrap_or_else(|| display_position(buffer, source))
}

/// Display position where a source range ends; `Before` excludes a following hint.
pub(crate) fn display_end(buffer: &Buffer, source: CharPos) -> usize {
    buffer
        .display_of_source(SourcePos::new(source.get()))
        .map(|pos| pos.get())
        .unwrap_or_else(|| display_position(buffer, source))
}

fn display_range(source: &TreeSource<'_>, buffer: &Buffer, range: NodeRange) -> SteelVal {
    vector(vec![
        n(display_start_of(source, buffer, range.start)),
        n(display_end_of(source, buffer, range.end)),
    ])
}

fn display_full_range(buffer: &Buffer) -> SteelVal {
    vector(vec![
        n(display_start(buffer, CharPos::ZERO)),
        n(display_end(buffer, CharPos::new(buffer.source_len()))),
    ])
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%tree-indent-context", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let context = with_tree(
                &rt,
                buffer,
                Some(position),
                |tree, source, tab_width, handle| {
                    tree_position(source, handle, position).map(|position| {
                        indent::context_with_column_offset(
                            tree,
                            source.text(),
                            position,
                            tab_width,
                            source.column_offset(),
                        )
                    })
                },
            )?
            .transpose()?;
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
            let range = with_tree(&rt, buffer, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(
                    nav::node_at(tree, source.text(), position)
                        .map(|range| display_range(source, handle, range)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(range.unwrap_or_else(|| vector(vec![])))
        }
    });
    prim(engine, &rt, "%tree-node-parent", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let range = with_tree(&rt, buffer, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(nav::parent_with_root(tree, source.text(), position).map(
                    |(range, is_root)| {
                        if is_root {
                            display_full_range(handle)
                        } else {
                            display_range(source, handle, range)
                        }
                    },
                ))
            })?
            .transpose()?
            .flatten();
            Ok(range.unwrap_or_else(|| vector(vec![])))
        }
    });
    prim(engine, &rt, "%tree-node-kind", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let kind = with_tree(&rt, buffer, Some(position), |tree, source, _, handle| {
                tree_position(source, handle, position)
                    .map(|position| nav::kind_at(tree, source.text(), position).unwrap_or_default())
            })?
            .transpose()?
            .unwrap_or_default();
            Ok(s(kind))
        }
    });
    prim(engine, &rt, "%tree-forward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(
                    nav::forward(tree, source.text(), position)
                        .map(|pos| display_end_of(source, handle, pos)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(moved.unwrap_or(position))
        }
    });
    prim(engine, &rt, "%tree-backward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, Some(position), |tree, source, _, handle| {
                let position = tree_position(source, handle, position)?;
                Ok::<_, SteelErr>(
                    nav::backward(tree, source.text(), position)
                        .map(|pos| display_start_of(source, handle, pos)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(moved.unwrap_or(position))
        }
    });
}
