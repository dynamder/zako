//! Small system primitives: time, env, key parsing, string helpers.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use steel::SteelVal;
use steel::gc::shared::ShareableMut;
use steel::parser::parser::Parser;
use steel::parser::tryfrom_visitor::TryFromExprKindForSteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use zako_core::grapheme;

use super::register::prim;
use super::{b, err, s, usize_arg, vector};
use crate::runtime::Runtime;

const MAX_FORMAT_DEPTH: usize = 128;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%doc-dir", |rt| {
        move || -> Result<String, steel::SteelErr> {
            rt.doc_dir()
                .map(|dir| dir.to_string_lossy().replace('\\', "/"))
                .ok_or_else(|| err("documentation is not available"))
        }
    });
    prim(engine, &rt, "%extension-status", |rt| {
        move |name: String| -> SteelVal {
            match rt.extension_status(&name) {
                Some(status) => s(status),
                None => b(false),
            }
        }
    });
    prim(engine, &rt, "%now-ms", |rt| {
        move || -> usize { rt.started.elapsed().as_millis() as usize }
    });
    prim(engine, &rt, "%quit!", |rt| {
        move || -> Result<(), steel::SteelErr> { rt.try_quit().map_err(err) }
    });
    prim(engine, &rt, "%quit?", |rt| move || -> bool { rt.is_quit() });
    engine.register_fn(
        "%ensure-eval-depth",
        |source: String| -> Result<bool, steel::SteelErr> {
            crate::engine::ensure_eval_depth(&source).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn(
        "%ensure-value-depth",
        |value: SteelVal| -> Result<bool, steel::SteelErr> {
            crate::engine::ensure_value_depth(&value).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn(
        "%read-datum",
        |source: String| -> Result<SteelVal, steel::SteelErr> { parse_datum(&source).map_err(err) },
    );
    engine.register_fn("%version", || -> String {
        zako_protocol::VERSION.to_string()
    });
    engine.register_fn("%getenv", |name: String| -> String {
        std::env::var(name).unwrap_or_default()
    });
    engine.register_fn("%key-char", |key: String| -> String {
        zako_core::key::key_char(&key)
            .map(|ch| ch.to_string())
            .unwrap_or_default()
    });
    engine.register_fn("%kbd", |spec: String| -> SteelVal {
        let chords: Vec<SteelVal> = zako_core::key::parse_kbd(&spec)
            .into_iter()
            .map(s)
            .collect();
        vector(chords)
    });
    engine.register_fn("%value->string", |value: SteelVal| -> String {
        format_value(&value)
    });
    engine.register_fn("%string-drop-last", |text: String| -> String {
        grapheme::drop_last_grapheme(&text).to_string()
    });
    engine.register_fn("%display-width", |text: String| -> usize {
        grapheme::display_width_with_tabs(&text, 8)
    });
    prim(engine, &rt, "%sleep-ms", |rt| {
        move |millis: i64| -> Result<(), steel::SteelErr> {
            let millis = usize_arg("sleep duration", millis)?;
            let deadline = Instant::now() + Duration::from_millis(millis as u64);
            loop {
                if rt.is_quit() || rt.interrupt_requested() {
                    return Err(err("Interrupted by user"));
                }
                let now = Instant::now();
                if now >= deadline {
                    return Ok(());
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
            }
        }
    });
}

fn parse_datum(source: &str) -> Result<SteelVal, String> {
    crate::engine::ensure_eval_depth(source)?;
    let mut forms = Parser::parse_without_lowering(source)
        .map_err(|error| format!("invalid datum: {error}"))?;
    if forms.len() != 1 {
        return Err(match forms.len() {
            0 => "expected one datum, found none".to_string(),
            count => format!("expected one datum, found {count}"),
        });
    }
    let value = TryFromExprKindForSteelVal::try_from_expr_kind_quoted(forms.remove(0))
        .map_err(|error| format!("invalid datum: {error}"))?;
    crate::engine::ensure_value_depth(&value)?;
    Ok(value)
}

fn format_value(value: &SteelVal) -> String {
    match value {
        SteelVal::StringV(text) => text.to_string(),
        SteelVal::SymbolV(symbol) => symbol.to_string(),
        _ if needs_safe_format(value) => without_error_header(safe_format(value)),
        other => without_error_header(format!("{other}")),
    }
}

type Identity = (usize, usize);

enum ScanTask {
    Enter(SteelVal),
    Leave(Identity),
}

/// Steel's `Display` panics on repeated `HeapAllocated` boxes, overflows the
/// stack on deep box chains, loses depth/cycle protection when rendering hash
/// maps and sets through `Debug`, and expands shared mutable or immutable
/// values, so all of those are rendered iteratively instead.
fn needs_safe_format(root: &SteelVal) -> bool {
    let mut tasks = vec![ScanTask::Enter(root.clone())];
    let mut active: HashSet<Identity> = HashSet::new();
    let mut finished: HashSet<Identity> = HashSet::new();
    while let Some(task) = tasks.pop() {
        let value = match task {
            ScanTask::Leave(id) => {
                active.remove(&id);
                finished.insert(id);
                continue;
            }
            ScanTask::Enter(value) => value,
        };
        if matches!(
            value,
            SteelVal::Boxed(_)
                | SteelVal::HeapAllocated(_)
                | SteelVal::HashMapV(_)
                | SteelVal::HashSetV(_)
        ) {
            return true;
        }
        let Some(id) = identity(&value) else {
            push_children(&mut tasks, &value);
            continue;
        };
        if active.contains(&id) || finished.contains(&id) {
            return true;
        }
        active.insert(id);
        tasks.push(ScanTask::Leave(id));
        push_children(&mut tasks, &value);
    }
    false
}

fn identity(value: &SteelVal) -> Option<Identity> {
    match value {
        SteelVal::ListV(list) if list.is_empty() => None,
        SteelVal::ListV(list) => Some(list.identity_tuple()),
        SteelVal::VectorV(_)
        | SteelVal::HashMapV(_)
        | SteelVal::HashSetV(_)
        | SteelVal::MutableVector(_)
        | SteelVal::Pair(_)
        | SteelVal::Boxed(_)
        | SteelVal::HeapAllocated(_)
        | SteelVal::CustomStruct(_) => value.as_ptr_usize().map(|ptr| (ptr, 0)),
        _ => None,
    }
}

fn push_children(tasks: &mut Vec<ScanTask>, value: &SteelVal) {
    let mut push = |value: SteelVal| tasks.push(ScanTask::Enter(value));
    match value {
        SteelVal::MutableVector(items) => items.borrow(|items| {
            items.iter().cloned().for_each(&mut push);
        }),
        SteelVal::Pair(pair) => {
            push(pair.car());
            push(pair.cdr());
        }
        SteelVal::CustomStruct(structure) => {
            if structure.is_transparent() {
                let mut index = 0;
                while let Some(field) = structure.get_index(index) {
                    push(field.clone());
                    index += 1;
                }
            }
        }
        SteelVal::ListV(list) => list.iter().cloned().for_each(&mut push),
        SteelVal::VectorV(vector) => vector.iter().cloned().for_each(&mut push),
        SteelVal::HashMapV(map) => {
            for (key, value) in map.iter() {
                push(key.clone());
                push(value.clone());
            }
        }
        SteelVal::HashSetV(set) => set.iter().cloned().for_each(&mut push),
        _ => {}
    }
}

enum RenderTask {
    Value(SteelVal, usize),
    Text(&'static str),
    Leave(Identity),
}

fn safe_format(root: &SteelVal) -> String {
    let mut out = String::new();
    let mut tasks = vec![RenderTask::Value(root.clone(), 0)];
    let mut active: HashSet<Identity> = HashSet::new();
    let mut finished: HashSet<Identity> = HashSet::new();
    while let Some(task) = tasks.pop() {
        match task {
            RenderTask::Text(text) => out.push_str(text),
            RenderTask::Leave(id) => {
                active.remove(&id);
                finished.insert(id);
            }
            RenderTask::Value(value, depth) => {
                if depth > MAX_FORMAT_DEPTH {
                    out.push_str("...");
                    continue;
                }
                let Some(id) = identity(&value) else {
                    out.push_str(&value.to_string());
                    continue;
                };
                if active.contains(&id) {
                    out.push_str("#<cycle>");
                    continue;
                }
                if finished.contains(&id) {
                    out.push_str("#<shared>");
                    continue;
                }
                active.insert(id);
                tasks.push(RenderTask::Leave(id));
                match &value {
                    SteelVal::Boxed(inner) => {
                        out.push_str("'#&");
                        tasks.push(RenderTask::Value(inner.read().clone(), depth + 1));
                    }
                    SteelVal::HeapAllocated(inner) => {
                        out.push_str("'#&");
                        tasks.push(RenderTask::Value(inner.get(), depth + 1));
                    }
                    SteelVal::MutableVector(items) => {
                        out.push_str("#(");
                        tasks.push(RenderTask::Text(")"));
                        let items = items.borrow(|items| items.clone());
                        push_delimited(&mut tasks, items, depth, " ", false);
                    }
                    SteelVal::VectorV(vector) => {
                        out.push_str("#(");
                        tasks.push(RenderTask::Text(")"));
                        push_delimited(&mut tasks, vector.iter().cloned(), depth, " ", false);
                    }
                    SteelVal::ListV(list) => {
                        out.push('(');
                        tasks.push(RenderTask::Text(")"));
                        push_delimited(&mut tasks, list.iter().cloned(), depth, " ", false);
                    }
                    SteelVal::Pair(pair) => {
                        out.push('(');
                        tasks.push(RenderTask::Text(")"));
                        tasks.push(RenderTask::Value(pair.cdr(), depth + 1));
                        tasks.push(RenderTask::Text(" . "));
                        tasks.push(RenderTask::Value(pair.car(), depth + 1));
                    }
                    SteelVal::CustomStruct(structure) => {
                        if structure.is_transparent() {
                            out.push('(');
                            out.push_str(&structure.name().to_string());
                            tasks.push(RenderTask::Text(")"));
                            let mut fields = Vec::new();
                            let mut index = 0;
                            while let Some(field) = structure.get_index(index) {
                                fields.push(field.clone());
                                index += 1;
                            }
                            push_delimited(&mut tasks, fields, depth, " ", true);
                        } else {
                            out.push('(');
                            out.push_str(&structure.name().to_string());
                            out.push(')');
                        }
                    }
                    SteelVal::HashMapV(map) => {
                        out.push_str("#<hashmap {");
                        tasks.push(RenderTask::Text("}>"));
                        let entries: Vec<(SteelVal, SteelVal)> = map
                            .iter()
                            .map(|(key, value)| (key.clone(), value.clone()))
                            .collect();
                        for (index, (key, value)) in entries.into_iter().enumerate().rev() {
                            tasks.push(RenderTask::Value(value, depth + 1));
                            tasks.push(RenderTask::Text(": "));
                            tasks.push(RenderTask::Value(key, depth + 1));
                            if index > 0 {
                                tasks.push(RenderTask::Text(", "));
                            }
                        }
                    }
                    SteelVal::HashSetV(set) => {
                        out.push_str("#<hashset {");
                        tasks.push(RenderTask::Text("}>"));
                        let items: Vec<SteelVal> = set.iter().cloned().collect();
                        push_delimited(&mut tasks, items, depth, ", ", false);
                    }
                    _ => out.push_str(&value.to_string()),
                }
            }
        }
    }
    out
}

fn push_delimited(
    tasks: &mut Vec<RenderTask>,
    items: impl IntoIterator<Item = SteelVal>,
    depth: usize,
    separator: &'static str,
    leading_separator: bool,
) {
    let items: Vec<SteelVal> = items.into_iter().collect();
    for (index, item) in items.into_iter().enumerate().rev() {
        tasks.push(RenderTask::Value(item, depth + 1));
        if index > 0 || leading_separator {
            tasks.push(RenderTask::Text(separator));
        }
    }
}

/// Steel renders a raised value as `Error: <Kind>: <message>`; the echo area
/// wants the message only.
fn without_error_header(text: String) -> String {
    let message = text
        .strip_prefix("Error: ")
        .and_then(|rest| rest.split_once(": "))
        .map(|(_kind, message)| message.trim_start().to_string());
    message.unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_the_steel_error_header() {
        assert_eq!(
            without_error_header("Error: Generic:  Quit".to_string()),
            "Quit"
        );
        assert_eq!(
            without_error_header("Error: TypeMismatch: car expected a pair".to_string()),
            "car expected a pair"
        );
        assert_eq!(without_error_header("plain text".to_string()), "plain text");
    }

    #[test]
    fn detects_a_cycle_that_crosses_a_box() {
        let cell = steel::gc::Gc::new_mut(SteelVal::BoolV(false));
        let value = SteelVal::Boxed(cell.clone());
        *cell.write() = value.clone();
        let rendered = format_value(&value);
        assert!(rendered.contains("cycle"));
    }

    #[test]
    fn formats_repeated_boxes_without_a_cycle_marker() {
        let shared = SteelVal::boxed(SteelVal::IntV(7));
        let value = SteelVal::ListV(vec![shared.clone(), shared].into());
        let rendered = format_value(&value);
        assert!(rendered.contains('7'));
        assert!(!rendered.contains("cycle"));
    }

    #[test]
    fn bounds_a_deep_box_chain() {
        let mut value = SteelVal::IntV(1);
        for _ in 0..300 {
            value = SteelVal::boxed(value);
        }
        let rendered = format_value(&value);
        assert!(rendered.ends_with("..."));
        assert!(rendered.len() < 4096);
    }

    #[test]
    fn formats_repeated_empty_lists_without_sharing() {
        let empty = SteelVal::ListV(Vec::<SteelVal>::new().into());
        let value = SteelVal::ListV(vec![empty.clone(), empty].into());
        assert_eq!(format_value(&value), "(() ())");
    }

    #[test]
    fn parses_exactly_one_datum_without_evaluating() {
        assert_eq!(format_value(&parse_datum("42").unwrap()), "42");
        assert_eq!(format_value(&parse_datum("(index)").unwrap()), "(index)");
        assert!(parse_datum("").is_err());
        assert!(parse_datum("(index) (index)").is_err());
        assert!(parse_datum("(index").is_err());
        assert!(parse_datum("(index) ) (define injected 1) (").is_err());
    }

    #[test]
    fn formats_shared_lists_linearly() {
        let mut value = SteelVal::ListV(vec![SteelVal::IntV(1)].into());
        for _ in 0..26 {
            let previous = value.clone();
            value = SteelVal::ListV(vec![previous.clone(), previous].into());
        }
        let rendered = format_value(&value);
        assert!(rendered.contains('1'));
        assert!(rendered.len() < 4096);
    }
}
