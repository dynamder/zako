//! Session scripts: `.zkeys` extended with expectations.
//!
//! The headless runner walks the steps in order. A check is evaluated where it
//! appears, an `eval:` runs through the Scheme command loop, and a `sleep:`
//! gives background work a deterministic window before the next check.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use zako_core::event::MouseKind;
use zako_core::ids::buffer_from_u64;
use zako_core::key::parse_kbd;
use zako_core::{Editor, InputEvent, KeyInput};
use zako_render::{Chrome, FrameDisplay};

mod frame;

pub use frame::{compare_snapshot, frame_text, snapshot};
use frame::{face_at, screen_rows};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Event(InputEvent),
    Check(Check),
    /// Run Scheme at this point in the timeline. `line` is where the step was
    /// written, so failures point at the script rather than the core.
    Eval {
        line: usize,
        source: String,
    },
    Sleep(Duration),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub line: usize,
    pub kind: CheckKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// The whole text of the current buffer.
    Buffer(String),
    /// One 1-based line of the current buffer, without its newline.
    Line { index: usize, text: String },
    /// 1-based line and column of point, as shown in the mode-line.
    Point { line: usize, col: usize },
    /// 1-based screen cell of the text cursor.
    Cursor { col: usize, row: usize },
    /// One 1-based row of the rendered frame.
    FrameRow { row: usize, text: String },
    /// The mode-line of the selected window.
    ModeLine(String),
    /// The echo area; the empty string means "nothing echoed".
    Echo(String),
    /// A prefix of the echo area, for messages with volatile tails.
    EchoPrefix(String),
    /// The minibuffer, as `prompt + input`; empty means "not open".
    Minibuffer(String),
    /// A window rectangle, its buffer and (optionally) selection state.
    Window {
        index: usize,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        buffer: String,
        selected: Option<bool>,
    },
    /// The face name at a 1-based screen cell.
    Face {
        row: usize,
        col: usize,
        face: String,
    },
    /// Compare the whole frame against `snapshots/<script>.<name>.frame`.
    Snapshot { name: String },
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

pub fn parse(text: &str) -> Result<Vec<Step>, ParseError> {
    let mut steps = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parsed = parse_line(trimmed, line).map_err(|message| ParseError { line, message })?;
        steps.extend(parsed);
    }
    Ok(steps)
}

fn parse_line(trimmed: &str, line: usize) -> Result<Vec<Step>, String> {
    if let Some(rest) = trimmed.strip_prefix("open:") {
        let path = rest.trim();
        if path.is_empty() {
            return Err("open: 需要路径".to_string());
        }
        let source = format!(
            "(begin (visit-file \"{}\") (set-auto-mode))",
            crate::engine::scheme_path(Path::new(path))
        );
        return Ok(vec![Step::Eval { line, source }]);
    }
    if let Some(rest) = trimmed.strip_prefix("eval:") {
        let source = string_arg(rest)?;
        if source.trim().is_empty() {
            return Err("eval: 需要 Scheme 表达式".to_string());
        }
        return Ok(vec![Step::Eval { line, source }]);
    }
    if let Some(rest) = trimmed.strip_prefix("paste:") {
        let text = string_arg(rest)?;
        return Ok(vec![Step::Event(InputEvent::Paste(text))]);
    }
    if let Some(rest) = trimmed.strip_prefix("text:") {
        let text = string_arg(rest)?;
        return Ok(text
            .chars()
            .map(|ch| Step::Event(InputEvent::Key(KeyInput::press(ch.to_string()))))
            .collect());
    }
    if let Some(rest) = trimmed.strip_prefix("sleep:") {
        return Ok(vec![Step::Sleep(parse_duration(rest)?)]);
    }
    if let Some(rest) = trimmed.strip_prefix("resize:") {
        let (width, height) = parse_size(rest)?;
        return Ok(vec![Step::Event(InputEvent::Resize(width, height))]);
    }
    if let Some(rest) = trimmed.strip_prefix("size:") {
        let (width, height) = parse_size(rest)?;
        return Ok(vec![Step::Event(InputEvent::Resize(width, height))]);
    }
    if let Some(rest) = trimmed.strip_prefix("mouse:") {
        return Ok(vec![Step::Event(parse_mouse(rest)?)]);
    }
    if let Some(rest) = trimmed.strip_prefix("focus:") {
        let focused = match rest.trim() {
            "in" => true,
            "out" => false,
            other => return Err(format!("focus: 需要 in 或 out，实际是 {other:?}")),
        };
        return Ok(vec![Step::Event(InputEvent::Focus(focused))]);
    }
    if let Some(check) = parse_check(trimmed, line)? {
        return Ok(vec![Step::Check(check)]);
    }
    let chords = parse_kbd(trimmed);
    if chords.is_empty() {
        return Err(format!("{trimmed:?} 既不是按键，也不是已知指令"));
    }
    Ok(chords
        .into_iter()
        .map(|chord| Step::Event(InputEvent::Key(KeyInput::press(chord))))
        .collect())
}

