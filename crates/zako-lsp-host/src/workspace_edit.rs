//! Apply an LSP `WorkspaceEdit` to editor buffers.
//!
//! `documentChanges` entries are applied in the listed order, so later entries
//! see the text produced by earlier ones. The `changes` map still applies each
//! file's edits as one simultaneous batch. Every target must resolve inside the
//! session workspace. File operations are deliberately rejected until they have
//! their own transaction design.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    root: &Path,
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

    if has_document_changes {
        let changes = edit
            .get("documentChanges")
            .and_then(Value::as_array)
            .ok_or_else(|| "documentChanges is not an array".to_string())?;
        let mut entries = Vec::new();
        for change in changes {
            document_change(change, root, &mut entries)?;
        }
        apply_sequential(editor, encoding, &entries)
    } else if has_changes {
        let changes = edit
            .get("changes")
            .and_then(Value::as_object)
            .ok_or_else(|| "changes is not an object".to_string())?;
        let mut pending = Vec::new();
        for (uri, edits) in changes {
            let path = resolve_uri(uri, root)?;
            let edits = edits
                .as_array()
                .ok_or_else(|| format!("edits for `{uri}` are not an array"))?;
            push_pending(&mut pending, path, None, edits);
        }
        apply_simultaneous(editor, encoding, &pending)
    } else {
        Ok(0)
    }
}

fn document_change(change: &Value, root: &Path, entries: &mut Vec<Pending>) -> Result<(), String> {
    if let Some(document) = change.get("textDocument") {
        let uri = document
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| "textDocument has no uri".to_string())?;
        let path = resolve_uri(uri, root)?;
        let version = document.get("version").and_then(Value::as_u64);
        let edits = change
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("edits for `{uri}` are not an array"))?;
        entries.push(Pending {
            path,
            version,
            edits: edits.to_vec(),
        });
        return Ok(());
    }
    if let Some(kind) = change.get("kind").and_then(Value::as_str) {
        return Err(format!("unsupported workspace edit change `{kind}`"));
    }
    Err("document change has no textDocument or kind".to_string())
}

