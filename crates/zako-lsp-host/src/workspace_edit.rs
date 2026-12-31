//! Apply an LSP `WorkspaceEdit` to editor buffers.
//!
//! `documentChanges` entries are applied in the listed order, so later entries
//! see the text produced by earlier ones. The `changes` map still applies each
//! file's edits as one simultaneous batch. Every target must resolve inside the
//! session workspace; targets that are neither open nor present on disk are
//! ignored because an edit cannot create a file. File operations are
//! deliberately rejected until they have their own transaction design.
//!
//! The whole edit is planned against shadow text before any buffer is mutated,
//! so an invalid entry leaves every buffer untouched.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use zako_core::ids::BufferId;
use zako_core::pos::SourcePos;
use zako_core::{Buffer, BufferVisibility, Editor, TextEdit};

use crate::session::{PositionEncoding, canonical_path, resolve_in_workspace, uri_to_path};

struct Pending {
    path: PathBuf,
    version: Option<u64>,
    edits: Vec<Value>,
}

/// Per-file text and version while planning, so later sequential entries see
/// the text produced by earlier ones without touching the real buffer.
struct Shadow {
    text: String,
    version: u64,
    start_version: u64,
}

struct SourceEdit {
    start: SourcePos,
    end: SourcePos,
    text: String,
}

struct Step {
    path: PathBuf,
    edits: Vec<SourceEdit>,
}

#[derive(Clone, Copy)]
enum VersionPolicy {
    /// `changes` batches must match the buffer version exactly.
    Exact,
    /// `documentChanges` entries may carry any version produced in the batch.
    Sequential,
}

struct Workspace {
    root: PathBuf,
    buffers: HashMap<PathBuf, BufferId>,
}

impl Workspace {
    fn new(editor: &Editor, root: &Path) -> Result<Self, String> {
        let root = canonical_path(root)
            .map_err(|error| format!("workspace root {}: {error}", root.display()))?;
        let mut buffers = HashMap::new();
        for (id, buffer) in editor.buffers() {
            if buffer.visibility != BufferVisibility::Shared {
                continue;
            }
            let Some(file) = buffer.file.as_deref() else {
                continue;
            };
            if let Ok(path) = resolve_in_workspace(&root, file) {
                buffers.insert(path, id);
            }
        }
        Ok(Self { root, buffers })
    }

    fn resolve_uri(&self, uri: &str) -> Result<PathBuf, String> {
        let path = uri_to_path(uri).ok_or_else(|| format!("unsupported URI `{uri}`"))?;
        resolve_in_workspace(&self.root, &path)
    }

    fn buffer(&self, path: &Path) -> Option<BufferId> {
        self.buffers.get(path).copied()
    }

    fn add(&mut self, path: PathBuf, id: BufferId) {
        self.buffers.insert(path, id);
    }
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
    Ok(apply_edit(editor, encoding, root, edit)?.files)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub files: usize,
    pub edits: usize,
}

pub fn apply_edit(
    editor: &mut Editor,
    encoding: PositionEncoding,
    root: &Path,
    edit: &Value,
) -> Result<Summary, String> {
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
        let mut workspace = Workspace::new(editor, root)?;
        let mut entries = Vec::new();
        for change in changes {
            document_change(change, &workspace, &mut entries)?;
        }
        let steps = plan(
            editor,
            &mut workspace,
            encoding,
            &entries,
            VersionPolicy::Sequential,
        )?;
        let edits = steps.iter().map(|step| step.edits.len()).sum();
        let files = commit(editor, &workspace, &steps)?;
        Ok(Summary { files, edits })
    } else if has_changes {
        let changes = edit
            .get("changes")
            .and_then(Value::as_object)
            .ok_or_else(|| "changes is not an object".to_string())?;
        let mut workspace = Workspace::new(editor, root)?;
        let mut pending: Vec<Pending> = Vec::new();
        let mut positions: HashMap<PathBuf, usize> = HashMap::new();
        for (uri, edits) in changes {
            let path = workspace.resolve_uri(uri)?;
            let edits = edits
                .as_array()
                .ok_or_else(|| format!("edits for `{uri}` are not an array"))?;
            match positions.get(&path) {
                Some(position) => pending[*position].edits.extend_from_slice(edits),
                None => {
                    positions.insert(path.clone(), pending.len());
                    pending.push(Pending {
                        path,
                        version: None,
                        edits: edits.to_vec(),
                    });
                }
            }
        }
        let steps = plan(
            editor,
            &mut workspace,
            encoding,
            &pending,
            VersionPolicy::Exact,
        )?;
        let edits = steps.iter().map(|step| step.edits.len()).sum();
        let files = commit(editor, &workspace, &steps)?;
        Ok(Summary { files, edits })
    } else {
        Ok(Summary { files: 0, edits: 0 })
    }
}