fn parse_check(trimmed: &str, line: usize) -> Result<Option<Check>, String> {
    let (name, rest) = match trimmed.split_once(':') {
        Some((name, rest)) => (name, rest),
        None => return Ok(None),
    };
    let kind = match name {
        "expect-buffer" => CheckKind::Buffer(string_arg(rest)?),
        "expect-line" => {
            let (index, rest) = index_arg(rest)?;
            CheckKind::Line {
                index,
                text: string_arg(rest)?,
            }
        }
        "expect-frame-row" => {
            let (row, rest) = index_arg(rest)?;
            CheckKind::FrameRow {
                row,
                text: string_arg(rest)?,
            }
        }
        "expect-point" => {
            let (line, col) = pair_arg(rest, ':')?;
            CheckKind::Point { line, col }
        }
        "expect-cursor" => {
            let (col, row) = pair_arg(rest, ':')?;
            CheckKind::Cursor { col, row }
        }
        "expect-window" => parse_window(rest)?,
        "expect-face" => {
            let (row, rest) = index_arg(rest)?;
            let (col, rest) = index_arg(rest)?;
            let face = rest.trim();
            if face.is_empty() {
                return Err("expect-face 需要 face 名".to_string());
            }
            CheckKind::Face {
                row,
                col,
                face: face.to_string(),
            }
        }
        "snapshot" => {
            let name = rest.trim();
            validate_snapshot_name(name)?;
            CheckKind::Snapshot {
                name: name.to_string(),
            }
        }
        "expect-mode-line" => CheckKind::ModeLine(string_arg(rest)?),
        "expect-echo" => CheckKind::Echo(string_arg(rest)?),
        "expect-echo-prefix" => CheckKind::EchoPrefix(string_arg(rest)?),
        "expect-minibuffer" => CheckKind::Minibuffer(string_arg(rest)?),
        other if other.starts_with("expect-") => {
            return Err(format!("未知断言 {other:?}"));
        }
        _ => return Ok(None),
    };
    Ok(Some(Check { line, kind }))
}

fn parse_window(rest: &str) -> Result<CheckKind, String> {
    let rest = rest.trim_start();
    let (index, rest) = usize_arg(rest)?;
    let (x, y, rest) = position_arg(rest)?;
    let (width, height, rest) = size_arg(rest)?;
    let rest = rest.trim_start();
    let (buffer, rest) = quoted_string_arg(rest)?;
    let selected = match rest.trim() {
        "" => None,
        "selected" => Some(true),
        "unselected" => Some(false),
        other => {
            return Err(format!(
                "expect-window 末尾只接受 selected 或 unselected，实际是 {other:?}"
            ));
        }
    };
    Ok(CheckKind::Window {
        index,
        x,
        y,
        width,
        height,
        buffer,
        selected,
    })
}

