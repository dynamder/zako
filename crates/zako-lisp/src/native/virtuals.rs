//! Virtual content primitives: provider-created spans and the read-only
//! projections that language/UI code needs. Positions are display char indices
//! unless a name says `source`.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::virtuals::{Region, SpanId, VirtualAccess};
use zako_core::{CharPos, FaceId, SourcePos};

use super::buffer::visible_buffer_id;
use super::register::prim;
use super::{core_err, err, n, vector};
use crate::runtime::Runtime;

fn span_id(value: i64) -> Result<SpanId, SteelErr> {
    u32::try_from(value)
        .map(SpanId::new)
        .map_err(|_| err(format!("virtual span id out of range: {value}")))
}

fn access(editable: bool, enterable: bool) -> Result<VirtualAccess, SteelErr> {
    if editable {
        if enterable {
            Ok(VirtualAccess::Editable)
        } else {
            Err(err("editable virtual content must be enterable"))
        }
    } else {
        Ok(VirtualAccess::ReadOnly { enterable })
    }
}

fn face(rt: &Runtime, name: &str) -> Result<Option<FaceId>, SteelErr> {
    if name.is_empty() {
        return Ok(None);
    }
    rt.editor
        .lock()
        .faces
        .id(name)
        .map(Some)
        .ok_or_else(|| err(format!("unknown face: {name}")))
}

fn region_value(region: Region) -> SteelVal {
    match region {
        Region::Real => SteelVal::BoolV(false),
        Region::Virtual(id) => n(id.get() as usize),
    }
}

/// Char range of a source line's contents, excluding its trailing newline.
fn source_line_range(text: &str, line: usize) -> Option<(usize, usize)> {
    let mut current = 0;
    let mut start = 0;
    let mut length = 0;
    for (index, character) in text.chars().enumerate() {
        length = index + 1;
        if character == '\n' {
            if current == line {
                return Some((start, index));
            }
            current += 1;
            start = index + 1;
        }
    }
    (current == line).then_some((start, length))
}

