//! Language-level policy: which grammar to use, which named queries exist,
//! how captures map to faces, and which language servers serve the language.
//!
//! A profile is plain data. It can be built in Rust for a builtin language, or
//! registered from Scheme for a user language. The profile never contains a
//! parsed tree or a server process; those belong to the buffer and the session.

use std::collections::HashMap;
use std::fmt;

use serde_json::Value;

use crate::grammar::Grammar;

/// A language server that can serve a profile.
///
/// `name` is stable and is half of the session key. The remaining fields are
/// startup policy; protocol state lives in `zako-lsp-host`.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub language_id: Option<String>,
    /// Ancestor entries (files or directories) used to find the workspace root.
    /// The first marker that exists wins; order is priority.
    pub root_markers: Vec<String>,
    /// Entries that must exist directly under the chosen root.
    pub required_root_patterns: Vec<String>,
    pub initialization_options: Value,
    /// Answer source for `workspace/configuration`.
    pub settings: Value,
    pub timeout_ms: u64,
    pub auto_start: bool,
}

impl ServerSpec {
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            language_id: None,
            root_markers: vec![".git".to_string()],
            required_root_patterns: Vec::new(),
            initialization_options: Value::Null,
            settings: Value::Null,
            timeout_ms: 3_000,
            auto_start: true,
        }
    }
}

/// Everything the syntax and server layers need to know about one language.
#[derive(Clone)]
pub struct LanguageProfile {
    /// zako language id, used by buffers and query caches.
    pub id: String,
    /// languageId sent to language servers; often differs from `id`.
    pub lsp_language_id: String,
    /// Extensions including the dot, or bare file names for extensionless files.
    pub file_types: Vec<String>,
    /// The grammar source: a builtin function or a dynamically loaded library.
    /// The profile keeps the loaded handle alive for every parser and query.
    pub grammar: Grammar,
    /// Named query sets: `highlights`, `indents`, `injections`, `textobjects`,
    /// `folds`, `locals`, `tags`. The engine does not interpret the names.
    pub queries: HashMap<String, String>,
    /// Capture name → face name for the highlight consumer.
    pub capture_faces: HashMap<String, String>,
    pub servers: Vec<ServerSpec>,
}

impl fmt::Debug for LanguageProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LanguageProfile")
            .field("id", &self.id)
            .field("grammar", &self.grammar)
            .field("lsp_language_id", &self.lsp_language_id)
            .field("file_types", &self.file_types)
            .field("queries", &self.queries.keys().collect::<Vec<_>>())
            .field("capture_faces", &self.capture_faces)
            .field("servers", &self.servers)
            .finish_non_exhaustive()
    }
}

impl LanguageProfile {
    pub fn query(&self, name: &str) -> Option<&str> {
        self.queries.get(name).map(String::as_str)
    }

    pub fn face_for_capture(&self, capture: &str) -> Option<&str> {
        self.capture_faces.get(capture).map(String::as_str)
    }

    pub fn matches_path(&self, path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        let name = lower.rsplit(['/', '\\']).next().unwrap_or(lower.as_str());
        self.file_types.iter().any(|file_type| {
            let file_type = file_type.to_ascii_lowercase();
            if file_type.starts_with('.') {
                lower.ends_with(&file_type)
            } else {
                // Accept both `"scm"` and `"Makefile"`; the former is a suffix,
                // the latter an exact file name.
                name == file_type || lower.ends_with(&format!(".{file_type}"))
            }
        })
    }
}

/// Runtime language registry. Builtins are present from startup; Scheme may
/// register additional profiles once it has read their queries.
#[derive(Default)]
pub struct LanguageRegistry {
    profiles: Vec<std::sync::Arc<LanguageProfile>>,
}

impl LanguageRegistry {
    pub fn with_builtins() -> Self {
        let mut registry = Self::default();
        registry.register(crate::scheme::profile());
        registry
    }

    /// Replace an existing profile with the same id, or append a new one.
    pub fn register(&mut self, profile: LanguageProfile) {
        let profile = std::sync::Arc::new(profile);
        match self
            .profiles
            .iter_mut()
            .find(|entry| entry.id == profile.id)
        {
            Some(entry) => *entry = profile,
            None => self.profiles.push(profile),
        }
    }

    pub fn by_id(&self, id: &str) -> Option<std::sync::Arc<LanguageProfile>> {
        self.profiles.iter().find(|entry| entry.id == id).cloned()
    }

    pub fn by_path(&self, path: &str) -> Option<std::sync::Arc<LanguageProfile>> {
        self.profiles
            .iter()
            .find(|entry| entry.matches_path(path))
            .cloned()
    }

    pub fn iter(&self) -> impl Iterator<Item = &std::sync::Arc<LanguageProfile>> {
        self.profiles.iter()
    }
}

/// Errors from parsing or querying. These are surfaced to Scheme and to the
/// language-health command instead of panicking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageError(pub String);

impl LanguageError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for LanguageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LanguageError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_types_accept_extensions_and_exact_names() {
        let mut profile = crate::scheme::profile();
        profile.file_types = vec!["scm".to_string(), "Makefile".to_string()];
        assert!(profile.matches_path("src/main.scm"));
        assert!(profile.matches_path("Makefile"));
        assert!(!profile.matches_path("src/main.rs"));
    }

    #[test]
    fn registry_replaces_a_profile_without_duplicating_it() {
        let mut registry = LanguageRegistry::with_builtins();
        let mut profile = crate::scheme::profile();
        profile.id = "canary".to_string();
        registry.register(profile.clone());
        registry.register(profile);
        assert_eq!(
            registry
                .iter()
                .filter(|profile| profile.id == "canary")
                .count(),
            1
        );
        assert!(registry.by_path("x.canary").is_none());
        assert!(registry.by_path("x.scm").is_some());
    }
}