fn parse_mouse(rest: &str) -> Result<InputEvent, String> {
    let mut parts = rest.split_whitespace();
    let x: usize = parts
        .next()
        .ok_or("mouse: 需要 X Y KIND")?
        .parse()
        .map_err(|_| "mouse: 的 X 不是整数".to_string())?;
    let y: usize = parts
        .next()
        .ok_or("mouse: 需要 X Y KIND")?
        .parse()
        .map_err(|_| "mouse: 的 Y 不是整数".to_string())?;
    let kind = match parts.next().ok_or("mouse: 需要 X Y KIND")? {
        "down" => MouseKind::Down,
        "up" => MouseKind::Up,
        "drag" => MouseKind::Drag,
        "move" => MouseKind::Move,
        "scroll-up" => MouseKind::ScrollUp,
        "scroll-down" => MouseKind::ScrollDown,
        "scroll-left" => MouseKind::ScrollLeft,
        "scroll-right" => MouseKind::ScrollRight,
        other => return Err(format!("未知 mouse kind: {other:?}")),
    };
    if parts.next().is_some() {
        return Err("mouse: 只接受 X Y KIND".to_string());
    }
    if x == 0 || y == 0 {
        return Err("mouse: 的坐标从 1 开始".to_string());
    }
    Ok(InputEvent::Mouse {
        x: (x - 1) as u16,
        y: (y - 1) as u16,
        kind,
    })
}

fn parse_duration(rest: &str) -> Result<Duration, String> {
    let value = rest.trim();
    let value = value.strip_suffix("ms").unwrap_or(value).trim();
    let millis: u64 = value
        .parse()
        .map_err(|_| format!("sleep: {value:?} 不是毫秒数"))?;
    Ok(Duration::from_millis(millis))
}

fn parse_size(rest: &str) -> Result<(u16, u16), String> {
    let value = rest.trim();
    let (width, height) = value
        .split_once('x')
        .or_else(|| value.split_once('X'))
        .ok_or_else(|| format!("{value:?} 不是 WxH"))?;
    let width: u16 = width
        .trim()
        .parse()
        .map_err(|_| format!("{width:?} 不是宽度"))?;
    let height: u16 = height
        .trim()
        .parse()
        .map_err(|_| format!("{height:?} 不是高度"))?;
    if width == 0 || height == 0 {
        return Err("尺寸必须大于 0".to_string());
    }
    Ok((width, height))
}

fn usize_arg(rest: &str) -> Result<(usize, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).ok_or("缺少参数")?;
    let value = parse_index(&rest[..end])?;
    Ok((value, &rest[end..]))
}

fn index_arg(rest: &str) -> Result<(usize, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).ok_or("缺少行号或内容")?;
    Ok((parse_index(&rest[..end])?, &rest[end..]))
}

fn parse_index(text: &str) -> Result<usize, String> {
    let value: usize = text
        .trim()
        .parse()
        .map_err(|_| format!("{text:?} 不是正整数"))?;
    if value == 0 {
        return Err("行号/列号从 1 开始".to_string());
    }
    Ok(value)
}

fn pair_arg(rest: &str, separator: char) -> Result<(usize, usize), String> {
    let value = rest.trim_start();
    let end = value.find(char::is_whitespace).unwrap_or(value.len());
    let token = &value[..end];
    let (left, right) = token
        .split_once(separator)
        .ok_or_else(|| format!("{token:?} 需要 A{separator}B"))?;
    Ok((parse_index(left)?, parse_index(right)?))
}

fn position_arg(rest: &str) -> Result<(usize, usize, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).ok_or("缺少位置")?;
    let token = &rest[..end];
    let (x, y) = token
        .split_once(':')
        .ok_or_else(|| format!("{token:?} 不是 X:Y"))?;
    Ok((parse_index(x)?, parse_index(y)?, &rest[end..]))
}

fn size_arg(rest: &str) -> Result<(usize, usize, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).ok_or("缺少尺寸")?;
    let token = &rest[..end];
    let (width, height) = token
        .split_once('x')
        .or_else(|| token.split_once('X'))
        .ok_or_else(|| format!("{token:?} 不是 WxH"))?;
    Ok((parse_index(width)?, parse_index(height)?, &rest[end..]))
}

