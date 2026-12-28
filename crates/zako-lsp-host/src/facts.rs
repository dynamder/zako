//! Normalize LSP results into the flat Scheme-facing fact rows. Positions are
//! display char indices; source/LSP conversions stay at this boundary.

use serde_json::Value;
use zako_core::Buffer;
use zako_core::pos::{CharPos, CharRange, SourcePos};

use crate::session::{PositionEncoding, char_at, char_at_checked};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    Text(String),
    Int(isize),
}

pub(crate) struct ReferenceLocation {
    pub uri: String,
    pub start: (u64, u64),
    pub end: (u64, u64),
}

fn position_pair(range: &Value, key: &str) -> Option<(u64, u64)> {
    let position = range.get(key)?;
    Some((
        position.get("line")?.as_u64()?,
        position.get("character")?.as_u64()?,
    ))
}

fn checked_position(
    value: Option<&Value>,
    buffer: &Buffer,
    encoding: PositionEncoding,
) -> Option<SourcePos> {
    let value = value?;
    let line = value.get("line")?.as_u64()?;
    let character = value.get("character")?.as_u64()?;
    char_at_checked(buffer, line, character, encoding)
}

/// LSP range to display range, clamping positions to the buffer.
pub(crate) fn display_range(
    value: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
) -> Option<CharRange> {
    let (start_line, start_character) = position_pair(value, "start")?;
    let (end_line, end_character) = position_pair(value, "end")?;
    let start = char_at(buffer, start_line, start_character, encoding);
    let end = char_at(buffer, end_line, end_character, encoding);
    let start = buffer.display_of_source_clamped(start);
    let end = buffer.display_of_source_clamped(end);
    (start <= end).then_some(CharRange::new(start, end))
}

pub(crate) fn display_range_for_positions(
    buffer: &Buffer,
    encoding: PositionEncoding,
    start: (u64, u64),
    end: (u64, u64),
) -> Option<CharRange> {
    let start = char_at(buffer, start.0, start.1, encoding);
    let end = char_at(buffer, end.0, end.1, encoding);
    let start = buffer.display_of_source_clamped(start);
    let end = buffer.display_of_source_clamped(end);
    (start <= end).then_some(CharRange::new(start, end))
}

fn documentation_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(object)) => object
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn completion_kind(kind: Option<u64>) -> &'static str {
    match kind {
        Some(1) => "text",
        Some(2) => "method",
        Some(3) => "function",
        Some(4) => "constructor",
        Some(5) => "field",
        Some(6) => "variable",
        Some(7) => "class",
        Some(8) => "interface",
        Some(9) => "module",
        Some(10) => "property",
        Some(11) => "unit",
        Some(12) => "value",
        Some(13) => "enum",
        Some(14) => "keyword",
        Some(15) => "snippet",
        Some(16) => "color",
        Some(17) => "file",
        Some(18) => "reference",
        Some(19) => "folder",
        Some(20) => "enumMember",
        Some(21) => "constant",
        Some(22) => "struct",
        Some(23) => "event",
        Some(24) => "operator",
        Some(25) => "typeParameter",
        _ => "item",
    }
}

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn completion_prefix_start(buffer: &Buffer, position: CharPos) -> Option<CharPos> {
    let source = buffer.source_of_display(position)?;
    let chars: Vec<char> = buffer.source_text().chars().collect();
    let mut start = source.get().min(chars.len());
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    Some(buffer.display_of_source_clamped(SourcePos::new(start)))
}

