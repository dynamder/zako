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
    f: impl FnOnce(&Tree, &str, usize, &Buffer) -> T,
) -> Result<Option<T>, SteelErr> {
    let editor = rt.editor.lock();
    let id = id_of(buffer);
    let tab_width = editor.options.tab_width;
    let Some(handle) = editor.buffer(id).ok() else {
        return Err(err("no such buffer"));
    };
    rt.lang
        .lock()
        .with_tree(id, handle, |tree, text| f(tree, text, tab_width, handle))
        .map_err(|error| err(error.to_string()))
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

fn display_range(buffer: &Buffer, range: NodeRange) -> SteelVal {
    vector(vec![
        n(display_start(buffer, range.start)),
        n(display_end(buffer, range.end)),
    ])
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%tree-indent-context", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let context = with_tree(&rt, buffer, |tree, text, tab_width, handle| {
                source_position(handle, position)
                    .map(|position| indent::context(tree, text, position, tab_width))
            })?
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
            let range = with_tree(&rt, buffer, |tree, text, _, handle| {
                let position = source_position(handle, position)?;
                Ok::<_, SteelErr>(
                    nav::node_at(tree, text, position).map(|range| display_range(handle, range)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(range.unwrap_or_else(|| vector(vec![])))
        }
    });
    prim(engine, &rt, "%tree-node-parent", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let range = with_tree(&rt, buffer, |tree, text, _, handle| {
                let position = source_position(handle, position)?;
                Ok::<_, SteelErr>(
                    nav::parent(tree, text, position).map(|range| display_range(handle, range)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(range.unwrap_or_else(|| vector(vec![])))
        }
    });
    prim(engine, &rt, "%tree-node-kind", |rt| {
        move |buffer: usize, position: usize| -> Result<SteelVal, SteelErr> {
            let kind = with_tree(&rt, buffer, |tree, text, _, handle| {
                source_position(handle, position)
                    .map(|position| nav::kind_at(tree, text, position).unwrap_or_default())
            })?
            .transpose()?
            .unwrap_or_default();
            Ok(s(kind))
        }
    });
    prim(engine, &rt, "%tree-forward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, |tree, text, _, handle| {
                let position = source_position(handle, position)?;
                Ok::<_, SteelErr>(
                    nav::forward(tree, text, position).map(|pos| display_position(handle, pos)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(moved.unwrap_or(position))
        }
    });
    prim(engine, &rt, "%tree-backward-node", |rt| {
        move |buffer: usize, position: usize| -> Result<usize, SteelErr> {
            let moved = with_tree(&rt, buffer, |tree, text, _, handle| {
                let position = source_position(handle, position)?;
                Ok::<_, SteelErr>(
                    nav::backward(tree, text, position).map(|pos| display_position(handle, pos)),
                )
            })?
            .transpose()?
            .flatten();
            Ok(moved.unwrap_or(position))
        }
    });
}
