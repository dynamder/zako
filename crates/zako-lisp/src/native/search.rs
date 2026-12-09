//! Literal search primitives. The matcher is pure; this module only converts
//! the result to char positions and a Steel vector.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;

use super::register::prim;
use super::{core_err, n, vector};
use crate::runtime::Runtime;
use crate::search;

enum Direction {
    Forward,
    Backward,
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%buffer-search-forward", |rt| {
        move |buffer: usize,
              start: usize,
              query: String,
              case_sensitive: bool|
              -> Result<SteelVal, SteelErr> {
            search(
                &rt,
                buffer,
                start,
                &query,
                case_sensitive,
                Direction::Forward,
            )
        }
    });
    prim(engine, &rt, "%buffer-search-backward", |rt| {
        move |buffer: usize,
              start: usize,
              query: String,
              case_sensitive: bool|
              -> Result<SteelVal, SteelErr> {
            search(
                &rt,
                buffer,
                start,
                &query,
                case_sensitive,
                Direction::Backward,
            )
        }
    });
}

fn search(
    rt: &Runtime,
    buffer: usize,
    start: usize,
    query: &str,
    case_sensitive: bool,
    direction: Direction,
) -> Result<SteelVal, SteelErr> {
    let text = rt
        .editor
        .lock()
        .buffer(buffer_from_u64(buffer as u64))
        .map_err(core_err)?
        .text();
    let found = match direction {
        Direction::Forward => search::find_forward(&text, start, query, case_sensitive),
        Direction::Backward => search::find_backward(&text, start, query, case_sensitive),
    };
    Ok(match found {
        Some(range) => vector(vec![n(range.start.get()), n(range.end.get())]),
        None => vector(Vec::new()),
    })
}