pub(crate) fn completion(
    result: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
    position: CharPos,
) -> Result<Vec<Vec<Fact>>, String> {
    let items: Vec<&Value> = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items.iter().collect(),
        Value::Object(object) => object
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| "textDocument/completion result has no items array".to_string())?
            .iter()
            .collect(),
        _ => {
            return Err(
                "textDocument/completion result is not an array or CompletionList".to_string(),
            );
        }
    };
    let prefix_start = completion_prefix_start(buffer, position);
    let fallback = prefix_start.map(|start| CharRange::new(start, position));
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let Some(label) = item.get("label").and_then(Value::as_str) else {
            continue;
        };
        let kind = completion_kind(item.get("kind").and_then(Value::as_u64));
        let detail = item.get("detail").and_then(Value::as_str).unwrap_or("");
        let documentation = documentation_text(item.get("documentation"));
        let text_edit = item.get("textEdit").filter(|value| value.is_object());
        let insert_text = text_edit
            .and_then(|edit| edit.get("newText"))
            .and_then(Value::as_str)
            .or_else(|| item.get("insertText").and_then(Value::as_str))
            .unwrap_or(label);
        let range = text_edit
            .and_then(|edit| {
                edit.get("range")
                    .or_else(|| edit.get("replace"))
                    .or_else(|| edit.get("insert"))
                    .and_then(|value| display_range(value, buffer, encoding))
            })
            .or(fallback)
            .unwrap_or_else(|| CharRange::new(position, position));
        rows.push(vec![
            Fact::Text(label.to_string()),
            Fact::Text(kind.to_string()),
            Fact::Text(detail.to_string()),
            Fact::Text(documentation),
            Fact::Text(insert_text.to_string()),
            Fact::Int(range.start.get() as isize),
            Fact::Int(range.end.get() as isize),
        ]);
    }
    Ok(rows)
}

pub(crate) fn prepare_rename(
    result: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
) -> Option<Vec<Fact>> {
    if result.is_null() {
        return None;
    }
    let range_value = result.get("range").unwrap_or(result);
    let range = display_range(range_value, buffer, encoding)?;
    let placeholder = result
        .get("placeholder")
        .and_then(Value::as_str)
        .unwrap_or("");
    Some(vec![
        Fact::Int(range.start.get() as isize),
        Fact::Int(range.end.get() as isize),
        Fact::Text(placeholder.to_string()),
    ])
}

pub(crate) fn formatting_edits(
    result: &Value,
    method: &str,
    buffer: &Buffer,
    encoding: PositionEncoding,
) -> Result<Vec<Vec<Fact>>, String> {
    let items = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err(format!("{method} result is not an array")),
    };
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let new_text = item
            .get("newText")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{method} edit has no newText"))?;
        let range = item
            .get("range")
            .ok_or_else(|| format!("{method} edit has no range"))?;
        let start = checked_position(range.get("start"), buffer, encoding)
            .ok_or_else(|| format!("{method} edit start is outside the buffer"))?;
        let end = checked_position(range.get("end"), buffer, encoding)
            .ok_or_else(|| format!("{method} edit end is outside the buffer"))?;
        if start > end {
            return Err(format!("{method} edit range starts after it ends"));
        }
        let range = buffer
            .display_range_of_source(start, end)
            .map_err(|error| format!("{method} edit range: {error}"))?;
        rows.push(vec![
            Fact::Int(range.start.get() as isize),
            Fact::Int(range.end.get() as isize),
            Fact::Text(new_text.to_string()),
        ]);
    }
    Ok(rows)
}

fn symbol_kind(kind: Option<u64>) -> &'static str {
    match kind {
        Some(1) => "file",
        Some(2) => "module",
        Some(3) => "namespace",
        Some(4) => "package",
        Some(5) => "class",
        Some(6) => "method",
        Some(7) => "property",
        Some(8) => "field",
        Some(9) => "constructor",
        Some(10) => "enum",
        Some(11) => "interface",
        Some(12) => "function",
        Some(13) => "variable",
        Some(14) => "constant",
        Some(15) => "string",
        Some(16) => "number",
        Some(17) => "boolean",
        Some(18) => "array",
        Some(19) => "object",
        Some(20) => "key",
        Some(21) => "null",
        Some(22) => "enumMember",
        Some(23) => "struct",
        Some(24) => "event",
        Some(25) => "operator",
        Some(26) => "typeParameter",
        _ => "symbol",
    }
}

