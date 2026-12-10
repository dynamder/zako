//! Apply an LSP `WorkspaceEdit` to editor buffers.
//!
//! Text edits are parsed and checked for every file before any buffer changes,
//! then each buffer applies its batch as one undo group. File operations are
//! deliberately rejected until they have their own transaction design.

use std::path::PathBuf;

use serde_json::Value;
use zako_core::ids::BufferId;
use zako_core::{Editor, TextEdit};

use crate::session::{PositionEncoding, char_at_checked, uri_to_path};

struct Pending {
    path: PathBuf,
    version: Option<u64>,
    edits: Vec<Value>,
}

pub fn apply(
    editor: &mut Editor,
    encoding: PositionEncoding,
    params: &Value,
) -> Result<usize, String> {
    let edit = params
        .get("edit")
        .ok_or_else(|| "workspace/applyEdit has no edit".to_string())?;
    let has_changes = edit.get("changes").is_some_and(|value| !value.is_null());
    let has_document_changes = edit
        .get("documentChanges")
        .is_some_and(|value| !value.is_null());
    if has_changes && has_document_changes {
        return Err("workspace edit contains both changes and documentChanges".to_string());
    }

    let mut pending = Vec::new();
    if has_document_changes {
        let changes = edit
            .get("documentChanges")
            .and_then(Value::as_array)
            .ok_or_else(|| "documentChanges is not an array".to_string())?;
        for change in changes {
            document_change(change, &mut pending)?;
        }
    } else if has_changes {
        let changes = edit
            .get("changes")
            .and_then(Value::as_object)
            .ok_or_else(|| "changes is not an object".to_string())?;
        for (uri, edits) in changes {
            let path = uri_to_path(uri).ok_or_else(|| format!("unsupported URI `{uri}`"))?;
            let edits = edits
                .as_array()
                .ok_or_else(|| format!("edits for `{uri}` are not an array"))?;
            push_pending(&mut pending, path, None, edits)?;
        }
    } else {
        return Ok(0);
    }

    let mut plans: Vec<(BufferId, Vec<TextEdit>)> = Vec::new();
    for document in pending {
        if document.edits.is_empty() {
            continue;
        }
        let id = match editor.find_buffer_by_file(&document.path) {
            Some(id) => id,
            None => {
                if !document.path.exists() {
                    return Err(format!("file does not exist: {}", document.path.display()));
                }
                editor
                    .load_file(&document.path)
                    .map_err(|error| error.to_string())?
            }
        };
        let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
        if let Some(version) = document.version
            && version != buffer.version
        {
            return Err(format!(
                "stale version for {}: edit has {version}, buffer has {}",
                document.path.display(),
                buffer.version
            ));
        }
        let edits = parse_edits(buffer, encoding, &document.edits)?;
        buffer
            .check_edits(&edits)
            .map_err(|error| format!("invalid edit for {}: {error}", document.path.display()))?;
        plans.push((id, edits));
    }

    for (id, edits) in &plans {
        editor
            .buffer_mut(*id)
            .map_err(|error| error.to_string())?
            .apply_edits(edits)
            .map_err(|error| error.to_string())?;
    }
    Ok(plans.len())
}

fn document_change(change: &Value, pending: &mut Vec<Pending>) -> Result<(), String> {
    if let Some(document) = change.get("textDocument") {
        let uri = document
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| "textDocument has no uri".to_string())?;
        let path = uri_to_path(uri).ok_or_else(|| format!("unsupported URI `{uri}`"))?;
        let version = document.get("version").and_then(Value::as_u64);
        let edits = change
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("edits for `{uri}` are not an array"))?;
        return push_pending(pending, path, version, edits);
    }
    if let Some(kind) = change.get("kind").and_then(Value::as_str) {
        return Err(format!("unsupported workspace edit change `{kind}`"));
    }
    Err("document change has no textDocument or kind".to_string())
}

