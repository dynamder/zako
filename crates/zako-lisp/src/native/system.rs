//! Small system primitives: time, env, key parsing, string helpers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use steel::SteelVal;
use steel::gc::shared::ShareableMut;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use zako_core::grapheme;

use super::register::prim;
use super::{b, err, s, vector};
use crate::runtime::Runtime;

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
        move || {
            rt.request_quit();
        }
    });
    prim(engine, &rt, "%quit?", |rt| move || -> bool { rt.is_quit() });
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
        match &value {
            SteelVal::StringV(text) => text.to_string(),
            SteelVal::SymbolV(symbol) => symbol.to_string(),
            _ if cycle_crosses_box(&value) => "#<cycle>".to_string(),
            other => without_error_header(format!("{other}")),
        }
    });
    engine.register_fn("%string-drop-last", |text: String| -> String {
        grapheme::drop_last_grapheme(&text).to_string()
    });
    engine.register_fn("%display-width", |text: String| -> usize {
        grapheme::display_width_with_tabs(&text, 8)
    });
    engine.register_fn("%sleep-ms", |millis: usize| {
        std::thread::sleep(std::time::Duration::from_millis(millis as u64));
    });
}

enum Visit {
    Enter(SteelVal),
    Leave(usize),
}

/// Steel's `Display` starts a fresh cycle detector whenever it descends into a
/// box, so a box that points back into its own value recurses until the stack
/// overflows. A cycle that crosses a box is therefore rendered as a plain
/// marker; cycles made only of pairs, lists or mutable vectors are left to
/// Steel, which already prints them with `#n=` labels.
fn cycle_crosses_box(root: &SteelVal) -> bool {
    let mut visits = vec![Visit::Enter(root.clone())];
    let mut path: Vec<(usize, bool)> = Vec::new();
    let mut positions: HashMap<usize, usize> = HashMap::new();
    let mut finished: HashSet<usize> = HashSet::new();
    while let Some(visit) = visits.pop() {
        match visit {
            Visit::Leave(id) => {
                positions.remove(&id);
                path.pop();
                finished.insert(id);
            }
            Visit::Enter(value) => {
                let Some((id, is_box)) = mutable_identity(&value) else {
                    push_children(&mut visits, &value);
                    continue;
                };
                if let Some(&start) = positions.get(&id) {
                    if path[start..].iter().any(|(_, is_box)| *is_box) {
                        return true;
                    }
                    continue;
                }
                if finished.contains(&id) {
                    continue;
                }
                positions.insert(id, path.len());
                path.push((id, is_box));
                visits.push(Visit::Leave(id));
                push_children(&mut visits, &value);
            }
        }
    }
    false
}

fn mutable_identity(value: &SteelVal) -> Option<(usize, bool)> {
    match value {
        SteelVal::Boxed(inner) => Some((inner.as_ptr() as usize, true)),
        SteelVal::HeapAllocated(inner) => Some((inner.as_ptr_usize(), true)),
        SteelVal::MutableVector(inner) => Some((inner.as_ptr_usize(), false)),
        SteelVal::Pair(pair) => Some((pair.as_ptr() as usize, false)),
        SteelVal::CustomStruct(structure) => Some((structure.as_ptr() as usize, false)),
        _ => None,
    }
}

fn push_children(visits: &mut Vec<Visit>, value: &SteelVal) {
    match value {
        SteelVal::Boxed(inner) => {
            let guard = inner.read();
            visits.push(Visit::Enter(SteelVal::clone(&guard)));
        }
        SteelVal::HeapAllocated(inner) => visits.push(Visit::Enter(inner.get())),
        SteelVal::MutableVector(items) => items.borrow(|items| {
            visits.extend(items.iter().cloned().map(Visit::Enter));
        }),
        SteelVal::Pair(pair) => {
            visits.push(Visit::Enter(pair.car()));
            visits.push(Visit::Enter(pair.cdr()));
        }
        SteelVal::CustomStruct(structure) => {
            if structure.is_transparent() {
                let mut index = 0;
                while let Some(field) = structure.get_index(index) {
                    visits.push(Visit::Enter(field.clone()));
                    index += 1;
                }
            }
        }
        SteelVal::ListV(list) => visits.extend(list.iter().cloned().map(Visit::Enter)),
        SteelVal::VectorV(vector) => visits.extend(vector.iter().cloned().map(Visit::Enter)),
        SteelVal::HashMapV(map) => {
            for (key, value) in map.iter() {
                visits.push(Visit::Enter(key.clone()));
                visits.push(Visit::Enter(value.clone()));
            }
        }
        SteelVal::HashSetV(set) => visits.extend(set.iter().cloned().map(Visit::Enter)),
        _ => {}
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
        assert!(cycle_crosses_box(&value));
    }

    #[test]
    fn plain_boxes_are_not_cycles() {
        let cell = steel::gc::Gc::new_mut(SteelVal::IntV(1));
        assert!(!cycle_crosses_box(&SteelVal::Boxed(cell)));
    }
}