fn quoted_string_arg(rest: &str) -> Result<(String, &str), String> {
    let rest = rest.trim_start();
    if !rest.starts_with('"') {
        return Err("这里需要带引号的字符串".to_string());
    }
    let (value, consumed) = unquote(rest)?;
    Ok((value, &rest[consumed..]))
}

fn unquote(rest: &str) -> Result<(String, usize), String> {
    let mut out = String::new();
    let mut chars = rest.char_indices().skip(1);
    while let Some((index, ch)) = chars.next() {
        match ch {
            '"' => return Ok((out, index + 1)),
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, '\\')) => out.push('\\'),
                Some((_, '"')) => out.push('"'),
                Some((_, other)) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return Err("字符串以反斜杠结尾".to_string()),
            },
            other => out.push(other),
        }
    }
    Err("字符串没有闭合的引号".to_string())
}

fn string_arg(rest: &str) -> Result<String, String> {
    let rest = rest.trim_start();
    if rest.starts_with('"') {
        return Ok(unquote(rest)?.0);
    }
    Ok(unescape(rest))
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn validate_snapshot_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("snapshot 需要名字".to_string());
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(format!("snapshot 名字只能包含字母、数字、- 和 _: {name:?}"));
    }
    Ok(())
}

/// The script itself plus where its snapshots live.
pub struct Session {
    source: String,
    steps: Vec<Step>,
    cursor: usize,
    snapshot_dir: PathBuf,
    bless: bool,
}