fn collect_symbol(
    item: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
    depth: usize,
    parent: isize,
    rows: &mut Vec<Vec<Fact>>,
) {
    let Some(name) = item.get("name").and_then(Value::as_str) else {
        return;
    };
    let range_value = item.get("range").or_else(|| {
        item.get("location")
            .and_then(|location| location.get("range"))
    });
    let Some(range) = range_value.and_then(|value| display_range(value, buffer, encoding)) else {
        return;
    };
    let selection = item
        .get("selectionRange")
        .and_then(|value| display_range(value, buffer, encoding));
    let (selection_start, selection_end) = match selection {
        Some(range) => (range.start.get() as isize, range.end.get() as isize),
        None => (-1, -1),
    };
    let index = rows.len() as isize;
    rows.push(vec![
        Fact::Text(name.to_string()),
        Fact::Text(symbol_kind(item.get("kind").and_then(Value::as_u64)).to_string()),
        Fact::Int(range.start.get() as isize),
        Fact::Int(range.end.get() as isize),
        Fact::Int(selection_start),
        Fact::Int(selection_end),
        Fact::Int(depth as isize),
        Fact::Int(parent),
    ]);
    if let Some(children) = item.get("children").and_then(Value::as_array) {
        for child in children {
            collect_symbol(child, buffer, encoding, depth + 1, index, rows);
        }
    }
}

/// Flatten documentSymbol or SymbolInformation into fact rows:
/// name, kind, range start/end, selection start/end, depth, parent row index.
pub(crate) fn symbols(
    result: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
) -> Result<Vec<Vec<Fact>>, String> {
    let items = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err("textDocument/documentSymbol result is not an array".to_string()),
    };
    let mut rows = Vec::new();
    for item in items {
        collect_symbol(item, buffer, encoding, 0, -1, &mut rows);
    }
    Ok(rows)
}

pub(crate) fn symbol_at(
    result: &Value,
    buffer: &Buffer,
    encoding: PositionEncoding,
    position: CharPos,
) -> Result<Option<Vec<Fact>>, String> {
    let position = position.get() as isize;
    let mut best: Option<(isize, Vec<Fact>)> = None;
    for row in symbols(result, buffer, encoding)? {
        let (start, end) = match (&row[2], &row[3]) {
            (Fact::Int(start), Fact::Int(end)) => (*start, *end),
            _ => continue,
        };
        if start <= position && position <= end {
            let span = end - start;
            if best.as_ref().is_none_or(|(best_span, _)| span < *best_span) {
                best = Some((
                    span,
                    vec![
                        row[0].clone(),
                        row[1].clone(),
                        row[2].clone(),
                        row[3].clone(),
                    ],
                ));
            }
        }
    }
    Ok(best.map(|(_, row)| row))
}

