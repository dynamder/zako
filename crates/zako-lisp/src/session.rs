//! Session scripts: `.zkeys` extended with expectations.
//!
//! The headless runner feeds the events into the real Scheme command loop; a
//! check is evaluated right before the next event is pulled, so it observes
//! the state as it is after the previous event finished. Checks after the last
//! event run once the loop is over.

use std::collections::BTreeMap;
use std::fmt;

use zako_core::key::parse_kbd;
use zako_core::{Editor, InputEvent, KeyInput};
use zako_render::{Chrome, FrameDisplay};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Visit a file before the first event is delivered.
    Open(std::path::PathBuf),
    Event(InputEvent),
    Check(Check),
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
    /// One 1-based row of the rendered frame at the given width.
    FrameRow { row: usize, text: String },
    /// The mode-line of the selected window.
    ModeLine(String),
    /// The echo area; the empty string means "nothing echoed".
    Echo(String),
    /// The minibuffer, as `prompt + input`; empty means "not open".
    Minibuffer(String),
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
        let parsed = parse_line(trimmed).map_err(|message| ParseError { line, message })?;
        for step in parsed {
            steps.push(match step {
                Step::Check(mut check) => {
                    check.line = line;
                    Step::Check(check)
                }
                other => other,
            });
        }
    }
    Ok(steps)
}

fn parse_line(trimmed: &str) -> Result<Vec<Step>, String> {
    if let Some(rest) = trimmed.strip_prefix("open:") {
        let path = rest.trim();
        if path.is_empty() {
            return Err("open: 需要路径".to_string());
        }
        return Ok(vec![Step::Open(std::path::PathBuf::from(path))]);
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
    if let Some(check) = parse_check(trimmed)? {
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

fn parse_check(trimmed: &str) -> Result<Option<Check>, String> {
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
            let value = rest.trim();
            let (line, col) = value
                .split_once(':')
                .ok_or_else(|| format!("expect-point 需要 L:C，实际是 {value:?}"))?;
            CheckKind::Point {
                line: parse_index(line)?,
                col: parse_index(col)?,
            }
        }
        "expect-mode-line" => CheckKind::ModeLine(string_arg(rest)?),
        "expect-echo" => CheckKind::Echo(string_arg(rest)?),
        "expect-minibuffer" => CheckKind::Minibuffer(string_arg(rest)?),
        other if other.starts_with("expect-") => {
            return Err(format!("未知断言 {other:?}"));
        }
        _ => return Ok(None),
    };
    Ok(Some(Check { line: 0, kind }))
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

fn string_arg(rest: &str) -> Result<String, String> {
    let rest = rest.trim_start();
    let Some(body) = rest.strip_prefix('"') else {
        return Ok(unescape(rest));
    };
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Ok(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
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

/// Event stream plus the checks scheduled against it.
pub struct Session {
    source: String,
    schedule: BTreeMap<usize, Vec<Check>>,
    consumed: usize,
}

impl Session {
    /// Splits steps into the event stream, the files to visit first, and this
    /// session's check schedule. Checks are keyed by how many events preceded
    /// them.
    pub fn split(
        source: impl Into<String>,
        steps: Vec<Step>,
    ) -> (Self, Vec<InputEvent>, Vec<std::path::PathBuf>) {
        let mut events = Vec::new();
        let mut opens = Vec::new();
        let mut schedule: BTreeMap<usize, Vec<Check>> = BTreeMap::new();
        for step in steps {
            match step {
                Step::Open(path) => opens.push(path),
                Step::Event(event) => events.push(event),
                Step::Check(check) => schedule.entry(events.len()).or_default().push(check),
            }
        }
        (
            Self {
                source: source.into(),
                schedule,
                consumed: 0,
            },
            events,
            opens,
        )
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn advance(&mut self) {
        self.consumed += 1;
    }

    pub fn take_due(&mut self) -> Vec<Check> {
        self.schedule.remove(&self.consumed).unwrap_or_default()
    }

    pub fn take_remaining(&mut self) -> Vec<Check> {
        std::mem::take(&mut self.schedule)
            .into_values()
            .flatten()
            .collect()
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
        CheckKind::FrameRow { row, text } => {
            let rows = frame_rows(frame);
            match rows.get(row - 1) {
                Some(actual) => same(&format!("frame row {row}"), text, actual),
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
        CheckKind::Minibuffer(expected) => {
            let actual = chrome
                .minibuffer
                .as_ref()
                .map(|(prompt, input)| format!("{prompt}{input}"))
                .unwrap_or_default();
            same("minibuffer", expected, &actual)
        }
    }
}

fn same(what: &str, expected: &str, actual: &str) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    Err(format!("{what}: 期望 {expected:?}\n  实际 {actual:?}"))
}

fn frame_rows(frame: &FrameDisplay) -> Vec<String> {
    let mut rows = vec![String::new(); frame.size.1 as usize];
    for window in &frame.windows {
        for line in &window.lines {
            if let Some(row) = rows.get_mut(line.row as usize) {
                *row = line.text.clone();
            }
        }
        if let Some(modeline) = &window.modeline {
            let row = window.rect.y as usize + window.rect.h as usize - 1;
            if let Some(slot) = rows.get_mut(row) {
                *slot = modeline.text.clone();
            }
        }
    }
    if let Some(bottom) = rows.len().checked_sub(1) {
        if let Some(echo) = &frame.echo {
            rows[bottom] = echo.text.clone();
        }
        if let Some(minibuffer) = &frame.minibuffer {
            rows[bottom] = minibuffer.text.clone();
        }
    }
    rows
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
    fn schedules_checks_by_event_count() {
        let steps = parse("a\nb\nexpect-point: 1:1\nc\n").expect("parse");
        let (session, events, opens) = Session::split("test.zkeys", steps);
        assert_eq!(events.len(), 3);
        assert!(opens.is_empty());
        assert!(session.schedule.contains_key(&2));
        assert!(!session.schedule.contains_key(&0));
    }
}
