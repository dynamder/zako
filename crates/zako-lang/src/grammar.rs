//! Grammar references: builtins linked into the binary, or grammars loaded
//! from a platform dynamic library.
//!
//! A loaded grammar owns its library handle. The handle outlives every parser
//! and query that uses the language because [`LanguageProfile`] holds a
//! [`Grammar`] clone.
//!
//! [`LanguageProfile`]: crate::profile::LanguageProfile

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tree_sitter::Language;
use tree_sitter_language::LanguageFn;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrammarError(pub String);

impl GrammarError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for GrammarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GrammarError {}

/// A parsed grammar reference. Builtins are cheap function pointers; dynamic
/// grammars hold the `dlopen` handle so the code cannot be unloaded while a
/// parser still points into it.
#[derive(Clone)]
pub enum Grammar {
    Builtin(fn() -> Language),
    Dynamic(Arc<LoadedGrammar>),
}

impl Grammar {
    pub fn builtin(load: fn() -> Language) -> Self {
        Self::Builtin(load)
    }

    pub fn language(&self) -> Language {
        match self {
            Self::Builtin(load) => load(),
            Self::Dynamic(grammar) => grammar.language.clone(),
        }
    }

    /// Load a grammar from `path`. `symbol` overrides the conventional
    /// `tree_sitter_<name>` symbol derived from the file name.
    pub fn load(path: &Path, symbol: Option<&str>) -> Result<Self, GrammarError> {
        if !path.is_file() {
            return Err(GrammarError::new(format!(
                "grammar library not found: {}",
                path.display()
            )));
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(extension.as_deref(), Some("so" | "dll" | "dylib")) {
            return Err(GrammarError::new(format!(
                "grammar library must be .so/.dll/.dylib: {}",
                path.display()
            )));
        }

        let symbol = match symbol {
            Some(symbol) if !symbol.is_empty() => symbol.to_string(),
            _ => symbol_for_path(path)?,
        };
        // SAFETY: the path exists and has a platform library extension. The
        // exported function is validated below before it is used as a parser
        // language; callers are responsible for trusting the library itself.
        let library = unsafe { libloading::Library::new(path) }.map_err(|error| {
            GrammarError::new(format!("cannot load {}: {error}", path.display()))
        })?;
        let name = format!("{symbol}\0");
        // SAFETY: we only borrow the symbol for this call and copy the returned
        // function pointer via `LanguageFn`.
        let load: libloading::Symbol<unsafe extern "C" fn() -> *const ()> = unsafe {
            library.get(name.as_bytes()).map_err(|error| {
                GrammarError::new(format!(
                    "{} does not export `{symbol}`: {error}",
                    path.display()
                ))
            })?
        };
        let language = Language::new(unsafe { LanguageFn::from_raw(*load) });
        let abi = language.abi_version();
        if !(tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION)
            .contains(&abi)
        {
            return Err(GrammarError::new(format!(
                "{} uses tree-sitter ABI {abi}; zako supports {}..={}",
                path.display(),
                tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION,
                tree_sitter::LANGUAGE_VERSION
            )));
        }
        if language.node_kind_count() == 0 {
            return Err(GrammarError::new(format!(
                "{} exported an empty grammar",
                path.display()
            )));
        }
        Ok(Self::Dynamic(Arc::new(LoadedGrammar {
            path: path.to_path_buf(),
            symbol,
            language,
            _library: library,
        })))
    }

    pub fn source(&self) -> String {
        match self {
            Self::Builtin(_) => "builtin".to_string(),
            Self::Dynamic(grammar) => grammar.path.display().to_string(),
        }
    }
}

impl fmt::Debug for Grammar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(_) => f.write_str("Grammar::Builtin"),
            Self::Dynamic(grammar) => f
                .debug_struct("Grammar::Dynamic")
                .field("path", &grammar.path)
                .field("symbol", &grammar.symbol)
                .finish(),
        }
    }
}

pub struct LoadedGrammar {
    path: PathBuf,
    symbol: String,
    language: Language,
    /// Field order matters: the library must remain loaded while `language`
    /// points into it. Drop order is declaration order, so this stays last.
    _library: libloading::Library,
}

impl LoadedGrammar {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }
}

/// Derive the conventional tree-sitter symbol from a library file name:
/// `libtree-sitter-scheme.so` → `tree_sitter_scheme`.
pub fn symbol_for_path(path: &Path) -> Result<String, GrammarError> {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| GrammarError::new(format!("invalid grammar path: {}", path.display())))?;
    let mut name = stem;
    if let Some(rest) = name.strip_prefix("lib") {
        name = rest;
    }
    if let Some(rest) = name.strip_prefix("tree-sitter-") {
        name = rest;
    }
    let name = name.replace('-', "_");
    if name.starts_with("tree_sitter_") {
        Ok(name)
    } else {
        Ok(format!("tree_sitter_{name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_symbols_from_platform_names() {
        assert_eq!(
            symbol_for_path(Path::new("libtree-sitter-scheme.so")).unwrap(),
            "tree_sitter_scheme"
        );
        assert_eq!(
            symbol_for_path(Path::new("tree-sitter-scheme.dll")).unwrap(),
            "tree_sitter_scheme"
        );
        assert_eq!(
            symbol_for_path(Path::new("tree_sitter_scheme.dylib")).unwrap(),
            "tree_sitter_scheme"
        );
    }

    #[test]
    fn missing_library_is_an_error() {
        let error = Grammar::load(Path::new("target/does-not-exist.dll"), None).unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[test]
    fn wrong_extension_is_rejected_before_dlopen() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let error = Grammar::load(&path, None).unwrap_err();
        assert!(error.to_string().contains(".so"), "{error}");
    }

    #[test]
    #[ignore = "set ZAKO_TEST_GRAMMAR_LIB to a tree-sitter grammar .so/.dll/.dylib"]
    fn loads_a_real_grammar() {
        let Some(path) = std::env::var_os("ZAKO_TEST_GRAMMAR_LIB") else {
            eprintln!("skipping: ZAKO_TEST_GRAMMAR_LIB is not set");
            return;
        };
        let symbol = std::env::var("ZAKO_TEST_GRAMMAR_SYMBOL").ok();
        let path = PathBuf::from(path);
        let path = if path.is_absolute() {
            path
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(path)
        };
        let grammar = Grammar::load(&path, symbol.as_deref()).expect("load grammar");
        let language = grammar.language();
        assert!(
            (tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION)
                .contains(&language.abi_version())
        );
        crate::parse::Document::new(language, "fixture").expect("parser accepts grammar");
    }
}
