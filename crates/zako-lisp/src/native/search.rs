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
    prim(engine, &rt, "%buffer-search-all", |rt| {
        move |buffer: usize,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool,
              limit: usize|
              -> Result<SteelVal, SteelErr> {
            search_all(
                &rt,
                buffer,
                start..end,
                &query,
                case_sensitive,
                SearchMode::Literal,
                limit,
            )
        }
    });
    prim(engine, &rt, "%buffer-search-regexp-all", |rt| {
        move |buffer: usize,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool,
              limit: usize|
              -> Result<SteelVal, SteelErr> {
            search_all(
                &rt,
                buffer,
                start..end,
                &query,
                case_sensitive,
                SearchMode::Regexp,
                limit,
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

fn search_all(
    rt: &Runtime,
    buffer: usize,
    range: std::ops::Range<usize>,
    query: &str,
    case_sensitive: bool,
    mode: SearchMode,
    limit: usize,
) -> Result<SteelVal, SteelErr> {
    let id = buffer_from_u64(buffer as u64);
    let (length, text) = {
        let editor = rt.editor.lock();
        let target = editor.buffer(id).map_err(core_err)?;
        (target.len(), target.text())
    };
    if range.start > range.end || range.end > length {
        return Err(err("bad search range"));
    }
    let ranges = search::find_all_in(
        &text,
        range.start,
        range.end,
        query,
        case_sensitive,
        mode,
        limit,
    )
    .map_err(|error| err(invalid_regexp_message(error)))?;
    Ok(vector(
        ranges
            .into_iter()
            .map(|range| vector(vec![n(range.start.get()), n(range.end.get())]))
            .collect(),
    ))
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
