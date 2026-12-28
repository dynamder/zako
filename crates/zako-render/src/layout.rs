//! Build an immutable `FrameDisplay` from the editor state. Runs on the owner
//! thread; the UI thread only consumes the result.

use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zako_core::pos::{
    BytePos, ByteRange, CellPos, CellRange, CharPos, CharRange, SourcePos, SourceRange,
};
use zako_core::{Buffer, Chrome, Editor, Window, ids::key_to_u64};

use crate::display::{FaceRun, FrameDisplay, LineDisplay, TextLine, WindowDisplay};
use zako_core::face::FaceId;

#[derive(Clone, Copy, Debug)]
struct DisplayRun {
    start: CharPos,
    end: CharPos,
    face: FaceId,
}

struct SourceSegment {
    display: CharRange,
    source: SourcePos,
}

fn line_source_segments(buffer: &Buffer, start: CharPos, end: CharPos) -> Vec<SourceSegment> {
    let mut segments = Vec::new();
    let mut cursor = start;
    for span in buffer.spans.overlapping(start, end) {
        let gap_end = span.range.start.max(cursor).min(end);
        if cursor < gap_end
            && let Some(source) = buffer.source_of_display(cursor)
        {
            segments.push(SourceSegment {
                display: CharRange::new(cursor, gap_end),
                source,
            });
        }
        cursor = cursor.max(span.range.end).min(end);
        if cursor >= end {
            break;
        }
    }
    if cursor < end
        && let Some(source) = buffer.source_of_display(cursor)
    {
        segments.push(SourceSegment {
            display: CharRange::new(cursor, end),
            source,
        });
    }
    segments
}

fn line_source_bounds(segments: &[SourceSegment]) -> Option<SourceRange> {
    let first = segments.first()?;
    let last = segments.last()?;
    Some(SourceRange::new(
        first.source,
        last.source + last.display.len(),
    ))
}

fn map_source_run(
    start: SourcePos,
    end: SourcePos,
    face: FaceId,
    segments: &[SourceSegment],
) -> Vec<DisplayRun> {
    let mut runs = Vec::new();
    for segment in segments {
        let segment_end = segment.source + segment.display.len();
        let start = start.max(segment.source);
        let end = end.min(segment_end);
        if start < end {
            let offset_start = start.get() - segment.source.get();
            let offset_end = end.get() - segment.source.get();
            runs.push(DisplayRun {
                start: segment.display.start + offset_start,
                end: segment.display.start + offset_end,
                face,
            });
        }
    }
    runs
}

fn diagnostic_runs(
    editor: &Editor,
    buffer: &Buffer,
    line_start: CharPos,
    line_end: CharPos,
    segments: &[SourceSegment],
) -> Vec<DisplayRun> {
    let mut runs = Vec::new();
    let projection = buffer.projection();
    for diagnostic in &buffer.diagnostics {
        let Some(face) = editor
            .options
            .diagnostic_faces
            .get(diagnostic.severity as usize)
            .copied()
            .flatten()
        else {
            continue;
        };
        runs.extend(map_source_run(
            diagnostic.start,
            diagnostic.end,
            face,
            segments,
        ));
        for span in buffer.spans.overlapping(line_start, line_end) {
            if span.kind.hidden().is_none() {
                continue;
            }
            let Some(hidden) = projection.source_range_of_span(span.id) else {
                continue;
            };
            if diagnostic.start < hidden.end && diagnostic.end > hidden.start {
                let start = span.range.start.max(line_start);
                let end = span.range.end.min(line_end);
                if start < end {
                    runs.push(DisplayRun { start, end, face });
                }
            }
        }
    }
    runs
}