fn apply_simultaneous(
    editor: &mut Editor,
    encoding: PositionEncoding,
    pending: &[Pending],
) -> Result<usize, String> {
    let mut plans: Vec<(BufferId, Vec<TextEdit>)> = Vec::new();
    for document in pending {
        if document.edits.is_empty() {
            continue;
        }
        let id = buffer_for(editor, &document.path)?;
        let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
        if let Some(version) = document.version
            && version != buffer.source_version
        {
            return Err(format!(
                "stale version for {}: edit has {version}, buffer has {}",
                document.path.display(),
                buffer.source_version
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

fn apply_sequential(
    editor: &mut Editor,
    encoding: PositionEncoding,
    entries: &[Pending],
) -> Result<usize, String> {
    let mut start_versions: HashMap<PathBuf, u64> = HashMap::new();
    let mut touched: HashSet<PathBuf> = HashSet::new();
    for document in entries {
        if document.edits.is_empty() {
            continue;
        }
        let id = buffer_for(editor, &document.path)?;
        let current = editor
            .buffer(id)
            .map_err(|error| error.to_string())?
            .source_version;
        let start = *start_versions
            .entry(document.path.clone())
            .or_insert(current);
        if let Some(version) = document.version
            && (version < start || version > current)
        {
            return Err(format!(
                "stale version for {}: edit has {version}, buffer has {current}",
                document.path.display()
            ));
        }
        let edits = {
            let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
            let edits = parse_edits(buffer, encoding, &document.edits)?;
            buffer.check_edits(&edits).map_err(|error| {
                format!("invalid edit for {}: {error}", document.path.display())
            })?;
            edits
        };
        editor
            .buffer_mut(id)
            .map_err(|error| error.to_string())?
            .apply_edits(&edits)
            .map_err(|error| error.to_string())?;
        touched.insert(document.path.clone());
    }
    Ok(touched.len())
}

fn push_pending(pending: &mut Vec<Pending>, path: PathBuf, version: Option<u64>, edits: &[Value]) {
    if let Some(existing) = pending.iter_mut().find(|item| item.path == path) {
        existing.version = existing.version.or(version);
        existing.edits.extend_from_slice(edits);
        return;
    }
    pending.push(Pending {
        path,
        version,
        edits: edits.to_vec(),
    });
}

fn resolve_uri(uri: &str, root: &Path) -> Result<PathBuf, String> {
    let path = uri_to_path(uri).ok_or_else(|| format!("unsupported URI `{uri}`"))?;
    resolve_path(root, &path)
}

fn resolve_path(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let root = canonicalize(root)
        .map_err(|error| format!("workspace root {}: {error}", root.display()))?;
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let resolved = match canonicalize(&path) {
        Ok(path) => path,
        Err(_) => {
            let parent = path
                .parent()
                .ok_or_else(|| format!("invalid path: {}", path.display()))?;
            let name = path
                .file_name()
                .ok_or_else(|| format!("invalid path: {}", path.display()))?;
            canonicalize(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?
                .join(name)
        }
    };
    if !resolved.starts_with(&root) {
        return Err(format!("path is outside the workspace: {}", path.display()));
    }
    Ok(resolved)
}

fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(strip_verbatim)
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
        }
    }
    path
}

fn buffer_for(editor: &mut Editor, path: &Path) -> Result<BufferId, String> {
    if let Some(id) = find_buffer(editor, path) {
        return Ok(id);
    }
    editor.load_file(path).map_err(|error| error.to_string())
}

fn find_buffer(editor: &Editor, path: &Path) -> Option<BufferId> {
    editor
        .buffers()
        .find(|(_, buffer)| {
            buffer
                .file
                .as_deref()
                .is_some_and(|file| same_file(file, path))
        })
        .map(|(id, _)| id)
}

fn same_file(first: &Path, second: &Path) -> bool {
    first == second
        || canonicalize(first)
            .ok()
            .is_some_and(|first| first == second)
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
    buffer
        .display_range_of_source(start, end)
        .map_err(|error| error.to_string())
}

fn parse_position(
    position: Option<&Value>,
    buffer: &zako_core::Buffer,
    encoding: PositionEncoding,
) -> Result<zako_core::SourcePos, String> {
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

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(1)
        );
        let id = find_buffer(&editor, &path).expect("buffer");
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

        assert!(apply(&mut editor, PositionEncoding::Utf8, &dir, &params).is_err());
        let id = find_buffer(&editor, &path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "abc");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn applies_document_changes_in_order() {
        let (dir, path) = fixture("order", "abcdef\n");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "documentChanges": [
                {
                    "textDocument": { "uri": uri, "version": 0 },
                    "edits": [{ "range": range(0, 0)["range"], "newText": "XYZ" }]
                },
                {
                    "textDocument": { "uri": uri, "version": 0 },
                    "edits": [{ "range": range(1, 1)["range"], "newText": "-" }]
                }
            ] }
        });

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(1)
        );
        let id = find_buffer(&editor, &path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "X-YZabcdef\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn accepts_a_sequential_entry_with_the_version_it_created() {
        let (dir, path) = fixture("sequence-version", "abcdef\n");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "documentChanges": [
                {
                    "textDocument": { "uri": uri, "version": 0 },
                    "edits": [{ "range": range(0, 0)["range"], "newText": "XY" }]
                },
                {
                    "textDocument": { "uri": uri, "version": 1 },
                    "edits": [{ "range": range(1, 1)["range"], "newText": "-" }]
                }
            ] }
        });

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(1)
        );
        let id = find_buffer(&editor, &path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "X-Yabcdef\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reuses_one_buffer_for_a_non_canonical_alias() {
        let (dir, path) = fixture("alias", "abcdef\n");
        let mut editor = Editor::new((80, 24));
        editor.load_file(&path).expect("buffer");
        let alias = dir.join("nested/../doc.txt");
        fs::create_dir_all(dir.join("nested")).unwrap();
        let alias_uri = path_to_uri(&alias);
        let params = json!({
            "edit": { "documentChanges": [{
                "textDocument": { "uri": alias_uri, "version": 0 },
                "edits": [{ "range": range(5, 6)["range"], "newText": "Z" }]
            }] }
        });

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(1)
        );
        assert_eq!(
            editor
                .buffers()
                .filter(|(_, buffer)| buffer.file.is_some())
                .count(),
            1
        );
        let id = find_buffer(&editor, &path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "abcdeZ\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_edits_outside_the_workspace() {
        let (dir, path) = fixture("outside", "abc");
        let outside = std::env::temp_dir().join(format!(
            "zako-edit-secret-{}-{}.txt",
            std::process::id(),
            "outside"
        ));
        fs::write(&outside, "secret").unwrap();
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "documentChanges": [{
                "textDocument": { "uri": path_to_uri(&outside), "version": 0 },
                "edits": [{ "range": range(0, 0)["range"], "newText": "PWNED" }]
            }] }
        });

        assert!(apply(&mut editor, PositionEncoding::Utf8, &dir, &params).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
        assert!(find_buffer(&editor, &outside).is_none());
        assert!(editor.buffers().all(|(_, buffer)| buffer.file.is_none()));
        assert!(path.exists());
        fs::remove_file(outside).unwrap();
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

        let error = apply(&mut editor, PositionEncoding::Utf8, &dir, &params).unwrap_err();
        assert!(error.contains("unsupported"));
        fs::remove_dir_all(dir).unwrap();
    }
}
