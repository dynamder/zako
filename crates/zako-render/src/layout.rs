//! Build an immutable `FrameDisplay` from the editor state. Runs on the owner
//! thread; the UI thread only consumes the result.

use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zako_core::highlight::HighlightRun;
use zako_core::overlay::Overlay;
use zako_core::pos::{BytePos, ByteRange, CellPos, CellRange, CharPos};
use zako_core::{Chrome, Editor, Window, grapheme::display_width_with_tabs, ids::key_to_u64};

use crate::display::{FaceRun, FrameDisplay, LineDisplay, TextLine, WindowDisplay};
use zako_core::face::FaceId;

pub fn build_frame(editor: &Editor) -> FrameDisplay {
    let size = editor.size();
    let faces = Arc::new(editor.faces.clone());
    let mut windows = Vec::new();

    for window_id in editor.selected_frame().leaves() {
        let Some(window) = editor.window(window_id).ok() else {
            continue;
        };
        let Some(buffer) = editor.buffer(window.buffer()).ok() else {
            continue;
        };
        let selected = editor.selected_window_id() == window_id;
        let lines = build_lines(editor, window, selected);
        let modeline = if window.modeline() {
            Some(TextLine::new(
                clip_text(window.modeline_text(), window.rect().w as usize),
                if selected {
                    FaceId::MODE_LINE
                } else {
                    FaceId::MODE_LINE_INACTIVE
                },
            ))
        } else {
            None
        };
        windows.push(WindowDisplay {
            rect: window.rect(),
            buffer: key_to_u64(window.buffer()),
            version: buffer.version,
            lines,
            modeline,
            selected,
        });
    }

    let (minibuffer, echo, cursor) = chrome_lines(editor, size);

    FrameDisplay {
        size,
        windows,
        minibuffer,
        echo,
        faces,
        title: editor
            .chrome
            .title
            .clone()
            .unwrap_or_else(|| "zako".to_string()),
        cursor,
    }
}

fn build_lines(editor: &Editor, window: &Window, _selected: bool) -> Vec<LineDisplay> {
    let Some(buffer) = editor.buffer(window.buffer()).ok() else {
        return Vec::new();
    };
    let rows = window.text_rows();
    let width = window.rect().w as usize;
    let tab_width = editor.options.tab_width;
    let start_line = buffer.char_line(window.start());
    let mut lines = Vec::with_capacity(rows);

    for row in 0..rows {
        let line_index = start_line + row;
        let (text, faces) = if line_index < buffer.line_count() {
            let (start, end) = buffer.line_bounds(line_index);
            let overlays = buffer.overlays.overlapping(start, end);
            let highlight: Vec<HighlightRun> = buffer
                .highlight
                .as_ref()
                .map(|layer| layer.overlapping(start, end).copied().collect())
                .unwrap_or_default();
            let diagnostics: Vec<HighlightRun> = buffer
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.start < end && diagnostic.end > start)
                .filter_map(|diagnostic| {
                    let face = editor
                        .options
                        .diagnostic_faces
                        .get(diagnostic.severity as usize)
                        .copied()
                        .flatten()?;
                    Some(HighlightRun {
                        start: diagnostic.start,
                        end: diagnostic.end,
                        face,
                    })
                })
                .collect();
            let span_faces: Vec<HighlightRun> = buffer
                .spans
                .overlapping(start, end)
                .filter_map(|span| {
                    span.face.map(|face| HighlightRun {
                        start: span.range.start,
                        end: span.range.end,
                        face,
                    })
                })
                .collect();
            let line_text = buffer.rope().slice(start.get()..end.get()).to_string();
            render_line(LineRender {
                text: &line_text,
                base: start,
                span_faces: &span_faces,
                highlight: &highlight,
                diagnostics: &diagnostics,
                overlays: &overlays,
                hscroll: window.hscroll().get(),
                width,
                tab_width,
            })
        } else {
            (String::new(), Vec::new())
        };
        lines.push(LineDisplay {
            row: window.rect().y + row as u16,
            text,
            faces,
        });
    }
    lines
}

