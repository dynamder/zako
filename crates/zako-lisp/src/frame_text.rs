//! Whole-frame text snapshots for the `%frame-snapshot` test API.

use zako_core::Editor;
use zako_core::ids::buffer_from_u64;
use zako_render::display::ComposedCell;
use zako_render::{FaceId, FrameDisplay, WindowDisplay};

fn row_text(row: &[ComposedCell]) -> String {
    let mut out = String::new();
    for cell in row {
        out.push_str(&cell.glyph);
    }
    out.trim_end().to_string()
}

fn push_row_faces(out: &mut String, frame: &FrameDisplay, index: usize, row: &[ComposedCell]) {
    let mut col = 0;
    while col < row.len() {
        let cell = &row[col];
        if !cell.written || cell.face == FaceId::DEFAULT {
            col += 1;
            continue;
        }
        let start = col;
        let face = cell.face;
        while col < row.len() && row[col].written && row[col].face == face {
            col += 1;
        }
        out.push_str(&format!(
            "face {} {} {} {}\n",
            index + 1,
            start + 1,
            col - start,
            face_name(frame, face)
        ));
    }
}

fn window_name(window: &WindowDisplay, editor: &Editor) -> String {
    buffer_from_u64(window.buffer)
        .and_then(|id| editor.buffer(id).ok())
        .map(|buffer| buffer.name.clone())
        .unwrap_or_else(|| "<missing>".to_string())
}

/// A stable, human-readable snapshot of everything the user can see.
pub fn snapshot(frame: &FrameDisplay, editor: &Editor) -> String {
    let mut out = String::from("# zako frame snapshot v1\n");
    out.push_str(&format!("size {}x{}\n", frame.size.0, frame.size.1));
    match frame.cursor {
        Some((x, y)) => out.push_str(&format!("cursor {} {}\n", x + 1, y + 1)),
        None => out.push_str("cursor none\n"),
    }
    for (index, window) in frame.windows.iter().enumerate() {
        let name = window_name(window, editor);
        out.push_str(&format!(
            "window {} {}:{} {}x{} {} {}\n",
            index + 1,
            window.rect.x as usize + 1,
            window.rect.y as usize + 1,
            window.rect.w,
            window.rect.h,
            if window.selected {
                "selected"
            } else {
                "unselected"
            },
            quote(&name),
        ));
    }
    for (index, layer) in frame.floating.iter().enumerate() {
        let name = window_name(layer, editor);
        out.push_str(&format!(
            "float {} {}:{} {}x{} z {} {}\n",
            index + 1,
            layer.rect.x as usize + 1,
            layer.rect.y as usize + 1,
            layer.rect.w,
            layer.rect.h,
            layer.z.unwrap_or_default(),
            quote(&name),
        ));
    }
    if let Some(minibuffer) = &frame.minibuffer_window {
        let name = window_name(minibuffer, editor);
        out.push_str(&format!(
            "minibuffer {}:{} {}x{} {}\n",
            minibuffer.rect.x as usize + 1,
            minibuffer.rect.y as usize + 1,
            minibuffer.rect.w,
            minibuffer.rect.h,
            quote(&name),
        ));
    }
    for index in 0..frame.size.1 as usize {
        let row = frame.composed_row(index);
        let text = row_text(&row);
        out.push_str(&format!("row {} {}\n", index + 1, quote(&text)));
        push_row_faces(&mut out, frame, index, &row);
    }
    out
}

fn face_name(frame: &FrameDisplay, face: FaceId) -> &str {
    frame.faces.name(face).unwrap_or("default")
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
