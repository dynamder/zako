//! Language profile registration and generic syntax primitives.
//!
//! Scheme owns the policy (which files, which queries, which faces, which
//! servers); these natives validate and store it, then expose query matches and
//! syntax errors as plain vectors. Ranges cross the Steel boundary in display
//! space while the language layer works in source coordinates, so they are
//! converted here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::pos::{CharPos, CharRange};
use zako_lang::profile::{LanguageProfile, ServerSpec};
use zako_lang::query::QueryMatch;

use super::buffer::visible_buffer_id;
use super::register::prim;
use super::tree::{display_end, display_start, source_position};
use super::{b, err, i, n, s, vector};
use crate::runtime::Runtime;

fn items(value: &SteelVal) -> Result<Vec<SteelVal>, SteelErr> {
    match value {
        SteelVal::ListV(list) => Ok(list.iter().cloned().collect()),
        SteelVal::VectorV(values) => Ok(values.iter().cloned().collect()),
        SteelVal::MutableVector(values) => Ok(values.get()),
        SteelVal::Void | SteelVal::BoolV(false) => Ok(Vec::new()),
        _ => Err(err("expected a list or vector")),
    }
}

fn text(value: &SteelVal) -> Option<&str> {
    match value {
        SteelVal::StringV(text) | SteelVal::SymbolV(text) => Some(text),
        _ => None,
    }
}

fn string(value: &SteelVal) -> Result<String, SteelErr> {
    text(value)
        .map(str::to_string)
        .ok_or_else(|| err("expected a string or symbol"))
}

fn pair(value: &SteelVal) -> Option<(SteelVal, SteelVal)> {
    match value {
        SteelVal::Pair(pair) => Some((pair.car(), pair.cdr())),
        SteelVal::ListV(list) => {
            let mut items = list.iter();
            Some((items.next()?.clone(), items.next()?.clone()))
        }
        _ => None,
    }
}

fn strings(value: &SteelVal) -> Result<Vec<String>, SteelErr> {
    items(value)?.iter().map(string).collect()
}

/// `((name . source) ...)`; a source that names an existing `.scm` file is read
/// relative to the session cwd, otherwise it is inline query text.
fn parse_queries(
    value: &SteelVal,
    cwd: &Path,
) -> Result<std::collections::HashMap<String, String>, SteelErr> {
    let mut queries = std::collections::HashMap::new();
    for entry in items(value)? {
        let (name, source) =
            pair(&entry).ok_or_else(|| err("query entry must be a (name . source) pair"))?;
        let name = string(&name)?;
        let source = string(&source)?;
        let source = if source.ends_with(".scm") {
            let path = resolve(&source, cwd);
            std::fs::read_to_string(&path)
                .map_err(|error| err(format!("cannot read query {}: {error}", path.display())))?
        } else {
            source
        };
        queries.insert(name, source);
    }
    Ok(queries)
}

fn parse_capture_faces(
    value: &SteelVal,
) -> Result<std::collections::HashMap<String, String>, SteelErr> {
    let mut faces = std::collections::HashMap::new();
    for entry in items(value)? {
        let (capture, face) =
            pair(&entry).ok_or_else(|| err("capture face must be a (capture . face) pair"))?;
        faces.insert(string(&capture)?, string(&face)?);
    }
    Ok(faces)
}

