//! crossterm -> zako canonical input mapping.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use zako_core::event::{InputEvent, KeyInput, KeyKind, MouseKind};
use zako_core::key as kbd;

pub fn map_event(event: Event) -> Option<InputEvent> {
    match event {
        Event::Key(key) => map_key(key).map(InputEvent::Key),
        Event::Mouse(mouse) => Some(InputEvent::Mouse {
            x: mouse.column,
            y: mouse.row,
            kind: map_mouse(mouse.kind),
        }),
        Event::Resize(width, height) => Some(InputEvent::Resize(width, height)),
        Event::Paste(text) => Some(InputEvent::Paste(text)),
        Event::FocusGained => Some(InputEvent::Focus(true)),
        Event::FocusLost => Some(InputEvent::Focus(false)),
    }
}

pub fn map_key(key: KeyEvent) -> Option<KeyInput> {
    let kind = match key.kind {
        KeyEventKind::Press => KeyKind::Press,
        KeyEventKind::Repeat => KeyKind::Repeat,
        KeyEventKind::Release => return None,
    };

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let mut shift = key.modifiers.contains(KeyModifiers::SHIFT);

    let base = match key.code {
        KeyCode::Char(ch) => {
            // Shift is already reflected in the character itself for text;
            // only named keys keep an explicit S- prefix.
            shift = false;
            if ctrl || alt {
                ch.to_ascii_lowercase().to_string()
            } else {
                ch.to_string()
            }
        }
        KeyCode::Backspace => "Backspace".to_string(),
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Left => "Left".to_string(),
        KeyCode::Right => "Right".to_string(),
        KeyCode::Up => "Up".to_string(),
        KeyCode::Down => "Down".to_string(),
        KeyCode::Home => "Home".to_string(),
        KeyCode::End => "End".to_string(),
        KeyCode::PageUp => "PageUp".to_string(),
        KeyCode::PageDown => "PageDown".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::BackTab => {
            shift = true;
            "Tab".to_string()
        }
        KeyCode::Delete => "Delete".to_string(),
        KeyCode::Insert => "Insert".to_string(),
        KeyCode::F(number) => format!("F{number}"),
        KeyCode::Esc => "Esc".to_string(),
        _ => return None,
    };

    Some(KeyInput {
        key: kbd::chord(&base, ctrl, alt, shift),
        kind,
    })
}

fn map_mouse(kind: MouseEventKind) -> MouseKind {
    match kind {
        MouseEventKind::Down(_) => MouseKind::Down,
        MouseEventKind::Up(_) => MouseKind::Up,
        MouseEventKind::Drag(_) => MouseKind::Drag,
        MouseEventKind::ScrollUp => MouseKind::ScrollUp,
        MouseEventKind::ScrollDown => MouseKind::ScrollDown,
        MouseEventKind::Moved => MouseKind::Move,
        MouseEventKind::ScrollLeft => MouseKind::ScrollLeft,
        MouseEventKind::ScrollRight => MouseKind::ScrollRight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn plain_characters_keep_case() {
        let mapped = map_key(press(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(mapped.key, "A");
        let mapped = map_key(press(KeyCode::Char('你'), KeyModifiers::empty())).unwrap();
        assert_eq!(mapped.key, "你");
    }

    #[test]
    fn control_and_alt() {
        assert_eq!(
            map_key(press(KeyCode::Char('x'), KeyModifiers::CONTROL))
                .unwrap()
                .key,
            "C-x"
        );
        assert_eq!(
            map_key(press(KeyCode::Char('X'), KeyModifiers::ALT))
                .unwrap()
                .key,
            "M-x"
        );
        assert_eq!(
            map_key(press(KeyCode::Char(' '), KeyModifiers::CONTROL))
                .unwrap()
                .key,
            "C-@"
        );
    }

    #[test]
    fn aliases_and_named_keys() {
        assert_eq!(
            map_key(press(KeyCode::Tab, KeyModifiers::empty()))
                .unwrap()
                .key,
            "Tab"
        );
        assert_eq!(
            map_key(press(KeyCode::Enter, KeyModifiers::empty()))
                .unwrap()
                .key,
            "Enter"
        );
        assert_eq!(
            map_key(press(KeyCode::Esc, KeyModifiers::empty()))
                .unwrap()
                .key,
            "Esc"
        );
        assert_eq!(
            map_key(press(KeyCode::Left, KeyModifiers::SHIFT))
                .unwrap()
                .key,
            "S-Left"
        );
        assert_eq!(
            map_key(press(KeyCode::Backspace, KeyModifiers::CONTROL))
                .unwrap()
                .key,
            "C-Backspace"
        );
    }

    #[test]
    fn release_is_ignored() {
        let mut key = press(KeyCode::Char('a'), KeyModifiers::empty());
        key.kind = KeyEventKind::Release;
        assert!(map_key(key).is_none());
    }
}
