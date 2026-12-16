//! Paint a `FrameDisplay` into a ratatui frame. No editor state is touched.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color as RColor, Modifier, Style};
use zako_core::pos::CellRange;
use zako_render::{Color, Face, FaceId, FaceTable, FrameDisplay, TextLine};

pub fn paint(frame: &mut Frame, display: &FrameDisplay) {
    paint_with_notice(frame, display, None);
}

/// Paint a frame, replacing the bottom row with `notice` when present.
///
/// The notice is UI-local (the session may be stuck); it never goes through the
/// owner.
pub fn paint_with_notice(frame: &mut Frame, display: &FrameDisplay, notice: Option<&str>) {
    let area = frame.area();
    {
        let buffer = frame.buffer_mut();
        for window in &display.windows {
            let rect = to_rect(window.rect);
            if rect.width == 0 || rect.height == 0 {
                continue;
            }
            for line in &window.lines {
                paint_line(
                    buffer,
                    rect.x,
                    line.row,
                    rect.width,
                    &line.text,
                    FaceId::DEFAULT,
                    &line.faces,
                    line.region,
                    &display.faces,
                );
            }
            if let Some(modeline) = &window.modeline {
                let modeline_rect = Rect::new(
                    rect.x,
                    rect.y + rect.height.saturating_sub(1),
                    rect.width,
                    1,
                );
                let style = to_style(display.faces.get(modeline.face));
                buffer.set_style(modeline_rect, style);
                paint_text_line(
                    buffer,
                    modeline_rect.x,
                    modeline_rect.y,
                    modeline_rect.width,
                    modeline,
                    &display.faces,
                );
            }
        }

        if let Some(minibuffer) = &display.minibuffer {
            paint_text_line(
                buffer,
                area.x,
                area.height.saturating_sub(1),
                area.width,
                minibuffer,
                &display.faces,
            );
        }
        if let Some(echo) = &display.echo {
            paint_text_line(
                buffer,
                area.x,
                area.height.saturating_sub(1),
                area.width,
                echo,
                &display.faces,
            );
        }
        if let Some(text) = notice {
            let line = TextLine::new(text, FaceId::DEFAULT);
            paint_text_line(
                buffer,
                area.x,
                area.height.saturating_sub(1),
                area.width,
                &line,
                &display.faces,
            );
        }
    }

    if let Some((x, y)) = display.cursor
        && x < area.width
        && y < area.height
    {
        frame.set_cursor_position(Position::new(x, y));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_line(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    text: &str,
    face: FaceId,
    runs: &[zako_render::FaceRun],
    region: Option<CellRange>,
    table: &FaceTable,
) {
    let area = buffer.area;
    if y >= area.y + area.height || x >= area.x + area.width {
        return;
    }
    let style = to_style(table.get(face));
    buffer.set_stringn(x, y, text, width as usize, style);

    if let Some(region) = region {
        let start = region.start.get().min(width as usize);
        let end = region.end.get().min(width as usize);
        if start < end {
            buffer.set_style(
                Rect::new(x + start as u16, y, (end - start) as u16, 1),
                to_style(table.get(FaceId::REGION)),
            );
        }
    }

    for run in runs {
        let Some(part) = text.get(run.bytes.start.get()..run.bytes.end.get()) else {
            continue;
        };
        if part.is_empty() || run.cells.is_empty() || run.cells.start.get() >= width as usize {
            continue;
        }
        let available = width as usize - run.cells.start.get();
        buffer.set_stringn(
            x + run.cells.start.get() as u16,
            y,
            part,
            available.min(run.cells.len()),
            to_style(table.get(run.face)),
        );
    }
}

fn paint_text_line(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    line: &TextLine,
    table: &FaceTable,
) {
    if width == 0 {
        return;
    }
    let area = buffer.area;
    if y >= area.y + area.height {
        return;
    }
    buffer.set_style(
        Rect::new(x, y, width.min(area.width.saturating_sub(x)), 1),
        to_style(table.get(line.face)),
    );
    paint_line(
        buffer, x, y, width, &line.text, line.face, &line.runs, None, table,
    );
}

fn to_rect(rect: zako_render::Rect) -> Rect {
    Rect::new(rect.x, rect.y, rect.w, rect.h)
}

fn to_style(face: Face) -> Style {
    let mut style = Style::default();
    if let Some(fg) = face.fg {
        style = style.fg(to_color(fg));
    }
    if let Some(bg) = face.bg {
        style = style.bg(to_color(bg));
    }
    let mut modifier = Modifier::empty();
    if face.bold {
        modifier |= Modifier::BOLD;
    }
    if face.italic {
        modifier |= Modifier::ITALIC;
    }
    if face.underline {
        modifier |= Modifier::UNDERLINED;
    }
    if face.dim {
        modifier |= Modifier::DIM;
    }
    if !modifier.is_empty() {
        style = style.add_modifier(modifier);
    }
    style
}

fn to_color(color: Color) -> RColor {
    match color {
        Color::Reset => RColor::Reset,
        Color::Black => RColor::Black,
        Color::Red => RColor::Red,
        Color::Green => RColor::Green,
        Color::Yellow => RColor::Yellow,
        Color::Blue => RColor::Blue,
        Color::Magenta => RColor::Magenta,
        Color::Cyan => RColor::Cyan,
        Color::Gray => RColor::Gray,
        Color::DarkGray => RColor::DarkGray,
        Color::LightRed => RColor::LightRed,
        Color::LightGreen => RColor::LightGreen,
        Color::LightYellow => RColor::LightYellow,
        Color::LightBlue => RColor::LightBlue,
        Color::LightMagenta => RColor::LightMagenta,
        Color::LightCyan => RColor::LightCyan,
        Color::White => RColor::White,
        Color::Indexed(index) => RColor::Indexed(index),
        Color::Rgb(r, g, b) => RColor::Rgb(r, g, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use zako_core::Editor;

    fn frame_display(text: &str, size: (u16, u16)) -> FrameDisplay {
        let mut editor = Editor::new(size);
        let id = editor.create_buffer("test.txt");
        editor.buffer_mut(id).unwrap().set_text(text).unwrap();
        editor.focus_buffer(id).unwrap();
        editor.ensure_point_visible(editor.selected_window_id());
        let window = editor.selected_window_id();
        editor
            .window_mut(window)
            .unwrap()
            .set_modeline_text(format!(" {}  Text  L1:1  -", "test.txt"));
        zako_render::build_frame(&editor)
    }

    #[test]
    fn paints_text_and_modeline() {
        let display = frame_display("hello\n", (30, 8));
        let mut terminal = Terminal::new(TestBackend::new(30, 8)).unwrap();
        terminal.draw(|frame| paint(frame, &display)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "h");
        let modeline_row = 8 - 1 - 1;
        let line: String = (0..30)
            .map(|x| buffer[(x, modeline_row)].symbol().to_string())
            .collect();
        assert!(line.contains("test.txt"));
    }

    #[test]
    fn region_tint_sits_under_background_faces() {
        use zako_core::pos::CharPos;
        use zako_core::{Color as CoreColor, Face as CoreFace};

        let mut editor = Editor::new((20, 6));
        let id = editor.create_buffer("test.txt");
        editor.buffer_mut(id).unwrap().set_text("abcdef\n").unwrap();
        editor.focus_buffer(id).unwrap();
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_point(CharPos::new(1));
            buffer.set_mark(CharPos::new(4));
        }
        let highlight = editor
            .faces
            .define("highlight", CoreFace::default().bg(CoreColor::Red));
        editor
            .buffer_mut(id)
            .unwrap()
            .overlays
            .add(CharPos::new(2), CharPos::new(3), highlight.0);
        editor.ensure_point_visible(editor.selected_window_id());
        let display = zako_render::build_frame(&editor);

        let mut terminal = Terminal::new(TestBackend::new(20, 6)).unwrap();
        terminal.draw(|frame| paint(frame, &display)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(1, 0)].bg, RColor::DarkGray);
        assert_eq!(buffer[(2, 0)].bg, RColor::Red);
        assert_eq!(buffer[(3, 0)].bg, RColor::DarkGray);
        assert_eq!(buffer[(4, 0)].bg, RColor::Reset);
    }

    #[test]
    fn wide_char_takes_one_cell_and_resets_next() {
        let display = frame_display("你好\n", (10, 4));
        let mut terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
        terminal.draw(|frame| paint(frame, &display)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "你");
        assert_eq!(buffer[(2, 0)].symbol(), "好");
    }
}