/// A server is a positional vector:
/// `#(name command args language-id [auto-start timeout settings-json
///   initialization-options-json])`.
fn parse_servers(value: &SteelVal) -> Result<Vec<ServerSpec>, SteelErr> {
    let mut servers = Vec::new();
    for entry in items(value)? {
        let fields = items(&entry)?;
        let field = |index: usize| -> Result<&SteelVal, SteelErr> {
            fields
                .get(index)
                .ok_or_else(|| err("server spec needs at least name and command"))
        };
        let name = string(field(0)?)?;
        let mut server = ServerSpec::new(name, string(field(1)?)?);
        if let Some(args) = fields.get(2) {
            server.args = strings(args)?;
        }
        if let Some(language_id) = fields.get(3) {
            let language_id = string(language_id)?;
            if !language_id.is_empty() {
                server.language_id = Some(language_id);
            }
        }
        if let Some(auto_start) = fields.get(4) {
            server.auto_start = match auto_start {
                SteelVal::BoolV(value) => *value,
                _ => true,
            };
        }
        if let Some(timeout) = fields.get(5)
            && let Some(timeout) = timeout.as_usize()
        {
            server.timeout_ms = timeout as u64;
        }
        if let Some(settings) = fields.get(6).and_then(text)
            && !settings.is_empty()
        {
            server.settings = serde_json::from_str(settings)
                .map_err(|error| err(format!("invalid server settings JSON: {error}")))?;
        }
        if let Some(options) = fields.get(7).and_then(text)
            && !options.is_empty()
        {
            server.initialization_options = serde_json::from_str(options)
                .map_err(|error| err(format!("invalid initializationOptions JSON: {error}")))?;
        }
        servers.push(server);
    }
    Ok(servers)
}

fn resolve(path: &str, cwd: &Path) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

fn query_matches(matches: Vec<QueryMatch>, buffer: &zako_core::Buffer) -> SteelVal {
    let rows = matches
        .into_iter()
        .map(|found| {
            let captures = found
                .captures
                .into_iter()
                .map(|capture| {
                    vector(vec![
                        s(capture.name),
                        s(capture.kind),
                        n(display_start(buffer, capture.range.start)),
                        n(display_end(buffer, capture.range.end)),
                    ])
                })
                .collect();
            let metadata = found
                .metadata
                .properties
                .into_iter()
                .map(|(key, value)| vector(vec![s(key), value.map(s).unwrap_or(SteelVal::Void)]))
                .collect();
            vector(vec![
                n(found.pattern as usize),
                vector(captures),
                vector(metadata),
            ])
        })
        .collect();
    vector(rows)
}

