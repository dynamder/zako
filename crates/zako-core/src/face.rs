//! Faces and the face registry.
//!
//! A face is a resolved style; the registry maps stable `u16` ids to faces and
//! names to ids. Only ids cross the thread boundary (they live in
//! `FaceRun`/`Overlay`), so the UI thread never needs editor state to paint.
//!
//! The first few ids are reserved for chrome that the renderer always knows
//! about. Everything else is allocated on demand: syntax highlighting and
//! diagnostic faces register by name from Scheme (`(%define-face "keyword" ...)`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Color {
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
    White,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
}

impl Face {
    pub fn fg(color: Color) -> Self {
        Self {
            fg: Some(color),
            ..Self::default()
        }
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }
}

/// Stable handle for a face. `u16` so it can sit inside `Overlay` and `FaceRun`
/// without widening the display contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FaceId(pub u16);

impl FaceId {
    pub const DEFAULT: FaceId = FaceId(0);
    pub const MODE_LINE: FaceId = FaceId(1);
    pub const MODE_LINE_INACTIVE: FaceId = FaceId(2);
    pub const MINIBUFFER: FaceId = FaceId(3);
    pub const MINIBUFFER_PROMPT: FaceId = FaceId(4);
    pub const ECHO: FaceId = FaceId(5);
    pub const ECHO_ERROR: FaceId = FaceId(6);
    pub const REGION: FaceId = FaceId(7);

    /// Number of reserved ids; user faces start here.
    pub const BUILTIN_COUNT: u16 = 8;

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Names of the reserved faces, in id order.
const BUILTIN_NAMES: [&str; FaceId::BUILTIN_COUNT as usize] = [
    "default",
    "mode-line",
    "mode-line-inactive",
    "minibuffer",
    "minibuffer-prompt",
    "echo",
    "echo-error",
    "region",
];

/// Name → id registry plus the resolved faces themselves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceTable {
    faces: Vec<Face>,
    names: HashMap<String, u16>,
}

impl Default for FaceTable {
    fn default() -> Self {
        let faces = vec![
            Face::default(),
            Face {
                fg: Some(Color::Black),
                bg: Some(Color::Cyan),
                bold: true,
                ..Face::default()
            },
            Face {
                fg: Some(Color::Gray),
                bg: Some(Color::DarkGray),
                ..Face::default()
            },
            Face::default(),
            Face::fg(Color::Cyan).bold(),
            Face::fg(Color::Gray),
            Face::fg(Color::LightRed),
            Face::bg(Face::default(), Color::DarkGray),
        ];
        let mut names = HashMap::new();
        for (index, name) in BUILTIN_NAMES.iter().enumerate() {
            names.insert((*name).to_string(), index as u16);
        }
        Self { faces, names }
    }
}

impl FaceTable {
    /// Define or redefine `name`, returning its id. Redefining keeps the id so
    /// already-painted overlays keep pointing at the same slot.
    pub fn define(&mut self, name: &str, face: Face) -> FaceId {
        if let Some(&id) = self.names.get(name) {
            self.faces[id as usize] = face;
            return FaceId(id);
        }
        let id = self.faces.len() as u16;
        self.faces.push(face);
        self.names.insert(name.to_string(), id);
        FaceId(id)
    }

    pub fn id(&self, name: &str) -> Option<FaceId> {
        self.names.get(name).map(|&id| FaceId(id))
    }

    pub fn contains(&self, id: FaceId) -> bool {
        id.index() < self.faces.len()
    }

    pub fn get(&self, id: FaceId) -> Face {
        self.faces
            .get(id.index())
            .copied()
            .unwrap_or_else(|| self.faces[0])
    }

    pub fn set(&mut self, id: FaceId, face: Face) {
        if let Some(slot) = self.faces.get_mut(id.index()) {
            *slot = face;
        }
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Name of a face id, for tests and diagnostics.
    pub fn name(&self, id: FaceId) -> Option<&str> {
        if (id.0 as usize) < BUILTIN_NAMES.len() {
            return Some(BUILTIN_NAMES[id.0 as usize]);
        }
        self.names
            .iter()
            .find(|(_, value)| **value == id.0)
            .map(|(name, _)| name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_keep_their_ids() {
        let table = FaceTable::default();
        assert_eq!(table.id("default"), Some(FaceId::DEFAULT));
        assert_eq!(table.id("mode-line"), Some(FaceId::MODE_LINE));
        assert_eq!(table.id("echo-error"), Some(FaceId::ECHO_ERROR));
        assert_eq!(table.len(), FaceId::BUILTIN_COUNT as usize);
        assert_eq!(table.name(FaceId::MODE_LINE), Some("mode-line"));
    }

    #[test]
    fn user_faces_get_fresh_ids_and_can_be_redefined() {
        let mut table = FaceTable::default();
        let keyword = table.define("keyword", Face::fg(Color::Cyan).bold());
        let string = table.define("string", Face::fg(Color::Green));
        assert_ne!(keyword, string);
        assert!(keyword.0 >= FaceId::BUILTIN_COUNT);

        let again = table.define("keyword", Face::fg(Color::Red));
        assert_eq!(again, keyword, "redefining keeps the id");
        assert_eq!(table.get(keyword).fg, Some(Color::Red));
    }

    #[test]
    fn unknown_ids_fall_back_to_default() {
        let table = FaceTable::default();
        assert!(!table.contains(FaceId(9999)));
        assert_eq!(table.get(FaceId(9999)), Face::default());
        assert_eq!(table.id("nope"), None);
    }
}