pub fn build_frame(editor: &Editor) -> FrameDisplay {
    let size = editor.size();
    let faces = Arc::new(editor.faces.clone());
    let selected = editor.selected_window_id();
    let mut windows = Vec::new();
    for window_id in editor.selected_frame().leaves() {
        if let Some(display) = build_window_display(editor, window_id, window_id == selected) {
            windows.push(display);
        }
    }

    let mut floating_ids = editor.selected_frame().floating().to_vec();
    floating_ids.sort_by_key(|id| {
        editor
            .window(*id)
            .ok()
            .and_then(|window| window.floating())
            .unwrap_or(0)
    });
    let mut floating = Vec::new();
    for window_id in floating_ids {
        if let Some(display) = build_window_display(editor, window_id, false) {
            floating.push(display);
        }
    }

    let minibuffer_window = editor
        .selected_frame()
        .minibuffer()
        .and_then(|window_id| build_window_display(editor, window_id, false));
    let (echo, cursor) = chrome_lines(editor, size);

    FrameDisplay {
        size,
        windows,
        floating,
        minibuffer_window,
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

fn build_window_display(
    editor: &Editor,
    window_id: zako_core::WindowId,
    selected: bool,
) -> Option<WindowDisplay> {
    let window = editor.window(window_id).ok()?;
    let buffer = editor.buffer(window.buffer()).ok()?;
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
    Some(WindowDisplay {
        rect: window.rect(),
        buffer: key_to_u64(window.buffer()),
        version: buffer.version,
        lines,
        modeline,
        selected,
        z: window.floating(),
    })
}

fn build_lines(editor: &Editor, window: &Window, _selected: bool) -> Vec<LineDisplay> {
    let Some(buffer) = editor.buffer(window.buffer()).ok() else {
        return Vec::new();
    };
    let rows = window.text_rows();
    let width = window.rect().w as usize;
    let tab_width = editor.options.tab_width;
    let start_line = buffer.char_line(window.start());
    let selection = buffer
        .selection_region()
        .ok()
        .flatten()
        .and_then(|_| buffer.region())
        .map(|(start, end)| (start.get(), end.get()));
    let bounds: Vec<Option<(CharPos, CharPos)>> = (0..rows)
        .map(|row| {
            let line_index = start_line + row;
            (line_index < buffer.line_count()).then(|| buffer.line_bounds(line_index))
        })
        .collect();
    let hscroll = window.hscroll().get();
    let mut lines = Vec::with_capacity(rows);

    for row in 0..rows {
        let (text, faces, region) = if let Some((start, end)) = bounds[row] {
            let region = selection.and_then(|(region_start, region_end)| {
                let start = region_start.max(start.get());
                let end = region_end.min(end.get());
                (start < end).then_some(start..end)
            });
            let segments = line_source_segments(buffer, start, end);
            let mut highlight = Vec::new();
            if let (Some(bounds), Some(layer)) =
                (line_source_bounds(&segments), buffer.highlight.as_ref())
            {
                for run in layer.overlapping(bounds.start, bounds.end) {
                    highlight.extend(map_source_run(run.start, run.end, run.face, &segments));
                }
            }
            let diagnostics = diagnostic_runs(editor, buffer, start, end, &segments);
            let span_faces: Vec<DisplayRun> = buffer
                .spans
                .overlapping(start, end)
                .filter_map(|span| {
                    span.face.map(|face| DisplayRun {
                        start: span.range.start,
                        end: span.range.end,
                        face,
                    })
                })
                .collect();
            let line_text = buffer.rope().slice(start.get()..end.get()).to_string();
            let visible = visible_char_range(&line_text, start, hscroll, width, tab_width);
            let (overlay_grid, overlay_grid_start) = match visible {
                Some(range) => (build_overlay_grid(buffer, range), range.start),
                None => (Vec::new(), start),
            };
            render_line(LineRender {
                text: &line_text,
                base: start,
                span_faces: &span_faces,
                highlight: &highlight,
                diagnostics: &diagnostics,
                overlay_grid: &overlay_grid,
                overlay_grid_start,
                region,
                hscroll,
                width,
                tab_width,
            })
        } else {
            (String::new(), Vec::new(), None)
        };
        lines.push(LineDisplay {
            row: window.rect().y + row as u16,
            text,
            faces,
            region,
        });
    }
    lines
}

/// Buffer chars that produce a cell within the horizontally scrolled window.
fn visible_char_range(
    text: &str,
    base: CharPos,
    hscroll: usize,
    width: usize,
    tab_width: usize,
) -> Option<CharRange> {
    if width == 0 {
        return None;
    }
    let tab_width = tab_width.max(1);
    let mut column = 0usize;
    let mut visible = 0usize;
    let mut char_index = base;
    let mut first: Option<CharPos> = None;
    let mut last: Option<CharPos> = None;
    for grapheme in text.graphemes(true) {
        let start = char_index;
        char_index += grapheme.chars().count();
        let advance = if grapheme == "\t" {
            tab_width - (column % tab_width)
        } else {
            UnicodeWidthStr::width(grapheme)
        };
        if column + advance <= hscroll || column < hscroll {
            column += advance;
            continue;
        }
        if visible + advance > width {
            break;
        }
        if advance > 0 {
            first.get_or_insert(start);
            last = Some(char_index);
        } else if first.is_some() {
            last = Some(char_index);
        }
        column += advance;
        visible += advance;
    }
    first
        .zip(last)
        .map(|(start, end)| CharRange::new(start, end))
}

fn build_overlay_grid(buffer: &Buffer, range: CharRange) -> Vec<Option<(u32, u16)>> {
    if range.is_empty() {
        return Vec::new();
    }
    let overlays = buffer.overlays.overlapping(range.start, range.end);
    if overlays.is_empty() {
        return Vec::new();
    }
    let span = range.len();
    let mut grid = vec![None; span];
    let mut next_cell: Vec<usize> = (0..=span).collect();
    let grid_start = range.start.get();
    let grid_end = range.end.get();
    for overlay in overlays.iter().rev() {
        if dsu_find(&mut next_cell, 0) >= span {
            break;
        }
        let clip_start = overlay.start.get().max(grid_start);
        let clip_end = overlay.end.get().min(grid_end);
        if clip_start >= clip_end {
            continue;
        }
        let mut index = dsu_find(&mut next_cell, clip_start - grid_start);
        let end = clip_end - grid_start;
        while index < end {
            grid[index] = Some((overlay.id, overlay.face));
            next_cell[index] = dsu_find(&mut next_cell, index + 1);
            index = dsu_find(&mut next_cell, index);
        }
    }
    grid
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
    span_faces: &'a [DisplayRun],
    highlight: &'a [DisplayRun],
    diagnostics: &'a [DisplayRun],
    overlay_grid: &'a [Option<(u32, u16)>],
    overlay_grid_start: CharPos,
    region: Option<std::ops::Range<usize>>,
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

fn render_line(line: LineRender<'_>) -> (String, Vec<FaceRun>, Option<CellRange>) {
    let LineRender {
        text,
        base,
        span_faces,
        highlight,
        diagnostics,
        overlay_grid,
        overlay_grid_start,
        region,
        hscroll,
        width,
        tab_width,
    } = line;
    if width == 0 {
        return (String::new(), Vec::new(), None);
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

    let region_cells = region.and_then(|range| region_cell_range(&cells, range));
    if cells.is_empty()
        || (region_cells.is_none()
            && span_faces.is_empty()
            && highlight.is_empty()
            && diagnostics.is_empty()
            && overlay_grid.is_empty())
    {
        return (out, Vec::new(), region_cells);
    }

    let mut faces = vec![None; cell_cursor];
    let base_layers = span_faces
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
        );
    for (buffer, face) in base_layers {
        paint_cells(&mut faces, &cells, buffer, face);
    }
    if !overlay_grid.is_empty() {
        let grid_start = overlay_grid_start.get();
        for cell in &cells {
            let start = cell.buffer.start.saturating_sub(grid_start);
            let end = (cell.buffer.end.saturating_sub(grid_start)).min(overlay_grid.len());
            if start >= end {
                continue;
            }
            let mut best: Option<(u32, u16)> = None;
            for entry in &overlay_grid[start..end] {
                if let Some(value) = entry
                    && best.is_none_or(|(best_id, _)| value.0 > best_id)
                {
                    best = Some(*value);
                }
            }
            if let Some((_, face)) = best {
                faces[cell.cells.clone()].fill(Some(FaceId(face)));
            }
        }
    }

    (out, face_runs(&cells, &faces), region_cells)
}

fn dsu_find(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

/// Cell span covered by a buffer-char selection range on this line.
fn region_cell_range(cells: &[Cell], range: std::ops::Range<usize>) -> Option<CellRange> {
    let first = cells
        .iter()
        .position(|cell| cell.buffer.end > range.start)?;
    let last = cells
        .iter()
        .rposition(|cell| cell.buffer.start < range.end)?;
    (first <= last).then(|| {
        CellRange::new(
            CellPos::new(cells[first].cells.start),
            CellPos::new(cells[last].cells.end),
        )
    })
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

fn chrome_lines(editor: &Editor, size: (u16, u16)) -> (Option<TextLine>, Option<(u16, u16)>) {
    let chrome: &Chrome = &editor.chrome;
    let width = size.0 as usize;
    let active = editor.minibuffer_active();
    let echo = if !active {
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

    let cursor = if active {
        minibuffer_cursor(editor, size)
    } else {
        window_cursor(editor, size)
    };

    (echo, cursor)
}

fn minibuffer_cursor(editor: &Editor, size: (u16, u16)) -> Option<(u16, u16)> {
    let window = editor.window(editor.minibuffer_window_id()).ok()?;
    let buffer = editor.buffer(window.buffer()).ok()?;
    let rect = window.rect();
    if rect.h == 0 || rect.w == 0 || rect.y >= size.1 {
        return None;
    }
    let point = buffer.point();
    let start_line = buffer.char_line(window.start());
    let point_line = buffer.char_line(point);
    if point_line < start_line {
        return None;
    }
    let row = point_line - start_line;
    if row >= rect.h as usize {
        return None;
    }
    let column = buffer.display_col(point, editor.options.tab_width);
    let x = column.get().min(rect.w.saturating_sub(1) as usize);
    Some((rect.x + x as u16, rect.y + row as u16))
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
        editor.buffer_mut(id).unwrap().set_text(text).unwrap();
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
    fn selection_becomes_region_cells() {
        let mut editor = editor_with("abcdef\n", (20, 6));
        let id = editor.current_buffer_id();
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_point(CharPos::new(1));
            buffer.set_mark(CharPos::new(4));
        }
        let frame = build_frame(&editor);
        assert_eq!(
            frame.windows[0].lines[0].region,
            Some(CellRange::new(CellPos::new(1), CellPos::new(4)))
        );
    }

    #[test]
    fn region_covers_only_the_selected_part_of_each_line() {
        let mut editor = editor_with("abcd\nefgh\n", (20, 6));
        let id = editor.current_buffer_id();
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_point(CharPos::new(2));
            buffer.set_mark(CharPos::new(8));
        }
        let frame = build_frame(&editor);
        let lines = &frame.windows[0].lines;
        assert_eq!(
            lines[0].region,
            Some(CellRange::new(CellPos::new(2), CellPos::new(4)))
        );
        assert_eq!(
            lines[1].region,
            Some(CellRange::new(CellPos::new(0), CellPos::new(3)))
        );
        assert_eq!(lines[2].region, None);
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
        editor.show_minibuffer("M-x ", "save").unwrap();
        let frame = build_frame(&editor);
        assert_eq!(frame.cursor, Some((8, 5)));
        assert_eq!(frame.echo, None);
        let minibuffer = frame.minibuffer_window.as_ref().unwrap();
        assert_eq!(minibuffer.rect, zako_core::Rect::new(0, 5, 20, 1));
        assert_eq!(minibuffer.lines[0].text, "M-x save");
        assert_eq!(frame.row_text(5), "M-x save");

        editor.hide_minibuffer().unwrap();
        editor.chrome = Chrome {
            echo: Some("Wrote file".to_string()),
            ..Chrome::default()
        };
        let frame = build_frame(&editor);
        assert_eq!(frame.echo.as_ref().unwrap().text, "Wrote file");
        assert_eq!(frame.row_text(5), "Wrote file");
    }

    #[test]
    fn minibuffer_window_renders_configured_rows() {
        let mut editor = editor_with("hello\n", (20, 8));
        editor.set_minibuffer_height(3).unwrap();
        editor.show_minibuffer("M-x ", "ab").unwrap();
        let frame = build_frame(&editor);
        assert_eq!(frame.windows[0].rect, zako_core::Rect::new(0, 0, 20, 5));
        let minibuffer = frame.minibuffer_window.as_ref().unwrap();
        assert_eq!(minibuffer.rect, zako_core::Rect::new(0, 5, 20, 3));
        assert_eq!(minibuffer.lines.len(), 3);
        assert_eq!(minibuffer.lines[0].row, 5);
        assert_eq!(minibuffer.lines[0].text, "M-x ab");
        assert_eq!(minibuffer.lines[1].text, "");
        assert_eq!(minibuffer.lines[2].text, "");
        assert_eq!(frame.row_text(5), "M-x ab");
        assert_eq!(frame.row_text(6), "");
        assert_eq!(frame.row_text(7), "");
        assert_eq!(frame.cursor, Some((6, 5)));
    }

    #[test]
    fn minibuffer_cursor_follows_wrapped_prompt_line() {
        let mut editor = editor_with("hello\n", (20, 8));
        editor.set_minibuffer_height(2).unwrap();
        editor.set_minibuffer_content("M-x aaaa\nbbbb").unwrap();
        editor.set_minibuffer_active(true);
        let frame = build_frame(&editor);
        let minibuffer = frame.minibuffer_window.as_ref().unwrap();
        assert_eq!(minibuffer.rect, zako_core::Rect::new(0, 6, 20, 2));
        assert_eq!(minibuffer.lines[0].text, "M-x aaaa");
        assert_eq!(minibuffer.lines[1].text, "bbbb");
        assert_eq!(frame.cursor, Some((4, 7)));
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
    fn source_highlight_runs_map_around_insert_spans() {
        use zako_core::highlight::{HighlightLayer, HighlightRun};
        use zako_core::pos::{SourcePos, SourceRange};
        use zako_core::{Color, Face};

        let mut editor = editor_with("abcd\n", (20, 6));
        let accent = editor.faces.define("syntax", Face::fg(Color::Blue));
        let id = editor.current_buffer_id();
        let buffer = editor.buffer_mut(id).unwrap();
        buffer
            .add_insert_span(
                CharPos::new(2),
                "XY",
                None,
                zako_core::virtuals::VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        buffer.highlight = Some(HighlightLayer {
            runs: vec![HighlightRun {
                start: SourcePos::new(2),
                end: SourcePos::new(3),
                face: accent,
            }],
            version: buffer.source_version,
            covered: SourceRange::new(SourcePos::new(0), SourcePos::new(4)),
        });

        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "abXYcd");
        assert!(line.faces.iter().any(|run| run.face == accent
            && run.cells == CellRange::new(CellPos::new(4), CellPos::new(5))));
    }

    #[test]
    fn diagnostics_inside_hidden_text_paint_the_stand_in() {
        use zako_core::pos::SourcePos;
        use zako_core::{Color, Diagnostic, Face};

        let mut editor = editor_with("abcd\n", (20, 6));
        let accent = editor.faces.define("error", Face::fg(Color::Red));
        editor.options.diagnostic_faces[1] = Some(accent);
        let id = editor.current_buffer_id();
        let buffer = editor.buffer_mut(id).unwrap();
        buffer
            .add_replace_span(
                SourcePos::new(1),
                SourcePos::new(3),
                "Z",
                None,
                zako_core::virtuals::VirtualAccess::ReadOnly { enterable: false },
            )
            .unwrap();
        buffer.diagnostics = vec![Diagnostic {
            start: SourcePos::new(1),
            end: SourcePos::new(3),
            severity: 1,
            message: "boom".to_string(),
            source: None,
            code: None,
        }];

        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "aZd");
        assert!(line.faces.iter().any(|run| run.face == accent
            && run.cells == CellRange::new(CellPos::new(1), CellPos::new(2))));
    }

    #[test]
    fn visible_char_range_clips_long_lines_and_horizontal_scroll() {
        let text = "a".repeat(10_000);
        assert_eq!(
            visible_char_range(&text, CharPos::new(5), 0, 20, 4),
            Some(CharRange::new(CharPos::new(5), CharPos::new(25)))
        );
        assert_eq!(
            visible_char_range(&text, CharPos::new(5), 100, 20, 4),
            Some(CharRange::new(CharPos::new(105), CharPos::new(125)))
        );
        assert_eq!(
            visible_char_range("\tbc", CharPos::ZERO, 4, 2, 4),
            Some(CharRange::new(CharPos::new(1), CharPos::new(3)))
        );
        assert_eq!(
            visible_char_range("你好", CharPos::ZERO, 1, 4, 4),
            Some(CharRange::new(CharPos::new(1), CharPos::new(2)))
        );
        assert_eq!(visible_char_range(&text, CharPos::ZERO, 0, 0, 4), None);
    }

    #[test]
    fn long_line_overlays_are_clipped_to_visible_cells() {
        use std::time::{Duration, Instant};
        use zako_core::{Color, Face};

        let line = "x".repeat(2_000_000);
        let mut editor = editor_with(&line, (20, 4));
        let accent = editor.faces.define("accent", Face::fg(Color::Red));
        let id = editor.current_buffer_id();
        editor.buffer_mut(id).unwrap().overlays.add(
            CharPos::ZERO,
            CharPos::new(line.chars().count()),
            accent.0,
        );

        let started = Instant::now();
        let frame = build_frame(&editor);
        let elapsed = started.elapsed();
        let width = frame.windows[0].rect.w as usize;
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "x".repeat(width));
        assert_eq!(
            line.faces,
            vec![FaceRun {
                bytes: ByteRange::new(BytePos::ZERO, BytePos::new(width)),
                cells: CellRange::new(CellPos::ZERO, CellPos::new(width)),
                face: accent,
            }]
        );
        assert!(
            elapsed < Duration::from_millis(750),
            "overlay rendering for a long line took {elapsed:?}"
        );

        let window = editor.selected_window_id();
        editor
            .window_mut(window)
            .unwrap()
            .set_hscroll(CellPos::new(1_000_000));
        let frame = build_frame(&editor);
        let line = &frame.windows[0].lines[0];
        assert_eq!(line.text, "x".repeat(width));
        assert_eq!(
            line.faces,
            vec![FaceRun {
                bytes: ByteRange::new(BytePos::ZERO, BytePos::new(width)),
                cells: CellRange::new(CellPos::ZERO, CellPos::new(width)),
                face: accent,
            }]
        );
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

#[cfg(test)]
mod float_tests {
    use super::*;
    use zako_core::{Editor, Rect};

    #[test]
    fn floating_layers_are_ordered_by_z_and_clipped_to_their_rect() {
        let mut editor = Editor::new((24, 8));
        let shared = editor.current_buffer_id();
        editor
            .buffer_mut(shared)
            .unwrap()
            .set_text("background\nlines\n")
            .unwrap();
        let low_buffer = editor.create_buffer("low");
        editor
            .buffer_mut(low_buffer)
            .unwrap()
            .set_text("low content that is wider than the box\nsecond\n")
            .unwrap();
        let high_buffer = editor.create_buffer("high");
        editor
            .buffer_mut(high_buffer)
            .unwrap()
            .set_text("high\n")
            .unwrap();
        let low = editor
            .open_float_window(low_buffer, Rect::new(2, 1, 8, 2), 2)
            .unwrap();
        let high = editor
            .open_float_window(high_buffer, Rect::new(4, 2, 6, 1), 9)
            .unwrap();

        let frame = build_frame(&editor);

        assert_eq!(frame.floating.len(), 2);
        assert_eq!(frame.floating[0].z, Some(2));
        assert_eq!(frame.floating[1].z, Some(9));
        assert_eq!(frame.floating[0].buffer, key_to_u64(low));
        assert_eq!(frame.floating[1].buffer, key_to_u64(high));
        assert!(
            frame
                .floating
                .iter()
                .all(|layer| !layer.selected && layer.modeline.is_none())
        );
        assert_eq!(frame.floating[0].rect, Rect::new(2, 1, 8, 2));
        assert_eq!(frame.floating[1].rect, Rect::new(4, 2, 6, 1));
        assert_eq!(frame.floating[0].lines.len(), 2);
        assert_eq!(frame.floating[0].lines[0].text, "low cont");
        assert!(
            frame.floating[1]
                .lines
                .iter()
                .all(|line| line.text.chars().count() <= 6)
        );
        assert_eq!(frame.row_text(2).trim_end(), "  sehigh");
    }
}