fn load_grammar(spec: &str, cwd: &Path) -> Result<zako_lang::grammar::Grammar, SteelErr> {
    if spec == "scheme" {
        return Ok(zako_lang::scheme::grammar());
    }
    // `path` or `path|symbol`; the symbol is normally derived from the file name.
    let (path, symbol) = match spec.split_once('|') {
        Some((path, symbol)) => (path, Some(symbol)),
        None => (spec, None),
    };
    if path.is_empty() {
        return Err(err("dynamic grammar needs a library path"));
    }
    let path = resolve(path, cwd);
    zako_lang::grammar::Grammar::load(&path, symbol).map_err(|error| err(error.to_string()))
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%register-language", move |rt| {
        move |id: String,
              lsp_language_id: String,
              grammar: String,
              file_types: SteelVal,
              queries: SteelVal,
              capture_faces: SteelVal,
              servers: SteelVal|
              -> Result<bool, SteelErr> {
            let grammar = load_grammar(&grammar, &rt.cwd)?;
            let profile = LanguageProfile {
                id,
                lsp_language_id,
                file_types: strings(&file_types)?,
                grammar,
                queries: parse_queries(&queries, &rt.cwd)?,
                capture_faces: parse_capture_faces(&capture_faces)?,
                servers: parse_servers(&servers)?,
            };
            rt.lang
                .lock()
                .register_language(profile)
                .map_err(|error| err(error.to_string()))?;
            let mut editor = rt.editor.lock();
            for (_, buffer) in editor.buffers_mut() {
                buffer.highlight = None;
            }
            Ok(true)
        }
    });

    prim(engine, &rt, "%register-language-alias", |rt| {
        move |alias: String, language: String| -> bool {
            rt.lang.lock().register_language_alias(alias, language);
            true
        }
    });

    prim(engine, &rt, "%query-run", |rt| {
        move |buffer: i64,
              name: String,
              source: String,
              start: isize,
              end: isize|
              -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let range = if start >= 0 && end > start {
                Some(CharRange::new(
                    source_position(handle, start as usize)?,
                    source_position(handle, end as usize)?,
                ))
            } else {
                None
            };
            let source = if source.is_empty() {
                None
            } else {
                Some(source)
            };
            let matches = rt
                .lang
                .lock()
                .run_query(id, handle, &name, source.as_deref(), range)
                .map_err(|error| err(error.to_string()))?;
            Ok(query_matches(matches, handle))
        }
    });

    prim(engine, &rt, "%injections", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let injections = rt
                .lang
                .lock()
                .injections(id, handle)
                .map_err(|error| err(error.to_string()))?;
            Ok(vector(
                injections
                    .into_iter()
                    .map(|injection| {
                        vector(vec![
                            s(injection.language),
                            n(display_start(handle, injection.range.start)),
                            n(display_end(handle, injection.range.end)),
                        ])
                    })
                    .collect(),
            ))
        }
    });

    prim(engine, &rt, "%folds", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let folds = rt
                .lang
                .lock()
                .folds(id, handle)
                .map_err(|error| err(error.to_string()))?;
            Ok(vector(
                folds
                    .into_iter()
                    .map(|fold| vector(vec![n(fold.start_line), n(fold.end_line), s(fold.kind)]))
                    .collect(),
            ))
        }
    });

    prim(engine, &rt, "%textobjects", |rt| {
        move |buffer: i64, position: isize| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let objects = rt
                .lang
                .lock()
                .textobjects(id, handle)
                .map_err(|error| err(error.to_string()))?;
            let position = if position >= 0 {
                Some(source_position(handle, position as usize)?)
            } else {
                None
            };
            Ok(vector(
                objects
                    .into_iter()
                    .filter(|object| {
                        position.is_none_or(|position| {
                            object.range.start <= position && position <= object.range.end
                        })
                    })
                    .map(|object| {
                        vector(vec![
                            s(object.object),
                            b(object.inner),
                            n(display_start(handle, object.range.start)),
                            n(display_end(handle, object.range.end)),
                            s(object.kind),
                        ])
                    })
                    .collect(),
            ))
        }
    });

    prim(engine, &rt, "%textobject-at", |rt| {
        move |buffer: i64,
              position: usize,
              object: String,
              inner: bool|
              -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let objects = rt
                .lang
                .lock()
                .textobjects(id, handle)
                .map_err(|error| err(error.to_string()))?;
            let position = source_position(handle, position)?;
            let pick = |wanted_inner: bool| {
                objects
                    .iter()
                    .filter(|candidate| {
                        candidate.object == object
                            && candidate.inner == wanted_inner
                            && candidate.range.start <= position
                            && position <= candidate.range.end
                    })
                    .min_by_key(|candidate| candidate.range.end.get() - candidate.range.start.get())
            };
            let found = pick(inner).or_else(|| if inner { pick(false) } else { None });
            Ok(match found {
                Some(object) => vector(vec![
                    n(display_start(handle, object.range.start)),
                    n(display_end(handle, object.range.end)),
                ]),
                None => vector(vec![]),
            })
        }
    });

    prim(engine, &rt, "%symbols", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let symbols = rt
                .lang
                .lock()
                .symbols(id, handle)
                .map_err(|error| err(error.to_string()))?;
            Ok(vector(
                symbols
                    .into_iter()
                    .map(|symbol| {
                        let (selection_start, selection_end) = match symbol.selection {
                            Some(range) => (
                                n(display_start(handle, range.start)),
                                n(display_end(handle, range.end)),
                            ),
                            None => (i(-1), i(-1)),
                        };
                        vector(vec![
                            s(symbol.name),
                            s(symbol.kind),
                            n(display_start(handle, symbol.range.start)),
                            n(display_end(handle, symbol.range.end)),
                            selection_start,
                            selection_end,
                        ])
                    })
                    .collect(),
            ))
        }
    });

    prim(engine, &rt, "%symbol-at", |rt| {
        move |buffer: i64, position: usize| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let symbols = rt
                .lang
                .lock()
                .symbols(id, handle)
                .map_err(|error| err(error.to_string()))?;
            let position = source_position(handle, position)?;
            let found = symbols
                .iter()
                .filter(|symbol| symbol.range.start <= position && position <= symbol.range.end)
                .min_by_key(|symbol| symbol.range.end.get() - symbol.range.start.get());
            Ok(match found {
                Some(symbol) => vector(vec![
                    s(symbol.name.clone()),
                    s(symbol.kind.clone()),
                    n(display_start(handle, symbol.range.start)),
                    n(display_end(handle, symbol.range.end)),
                ]),
                None => vector(vec![]),
            })
        }
    });

    prim(engine, &rt, "%syntax-errors", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let diagnostics = rt
                .lang
                .lock()
                .syntax_errors(id, handle)
                .map_err(|error| err(error.to_string()))?;
            let rows = diagnostics
                .into_iter()
                .map(|diagnostic| {
                    vector(vec![
                        n(display_start(handle, CharPos::new(diagnostic.start.get()))),
                        n(display_end(handle, CharPos::new(diagnostic.end.get()))),
                        n(diagnostic.severity as usize),
                        s(diagnostic.message),
                        s(diagnostic.source.unwrap_or_default()),
                    ])
                })
                .collect();
            Ok(vector(rows))
        }
    });

    prim(engine, &rt, "%buffer-diagnostics", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let mut rows: Vec<_> = handle
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    (
                        display_start(handle, CharPos::new(diagnostic.start.get())),
                        display_end(handle, CharPos::new(diagnostic.end.get())),
                        diagnostic.severity,
                        diagnostic.message.clone(),
                        diagnostic.source.clone().unwrap_or_default(),
                        diagnostic.code.clone().unwrap_or_default(),
                    )
                })
                .collect();
            rows.sort_by(|a, b| (a.0, a.2, &a.4, &a.3, a.1).cmp(&(b.0, b.2, &b.4, &b.3, b.1)));
            Ok(vector(
                rows.into_iter()
                    .map(|(start, end, severity, message, source, code)| {
                        vector(vec![
                            n(start),
                            n(end),
                            n(severity as usize),
                            s(message),
                            s(source),
                            s(code),
                        ])
                    })
                    .collect(),
            ))
        }
    });

    prim(engine, &rt, "%language-health", |rt| {
        move || -> SteelVal {
            let health = rt.lang.lock().health();
            vector(
                health
                    .into_iter()
                    .map(|(key, message)| vector(vec![s(key), s(message)]))
                    .collect(),
            )
        }
    });

    prim(engine, &rt, "%language-profiles", |rt| {
        move || -> SteelVal {
            vector(
                rt.lang
                    .lock()
                    .profiles()
                    .into_iter()
                    .map(|profile| s(profile.id.clone()))
                    .collect(),
            )
        }
    });

    prim(engine, &rt, "%language-id", |rt| {
        move |buffer: i64| -> Result<SteelVal, SteelErr> {
            let id = visible_buffer_id(&rt, buffer)?;
            let editor = rt.editor.lock();
            let handle = editor.buffer(id).map_err(super::core_err)?;
            let profile = rt.lang.lock().profile_for_buffer(handle);
            Ok(profile
                .map(|profile| s(profile.id.clone()))
                .unwrap_or(SteelVal::Void))
        }
    });

    prim(engine, &rt, "%language-for-path", |rt| {
        move |path: String| -> SteelVal {
            rt.lang
                .lock()
                .profile_for_path(&path)
                .map(|profile| s(profile.id.clone()))
                .unwrap_or(SteelVal::Void)
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use parking_lot::Mutex;
    use steel::SteelVal;
    use steel::steel_vm::engine::Engine;
    use zako_core::ids::key_to_u64;
    use zako_core::pos::SourcePos;
    use zako_core::{BufferId, Diagnostic, Editor};
    use zako_protocol::ReplyRoutes;
    use zako_render::RenderSlot;

    use crate::runtime::Runtime;

    fn engine_and_buffer(text: &str) -> (Arc<Runtime>, Engine, BufferId) {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _reply_rx) = crossbeam_channel::unbounded();
        let runtime = Runtime::new(
            editor,
            mailbox,
            replies,
            ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        let engine = crate::engine::create_engine(&runtime);
        let mut editor = runtime.editor.lock();
        let id = editor.create_buffer("diag-test");
        editor.buffer_mut(id).unwrap().set_text(text).unwrap();
        drop(editor);
        (runtime, engine, id)
    }

    fn push_diagnostics(runtime: &Runtime, id: BufferId, diagnostics: Vec<Diagnostic>) {
        runtime.editor.lock().buffer_mut(id).unwrap().diagnostics = diagnostics;
    }

    fn run_value(engine: &mut Engine, source: String) -> SteelVal {
        engine
            .run(source.clone())
            .unwrap_or_else(|error| panic!("{source}: {error}"))
            .pop()
            .expect("one value")
    }

    fn vector_items(value: SteelVal) -> Vec<SteelVal> {
        match value {
            SteelVal::VectorV(values) => values.iter().cloned().collect(),
            other => panic!("expected vector, got {other:?}"),
        }
    }

    fn row_values(value: SteelVal) -> Vec<SteelVal> {
        vector_items(value)
    }

    fn int_value(value: &SteelVal) -> isize {
        match value {
            SteelVal::IntV(number) => *number,
            other => panic!("expected integer, got {other:?}"),
        }
    }

    fn string_value(value: &SteelVal) -> String {
        match value {
            SteelVal::StringV(text) => text.to_string(),
            other => panic!("expected string, got {other:?}"),
        }
    }

    #[test]
    fn buffer_diagnostics_returns_sorted_display_rows() {
        let (_runtime, mut engine, id) = engine_and_buffer("abc\ndef");
        push_diagnostics(
            &_runtime,
            id,
            vec![
                Diagnostic {
                    start: SourcePos::new(6),
                    end: SourcePos::new(7),
                    severity: 2,
                    message: "warn".to_string(),
                    source: Some("lsp".to_string()),
                    code: None,
                },
                Diagnostic {
                    start: SourcePos::new(0),
                    end: SourcePos::new(3),
                    severity: 1,
                    message: "err".to_string(),
                    source: None,
                    code: Some("E1".to_string()),
                },
            ],
        );
        let rows = vector_items(run_value(
            &mut engine,
            format!("(%buffer-diagnostics {})", key_to_u64(id) as i64),
        ));
        assert_eq!(rows.len(), 2);
        let first = row_values(rows[0].clone());
        assert_eq!(int_value(&first[0]), 0);
        assert_eq!(int_value(&first[1]), 3);
        assert_eq!(int_value(&first[2]), 1);
        assert_eq!(string_value(&first[3]), "err");
        assert_eq!(string_value(&first[4]), "");
        assert_eq!(string_value(&first[5]), "E1");
        let second = row_values(rows[1].clone());
        assert_eq!(int_value(&second[0]), 6);
        assert_eq!(int_value(&second[1]), 7);
        assert_eq!(int_value(&second[2]), 2);
        assert_eq!(string_value(&second[3]), "warn");
        assert_eq!(string_value(&second[4]), "lsp");
        assert_eq!(string_value(&second[5]), "");
    }

    #[test]
    fn buffer_diagnostics_maps_virtual_text_and_rejects_unknown_buffers() {
        let (runtime, mut engine, id) = engine_and_buffer("abc");
        push_diagnostics(
            &runtime,
            id,
            vec![Diagnostic {
                start: SourcePos::new(0),
                end: SourcePos::new(2),
                severity: 1,
                message: "err".to_string(),
                source: None,
                code: None,
            }],
        );
        let scheme_id = key_to_u64(id) as i64;
        run_value(
            &mut engine,
            format!("(%virtual-insert {scheme_id} 0 \">>\" \"\" #f #t)"),
        );
        let rows = vector_items(run_value(
            &mut engine,
            format!("(%buffer-diagnostics {scheme_id})"),
        ));
        let row = row_values(rows[0].clone());
        assert_eq!(int_value(&row[0]), 2);
        assert_eq!(int_value(&row[1]), 4);

        let before = int_value(&run_value(
            &mut engine,
            format!("(%buffer-version {scheme_id})"),
        ));
        run_value(
            &mut engine,
            format!("(%buffer-insert! {scheme_id} 0 \"z\")"),
        );
        let after = int_value(&run_value(
            &mut engine,
            format!("(%buffer-version {scheme_id})"),
        ));
        assert!(after > before, "version should change after an edit");

        assert!(engine.run("(%buffer-diagnostics 999999)").is_err());
    }
}