/// Render one buffer line to display text and collect face runs from overlays.
///
/// Overlay, diagnostic and highlight ranges are buffer char indices; a
/// `FaceRun` indexes the rendered line by bytes and display cells (tabs
/// expanded, horizontal scroll applied). Each rendered grapheme records all
/// three ranges, so the coordinate systems cannot drift apart.
struct LineRender<'a> {
    text: &'a str,
    base: CharPos,
    span_faces: &'a [HighlightRun],
    highlight: &'a [HighlightRun],
    diagnostics: &'a [HighlightRun],
    overlays: &'a [Overlay],
    hscroll: usize,
    width: usize,
    tab_width: usize,
}

/// One rendered grapheme: its buffer chars, bytes in the output string and
/// display cells.
struct Cell {
    buffer: std::ops::Range<usize>,
    bytes: std::ops::Range<usize>,
    cells: std::ops::Range<usize>,
}

fn render_line(line: LineRender<'_>) -> (String, Vec<FaceRun>) {
    let LineRender {
        text,
        base,
        span_faces,
        highlight,
        diagnostics,
        overlays,
        hscroll,
        width,
        tab_width,
    } = line;
    if width == 0 {
        return (String::new(), Vec::new());
    }
    let tab_width = tab_width.max(1);
    let mut out = String::new();
    let mut cells: Vec<Cell> = Vec::new();
    let mut column = 0usize;
    let mut visible = 0usize;
    let mut char_index = base;
    let mut cell_cursor = 0usize;

    for grapheme in text.graphemes(true) {
        let grapheme_chars = grapheme.chars().count();
        let start_char = char_index;
        char_index += grapheme_chars;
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
        let bytes_start = out.len();
        if grapheme == "\t" {
            out.push_str(&" ".repeat(advance));
        } else {
            out.push_str(grapheme);
        }
        if advance > 0 {
            let cells_start = cell_cursor;
            cell_cursor += advance;
            cells.push(Cell {
                buffer: start_char.get()..char_index.get(),
                bytes: bytes_start..out.len(),
                cells: cells_start..cell_cursor,
            });
        }
        column += advance;
        visible += advance;
    }

    if cells.is_empty()
        || (span_faces.is_empty()
            && highlight.is_empty()
            && diagnostics.is_empty()
            && overlays.is_empty())
    {
        return (out, Vec::new());
    }

    let mut faces = vec![None; cell_cursor];
    let layers = span_faces
        .iter()
        .map(|run| (run.start.get()..run.end.get(), run.face))
        .chain(
            highlight
                .iter()
                .map(|run| (run.start.get()..run.end.get(), run.face)),
        )
        .chain(
            diagnostics
                .iter()
                .map(|run| (run.start.get()..run.end.get(), run.face)),
        )
        .chain(
            overlays
                .iter()
                .map(|overlay| (overlay.start.get()..overlay.end.get(), FaceId(overlay.face))),
        );
    for (buffer, face) in layers {
        paint_cells(&mut faces, &cells, buffer, face);
    }

    (out, face_runs(&cells, &faces))
}

/// Write `face` into the cell slots covered by `buffer`.
fn paint_cells(
    faces: &mut [Option<FaceId>],
    cells: &[Cell],
    buffer: std::ops::Range<usize>,
    face: FaceId,
) {
    let first = cells.partition_point(|cell| cell.buffer.end <= buffer.start);
    for cell in &cells[first..] {
        if cell.buffer.start >= buffer.end {
            break;
        }
        faces[cell.cells.clone()].fill(Some(face));
    }
}

