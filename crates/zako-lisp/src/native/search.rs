//! Literal and regexp search primitives. Searches are region-local: a Real
//! search never crosses a virtual span and a Virtual search only sees the span
//! text. The matcher is pure; this module translates between region text and
//! display positions.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::pos::{CharPos, CharRange, RealPos};
use zako_core::{Bias, Buffer, CoreError, Region};

use super::buffer::visible_buffer_id;
use super::register::prim;
use super::{core_err, err, n, s, usize_arg, vector};
use crate::runtime::Runtime;
use crate::search::{self, SearchMode};

#[derive(Clone, Copy)]
enum Direction {
    Forward,
    Backward,
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%buffer-search-forward", |rt| {
        move |buffer: i64,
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
        move |buffer: i64,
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
        move |buffer: i64,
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
        move |buffer: i64,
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
        move |buffer: i64,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool,
              limit: i64|
              -> Result<SteelVal, SteelErr> {
            let limit = usize_arg("search limit", limit)?;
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
        move |buffer: i64,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool,
              limit: i64|
              -> Result<SteelVal, SteelErr> {
            let limit = usize_arg("search limit", limit)?;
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
        move |buffer: i64,
              start: usize,
              end: usize,
              query: String,
              case_sensitive: bool|
              -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let target = editor.buffer(id).map_err(core_err)?;
            if start > end || end > target.len() {
                return Err(core_err(CoreError::BadRange {
                    start,
                    end,
                    len: target.len(),
                }));
            }
            let (text, start, end) = match target.point_region() {
                Region::Real => {
                    let start = target
                        .real_of_display(CharPos::new(start))
                        .ok_or_else(|| core_err(CoreError::RegionMismatch))?;
                    let end = target
                        .real_of_display(CharPos::new(end))
                        .ok_or_else(|| core_err(CoreError::RegionMismatch))?;
                    (target.real_text(), start.get(), end.get())
                }
                Region::Virtual(id) => {
                    let span = target
                        .spans
                        .get(id)
                        .ok_or_else(|| core_err(CoreError::StaleUndoTarget))?;
                    if !span.access.enterable()
                        || start < span.range.start.get()
                        || end > span.range.end.get()
                    {
                        return Err(core_err(CoreError::RegionMismatch));
                    }
                    let text = target
                        .span_text(id)
                        .ok_or_else(|| core_err(CoreError::StaleUndoTarget))?;
                    let offset = span.range.start.get();
                    (text, start - offset, end - offset)
                }
            };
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
    buffer: i64,
    start: usize,
    query: &str,
    case_sensitive: bool,
    mode: SearchMode,
    direction: Direction,
) -> Result<SteelVal, SteelErr> {
    let id = visible_buffer_id(rt, buffer)?;
    let editor = rt.editor.lock();
    let target = editor.buffer(id).map_err(core_err)?;
    let found = match target.point_region() {
        Region::Real => {
            let Some(from) = target.real_of_display(CharPos::new(start)) else {
                return Ok(vector(Vec::new()));
            };
            let text = target.real_text();
            search_real(
                target,
                &text,
                from.get(),
                query,
                case_sensitive,
                mode,
                direction,
            )
        }
        Region::Virtual(id) => {
            let Some(span) = target.spans.get(id) else {
                return Ok(vector(Vec::new()));
            };
            let Some(text) = target.span_text(id) else {
                return Ok(vector(Vec::new()));
            };
            let offset = start
                .saturating_sub(span.range.start.get())
                .min(text.chars().count());
            let found = match direction {
                Direction::Forward => {
                    search::find_forward(&text, offset, query, case_sensitive, mode)
                }
                Direction::Backward => {
                    search::find_backward(&text, offset, query, case_sensitive, mode)
                }
            };
            found.map(|range| {
                range.map(|range| {
                    CharRange::new(
                        span.range.start + range.start.get(),
                        span.range.start + range.end.get(),
                    )
                })
            })
        }
    };
    match found {
        Ok(Some(range)) => Ok(vector(vec![n(range.start.get()), n(range.end.get())])),
        Ok(None) => Ok(vector(Vec::new())),
        Err(error) => Err(err(invalid_regexp_message(error))),
    }
}

fn search_real(
    target: &Buffer,
    text: &str,
    start: usize,
    query: &str,
    case_sensitive: bool,
    mode: SearchMode,
    direction: Direction,
) -> Result<Option<CharRange>, regex::Error> {
    let mut cursor = start;
    loop {
        let found = match direction {
            Direction::Forward => search::find_forward(text, cursor, query, case_sensitive, mode)?,
            Direction::Backward => {
                search::find_backward(text, cursor, query, case_sensitive, mode)?
            }
        };
        let Some(range) = found else {
            return Ok(None);
        };
        if let Some(display) = map_real_match(target, range) {
            return Ok(Some(display));
        }
        match direction {
            Direction::Forward => {
                cursor = range.end.get().max(cursor.saturating_add(1));
                if cursor >= text.chars().count() {
                    return Ok(None);
                }
            }
            Direction::Backward => {
                if range.start.get() == 0 {
                    return Ok(None);
                }
                cursor = range.start.get();
            }
        }
    }
}

fn search_all(
    rt: &Runtime,
    buffer: i64,
    range: std::ops::Range<usize>,
    query: &str,
    case_sensitive: bool,
    mode: SearchMode,
    limit: usize,
) -> Result<SteelVal, SteelErr> {
    let id = visible_buffer_id(rt, buffer)?;
    let editor = rt.editor.lock();
    let target = editor.buffer(id).map_err(core_err)?;
    let found: Vec<CharRange> = match target.point_region() {
        Region::Real => {
            let Some(start) = real_offset_after(target, CharPos::new(range.start)) else {
                return Ok(vector(Vec::new()));
            };
            let Some(end) = real_offset_before(target, CharPos::new(range.end)) else {
                return Ok(vector(Vec::new()));
            };
            let text = target.real_text();
            search::find_all_in(
                &text,
                start.get(),
                end.get(),
                query,
                case_sensitive,
                mode,
                limit,
            )
            .map_err(|error| err(invalid_regexp_message(error)))?
            .into_iter()
            .filter_map(|range| map_real_match(target, range))
            .collect()
        }
        Region::Virtual(id) => {
            let Some(span) = target.spans.get(id) else {
                return Ok(vector(Vec::new()));
            };
            let Some(text) = target.span_text(id) else {
                return Ok(vector(Vec::new()));
            };
            let offset = span.range.start.get();
            let start = range.start.saturating_sub(offset).min(text.chars().count());
            let end = range.end.saturating_sub(offset).min(text.chars().count());
            search::find_all_in(&text, start, end, query, case_sensitive, mode, limit)
                .map_err(|error| err(invalid_regexp_message(error)))?
                .into_iter()
                .map(|range| {
                    CharRange::new(
                        span.range.start + range.start.get(),
                        span.range.start + range.end.get(),
                    )
                })
                .collect()
        }
    };
    Ok(vector(
        found
            .into_iter()
            .map(|range| vector(vec![n(range.start.get()), n(range.end.get())]))
            .collect(),
    ))
}

/// Real offset that starts at or after a display position. A position inside a
/// virtual span is moved to the span end, where real text resumes.
fn real_offset_after(target: &Buffer, pos: CharPos) -> Option<RealPos> {
    if let Some(real) = target.real_of_display(pos) {
        return Some(real);
    }
    let span = target.spans.span_at(pos)?;
    target.real_of_display(span.range.end)
}

/// Real offset that ends at or before a display position. A position inside a
/// virtual span is moved back to the span start, where real text stops.
fn real_offset_before(target: &Buffer, pos: CharPos) -> Option<RealPos> {
    if let Some(real) = target.real_of_display(pos) {
        return Some(real);
    }
    let span = target.spans.span_at(pos)?;
    target.real_of_display(span.range.start)
}

/// Map a match in real text back to display positions. The match must sit in a
/// single real segment; a match that jumps over a virtual span is rejected.
fn map_real_match(target: &Buffer, range: CharRange) -> Option<CharRange> {
    if range.start == range.end {
        let pos = target.display_of_real(RealPos::new(range.start.get()), Bias::Before)?;
        return Some(CharRange::new(pos, pos));
    }
    let start = target.display_of_real(RealPos::new(range.start.get()), Bias::After)?;
    let end = target.display_of_real(RealPos::new(range.end.get()), Bias::Before)?;
    if start >= end || target.spans.overlapping(start, end).next().is_some() {
        return None;
    }
    Some(CharRange::new(start, end))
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
