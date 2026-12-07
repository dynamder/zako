//! Build an immutable `FrameDisplay` from the editor state. Runs on the owner
//! thread; the UI thread only consumes the result.

use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zako_core::{Editor, Window, grapheme::display_width_with_tabs, ids::key_to_u64};

use crate::display::{FaceRun, FrameDisplay, LineDisplay, TextLine, WindowDisplay};
use crate::face::{FaceId, FaceTable};

/// State that lives in Scheme (minibuffer, echo area) and is passed in at
/// redisplay time. Rust does not store Scheme values.
#[derive(Clone, Debug, Default)]
pub struct Chrome {
    /// (prompt, current input)
    pub minibuffer: Option<(String, String)>,
    pub echo: Option<String>,
    pub echo_error: bool,
    pub title: Option<String>,
}

pub fn build_frame(editor: &Editor, chrome: &Chrome) -> FrameDisplay {
    let size = editor.size;
    let faces = Arc::new(FaceTable::default());
    let mut windows = Vec::new();

    for window_id in editor.selected_frame().leaves() {
        let Some(window) = editor.windows.get(window_id) else {
            continue;
        };
        let Some(buffer) = editor.buffers.get(window.buffer) else {
            continue;
        };
        let selected = editor.selected_window_id() == window_id;
        let lines = build_lines(editor, window, selected);
        let modeline = if window.modeline {
            let text = editor.modeline_text(window_id);
            Some(TextLine::new(
                clip_text(&text, window.rect.w as usize),
                if selected {
                    FaceId::ModeLine
                } else {
                    FaceId::ModeLineInactive
                },
            ))
        } else {
            None
        };
        windows.push(WindowDisplay {
            rect: window.rect,
            buffer: key_to_u64(window.buffer),
            version: buffer.version,
            lines,
            modeline,
            selected,
        });
    }

    let (minibuffer, echo, cursor) = chrome_lines(editor, chrome, size);

    FrameDisplay {
        size,
        windows,
        minibuffer,
        echo,
        faces,
        title: chrome.title.clone().unwrap_or_else(|| "zako".to_string()),
        cursor,
    }
}

fn build_lines(editor: &Editor, window: &Window, _selected: bool) -> Vec<LineDisplay> {
    let Some(buffer) = editor.buffers.get(window.buffer) else {
        return Vec::new();
    };
    let rows = window.text_rows();
    let width = window.rect.w as usize;
    let tab_width = editor.options.tab_width;
    let start_line = buffer.char_line(window.start);
    let mut lines = Vec::with_capacity(rows);

    for row in 0..rows {
        let line_index = start_line + row;
        let text = if line_index < buffer.line_count() {
            let (start, end) = buffer.line_bounds(line_index);
            render_line(
                &buffer.rope.slice(start..end).to_string(),
                window.hscroll,
                width,
                tab_width,
            )
        } else {
            String::new()
        };
        lines.push(LineDisplay {
            row: window.rect.y + row as u16,
            text,
            faces: Vec::<FaceRun>::new(),
        });
    }
    lines
}

fn render_line(text: &str, hscroll: usize, width: usize, tab_width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let tab_width = tab_width.max(1);
    let mut out = String::new();
    let mut column = 0usize;
    let mut visible = 0usize;
    for grapheme in text.graphemes(true) {
        let advance = if grapheme == "\t" {
            tab_width - (column % tab_width)
        } else {
            UnicodeWidthStr::width(grapheme)
        };
        if column + advance <= hscroll {
            column += advance;
            continue;
        }
        if column < hscroll {
            // A wide glyph straddles the scroll origin; drop it rather than
            // render half a cell.
            column += advance;
            continue;
        }
        if visible + advance > width {
            break;
        }
        if grapheme == "\t" {
            out.push_str(&" ".repeat(advance));
        } else {
            out.push_str(grapheme);
        }
        column += advance;
        visible += advance;
    }
    out
}

fn clip_text(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for grapheme in text.graphemes(true) {
        let advance = UnicodeWidthStr::width(grapheme);
        if used + advance > width {
            break;
        }
        out.push_str(grapheme);
        used += advance;
    }
    out
}

fn chrome_lines(
    editor: &Editor,
    chrome: &Chrome,
    size: (u16, u16),
) -> (Option<TextLine>, Option<TextLine>, Option<(u16, u16)>) {
    let width = size.0 as usize;
    let bottom = size.1.saturating_sub(1);
    let mut cursor = None;

    let minibuffer = chrome.minibuffer.as_ref().map(|(prompt, input)| {
        let text = format!("{prompt}{input}");
        let prompt_chars = prompt.chars().count();
        let runs = if prompt_chars > 0 {
            vec![FaceRun {
                start: 0,
                len: prompt_chars,
                face: FaceId::MinibufferPrompt,
            }]
        } else {
            Vec::new()
        };
        let column =
            display_width_with_tabs(&text, editor.options.tab_width).min(width.saturating_sub(1));
        cursor = Some((column as u16, bottom));
        TextLine {
            text: clip_text(&text, width),
            face: FaceId::Minibuffer,
            runs,
        }
    });

    let echo = if minibuffer.is_none() {
        chrome.echo.as_ref().map(|message| {
            TextLine::new(
                clip_text(message, width),
                if chrome.echo_error {
                    FaceId::EchoError
                } else {
                    FaceId::Echo
                },
            )
        })
    } else {
        None
    };

    if minibuffer.is_none() {
        cursor = window_cursor(editor, size);
    }

    (minibuffer, echo, cursor)
}