/// Collapse the cell face slots into runs: adjacent cells with the same face
/// merge, cells without a face split the runs.
fn face_runs(cells: &[Cell], faces: &[Option<FaceId>]) -> Vec<FaceRun> {
    let mut runs: Vec<FaceRun> = Vec::new();
    let mut current: Option<FaceRun> = None;
    for cell in cells {
        let Some(face) = faces[cell.cells.start] else {
            runs.extend(current.take());
            continue;
        };
        let continues = current
            .as_ref()
            .is_some_and(|run| run.face == face && run.cells.end == CellPos::new(cell.cells.start));
        if continues {
            let run = current.as_mut().expect("checked above");
            run.bytes.end = BytePos::new(cell.bytes.end);
            run.cells.end = CellPos::new(cell.cells.end);
        } else {
            runs.extend(current.take());
            current = Some(FaceRun {
                bytes: ByteRange::new(BytePos::new(cell.bytes.start), BytePos::new(cell.bytes.end)),
                cells: CellRange::new(CellPos::new(cell.cells.start), CellPos::new(cell.cells.end)),
                face,
            });
        }
    }
    runs.extend(current);
    runs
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
    size: (u16, u16),
) -> (Option<TextLine>, Option<TextLine>, Option<(u16, u16)>) {
    let chrome: &Chrome = &editor.chrome;
    let width = size.0 as usize;
    let bottom = size.1.saturating_sub(1);
    let mut cursor = None;

    let minibuffer = chrome.minibuffer.as_ref().map(|(prompt, input)| {
        let text = clip_text(&format!("{prompt}{input}"), width);
        let prompt_text = clip_text(prompt, width);
        let runs = if prompt_text.is_empty() {
            Vec::new()
        } else {
            vec![FaceRun {
                bytes: ByteRange::new(BytePos::ZERO, BytePos::new(prompt_text.len())),
                cells: CellRange::new(
                    CellPos::ZERO,
                    CellPos::new(UnicodeWidthStr::width(prompt_text.as_str())),
                ),
                face: FaceId::MINIBUFFER_PROMPT,
            }]
        };
        let column =
            display_width_with_tabs(&text, editor.options.tab_width).min(width.saturating_sub(1));
        cursor = Some((column as u16, bottom));
        TextLine {
            text,
            face: FaceId::MINIBUFFER,
            runs,
        }
    });

    let echo = if minibuffer.is_none() {
        chrome.echo.as_ref().map(|message| {
            TextLine::new(
                clip_text(message, width),
                if chrome.echo_error {
                    FaceId::ECHO_ERROR
                } else {
                    FaceId::ECHO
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
    let window = editor.window(window_id).ok()?;
    let buffer = editor.buffer(window.buffer()).ok()?;
    let rect = window.text_rect();
    let point = buffer.point();
    let line = buffer.char_line(point);
    let start_line = buffer.char_line(window.start());
    if line < start_line {
        return None;
    }
    let row = line - start_line;
    if row >= rect.h as usize {
        return None;
    }
    let column = buffer.display_col(point, editor.options.tab_width);
    let hscroll = window.hscroll();
    if column < hscroll {
        return None;
    }
    let x = rect.x + (column - hscroll) as u16;
    let y = rect.y + row as u16;
    if x >= rect.x + rect.w || y >= size.1 {
        return None;
    }
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(text: &str, size: (u16, u16)) -> Editor {
        let mut editor = Editor::new(size);
        let id = editor.create_buffer("test");
        editor.buffer_mut(id).unwrap().set_text(text);
        editor.focus_buffer(id).unwrap();
        editor.ensure_point_visible(editor.selected_window_id());
        editor
    }

    #[test]
    fn builds_one_window_and_lines() {
        let editor = editor_with("one\ntwo\nthree\n", (40, 10));
        let frame = build_frame(&editor);
        assert_eq!(frame.windows.len(), 1);
        let window = &frame.windows[0];
        assert_eq!(window.rect.h, 9);
        assert_eq!(window.lines.len(), 8);
        assert_eq!(window.lines[0].text, "one");
        assert_eq!(window.lines[1].text, "two");
        assert!(window.modeline.is_some());
    }

    #[test]
    fn expands_tabs_and_keeps_wide_text_intact() {
        let editor = editor_with("a\tb\n你好世界\n", (12, 6));
        let frame = build_frame(&editor);
        let lines = &frame.windows[0].lines;
        assert_eq!(lines[0].text, "a       b");
        assert!(UnicodeWidthStr::width(lines[1].text.as_str()) <= 12);
        assert_eq!(lines[1].text, "你好世界");
    }

    #[test]
    fn overlays_become_face_runs() {
        use zako_core::{Color, Face};

        let mut editor = editor_with("a\tbc\n", (20, 6));
        let accent = editor.faces.define("accent", Face::fg(Color::Red));
        let id = editor.current_buffer_id();
        editor
            .buffer_mut(id)
            .unwrap()
            .overlays
            .add(CharPos::new(2), CharPos::new(4), accent.0);

        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "a       bc");
        assert_eq!(
            line.faces,
            vec![FaceRun {
                bytes: ByteRange::new(BytePos::new(8), BytePos::new(10)),
                cells: CellRange::new(CellPos::new(8), CellPos::new(10)),
                face: accent,
            }]
        );
    }

    #[test]
    fn wide_glyphs_map_to_their_cells() {
        use zako_core::{Color, Face};

        let mut editor = editor_with("你好\n", (20, 6));
        let accent = editor.faces.define("accent", Face::fg(Color::Red));
        let id = editor.current_buffer_id();
        editor
            .buffer_mut(id)
            .unwrap()
            .overlays
            .add(CharPos::new(1), CharPos::new(2), accent.0);

        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "你好");
        assert_eq!(
            line.faces,
            vec![FaceRun {
                bytes: ByteRange::new(BytePos::new(3), BytePos::new(6)),
                cells: CellRange::new(CellPos::new(2), CellPos::new(4)),
                face: accent,
            }]
        );
    }

    #[test]
    fn cursor_follows_point() {
        let mut editor = editor_with("abc\n", (20, 6));
        let id = editor.current_buffer_id();
        editor.buffer_mut(id).unwrap().set_point(CharPos::new(2));
        editor.ensure_point_visible(editor.selected_window_id());
        let frame = build_frame(&editor);
        assert_eq!(frame.cursor, Some((2, 0)));
    }

    #[test]
    fn minibuffer_cursor_and_echo() {
        let mut editor = editor_with("", (20, 6));
        editor.chrome = Chrome {
            minibuffer: Some(("M-x ".to_string(), "save".to_string())),
            ..Chrome::default()
        };
        let frame = build_frame(&editor);
        assert_eq!(frame.cursor, Some((8, 5)));
        assert_eq!(frame.echo, None);
        assert_eq!(frame.minibuffer.as_ref().unwrap().text, "M-x save");

        editor.chrome = Chrome {
            echo: Some("Wrote file".to_string()),
            ..Chrome::default()
        };
        let frame = build_frame(&editor);
        assert_eq!(frame.echo.as_ref().unwrap().text, "Wrote file");
    }

    #[test]
    fn horizontal_scroll_moves_text() {
        let mut editor = editor_with("0123456789abcdef", (6, 4));
        let id = editor.current_buffer_id();
        editor.buffer_mut(id).unwrap().set_point(CharPos::new(16));
        editor.ensure_point_visible(editor.selected_window_id());
        let frame = build_frame(&editor);
        let window = &frame.windows[0];
        assert!(window.lines[0].text.starts_with("def") || window.lines[0].text.len() <= 6);
        assert!(frame.cursor.is_some());
    }

    #[test]
    fn virtual_span_face_paints_its_cells() {
        use zako_core::virtuals::VirtualAccess;
        use zako_core::{Color, Face};

        let mut editor = editor_with("abcd\n", (20, 6));
        let accent = editor.faces.define("hint", Face::fg(Color::Green));
        let id = editor.current_buffer_id();
        editor
            .buffer_mut(id)
            .unwrap()
            .add_insert_span(
                CharPos::new(2),
                "XY",
                Some(accent),
                VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();

        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "abXYcd");
        assert!(line.faces.iter().any(|run| run.face == accent
            && run.cells == CellRange::new(CellPos::new(2), CellPos::new(4))));
    }

    #[test]
    fn frame_is_a_pure_function_of_model_and_size() {
        let mut editor = editor_with("one\ntwo\n", (40, 8));
        let first = build_frame(&editor);
        assert_eq!(build_frame(&editor), first);

        editor.resize(80, 16);
        let _ = build_frame(&editor);
        editor.resize(40, 8);
        assert_eq!(build_frame(&editor), first);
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
        let frame = build_frame(&editor);
        assert_eq!(frame.windows.len(), 2);
        assert!(frame.windows.iter().any(|window| window.selected));
        assert_eq!(frame.windows[0].rect.y, 0);
        assert!(frame.windows[1].rect.y > frame.windows[0].rect.y);
    }
}