fn push_pending(
    pending: &mut Vec<Pending>,
    path: PathBuf,
    version: Option<u64>,
    edits: &[Value],
) -> Result<(), String> {
    if let Some(existing) = pending.iter_mut().find(|item| item.path == path) {
        if existing.version.is_some() && version.is_some() && existing.version != version {
            return Err(format!(
                "workspace edit has conflicting versions for {}",
                path.display()
            ));
        }
        existing.version = existing.version.or(version);
        existing.edits.extend_from_slice(edits);
        return Ok(());
    }
    pending.push(Pending {
        path,
        version,
        edits: edits.to_vec(),
    });
    Ok(())
}

fn parse_edits(
    buffer: &zako_core::Buffer,
    encoding: PositionEncoding,
    edits: &[Value],
) -> Result<Vec<TextEdit>, String> {
    edits
        .iter()
        .map(|edit| {
            let text = edit
                .get("newText")
                .and_then(Value::as_str)
                .ok_or_else(|| "edit has no newText".to_string())?;
            let range = parse_range(edit.get("range"), buffer, encoding)?;
            Ok(TextEdit {
                range,
                text: text.to_string(),
            })
        })
        .collect()
}

fn parse_range(
    range: Option<&Value>,
    buffer: &zako_core::Buffer,
    encoding: PositionEncoding,
) -> Result<zako_core::CharRange, String> {
    let range = range.ok_or_else(|| "edit has no range".to_string())?;
    let start = parse_position(range.get("start"), buffer, encoding)?;
    let end = parse_position(range.get("end"), buffer, encoding)?;
    if start > end {
        return Err(format!(
            "edit range starts after it ends: {start:?}..{end:?}"
        ));
    }
    Ok(zako_core::CharRange::new(start, end))
}

fn parse_position(
    position: Option<&Value>,
    buffer: &zako_core::Buffer,
    encoding: PositionEncoding,
) -> Result<zako_core::CharPos, String> {
    let position = position.ok_or_else(|| "range has no position".to_string())?;
    let line = position
        .get("line")
        .and_then(Value::as_u64)
        .ok_or_else(|| "position has no line".to_string())?;
    let character = position
        .get("character")
        .and_then(Value::as_u64)
        .ok_or_else(|| "position has no character".to_string())?;
    char_at_checked(buffer, line, character, encoding)
        .ok_or_else(|| format!("position {line}:{character} is outside the buffer"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use zako_core::Editor;

    use crate::session::path_to_uri;

    fn fixture(name: &str, text: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("zako-edit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.txt");
        fs::write(&path, text).unwrap();
        (dir, path)
    }

    fn range(start: u64, end: u64) -> Value {
        json!({
            "range": {
                "start": { "line": 0, "character": start },
                "end": { "line": 0, "character": end },
            }
        })
    }

    #[test]
    fn applies_changes_and_marks_the_buffer_modified() {
        let (dir, path) = fixture("changes", "abc");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "changes": { uri: [
                { "range": range(0, 1)["range"], "newText": "A" }
            ] } }
        });

        assert_eq!(apply(&mut editor, PositionEncoding::Utf8, &params), Ok(1));
        let id = editor.find_buffer_by_file(&path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "Abc");
        assert!(editor.buffer(id).unwrap().modified);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_stale_versions_before_mutating() {
        let (dir, path) = fixture("version", "abc");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "documentChanges": [{
                "textDocument": { "uri": uri, "version": 99 },
                "edits": [
                    { "range": range(0, 1)["range"], "newText": "A" }
                ]
            }] }
        });

        assert!(apply(&mut editor, PositionEncoding::Utf8, &params).is_err());
        let id = editor.find_buffer_by_file(&path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "abc");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_file_operations() {
        let (dir, path) = fixture("file-op", "abc");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "documentChanges": [{ "kind": "create", "uri": uri }] }
        });

        let error = apply(&mut editor, PositionEncoding::Utf8, &params).unwrap_err();
        assert!(error.contains("unsupported"));
        fs::remove_dir_all(dir).unwrap();
    }
}