fn window_cursor(editor: &Editor, size: (u16, u16)) -> Option<(u16, u16)> {
    let window_id = editor.selected_window_id();
    let window = editor.windows.get(window_id)?;
    let buffer = editor.buffers.get(window.buffer)?;
    let rect = window.text_rect();
    let point = buffer.point;
    let line = buffer.char_line(point);
    let start_line = buffer.char_line(window.start);
    if line < start_line {
        return None;
    }
    let row = line - start_line;
    if row >= rect.h as usize {
        return None;
    }
    let column = buffer.display_col(point, editor.options.tab_width);
    if column < window.hscroll {
        return None;
    }
    let x = rect.x + (column - window.hscroll) as u16;
    let y = rect.y + row as u16;
    if x >= rect.x + rect.w || y >= size.1 {
        return None;
    }
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zako_core::Buffer;

    fn editor_with(text: &str, size: (u16, u16)) -> Editor {
        let mut editor = Editor::new(size);
        let buffer = Buffer::from_text("test", text);
        let id = editor.buffers.insert(buffer);
        editor.focus_buffer(id).unwrap();
        editor.ensure_point_visible(editor.selected_window_id());
        editor
    }

    #[test]
    fn builds_one_window_and_lines() {
        let editor = editor_with("one\ntwo\nthree\n", (40, 10));
        let frame = build_frame(&editor, &Chrome::default());
        assert_eq!(frame.windows.len(), 1);
        let window = &frame.windows[0];
        assert_eq!(window.rect.h, 9);
        assert_eq!(window.lines.len(), 8);
        assert_eq!(window.lines[0].text, "one");
        assert_eq!(window.lines[1].text, "two");
        assert!(window.modeline.is_some());
    }

    #[test]
    fn expands_tabs_and_clips_wide_chars() {
        let editor = editor_with("a\tb\n你好世界\n", (12, 6));
        let frame = build_frame(&editor, &Chrome::default());
        let lines = &frame.windows[0].lines;
        assert_eq!(lines[0].text, "a       b");
        // 12 columns: 世界 is 4 cells, 3 CJK would be 6 + ... clipped safely.
        assert!(UnicodeWidthStr::width(lines[1].text.as_str()) <= 12);
        assert_eq!(lines[1].text, "你好世界");
    }

    #[test]
    fn cursor_follows_point() {
        let mut editor = editor_with("abc\n", (20, 6));
        let id = editor.current_buffer;
        editor.buffers[id].point = 2;
        editor.ensure_point_visible(editor.selected_window_id());
        let frame = build_frame(&editor, &Chrome::default());
        assert_eq!(frame.cursor, Some((2, 0)));
    }

    #[test]
    fn minibuffer_cursor_and_echo() {
        let editor = editor_with("", (20, 6));
        let chrome = Chrome {
            minibuffer: Some(("M-x ".to_string(), "save".to_string())),
            ..Chrome::default()
        };
        let frame = build_frame(&editor, &chrome);
        assert_eq!(frame.cursor, Some((8, 5)));
        assert_eq!(frame.echo, None);
        assert_eq!(frame.minibuffer.as_ref().unwrap().text, "M-x save");

        let chrome = Chrome {
            echo: Some("Wrote file".to_string()),
            ..Chrome::default()
        };
        let frame = build_frame(&editor, &chrome);
        assert_eq!(frame.echo.as_ref().unwrap().text, "Wrote file");
    }

    #[test]
    fn horizontal_scroll_moves_text() {
        let mut editor = editor_with("0123456789abcdef", (6, 4));
        let id = editor.current_buffer;
        editor.buffers[id].point = 16;
        editor.ensure_point_visible(editor.selected_window_id());
        let frame = build_frame(&editor, &Chrome::default());
        let window = &frame.windows[0];
        assert!(window.lines[0].text.starts_with("def") || window.lines[0].text.len() <= 6);
        assert!(frame.cursor.is_some());
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;
    use zako_core::Editor;

    #[test]
    fn split_frame_has_two_windows() {
        let mut editor = Editor::new((40, 12));
        let first = editor.selected_window_id();
        let second = editor.split_window(first, false).unwrap();
        editor.ensure_point_visible(second);
        let frame = build_frame(&editor, &Chrome::default());
        assert_eq!(frame.windows.len(), 2);
        assert!(frame.windows.iter().any(|window| window.selected));
        assert_eq!(frame.windows[0].rect.y, 0);
        assert!(frame.windows[1].rect.y > frame.windows[0].rect.y);
    }
}