fn document_change(
    change: &Value,
    workspace: &Workspace,
    entries: &mut Vec<Pending>,
) -> Result<(), String> {
    if let Some(document) = change.get("textDocument") {
        let uri = document
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| "textDocument has no uri".to_string())?;
        let path = workspace.resolve_uri(uri)?;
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

fn plan(
    editor: &mut Editor,
    workspace: &mut Workspace,
    encoding: PositionEncoding,
    entries: &[Pending],
    versions: VersionPolicy,
) -> Result<Vec<Step>, String> {
    let mut shadows: HashMap<PathBuf, Shadow> = HashMap::new();
    let mut steps = Vec::new();
    for entry in entries {
        if entry.edits.is_empty() {
            continue;
        }
        let Some(id) = buffer_for(editor, workspace, &entry.path)? else {
            continue;
        };
        if !shadows.contains_key(&entry.path) {
            let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
            if buffer.is_read_only() {
                return Err(format!("{} is read-only", entry.path.display()));
            }
            shadows.insert(
                entry.path.clone(),
                Shadow {
                    text: buffer.source_text(),
                    version: buffer.source_version,
                    start_version: buffer.source_version,
                },
            );
        }
        let shadow = shadows.get_mut(&entry.path).expect("shadow inserted above");
        if let Some(version) = entry.version {
            let stale = match versions {
                VersionPolicy::Exact => version != shadow.version,
                VersionPolicy::Sequential => {
                    version < shadow.start_version || version > shadow.version
                }
            };
            if stale {
                return Err(format!(
                    "stale version for {}: edit has {version}, buffer has {}",
                    entry.path.display(),
                    shadow.version
                ));
            }
        }

        let mut current = Buffer::from_text("workspace-edit", &shadow.text);
        let edits = parse_edits(&current, encoding, &entry.edits)?;
        current
            .check_edits(&edits)
            .map_err(|error| format!("invalid edit for {}: {error}", entry.path.display()))?;
        current
            .apply_edits(&edits)
            .map_err(|error| format!("invalid edit for {}: {error}", entry.path.display()))?;
        shadow.version = shadow.version.wrapping_add(current.source_version);
        shadow.text = current.source_text();
        steps.push(Step {
            path: entry.path.clone(),
            edits: edits
                .into_iter()
                .map(|edit| SourceEdit {
                    start: SourcePos::new(edit.range.start.get()),
                    end: SourcePos::new(edit.range.end.get()),
                    text: edit.text,
                })
                .collect(),
        });
    }
    Ok(steps)
}

fn commit(editor: &mut Editor, workspace: &Workspace, steps: &[Step]) -> Result<usize, String> {
    let mut touched: HashSet<PathBuf> = HashSet::new();
    for step in steps {
        let id = workspace
            .buffer(&step.path)
            .ok_or_else(|| format!("buffer for {} disappeared", step.path.display()))?;
        let edits = {
            let buffer = editor.buffer(id).map_err(|error| error.to_string())?;
            step.edits
                .iter()
                .map(|edit| {
                    let range = buffer
                        .display_range_of_source(edit.start, edit.end)
                        .map_err(|error| {
                            format!("invalid edit for {}: {error}", step.path.display())
                        })?;
                    Ok(TextEdit {
                        range,
                        text: edit.text.clone(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?
        };
        editor
            .buffer_mut(id)
            .map_err(|error| error.to_string())?
            .apply_edits(&edits)
            .map_err(|error| error.to_string())?;
        touched.insert(step.path.clone());
    }
    Ok(touched.len())
}

fn buffer_for(
    editor: &mut Editor,
    workspace: &mut Workspace,
    path: &Path,
) -> Result<Option<BufferId>, String> {
    if let Some(id) = workspace.buffer(path) {
        return Ok(Some(id));
    }
    if !path.exists() {
        return Ok(None);
    }
    if let Some(id) = find_buffer(editor, path) {
        workspace.add(path.to_path_buf(), id);
        return Ok(Some(id));
    }
    let id = editor.load_file(path).map_err(|error| error.to_string())?;
    workspace.add(path.to_path_buf(), id);
    Ok(Some(id))
}

fn find_buffer(editor: &Editor, path: &Path) -> Option<BufferId> {
    crate::session::find_buffer_for_file(editor, path)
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
    crate::session::char_at_checked(buffer, line, character, encoding)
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
    fn ignores_a_private_context_visiting_the_same_path() {
        let (dir, path) = fixture("private", "abc");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(zako_core::ClientId(1), " *client-1*");
        {
            let buffer = editor.buffer_mut(private).unwrap();
            buffer.file = Some(path.clone());
            buffer.set_text("secret").unwrap();
        }
        let params = json!({
            "edit": { "changes": { uri: [
                { "range": range(0, 1)["range"], "newText": "A" }
            ] } }
        });

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(1)
        );
        assert_eq!(editor.buffer(private).unwrap().text(), "secret");
        let id = find_buffer(&editor, &path).expect("shared buffer");
        assert_ne!(id, private);
        assert_eq!(editor.buffer(id).unwrap().text(), "Abc");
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

    #[test]
    fn invalid_sequential_entry_leaves_the_buffer_untouched() {
        let (dir, path) = fixture("atomic", "abcdef\n");
        let uri = path_to_uri(&path);
        let mut editor = Editor::new((80, 24));
        editor.load_file(&path).expect("buffer");
        let params = json!({
            "edit": { "documentChanges": [
                {
                    "textDocument": { "uri": uri, "version": 0 },
                    "edits": [{ "range": range(0, 0)["range"], "newText": "X" }]
                },
                {
                    "textDocument": { "uri": uri, "version": 0 },
                    "edits": [{ "range": {
                        "start": { "line": 99, "character": 0 },
                        "end": { "line": 99, "character": 1 }
                    }, "newText": "Z" }]
                }
            ] }
        });

        assert!(apply(&mut editor, PositionEncoding::Utf8, &dir, &params).is_err());
        let id = find_buffer(&editor, &path).expect("buffer");
        assert_eq!(editor.buffer(id).unwrap().text(), "abcdef\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_targets_are_not_loaded_as_empty_buffers() {
        let (dir, _path) = fixture("missing", "abcdef\n");
        let uri = path_to_uri(&dir.join("absent.txt"));
        let mut editor = Editor::new((80, 24));
        let params = json!({
            "edit": { "changes": { uri: [
                { "range": range(0, 0)["range"], "newText": "X" }
            ] } }
        });

        assert_eq!(
            apply(&mut editor, PositionEncoding::Utf8, &dir, &params),
            Ok(0)
        );
        assert_eq!(
            editor
                .buffers()
                .filter(|(_, buffer)| buffer.file.is_some())
                .count(),
            0
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