fn parse_region(value: &SteelVal) -> Result<Region, SteelErr> {
    match value {
        SteelVal::BoolV(false) => Ok(Region::Real),
        SteelVal::IntV(id) if *id >= 0 => span_id(*id as i64).map(Region::Virtual),
        _ => Err(err("region must be #f or a virtual span id")),
    }
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%virtual-insert", |rt| {
        move |buffer: i64,
              at: usize,
              text: String,
              face_name: String,
              editable: bool,
              enterable: bool|
              -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let face = face(&rt, &face_name)?;
            let access = access(editable, enterable)?;
            let mut editor = rt.editor.lock();
            let id = editor
                .buffer_mut(buffer)
                .map_err(core_err)?
                .add_insert_span(CharPos::new(at), &text, face, access)
                .map_err(core_err)?;
            Ok(id.get() as usize)
        }
    });
    prim(engine, &rt, "%virtual-replace", |rt| {
        move |buffer: i64,
              source_start: usize,
              source_end: usize,
              text: String,
              face_name: String,
              editable: bool,
              enterable: bool|
              -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let face = face(&rt, &face_name)?;
            let access = access(editable, enterable)?;
            let mut editor = rt.editor.lock();
            let id = editor
                .buffer_mut(buffer)
                .map_err(core_err)?
                .add_replace_span(
                    SourcePos::new(source_start),
                    SourcePos::new(source_end),
                    &text,
                    face,
                    access,
                )
                .map_err(core_err)?;
            Ok(id.get() as usize)
        }
    });
    prim(engine, &rt, "%virtual-remove", |rt| {
        move |buffer: i64, id: i64| -> Result<bool, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id = span_id(id)?;
            rt.editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .remove_span(id)
                .map_err(core_err)?;
            Ok(true)
        }
    });
    prim(engine, &rt, "%virtual-policy!", |rt| {
        move |buffer: i64, id: i64, editable: bool, enterable: bool| -> Result<(), SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id = span_id(id)?;
            let access = access(editable, enterable)?;
            rt.editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .set_span_access(id, access)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%virtual-text", |rt| {
        move |buffer: i64, id: i64| -> Result<String, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id = span_id(id)?;
            rt.editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .span_text(id)
                .ok_or_else(|| {
                    core_err(zako_core::CoreError::Virtual(
                        zako_core::VirtualError::UnknownSpan(id.get()),
                    ))
                })
        }
    });
    prim(engine, &rt, "%virtual-range", |rt| {
        move |buffer: i64, id: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id = span_id(id)?;
            let editor = rt.editor.lock();
            let span = editor.buffer(buffer).map_err(core_err)?.spans.get(id);
            Ok(match span {
                Some(span) => vector(vec![n(span.range.start.get()), n(span.range.end.get())]),
                None => vector(Vec::new()),
            })
        }
    });
    prim(engine, &rt, "%virtual-source-range", |rt| {
        move |buffer: i64, id: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let id = span_id(id)?;
            let editor = rt.editor.lock();
            let target = editor.buffer(buffer).map_err(core_err)?;
            let span = target.span(id).ok_or_else(|| err("no such virtual span"))?;
            if let Some(range) = target.projection().source_range_of_span(id) {
                return Ok(vector(vec![n(range.start.get()), n(range.end.get())]));
            }
            let start = target
                .source_of_display(span.range.start)
                .ok_or_else(|| err("virtual span has no source position"))?;
            let end = start.get() + span.source_len();
            Ok(vector(vec![n(start.get()), n(end)]))
        }
    });
    prim(engine, &rt, "%virtual-span-at", |rt| {
        move |buffer: i64, pos: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let span = editor
                .buffer(buffer)
                .map_err(core_err)?
                .spans
                .span_at(CharPos::new(pos));
            Ok(match span {
                Some(span) => n(span.id.get() as usize),
                None => SteelVal::BoolV(false),
            })
        }
    });
    prim(engine, &rt, "%source-text", |rt| {
        move |buffer: i64| -> Result<String, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            Ok(rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .source_text())
        }
    });
    prim(engine, &rt, "%source-line-range", |rt| {
        move |buffer: i64, line: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let text = rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .source_text();
            Ok(match source_line_range(&text, line) {
                Some((start, end)) => vector(vec![n(start), n(end)]),
                None => vector(Vec::new()),
            })
        }
    });
    prim(engine, &rt, "%source-pos", |rt| {
        move |buffer: i64, display_pos: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let pos = rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .source_of_display(CharPos::new(display_pos));
            Ok(match pos {
                Some(pos) => n(pos.get()),
                None => SteelVal::BoolV(false),
            })
        }
    });
    prim(engine, &rt, "%display-pos", |rt| {
        move |buffer: i64, source_pos: usize| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let pos = rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .display_of_source(SourcePos::new(source_pos));
            Ok(match pos {
                Some(pos) => n(pos.get()),
                None => SteelVal::BoolV(false),
            })
        }
    });
    prim(engine, &rt, "%buffer-mark-region", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            Ok(region_value(
                rt.editor
                    .lock()
                    .buffer(buffer)
                    .map_err(core_err)?
                    .mark_region(),
            ))
        }
    });
    prim(engine, &rt, "%selection-region", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .selection_region()
                .map_err(core_err)?;
            Ok(match region {
                Some(region) => region_value(region),
                None => SteelVal::BoolV(false),
            })
        }
    });
    prim(engine, &rt, "%region-substring", |rt| {
        move |buffer: i64, start: usize, end: usize, region: SteelVal| -> Result<String, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            rt.editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .region_substring(CharPos::new(start), CharPos::new(end), region)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%region-line-bounds", |rt| {
        move |buffer: i64, pos: usize, region: SteelVal| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            let (start, end) = rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .region_line_bounds(CharPos::new(pos), region)
                .map_err(core_err)?;
            Ok(vector(vec![n(start.get()), n(end.get())]))
        }
    });
    prim(engine, &rt, "%region-end", |rt| {
        move |buffer: i64, region: SteelVal| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            Ok(rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .region_end(region)
                .map_err(core_err)?
                .get())
        }
    });
    prim(engine, &rt, "%delete-region!", |rt| {
        move |buffer: i64, start: usize, end: usize, region: SteelVal| -> Result<String, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            rt.editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .delete_region(CharPos::new(start), CharPos::new(end), region)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%delete-region-exact!", |rt| {
        move |buffer: i64, start: usize, end: usize, region: SteelVal| -> Result<String, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            rt.editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .delete_region_exact(CharPos::new(start), CharPos::new(end), region)
                .map_err(core_err)
        }
    });
    prim(engine, &rt, "%insert-region!", |rt| {
        move |buffer: i64, pos: usize, text: String, region: SteelVal| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            Ok(rt
                .editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .insert_region(CharPos::new(pos), &text, region)
                .map_err(core_err)?
                .get())
        }
    });
    prim(engine, &rt, "%virtual-spans", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let target = editor.buffer(buffer).map_err(core_err)?;
            Ok(vector(
                target
                    .spans
                    .iter()
                    .map(|span| {
                        vector(vec![
                            n(span.id.get() as usize),
                            n(span.range.start.get()),
                            n(span.range.end.get()),
                            SteelVal::BoolV(span.access.enterable()),
                        ])
                    })
                    .collect(),
            ))
        }
    });
    prim(engine, &rt, "%virtual-count", |rt| {
        move |buffer: i64| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            Ok(rt
                .editor
                .lock()
                .buffer(buffer)
                .map_err(core_err)?
                .spans
                .len())
        }
    });
    prim(engine, &rt, "%point-region", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            Ok(region_value(
                rt.editor
                    .lock()
                    .buffer(buffer)
                    .map_err(core_err)?
                    .point_region(),
            ))
        }
    });
    prim(engine, &rt, "%set-point-region!", |rt| {
        move |buffer: i64, pos: usize, region: SteelVal| -> Result<usize, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            let region = parse_region(&region)?;
            Ok(rt
                .editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .set_point_region(CharPos::new(pos), region)
                .get())
        }
    });
    prim(engine, &rt, "%toggle-point-region!", |rt| {
        move |buffer: i64| -> Result<bool, SteelErr> {
            let buffer = visible_buffer_id(&rt, buffer)?;
            Ok(rt
                .editor
                .lock()
                .buffer_mut(buffer)
                .map_err(core_err)?
                .toggle_point_region())
        }
    });
}

#[cfg(test)]
mod tests {
    use super::source_line_range;

    #[test]
    fn source_line_ranges_exclude_the_trailing_newline() {
        assert_eq!(source_line_range("", 0), Some((0, 0)));
        assert_eq!(source_line_range("ab\ncd\n", 0), Some((0, 2)));
        assert_eq!(source_line_range("ab\ncd\n", 1), Some((3, 5)));
        assert_eq!(source_line_range("ab\ncd\n", 2), Some((6, 6)));
        assert_eq!(source_line_range("ab\ncd\n", 3), None);
    }
}
