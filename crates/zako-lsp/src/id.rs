//! JSON-RPC request ids. Servers may use numbers or strings; other JSON values
//! are not valid ids and are rejected at the protocol boundary.

use std::fmt;

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ServerRequestId(Repr);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Repr {
    Number(i64),
    Text(String),
}

impl ServerRequestId {
    pub fn number(value: i64) -> Self {
        Self(Repr::Number(value))
    }

    pub fn text(value: impl Into<String>) -> Self {
        Self(Repr::Text(value.into()))
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        match value {
            Value::Number(number) => number.as_i64().map(Self::number),
            Value::String(text) => Some(Self::text(text.clone())),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match &self.0 {
            Repr::Number(number) => Value::from(*number),
            Repr::Text(text) => Value::String(text.clone()),
        }
    }
}

impl fmt::Display for ServerRequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Number(number) => number.fmt(f),
            Repr::Text(text) => text.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_and_strings_round_trip() {
        for value in [json!(7), json!("edit-1")] {
            let id = ServerRequestId::from_json(&value).expect("valid id");
            assert_eq!(id.to_json(), value);
        }
        assert!(ServerRequestId::from_json(&json!(null)).is_none());
        assert!(ServerRequestId::from_json(&json!({})).is_none());
    }
}