pub(crate) fn reference_locations(
    result: &Value,
    method: &str,
) -> Result<Vec<ReferenceLocation>, String> {
    let items = match result {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err(format!("{method} result is not an array")),
    };
    let mut locations = Vec::new();
    for item in items {
        let Some(uri) = item
            .get("uri")
            .or_else(|| item.get("targetUri"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(range) = item
            .get("range")
            .or_else(|| item.get("targetSelectionRange"))
            .or_else(|| item.get("targetRange"))
        else {
            continue;
        };
        let Some(start) = position_pair(range, "start") else {
            continue;
        };
        let Some(end) = position_pair(range, "end") else {
            continue;
        };
        locations.push(ReferenceLocation {
            uri: uri.to_string(),
            start,
            end,
        });
    }
    Ok(locations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zako_core::VirtualAccess;

    fn buffer(text: &str) -> Buffer {
        Buffer::from_text("test", text)
    }

    #[test]
    fn completion_uses_text_edit_range_and_falls_back_to_word_prefix() {
        let buffer = buffer("(dis)");
        let position = CharPos::new(4);
        let result = json!({
            "isIncomplete": true,
            "items": [
                {
                    "label": "display",
                    "kind": 3,
                    "detail": "fn",
                    "documentation": { "kind": "markdown", "value": "show" },
                    "textEdit": {
                        "range": {
                            "start": { "line": 0, "character": 1 },
                            "end": { "line": 0, "character": 4 }
                        },
                        "newText": "display"
                    }
                },
                { "label": "dot", "kind": 1, "insertText": "do" }
            ]
        });
        let rows = completion(&result, &buffer, PositionEncoding::Utf8, position).unwrap();
        assert_eq!(
            rows[0],
            vec![
                Fact::Text("display".into()),
                Fact::Text("function".into()),
                Fact::Text("fn".into()),
                Fact::Text("show".into()),
                Fact::Text("display".into()),
                Fact::Int(1),
                Fact::Int(4),
            ]
        );
        assert_eq!(
            rows[1],
            vec![
                Fact::Text("dot".into()),
                Fact::Text("text".into()),
                Fact::Text("".into()),
                Fact::Text("".into()),
                Fact::Text("do".into()),
                Fact::Int(1),
                Fact::Int(4),
            ]
        );
    }

    #[test]
    fn completion_accepts_an_array_and_utf16_positions() {
        let buffer = buffer("你d");
        let result = json!([{
            "label": "display",
            "textEdit": {
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 1 }
                },
                "newText": "display"
            }
        }]);
        let rows = completion(&result, &buffer, PositionEncoding::Utf16, CharPos::new(2)).unwrap();
        assert_eq!(rows[0][5], Fact::Int(0));
        assert_eq!(rows[0][6], Fact::Int(1));
    }

    #[test]
    fn prepare_rename_accepts_range_and_placeholder_or_null() {
        let buffer = buffer("abc def");
        let result = json!({
            "range": {
                "start": { "line": 0, "character": 4 },
                "end": { "line": 0, "character": 7 }
            },
            "placeholder": "def"
        });
        assert_eq!(
            prepare_rename(&result, &buffer, PositionEncoding::Utf8),
            Some(vec![Fact::Int(4), Fact::Int(7), Fact::Text("def".into())])
        );
        assert_eq!(
            prepare_rename(&Value::Null, &buffer, PositionEncoding::Utf8),
            None
        );
        let bare_range = json!({
            "start": { "line": 0, "character": 0 },
            "end": { "line": 0, "character": 3 }
        });
        assert_eq!(
            prepare_rename(&bare_range, &buffer, PositionEncoding::Utf8),
            Some(vec![Fact::Int(0), Fact::Int(3), Fact::Text("".into())])
        );
    }

    #[test]
    fn formatting_edits_convert_source_ranges_and_reject_invalid_rows() {
        let buffer = buffer("abc\ndef\n");
        let result = json!([{
            "range": {
                "start": { "line": 1, "character": 0 },
                "end": { "line": 1, "character": 3 }
            },
            "newText": "XYZ"
        }]);
        let rows = formatting_edits(
            &result,
            "textDocument/formatting",
            &buffer,
            PositionEncoding::Utf8,
        )
        .unwrap();
        assert_eq!(
            rows,
            vec![vec![Fact::Int(4), Fact::Int(7), Fact::Text("XYZ".into())]]
        );
        let invalid = json!([{ "range": {
            "start": { "line": 9, "character": 0 },
            "end": { "line": 9, "character": 1 }
        }, "newText": "x" }]);
        assert!(
            formatting_edits(
                &invalid,
                "textDocument/formatting",
                &buffer,
                PositionEncoding::Utf8
            )
            .is_err()
        );
    }

    #[test]
    fn reference_locations_skip_malformed_entries() {
        let result = json!([
            {
                "uri": "file:///a.scm",
                "range": {
                    "start": { "line": 0, "character": 1 },
                    "end": { "line": 0, "character": 2 }
                }
            },
            { "uri": "file:///missing.scm" },
            {
                "targetUri": "file:///b.scm",
                "targetSelectionRange": {
                    "start": { "line": 2, "character": 0 },
                    "end": { "line": 2, "character": 3 }
                }
            }
        ]);
        let locations = reference_locations(&result, "textDocument/references").unwrap();
        assert_eq!(locations.len(), 2);
        assert_eq!(locations[0].uri, "file:///a.scm");
        assert_eq!(locations[0].start, (0, 1));
        assert_eq!(locations[1].uri, "file:///b.scm");
        assert_eq!(locations[1].end, (2, 3));
        assert!(reference_locations(&Value::Null, "x").unwrap().is_empty());
        assert!(reference_locations(&json!({}), "x").is_err());
    }

    fn row_text(row: &[Fact], index: usize) -> &str {
        match &row[index] {
            Fact::Text(text) => text,
            _ => panic!("expected text at {index}"),
        }
    }

    fn row_int(row: &[Fact], index: usize) -> isize {
        match &row[index] {
            Fact::Int(value) => *value,
            _ => panic!("expected int at {index}"),
        }
    }

    fn symbol_range(start: u64, end: u64) -> Value {
        json!({
            "start": { "line": 0, "character": start },
            "end": { "line": 0, "character": end }
        })
    }

    #[test]
    fn symbols_preserve_nested_depth_and_parent_order() {
        let buffer = buffer("abcdefghij");
        let result = json!([
            {
                "name": "a",
                "kind": 12,
                "range": symbol_range(0, 10),
                "selectionRange": symbol_range(0, 1),
                "children": [
                    {
                        "name": "b",
                        "kind": 12,
                        "range": symbol_range(1, 9),
                        "selectionRange": symbol_range(1, 2),
                        "children": [
                            {
                                "name": "c",
                                "kind": 13,
                                "range": symbol_range(2, 5),
                                "selectionRange": symbol_range(2, 3)
                            }
                        ]
                    },
                    {
                        "name": "d",
                        "kind": 12,
                        "range": symbol_range(6, 9),
                        "selectionRange": symbol_range(6, 7)
                    }
                ]
            },
            {
                "name": "e",
                "kind": 14,
                "range": symbol_range(0, 10)
            }
        ]);
        let rows = symbols(&result, &buffer, PositionEncoding::Utf8).unwrap();
        let summary: Vec<(&str, isize, isize)> = rows
            .iter()
            .map(|row| (row_text(row, 0), row_int(row, 6), row_int(row, 7)))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("a", 0, -1),
                ("b", 1, 0),
                ("c", 2, 1),
                ("d", 1, 0),
                ("e", 0, -1),
            ]
        );
        assert_eq!(rows[0].len(), 8);
        assert_eq!((row_int(&rows[4], 4), row_int(&rows[4], 5)), (-1, -1));
    }

    #[test]
    fn symbols_accept_flat_symbol_information() {
        let buffer = buffer("abcdef");
        let result = json!([{
            "name": "flat",
            "kind": 13,
            "location": {
                "uri": "file:///x.scm",
                "range": symbol_range(1, 4)
            }
        }]);
        let rows = symbols(&result, &buffer, PositionEncoding::Utf8).unwrap();
        assert_eq!(
            rows[0],
            vec![
                Fact::Text("flat".into()),
                Fact::Text("variable".into()),
                Fact::Int(1),
                Fact::Int(4),
                Fact::Int(-1),
                Fact::Int(-1),
                Fact::Int(0),
                Fact::Int(-1),
            ]
        );
    }

    #[test]
    fn symbols_treat_null_as_empty_and_reject_non_arrays() {
        let buffer = buffer("abc");
        assert!(
            symbols(&Value::Null, &buffer, PositionEncoding::Utf8)
                .unwrap()
                .is_empty()
        );
        for value in [json!({}), json!("symbols"), json!(12)] {
            assert_eq!(
                symbols(&value, &buffer, PositionEncoding::Utf8).unwrap_err(),
                "textDocument/documentSymbol result is not an array"
            );
        }
    }

    #[test]
    fn symbols_skip_malformed_entries_without_losing_siblings() {
        let buffer = buffer("abcdef");
        let result = json!([
            { "name": "ok", "kind": 12, "range": symbol_range(0, 2) },
            { "kind": 12, "range": symbol_range(0, 2) },
            { "name": "no-range", "kind": 12 },
            { "name": "reversed", "kind": 12, "range": symbol_range(4, 2) },
            { "name": "also-ok", "kind": 13, "range": symbol_range(2, 4) }
        ]);
        let rows = symbols(&result, &buffer, PositionEncoding::Utf8).unwrap();
        let names: Vec<&str> = rows.iter().map(|row| row_text(row, 0)).collect();
        assert_eq!(names, vec!["ok", "also-ok"]);
        assert_eq!((row_int(&rows[1], 6), row_int(&rows[1], 7)), (0, -1));
    }

    #[test]
    fn symbols_map_all_lsp_kinds_and_fall_back_for_unknown() {
        let buffer = buffer("abc");
        let expected = [
            "file",
            "module",
            "namespace",
            "package",
            "class",
            "method",
            "property",
            "field",
            "constructor",
            "enum",
            "interface",
            "function",
            "variable",
            "constant",
            "string",
            "number",
            "boolean",
            "array",
            "object",
            "key",
            "null",
            "enumMember",
            "struct",
            "event",
            "operator",
            "typeParameter",
        ];
        for (index, kind) in expected.iter().enumerate() {
            let result = json!([{
                "name": "s",
                "kind": index + 1,
                "range": symbol_range(0, 1)
            }]);
            let rows = symbols(&result, &buffer, PositionEncoding::Utf8).unwrap();
            assert_eq!(row_text(&rows[0], 1), *kind);
        }
        for kind in [None, Some(99)] {
            let item = match kind {
                Some(kind) => json!({ "name": "s", "kind": kind, "range": symbol_range(0, 1) }),
                None => json!({ "name": "s", "range": symbol_range(0, 1) }),
            };
            let rows = symbols(&json!([item]), &buffer, PositionEncoding::Utf8).unwrap();
            assert_eq!(row_text(&rows[0], 1), "symbol");
        }
    }

    #[test]
    fn symbols_convert_each_negotiated_position_encoding() {
        let buffer = buffer("a😀b");
        let encodings = [
            (PositionEncoding::Utf8, 1, 5),
            (PositionEncoding::Utf16, 1, 3),
            (PositionEncoding::Utf32, 1, 2),
        ];
        for (encoding, start, end) in encodings {
            let result = json!([{
                "name": "emoji",
                "kind": 12,
                "range": {
                    "start": { "line": 0, "character": start },
                    "end": { "line": 0, "character": end }
                },
                "selectionRange": {
                    "start": { "line": 0, "character": start },
                    "end": { "line": 0, "character": end }
                }
            }]);
            let rows = symbols(&result, &buffer, encoding).unwrap();
            assert_eq!((row_int(&rows[0], 2), row_int(&rows[0], 3)), (1, 2));
            assert_eq!((row_int(&rows[0], 4), row_int(&rows[0], 5)), (1, 2));
        }
        let clamped = json!([{
            "name": "past-end",
            "kind": 12,
            "range": {
                "start": { "line": 99, "character": 99 },
                "end": { "line": 99, "character": 99 }
            }
        }]);
        let rows = symbols(&clamped, &buffer, PositionEncoding::Utf16).unwrap();
        assert_eq!((row_int(&rows[0], 2), row_int(&rows[0], 3)), (3, 3));
    }

    #[test]
    fn symbols_clamp_through_virtual_inserts_and_fold_replacements() {
        let mut inserted = Buffer::from_text("test", "abcdef");
        inserted
            .add_insert_span(
                CharPos::new(0),
                ">>",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        let result = json!([{
            "name": "ins",
            "kind": 12,
            "range": symbol_range(1, 3)
        }]);
        let rows = symbols(&result, &inserted, PositionEncoding::Utf8).unwrap();
        assert_eq!((row_int(&rows[0], 2), row_int(&rows[0], 3)), (3, 5));

        let mut folded = Buffer::from_text("test", "abcdef");
        folded
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(4),
                "…",
                None,
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        let result = json!([{
            "name": "fold",
            "kind": 12,
            "range": symbol_range(2, 4),
            "selectionRange": symbol_range(2, 3)
        }]);
        let rows = symbols(&result, &folded, PositionEncoding::Utf8).unwrap();
        assert_eq!((row_int(&rows[0], 2), row_int(&rows[0], 3)), (1, 2));
        assert_eq!((row_int(&rows[0], 4), row_int(&rows[0], 5)), (1, 1));
    }
}