impl Session {
    pub fn new(
        source: impl Into<String>,
        steps: Vec<Step>,
        snapshot_dir: impl Into<PathBuf>,
        bless: bool,
    ) -> Self {
        Self {
            source: source.into(),
            steps,
            cursor: 0,
            snapshot_dir: snapshot_dir.into(),
            bless,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn bless(&self) -> bool {
        self.bless
    }

    pub fn advance(&mut self) -> Option<Step> {
        let step = self.steps.get(self.cursor).cloned();
        if step.is_some() {
            self.cursor += 1;
        }
        step
    }

    /// `snapshots/<script-stem>.<name>.frame`.
    pub fn snapshot_path(&self, name: &str) -> PathBuf {
        self.snapshot_dir
            .join(format!("{}.{name}.frame", self.stem()))
    }

    fn stem(&self) -> String {
        Path::new(&self.source)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "session".to_string())
    }
}

pub fn evaluate(
    check: &CheckKind,
    editor: &Editor,
    chrome: &Chrome,
    frame: &FrameDisplay,
) -> Result<(), String> {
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
            let actual = editor.modeline_text(editor.selected_window_id());
            same("mode-line", expected, &actual)
        }
        CheckKind::Echo(expected) => {
            let actual = chrome.echo.clone().unwrap_or_default();
            same("echo", expected, &actual)
        }
        CheckKind::EchoPrefix(expected) => {
            let actual = chrome.echo.clone().unwrap_or_default();
            if actual.starts_with(expected) {
                Ok(())
            } else {
                Err(format!("echo: 期望前缀 {expected:?}\n  实际 {actual:?}"))
            }
        }
        CheckKind::Minibuffer(expected) => {
            let actual = chrome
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
        } => {
            let Some(window) = frame.windows.get(index - 1) else {
                return Err(format!(
                    "window {index}: 当前只有 {} 个窗口",
                    frame.windows.len()
                ));
            };
            let actual_rect = (
                window.rect.x as usize + 1,
                window.rect.y as usize + 1,
                window.rect.w as usize,
                window.rect.h as usize,
            );
            if actual_rect != (*x, *y, *width, *height) {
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
            if let Some(selected) = selected {
                if window.selected != *selected {
                    return Err(format!(
                        "window {index}: 期望 {}，实际 {}",
                        if *selected { "selected" } else { "unselected" },
                        if window.selected {
                            "selected"
                        } else {
                            "unselected"
                        }
                    ));
                }
            }
            Ok(())
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_and_checks_in_order() {
        let steps = parse(
            "# comment\n\
             text: ab\n\
             expect-point: 1:3\n\
             C-f\n\
             paste: \"x\\ny\"\n\
             expect-buffer: \"a\\tb\"\n",
        )
        .expect("parse");
        assert_eq!(steps.len(), 3 + 1 + 1 + 1);
        assert!(matches!(steps[2], Step::Check(_)));
        match &steps[3] {
            Step::Event(InputEvent::Key(key)) => assert_eq!(key.key, "C-f"),
            other => panic!("expected key event, got {other:?}"),
        }
        match &steps[4] {
            Step::Event(InputEvent::Paste(text)) => assert_eq!(text, "x\ny"),
            other => panic!("expected paste event, got {other:?}"),
        }
    }

    #[test]
    fn rejects_unknown_check_names() {
        let error = parse("expect-nothing: 1\n").expect_err("must fail");
        assert_eq!(error.line, 1);
        assert!(error.message.contains("未知断言"));
    }

    #[test]
    fn parses_the_ui_directives() {
        let steps = parse(
            "size: 100x30\n\
             resize: 40x20\n\
             mouse: 3 5 down\n\
             focus: out\n\
             sleep: 25\n\
             eval: \"(+ 1 2)\"\n",
        )
        .expect("parse");
        assert!(matches!(steps[0], Step::Event(InputEvent::Resize(100, 30))));
        assert!(matches!(steps[1], Step::Event(InputEvent::Resize(40, 20))));
        assert!(matches!(
            steps[2],
            Step::Event(InputEvent::Mouse {
                x: 2,
                y: 4,
                kind: MouseKind::Down
            })
        ));
        assert!(matches!(steps[3], Step::Event(InputEvent::Focus(false))));
        assert!(matches!(steps[4], Step::Sleep(duration) if duration.as_millis() == 25));
        assert!(matches!(steps[5], Step::Eval { .. }));
    }

    #[test]
    fn parses_window_face_and_snapshot_checks() {
        let steps = parse(
            "expect-window: 2 1:13 80x11 \"notes.scm\" selected\n\
             expect-face: 11 1 mode-line\n\
             expect-cursor: 13:1\n\
             snapshot: after-split\n",
        )
        .expect("parse");
        match &steps[0] {
            Step::Check(Check {
                kind:
                    CheckKind::Window {
                        index,
                        x,
                        y,
                        width,
                        height,
                        buffer,
                        selected,
                    },
                ..
            }) => {
                assert_eq!(
                    (*index, *x, *y, *width, *height, buffer.as_str(), *selected),
                    (2, 1, 13, 80, 11, "notes.scm", Some(true))
                );
            }
            other => panic!("expected window check, got {other:?}"),
        }
        assert!(matches!(
            steps[1],
            Step::Check(Check {
                kind: CheckKind::Face { .. },
                ..
            })
        ));
        assert!(matches!(
            steps[2],
            Step::Check(Check {
                kind: CheckKind::Cursor { col: 13, row: 1 },
                ..
            })
        ));
        assert!(matches!(
            steps[3],
            Step::Check(Check {
                kind: CheckKind::Snapshot { .. },
                ..
            })
        ));
    }

    #[test]
    fn rejects_bad_snapshot_names_and_unknown_mouse_kinds() {
        assert!(parse("snapshot: ../escape\n").is_err());
        assert!(parse("mouse: 1 2 teleport\n").is_err());
        assert!(parse("sleep: soon\n").is_err());
    }

    #[test]
    fn open_becomes_an_in_band_eval() {
        let steps = parse("open: lisp/tests/fixtures/cjk.txt\n").expect("parse");
        match &steps[0] {
            Step::Eval { source, .. } => {
                assert!(source.contains("visit-file"));
                assert!(source.contains("set-auto-mode"));
            }
            other => panic!("expected eval, got {other:?}"),
        }
    }
}
