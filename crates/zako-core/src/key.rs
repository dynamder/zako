//! Canonical key spelling shared by the TUI backend, `kbd` and keymaps.
//!
//! TUI terminals cannot distinguish `Tab`/`C-i`, `Enter`/`C-m` or
//! `Esc`/`C-[`; those all collapse to the canonical control spelling. Named
//! keys keep their capitalisation (`Backspace`, `S-Left`, `F5`), printable
//! characters stay literal (`A`, `你`, ` `) unless a modifier is present.

use unicode_segmentation::UnicodeSegmentation;

/// Build a canonical chord from a base name / character and modifiers.
///
/// `base` is either a single character or one of the named keys
/// (`Backspace`, `Left`, `F5`, ...).
pub fn chord(base: &str, ctrl: bool, alt: bool, shift: bool) -> String {
    // Aliases mandated by the terminal matrix in docs/design.md 5.3.
    if !alt {
        match base {
            "Tab" if !shift => return "C-i".to_string(),
            "Enter" if !ctrl => return "C-m".to_string(),
            "Esc" if !ctrl => return "C-[".to_string(),
            " " if ctrl => return "C-@".to_string(),
            _ => {}
        }
    }
    if ctrl && !alt && base.eq_ignore_ascii_case("space") {
        return "C-@".to_string();
    }

    let mut modifiers = String::new();
    if ctrl {
        modifiers.push_str("C-");
    }
    if alt {
        modifiers.push_str("M-");
    }
    if shift {
        modifiers.push_str("S-");
    }

    // Letters always appear lower-case in modified chords so `M-x` and
    // `C-M-x` are stable across terminals that report either case.
    let base = if (ctrl || alt) && base.chars().count() == 1 {
        base.to_ascii_lowercase()
    } else {
        base.to_string()
    };
    format!("{modifiers}{base}")
}

/// Parse an Emacs-flavoured key description: `"C-x C-s"`, `"M-x"`,
/// `"C-SPC"`, `"S-Left"`, `"C-x C-f"`. Whitespace separates chords.
pub fn parse_kbd(spec: &str) -> Vec<String> {
    let mut chords = Vec::new();
    for token in spec.split_whitespace() {
        if let Some(chord) = parse_chord(token) {
            chords.push(chord);
        }
    }
    chords
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len()
        && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

pub fn parse_chord(token: &str) -> Option<String> {
    let mut rest = token;
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;

    loop {
        if let Some(stripped) = strip_prefix_ci(rest, "ctrl-") {
            ctrl = true;
            rest = stripped;
        } else if let Some(stripped) = strip_prefix_ci(rest, "c-") {
            ctrl = true;
            rest = stripped;
        } else if let Some(stripped) = strip_prefix_ci(rest, "alt-") {
            alt = true;
            rest = stripped;
        } else if let Some(stripped) = strip_prefix_ci(rest, "m-") {
            alt = true;
            rest = stripped;
        } else if let Some(stripped) = strip_prefix_ci(rest, "shift-") {
            shift = true;
            rest = stripped;
        } else if let Some(stripped) = strip_prefix_ci(rest, "s-") {
            shift = true;
            rest = stripped;
        } else {
            break;
        }
        if rest.is_empty() {
            return None;
        }
    }

    let base = match rest.to_ascii_lowercase().as_str() {
        "tab" => "Tab",
        "ret" | "return" | "enter" => "Enter",
        "esc" | "escape" => "Esc",
        "spc" | "space" => " ",
        "bs" | "backspace" => "Backspace",
        "del" | "delete" => "Delete",
        "ins" | "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pgup" | "pageup" => "PageUp",
        "pgdn" | "pagedown" => "PageDown",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        other if other.starts_with('f') && other[1..].parse::<u8>().is_ok() => {
            return Some(format!(
                "{}{}",
                modifier_prefix(ctrl, alt, shift),
                rest.to_ascii_uppercase()
            ));
        }
        _ => rest,
    };

    // A single literal character keeps its case when unmodified.
    Some(chord(base, ctrl, alt, shift))
}

fn modifier_prefix(ctrl: bool, alt: bool, shift: bool) -> &'static str {
    match (ctrl, alt, shift) {
        (false, false, false) => "",
        (true, false, false) => "C-",
        (false, true, false) => "M-",
        (false, false, true) => "S-",
        (true, true, false) => "C-M-",
        (true, false, true) => "C-S-",
        (false, true, true) => "M-S-",
        (true, true, true) => "C-M-S-",
    }
}

/// The literal text a key would insert, if it is a plain printable key.
pub fn key_char(key: &str) -> Option<char> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Some(ch),
        _ => {
            let graphemes: Vec<&str> = key.graphemes(true).collect();
            if graphemes.len() == 1 {
                graphemes[0].chars().next()
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_aliases() {
        assert_eq!(chord("Tab", false, false, false), "C-i");
        assert_eq!(chord("Enter", false, false, false), "C-m");
        assert_eq!(chord("Esc", false, false, false), "C-[");
        assert_eq!(chord(" ", true, false, false), "C-@");
        assert_eq!(chord("i", true, false, false), "C-i");
        assert_eq!(chord("x", false, true, false), "M-x");
    }

    #[test]
    fn named_keys_and_modifiers() {
        assert_eq!(chord("Left", false, false, true), "S-Left");
        assert_eq!(chord("Left", true, true, false), "C-M-Left");
        assert_eq!(chord("Backspace", true, false, false), "C-Backspace");
        assert_eq!(chord("F5", false, false, false), "F5");
    }

    #[test]
    fn kbd_parsing() {
        assert_eq!(parse_kbd("C-x C-s"), vec!["C-x", "C-s"]);
        assert_eq!(parse_kbd("M-x"), vec!["M-x"]);
        assert_eq!(parse_kbd("C-SPC"), vec!["C-@"]);
        assert_eq!(parse_kbd("C-x 4 f"), vec!["C-x", "4", "f"]);
        assert_eq!(parse_kbd("S-Left"), vec!["S-Left"]);
        assert_eq!(parse_kbd("C-M-x"), vec!["C-M-x"]);
        assert_eq!(parse_kbd("C--"), vec!["C--"]);
        assert_eq!(parse_kbd("F10"), vec!["F10"]);
    }

    #[test]
    fn key_chars() {
        assert_eq!(key_char("a"), Some('a'));
        assert_eq!(key_char("你"), Some('你'));
        assert_eq!(key_char("C-x"), None);
        assert_eq!(key_char("Backspace"), None);
    }
}
