//! Check evaluation: compare live editor/frame state with a parsed check.

use zako_core::Editor;
use zako_core::ids::buffer_from_u64;
use zako_render::FrameDisplay;

use super::CheckKind;
use super::frame::{face_at, screen_rows};

pub fn evaluate(check: &CheckKind, editor: &Editor, frame: &FrameDisplay) -> Result<(), String> {
    match check {
        CheckKind::Buffer(expected) => {
            let actual = editor.current_buffer().text();
            same("buffer", expected, &actual)
        }
        CheckKind::Line { index, text } => {
            let buffer = editor.current_buffer().text();
            match buffer.split('\n').nth(index - 1) {
                Some(actual) => same(&format!("line {index}"), text, actual),
                None => Err(format!(
                    "line {index}: 缓冲区只有 {} 行",
                    buffer.lines().count()
                )),
            }
        }
        CheckKind::Point { line, col } => {
            let buffer = editor.current_buffer();
            let actual = (
                buffer.char_line(buffer.point) + 1,
                buffer.char_col(buffer.point) + 1,
            );
            if actual != (*line, *col) {
                return Err(format!(
                    "point: 期望 {line}:{col}，实际 {}:{}",
                    actual.0, actual.1
                ));
            }
            Ok(())
        }
        CheckKind::Cursor { col, row } => match frame.cursor {
            Some((x, y)) if (x as usize + 1, y as usize + 1) == (*col, *row) => Ok(()),
            Some((x, y)) => Err(format!(
                "cursor: 期望 {col}:{row}，实际 {}:{}",
                x + 1,
                y + 1
            )),
            None => Err("cursor: 当前帧没有光标".to_string()),
        },
        CheckKind::FrameRow { row, text } => {
            let rows = screen_rows(frame);
            match rows.get(row - 1) {
                Some(actual) => same(&format!("frame row {row}"), text, &actual.text()),
                None => Err(format!("frame row {row}: 帧只有 {} 行", rows.len())),
            }
        }
        CheckKind::ModeLine(expected) => {
            let window = editor.selected_window_id();
            let actual = editor
                .windows
                .get(window)
                .map(|window| window.modeline_text.as_str())
                .unwrap_or("");
            same("mode-line", expected, actual)
        }
        CheckKind::Echo(expected) => {
            let actual = editor.chrome.echo.clone().unwrap_or_default();
            same("echo", expected, &actual)
        }
        CheckKind::EchoPrefix(expected) => {
            let actual = editor.chrome.echo.clone().unwrap_or_default();
            if actual.starts_with(expected) {
                Ok(())
            } else {
                Err(format!("echo: 期望前缀 {expected:?}\n  实际 {actual:?}"))
            }
        }
        CheckKind::Minibuffer(expected) => {
            let actual = editor
                .chrome
                .minibuffer
                .as_ref()
                .map(|(prompt, input)| format!("{prompt}{input}"))
                .unwrap_or_default();
            same("minibuffer", expected, &actual)
        }
        CheckKind::Window {
            index,
            x,
            y,
            width,
            height,
            buffer,
            selected,
        } => check_window(
            frame,
            editor,
            *index,
            (*x, *y, *width, *height),
            buffer,
            *selected,
        ),
        CheckKind::Face { row, col, face } => {
            let actual = face_at(frame, *row, *col).ok_or_else(|| {
                format!("face: {row}:{col} 不在任何窗口内（帧 {} 行）", frame.size.1)
            })?;
            if actual != *face {
                return Err(format!("face: {row}:{col} 期望 {face:?}，实际 {actual:?}"));
            }
            Ok(())
        }
        CheckKind::Snapshot { .. } => Err("snapshot 由运行时处理".to_string()),
    }
}

fn same(what: &str, expected: &str, actual: &str) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    Err(format!("{what}: 期望 {expected:?}\n  实际 {actual:?}"))
}

/// One `expect-window` check: rectangle, buffer name and optional selection.
fn check_window(
    frame: &FrameDisplay,
    editor: &Editor,
    index: usize,
    expected: (usize, usize, usize, usize),
    buffer: &str,
    selected: Option<bool>,
) -> Result<(), String> {
    let Some(window) = frame.windows.get(index - 1) else {
        return Err(format!(
            "window {index}: 当前只有 {} 个窗口",
            frame.windows.len()
        ));
    };
    let (x, y, width, height) = expected;
    let actual_rect = (
        window.rect.x as usize + 1,
        window.rect.y as usize + 1,
        window.rect.w as usize,
        window.rect.h as usize,
    );
    if actual_rect != (x, y, width, height) {
        return Err(format!(
            "window {index}: 期望 {x}:{y} {width}x{height}，实际 {}:{} {}x{}",
            actual_rect.0, actual_rect.1, actual_rect.2, actual_rect.3
        ));
    }
    let actual_name = editor
        .buffer(buffer_from_u64(window.buffer))
        .map(|buffer| buffer.name.as_str())
        .unwrap_or("<missing>");
    if actual_name != buffer {
        return Err(format!(
            "window {index}: 期望 buffer {buffer:?}，实际 {actual_name:?}"
        ));
    }
    if let Some(selected) = selected
        && window.selected != selected
    {
        return Err(format!(
            "window {index}: 期望 {}，实际 {}",
            if selected { "selected" } else { "unselected" },
            if window.selected {
                "selected"
            } else {
                "unselected"
            }
        ));
    }
    Ok(())
}
