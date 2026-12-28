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
            paint_window(buffer, area, window, &display.faces, false);
        }
        for window in &display.floating {
            paint_window(buffer, area, window, &display.faces, true);
        }

        if let Some(minibuffer) = &display.minibuffer_window {
            paint_window(buffer, area, minibuffer, &display.faces, true);
        }
        let chrome_row = display
            .minibuffer_window
            .as_ref()
            .map(|window| window.rect.y)
            .unwrap_or_else(|| area.height.saturating_sub(1))
            .min(area.height.saturating_sub(1));
        if let Some(echo) = &display.echo {
            clear_row(buffer, area.x, chrome_row, area.width);
            paint_text_line(buffer, area.x, chrome_row, area.width, echo, &display.faces);
        }
        if let Some(text) = notice {
            clear_row(buffer, area.x, chrome_row, area.width);
            let line = TextLine::new(text, FaceId::DEFAULT);
            paint_text_line(
                buffer,
                area.x,
                chrome_row,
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

fn paint_window(
    buffer: &mut Buffer,
    area: Rect,
    window: &zako_render::WindowDisplay,
    table: &FaceTable,
    opaque: bool,
) {
    let rect = to_rect(window.rect);
    let visible = clip_rect(rect, area);
    if visible.width == 0 || visible.height == 0 {
        return;
    }
    if opaque {
        let blank = " ".repeat(visible.width as usize);
        for y in visible.y..visible.y + visible.height {
            buffer.set_stringn(
                visible.x,
                y,
                &blank,
                visible.width as usize,
                Style::default(),
            );
        }
    }
    for line in &window.lines {
        if line.row < visible.y || line.row >= visible.y + visible.height {
            continue;
        }
        paint_line(
            buffer,
            visible.x,
            line.row,
            visible.width,
            &line.text,
            FaceId::DEFAULT,
            &line.faces,
            line.region,
            table,
        );
    }
    if let Some(modeline) = &window.modeline {
        let bottom = rect.y + rect.height.saturating_sub(1);
        if bottom >= visible.y && bottom < visible.y + visible.height {
            let style = to_style(table.get(modeline.face));
            buffer.set_style(Rect::new(visible.x, bottom, visible.width, 1), style);
            paint_text_line(buffer, visible.x, bottom, visible.width, modeline, table);
        }
    }
}

fn clear_row(buffer: &mut Buffer, x: u16, y: u16, width: u16) {
    if width == 0 {
        return;
    }
    let blank = " ".repeat(width as usize);
    buffer.set_stringn(x, y, &blank, width as usize, Style::default());
}

fn clip_rect(rect: Rect, area: Rect) -> Rect {
    let x = rect.x.max(area.x);
    let y = rect.y.max(area.y);
    let right = rect
        .x
        .saturating_add(rect.width)
        .min(area.x.saturating_add(area.width));
    let bottom = rect
        .y
        .saturating_add(rect.height)
        .min(area.y.saturating_add(area.height));
    Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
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

    #[test]
    fn floating_layers_paint_in_z_order() {
        use zako_core::Rect as CoreRect;

        let mut editor = Editor::new((12, 5));
        let background = editor.current_buffer_id();
        editor
            .buffer_mut(background)
            .unwrap()
            .set_text("012345678901\nabcdefghijkl\n")
            .unwrap();
        let low_buffer = editor.create_buffer("low");
        editor
            .buffer_mut(low_buffer)
            .unwrap()
            .set_text("LLLLLLLL\nMMMMMMMM\n")
            .unwrap();
        let high_buffer = editor.create_buffer("high");
        editor
            .buffer_mut(high_buffer)
            .unwrap()
            .set_text("HHHHHH\n")
            .unwrap();
        let _low = editor
            .open_float_window(low_buffer, CoreRect::new(1, 0, 8, 2), 1)
            .unwrap();
        let _high = editor
            .open_float_window(high_buffer, CoreRect::new(3, 0, 6, 1), 5)
            .unwrap();
        let display = zako_render::build_frame(&editor);
        let mut terminal = Terminal::new(TestBackend::new(12, 5)).unwrap();
        terminal.draw(|frame| paint(frame, &display)).unwrap();
        let buffer = terminal.backend().buffer();

        assert_eq!(buffer[(0, 0)].symbol(), "0");
        assert_eq!(buffer[(1, 0)].symbol(), "L");
        assert_eq!(buffer[(2, 0)].symbol(), "L");
        assert_eq!(buffer[(3, 0)].symbol(), "H");
        assert_eq!(buffer[(8, 0)].symbol(), "H");
        assert_eq!(buffer[(9, 0)].symbol(), "9");
        assert_eq!(buffer[(1, 1)].symbol(), "M");
        assert_eq!(buffer[(9, 1)].symbol(), "j");
    }

    #[test]
    fn floating_layer_clips_to_frame_and_sits_under_chrome() {
        use zako_render::{LineDisplay, WindowDisplay};

        let mut display = FrameDisplay::empty((10, 4));
        display.windows.push(WindowDisplay {
            rect: zako_render::Rect::new(0, 0, 10, 4),
            buffer: 1,
            version: 0,
            lines: vec![LineDisplay {
                row: 0,
                text: "0000000000".to_string(),
                faces: Vec::new(),
                region: None,
            }],
            modeline: None,
            selected: true,
            z: None,
        });
        display.floating.push(WindowDisplay {
            rect: zako_render::Rect::new(8, 0, 5, 4),
            buffer: 2,
            version: 0,
            lines: vec![
                LineDisplay {
                    row: 0,
                    text: "ABCDE".to_string(),
                    faces: Vec::new(),
                    region: None,
                },
                LineDisplay {
                    row: 3,
                    text: "ZZZZ".to_string(),
                    faces: Vec::new(),
                    region: None,
                },
            ],
            modeline: None,
            selected: false,
            z: Some(7),
        });
        display.minibuffer_window = Some(WindowDisplay {
            rect: zako_render::Rect::new(0, 3, 10, 1),
            buffer: 3,
            version: 0,
            lines: vec![LineDisplay {
                row: 3,
                text: "prompt".to_string(),
                faces: Vec::new(),
                region: None,
            }],
            modeline: None,
            selected: false,
            z: None,
        });
        let mut terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
        terminal.draw(|frame| paint(frame, &display)).unwrap();
        let buffer = terminal.backend().buffer();

        assert_eq!(buffer[(8, 0)].symbol(), "A");
        assert_eq!(buffer[(9, 0)].symbol(), "B");
        let mut bottom = String::new();
        for x in 0..10 {
            bottom.push_str(buffer[(x, 3)].symbol());
        }
        assert_eq!(bottom, "prompt    ");
    }
}
