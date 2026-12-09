//! Convert the Scheme state document to JSON.
//!
//! This is the only place the owner thread turns a Scheme value into data, and
//! it is deliberately narrow: a whitelist of scalar/container types, a depth
//! and node budget, and opaque placeholders for everything else. Nothing is
//! stored after the call.

use serde_json::{Map, Value};
use steel::SteelVal;

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 100_000;

pub fn to_json(value: &SteelVal) -> Result<Value, String> {
    let mut budget = MAX_NODES;
    convert(value, 0, &mut budget)
}

fn convert(value: &SteelVal, depth: usize, budget: &mut usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err("state document is too deep".to_string());
    }
    if *budget == 0 {
        return Err("state document is too large".to_string());
    }
    *budget -= 1;

    match value {
        SteelVal::BoolV(value) => Ok(Value::Bool(*value)),
        SteelVal::IntV(value) => Ok(Value::from(*value)),
        SteelVal::NumV(value) if value.is_finite() => Ok(Value::from(*value)),
        SteelVal::NumV(_) => Ok(Value::Null),
        SteelVal::StringV(value) => Ok(Value::String(value.to_string())),
        SteelVal::CharV(value) => Ok(Value::String(value.to_string())),
        SteelVal::SymbolV(value) if value.as_str() == "null" => Ok(Value::Null),
        SteelVal::SymbolV(value) => Ok(Value::String(value.to_string())),
        SteelVal::Void => Ok(Value::Null),
        SteelVal::VectorV(vector) => {
            let items: Vec<&SteelVal> = vector.iter().collect();
            if matches!(items.first(), Some(SteelVal::SymbolV(tag)) if tag.as_str() == "object") {
                return object(&items[1..], depth, budget);
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(convert(item, depth + 1, budget)?);
            }
            Ok(Value::Array(out))
        }
        SteelVal::ListV(list) => {
            let mut out = Vec::new();
            for item in list.iter() {
                out.push(convert(item, depth + 1, budget)?);
            }
            Ok(Value::Array(out))
        }
        SteelVal::Pair(pair) => Ok(Value::Array(vec![
            convert(pair.car_ref(), depth + 1, budget)?,
            convert(pair.cdr_ref(), depth + 1, budget)?,
        ])),
        _ => Ok(Value::String("#<opaque>".to_string())),
    }
}

/// `(vector 'object key value key value ...)` becomes a JSON object.
fn object(items: &[&SteelVal], depth: usize, budget: &mut usize) -> Result<Value, String> {
    if items.len() % 2 != 0 {
        return Err("state object has an odd number of fields".to_string());
    }
    let mut map = Map::new();
    for field in items.chunks(2) {
        let key = match field[0] {
            SteelVal::StringV(key) => key.to_string(),
            SteelVal::SymbolV(key) => key.to_string(),
            _ => return Err("state object key is not a string or symbol".to_string()),
        };
        map.insert(key, convert(field[1], depth + 1, budget)?);
    }
    Ok(Value::Object(map))
}
