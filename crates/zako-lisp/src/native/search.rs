//! Literal and regexp search primitives. The matcher is pure; this module
//! only converts the result to char positions and a Steel vector.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::ids::buffer_from_u64;

use super::register::prim;
use super::{core_err, err, n, s, vector};
use crate::runtime::Runtime;
use crate::search::{self, SearchMode};

#[derive(Clone, Copy)]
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
                SearchMode::Literal,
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
                SearchMode::Literal,
                Direction::Backward,
            )
        }
    });
    prim(engine, &rt, "%buffer-search-regexp-forward", |rt| {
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
                SearchMode::Regexp,
                Direction::Forward,
            )
        }
    });
    prim(engine, &rt, "%buffer-search-regexp-backward", |rt| {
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
                SearchMode::Regexp,
                Direction::Backward,
            )
        }
    });
    prim(engine, &rt, "%buffer-regexp-groups", |rt| {
        move |buffer: usize,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool|
              -> Result<SteelVal, SteelErr> {
            let text = rt
                .editor
                .lock()
                .buffer(buffer_from_u64(buffer as u64))
                .map_err(core_err)?
                .text();
            match search::groups_at(&text, start, end, &query, case_sensitive) {
                Ok(Some(groups)) => Ok(vector(groups.into_iter().map(s).collect())),
                Ok(None) => Ok(vector(Vec::new())),
                Err(error) => Err(err(invalid_regexp_message(error))),
            }
        }
    });
}

fn search(
    rt: &Runtime,
    buffer: usize,
    start: usize,
    query: &str,
    case_sensitive: bool,
    mode: SearchMode,
    direction: Direction,
) -> Result<SteelVal, SteelErr> {
    let text = rt
        .editor
        .lock()
        .buffer(buffer_from_u64(buffer as u64))
        .map_err(core_err)?
        .text();
    let found = match direction {
        Direction::Forward => search::find_forward(&text, start, query, case_sensitive, mode),
        Direction::Backward => search::find_backward(&text, start, query, case_sensitive, mode),
    };
    match found {
        Ok(Some(range)) => Ok(vector(vec![n(range.start.get()), n(range.end.get())])),
        Ok(None) => Ok(vector(Vec::new())),
        Err(error) => Err(err(invalid_regexp_message(error))),
    }
}

fn invalid_regexp_message(error: regex::Error) -> String {
    let text = error.to_string();
    let detail = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("invalid pattern")
        .trim();
    format!("Invalid regexp: {detail}")
}
