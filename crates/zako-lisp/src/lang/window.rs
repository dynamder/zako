//! Bounded parse windows for point queries and viewport highlighting on large
//! buffers, aligned with the tree-sitter-scheme lexical grammar.

use unicode_width::UnicodeWidthChar;
use zako_core::Buffer;
use zako_core::grapheme::display_width_with_tabs;
use zako_core::pos::{CharPos, CharRange};

pub(crate) const TREE_WINDOW_CHARS: usize = 1 << 14;
pub(crate) const TREE_WINDOW_HARD_CHARS: usize = 1 << 15;
const DEGRADED_WINDOW_CHARS: usize = 1 << 10;
const LOOKAHEAD_CHARS: usize = 64;
const START_SIGNATURE_CHARS: usize = 8;
const MAX_SKIP_DEPTH: usize = 1024;

#[derive(Clone, Copy)]
struct Anchor {
    char_pos: usize,
    byte_pos: usize,
}

#[derive(Clone, Copy)]
enum Mode {
    Normal,
    String(Anchor),
    Pipe(Anchor),
    LineComment(Anchor),
    BlockComment(Anchor, usize),
}

impl Mode {
    fn anchor(self) -> Option<Anchor> {
        match self {
            Mode::Normal => None,
            Mode::String(anchor)
            | Mode::Pipe(anchor)
            | Mode::LineComment(anchor)
            | Mode::BlockComment(anchor, _) => Some(anchor),
        }
    }
}

struct ScanOutcome {
    last_top_level: Option<Anchor>,
    prefix_start: Option<Anchor>,
    depth: usize,
    literal_at_focus: Option<Anchor>,
    last_safe_line_start: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct WindowChoice {
    pub(crate) range: CharRange,
    pub(crate) column_offset: usize,
}

pub(crate) struct CachedWindow {
    language_id: String,
    source_version: u64,
    source_len: usize,
    range: CharRange,
    column_offset: usize,
    start_signature: String,
}

impl CachedWindow {
    pub(crate) fn new(
        language_id: String,
        source_version: u64,
        source_len: usize,
        choice: WindowChoice,
        start_signature: String,
    ) -> Self {
        Self {
            language_id,
            source_version,
            source_len,
            range: choice.range,
            column_offset: choice.column_offset,
            start_signature,
        }
    }

    pub(crate) fn try_reuse(
        &mut self,
        buffer: &Buffer,
        language_id: &str,
        source_version: u64,
        focus: CharPos,
        required_end: CharPos,
        tab_width: usize,
    ) -> Option<WindowChoice> {
        if self.language_id != language_id {
            return None;
        }
        let len = buffer.source_len();
        let focus = focus.get().min(len);
        let required_end = required_end.get().min(len);
        let mut range = self.range;
        let mut column_offset = self.column_offset;

        if self.source_version != source_version {
            let old_start = range.start.get();
            let old_end = range.end.get();
            if old_start >= len {
                return None;
            }
            let probe_end = (old_start + 64).min(len);
            let probe = buffer.source_range_text(CharRange::new(
                CharPos::new(old_start),
                CharPos::new(probe_end),
            ));
            let keeps_start = !self.start_signature.is_empty()
                && probe
                    .chars()
                    .zip(self.start_signature.chars())
                    .next()
                    .is_some_and(|(current, previous)| current == previous);
            if keeps_start {
                let delta = len as isize - self.source_len as isize;
                let mut new_end = old_end;
                if delta >= 0 {
                    let max_end = (old_start + TREE_WINDOW_HARD_CHARS).min(len);
                    new_end = old_end.saturating_add(delta as usize).min(max_end);
                }
                new_end = new_end.min(len);
                range = CharRange::new(
                    CharPos::new(old_start),
                    CharPos::new(new_end.max(old_start)),
                );
            } else if !self.start_signature.is_empty() {
                let shift = find_prefix_shift(&probe, &self.start_signature)?;
                let new_start = old_start.checked_add(shift)?;
                if new_start >= len {
                    return None;
                }
                let new_end = old_end.saturating_add(shift).min(len);
                let inserted = buffer.source_range_text(CharRange::new(
                    CharPos::new(old_start),
                    CharPos::new(new_start),
                ));
                column_offset = advance_column(column_offset, &inserted, tab_width);
                range = CharRange::new(
                    CharPos::new(new_start),
                    CharPos::new(new_end.max(new_start)),
                );
            } else {
                return None;
            }
        }

        if range.len() > TREE_WINDOW_HARD_CHARS {
            return None;
        }
        if range.start.get() > focus || range.end.get() < focus || range.end.get() < required_end {
            return None;
        }
        self.source_version = source_version;
        self.source_len = len;
        self.range = range;
        self.column_offset = column_offset;
        Some(WindowChoice {
            range,
            column_offset,
        })
    }
}

pub(crate) fn signature(text: &str) -> String {
    text.chars().take(START_SIGNATURE_CHARS).collect()
}

pub(crate) fn choose_window(
    buffer: &Buffer,
    focus: CharPos,
    required_end: CharPos,
    tab_width: usize,
) -> WindowChoice {
    let len = buffer.source_len();
    let focus = focus.get().min(len);
    let required_end = required_end.get().min(len).max(focus);
    if len == 0 {
        return WindowChoice {
            range: CharRange::new(CharPos::ZERO, CharPos::ZERO),
            column_offset: 0,
        };
    }
    let scan_end = focus.saturating_add(LOOKAHEAD_CHARS + 1).min(len);
    let prefix = buffer.source_range_text(CharRange::new(CharPos::ZERO, CharPos::new(scan_end)));
    let scan = scan_prefix(&prefix, focus);

    let mut start = None;
    if let Some(scan) = &scan {
        let form = scan.last_top_level.filter(|anchor| {
            anchor.char_pos <= focus && focus - anchor.char_pos < TREE_WINDOW_CHARS
        });
        let hard_form = scan.last_top_level.filter(|anchor| {
            anchor.char_pos <= focus && focus - anchor.char_pos < TREE_WINDOW_HARD_CHARS
        });
        let literal = scan.literal_at_focus.filter(|anchor| {
            anchor.char_pos <= focus && focus - anchor.char_pos < TREE_WINDOW_HARD_CHARS
        });
        let pending = scan.prefix_start.filter(|anchor| {
            anchor.char_pos <= focus
                && scan.depth == 0
                && focus - anchor.char_pos < TREE_WINDOW_CHARS
        });
        if let Some(literal) = literal {
            if let Some(form) = form {
                start = Some((form.char_pos, form.byte_pos, TREE_WINDOW_CHARS));
            } else if let Some(form) = hard_form {
                start = Some((form.char_pos, form.byte_pos, TREE_WINDOW_HARD_CHARS));
            } else if focus - literal.char_pos < TREE_WINDOW_CHARS {
                start = Some((literal.char_pos, literal.byte_pos, TREE_WINDOW_CHARS));
            } else {
                start = Some((literal.char_pos, literal.byte_pos, TREE_WINDOW_HARD_CHARS));
            }
        } else if let Some(form) = form {
            start = Some((form.char_pos, form.byte_pos, TREE_WINDOW_CHARS));
        } else if let Some(pending) = pending {
            start = Some((pending.char_pos, pending.byte_pos, TREE_WINDOW_CHARS));
        } else if scan.last_safe_line_start <= focus
            && focus - scan.last_safe_line_start < TREE_WINDOW_CHARS
        {
            let position = scan.last_safe_line_start;
            start = Some((position, byte_of_char(&prefix, position), TREE_WINDOW_CHARS));
        }
    }

    let (mut start_char, mut start_byte, span) = match start {
        Some((char_pos, byte_pos, span)) => (char_pos, byte_pos, span),
        None => {
            let mut position = focus.saturating_sub(DEGRADED_WINDOW_CHARS / 2);
            if position + DEGRADED_WINDOW_CHARS < required_end {
                position = required_end.saturating_sub(DEGRADED_WINDOW_CHARS);
            }
            if focus < len && position + DEGRADED_WINDOW_CHARS <= focus {
                position = focus + 1 - DEGRADED_WINDOW_CHARS;
            }
            let position = position.min(len);
            (
                position,
                byte_of_char(&prefix, position),
                DEGRADED_WINDOW_CHARS,
            )
        }
    };
    let mut end = (start_char + span).min(len);
    if focus < len && end <= focus {
        start_char = (focus + 1).saturating_sub(span);
        start_byte = byte_of_char(&prefix, start_char);
        end = (start_char + span).min(len);
    }
    let start_byte = start_byte.min(prefix.len());
    let line_start_byte = prefix[..start_byte]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let column_offset = display_width_with_tabs(&prefix[line_start_byte..start_byte], tab_width);
    WindowChoice {
        range: CharRange::new(CharPos::new(start_char), CharPos::new(end)),
        column_offset,
    }
}

fn byte_of_char(text: &str, char_pos: usize) -> usize {
    text.char_indices()
        .nth(char_pos)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn find_prefix_shift(probe: &str, signature: &str) -> Option<usize> {
    for (index, (byte, _)) in probe.char_indices().enumerate().skip(1).take(32) {
        if probe[byte..].starts_with(signature) {
            return Some(index);
        }
    }
    None
}

fn advance_column(mut column: usize, text: &str, tab_width: usize) -> usize {
    let tab_width = tab_width.max(1);
    for ch in text.chars() {
        match ch {
            '\n' => column = 0,
            '\t' => column += tab_width - (column % tab_width),
            _ => column += UnicodeWidthChar::width(ch).unwrap_or(0),
        }
    }
    column
}

fn next_char(text: &str, index: usize) -> Option<(char, usize)> {
    let byte = *text.as_bytes().get(index)?;
    if byte < 0x80 {
        return Some((byte as char, 1));
    }
    let ch = text.get(index..)?.chars().next()?;
    Some((ch, ch.len_utf8()))
}

fn is_line_terminator(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn scan_prefix(text: &str, focus: usize) -> Option<ScanOutcome> {
    let mut index = 0usize;
    let mut char_index = 0usize;
    let mut mode = Mode::Normal;
    let mut depth = 0usize;
    let mut last_top_level = None;
    let mut prefix_start = None;
    let mut last_safe_line_start = 0usize;
    let mut literal_at_focus = None;

    while index < text.len() && char_index <= focus {
        if char_index == focus {
            literal_at_focus = mode.anchor();
        }
        let (ch, char_len) = next_char(text, index)?;
        let anchor = Anchor {
            char_pos: char_index,
            byte_pos: index,
        };
        match mode {
            Mode::Normal => match ch {
                '"' => {
                    if depth == 0 {
                        prefix_start = None;
                    }
                    mode = Mode::String(anchor);
                    index += char_len;
                    char_index += 1;
                }
                ';' => {
                    mode = Mode::LineComment(anchor);
                    index += char_len;
                    char_index += 1;
                }
                '|' => {
                    if depth == 0 {
                        prefix_start = None;
                    }
                    mode = Mode::Pipe(anchor);
                    index += char_len;
                    char_index += 1;
                }
                '(' | '[' => {
                    if depth == 0 {
                        last_top_level = Some(prefix_start.take().unwrap_or(anchor));
                    }
                    depth += 1;
                    index += char_len;
                    char_index += 1;
                }
                ')' | ']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        prefix_start = None;
                    }
                    index += char_len;
                    char_index += 1;
                }
                '\'' | '`' => {
                    if depth == 0 && prefix_start.is_none() {
                        prefix_start = Some(anchor);
                    }
                    index += char_len;
                    char_index += 1;
                }
                ',' => {
                    if depth == 0 && prefix_start.is_none() {
                        prefix_start = Some(anchor);
                    }
                    let extra = usize::from(text[index + char_len..].starts_with('@'));
                    index += 1 + extra;
                    char_index += 1 + extra;
                }
                '#' => {
                    let rest = &text[index..];
                    if rest.starts_with("#|") {
                        mode = Mode::BlockComment(anchor, 1);
                        index += 2;
                        char_index += 2;
                    } else if rest.starts_with("#;") {
                        let end = skip_datum_comment(text, index + 2)?;
                        let skipped = &text[index..end];
                        let end_char = char_index + skipped.chars().count();
                        if focus >= char_index && focus < end_char {
                            literal_at_focus = Some(anchor);
                            break;
                        }
                        index = end;
                        char_index = end_char;
                    } else if rest.starts_with("#\\") {
                        if depth == 0 {
                            prefix_start = None;
                        }
                        index += 2;
                        char_index += 2;
                        if index < text.len() {
                            let (next, next_len) = next_char(text, index)?;
                            index += next_len;
                            char_index += 1;
                            if next == '\n' {
                                last_safe_line_start = char_index;
                            }
                        }
                    } else if rest.starts_with("#vu8(") {
                        if depth == 0 {
                            last_top_level = Some(prefix_start.take().unwrap_or(anchor));
                        }
                        depth += 1;
                        index += 5;
                        char_index += 5;
                    } else if rest.starts_with("#u8(") {
                        if depth == 0 {
                            last_top_level = Some(prefix_start.take().unwrap_or(anchor));
                        }
                        depth += 1;
                        index += 4;
                        char_index += 4;
                    } else if rest.starts_with("#(") {
                        if depth == 0 {
                            last_top_level = Some(prefix_start.take().unwrap_or(anchor));
                        }
                        depth += 1;
                        index += 2;
                        char_index += 2;
                    } else if rest.starts_with("#'") || rest.starts_with("#`") {
                        if depth == 0 && prefix_start.is_none() {
                            prefix_start = Some(anchor);
                        }
                        index += 2;
                        char_index += 2;
                    } else if rest.starts_with("#,@") {
                        if depth == 0 && prefix_start.is_none() {
                            prefix_start = Some(anchor);
                        }
                        index += 3;
                        char_index += 3;
                    } else if rest.starts_with("#,") {
                        if depth == 0 && prefix_start.is_none() {
                            prefix_start = Some(anchor);
                        }
                        index += 2;
                        char_index += 2;
                    } else if rest.starts_with("#!") {
                        let length = directive_len(rest);
                        index += length;
                        char_index += length;
                    } else if let Some(length) = datum_label_prefix_len(rest) {
                        if depth == 0 && prefix_start.is_none() {
                            prefix_start = Some(anchor);
                        }
                        index += length;
                        char_index += length;
                    } else if let Some(length) = datum_label_ref_len(rest) {
                        if depth == 0 {
                            prefix_start = None;
                        }
                        index += length;
                        char_index += length;
                    } else {
                        if depth == 0 {
                            prefix_start = None;
                        }
                        index += 1;
                        char_index += 1;
                    }
                }
                '\\' => {
                    if depth == 0 {
                        prefix_start = None;
                    }
                    if let Some(length) = symbol_escape_len(&text[index..]) {
                        index += length;
                        char_index += length;
                    } else {
                        index += char_len;
                        char_index += 1;
                    }
                }
                other if other.is_whitespace() => {
                    index += char_len;
                    char_index += 1;
                    if other == '\n' {
                        last_safe_line_start = char_index;
                    }
                }
                _ => {
                    if depth == 0 {
                        prefix_start = None;
                    }
                    index += char_len;
                    char_index += 1;
                }
            },
            Mode::String(_) => match ch {
                '\\' => {
                    index += char_len;
                    char_index += 1;
                    if let Some((_, next_len)) = next_char(text, index) {
                        index += next_len;
                        char_index += 1;
                    }
                }
                '"' => {
                    mode = Mode::Normal;
                    index += char_len;
                    char_index += 1;
                }
                _ => {
                    index += char_len;
                    char_index += 1;
                }
            },
            Mode::Pipe(_) => match ch {
                '\\' => {
                    index += char_len;
                    char_index += 1;
                    if let Some((_, next_len)) = next_char(text, index) {
                        index += next_len;
                        char_index += 1;
                    }
                }
                '|' => {
                    mode = Mode::Normal;
                    index += char_len;
                    char_index += 1;
                }
                _ => {
                    index += char_len;
                    char_index += 1;
                }
            },
            Mode::LineComment(_) => {
                index += char_len;
                char_index += 1;
                if is_line_terminator(ch) {
                    mode = Mode::Normal;
                    if ch == '\n' {
                        last_safe_line_start = char_index;
                    }
                }
            }
            Mode::BlockComment(start, nesting) => {
                if text[index..].starts_with("#|") {
                    mode = Mode::BlockComment(start, nesting + 1);
                    index += 2;
                    char_index += 2;
                } else if text[index..].starts_with("|#") {
                    if nesting == 1 {
                        mode = Mode::Normal;
                    } else {
                        mode = Mode::BlockComment(start, nesting - 1);
                    }
                    index += 2;
                    char_index += 2;
                } else {
                    index += char_len;
                    char_index += 1;
                }
            }
        }
        if char_index > focus
            && literal_at_focus.is_none()
            && let Some(anchor) = mode.anchor()
            && anchor.char_pos <= focus
        {
            literal_at_focus = Some(anchor);
        }
    }
    if literal_at_focus.is_none()
        && let Some(anchor) = mode.anchor()
        && anchor.char_pos <= focus
    {
        literal_at_focus = Some(anchor);
    }
    Some(ScanOutcome {
        last_top_level,
        prefix_start,
        depth,
        literal_at_focus,
        last_safe_line_start,
    })
}

fn directive_len(rest: &str) -> usize {
    let mut length = 2;
    for ch in rest[2..].chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            length += ch.len_utf8();
        } else {
            break;
        }
    }
    length
}

fn datum_label_prefix_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'#') {
        return None;
    }
    let mut index = 1;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == 1 || bytes.get(index) != Some(&b'=') {
        return None;
    }
    Some(index + 1)
}

fn datum_label_ref_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'#') {
        return None;
    }
    let mut index = 1;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == 1 || bytes.get(index) != Some(&b'#') {
        return None;
    }
    Some(index + 1)
}

fn datum_prefix_len(rest: &str) -> Option<usize> {
    for prefix in ["'", "`", ",@", ",", "#'", "#`", "#,@", "#,"] {
        if rest.starts_with(prefix) {
            return Some(prefix.len());
        }
    }
    datum_label_prefix_len(rest)
}

fn symbol_escape_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'\\') || bytes.get(1) != Some(&b'x') {
        return None;
    }
    let mut index = 2;
    let start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_hexdigit) {
        index += 1;
    }
    if index == start || bytes.get(index) != Some(&b';') {
        return None;
    }
    Some(index + 1)
}

fn skip_line_comment(text: &str, start: usize) -> usize {
    let mut index = start + 1;
    while let Some((ch, char_len)) = next_char(text, index) {
        if is_line_terminator(ch) {
            break;
        }
        index += char_len;
    }
    index
}

fn skip_block_comment(text: &str, start: usize) -> usize {
    let mut index = start + 2;
    let mut nesting = 1usize;
    while index < text.len() {
        if text[index..].starts_with("#|") {
            nesting += 1;
            index += 2;
        } else if text[index..].starts_with("|#") {
            nesting -= 1;
            index += 2;
            if nesting == 0 {
                return index;
            }
        } else if let Some((_, char_len)) = next_char(text, index) {
            index += char_len;
        } else {
            break;
        }
    }
    text.len()
}

fn skip_string_literal(text: &str, start: usize) -> usize {
    let mut index = start + 1;
    while let Some((ch, char_len)) = next_char(text, index) {
        match ch {
            '\\' => {
                index += char_len;
                if let Some((_, next_len)) = next_char(text, index) {
                    index += next_len;
                }
            }
            '"' => return index + char_len,
            _ => index += char_len,
        }
    }
    text.len()
}

fn skip_pipe_symbol(text: &str, start: usize) -> usize {
    let mut index = start + 1;
    while let Some((ch, char_len)) = next_char(text, index) {
        match ch {
            '\\' => {
                index += char_len;
                if let Some((_, next_len)) = next_char(text, index) {
                    index += next_len;
                }
            }
            '|' => return index + char_len,
            _ => index += char_len,
        }
    }
    text.len()
}

fn skip_char_literal(text: &str, start: usize) -> usize {
    let mut index = start + 2;
    let Some((ch, char_len)) = next_char(text, index) else {
        return text.len();
    };
    index += char_len;
    if ch == 'x' || ch == 'X' {
        let hex_start = index;
        while let Some((next, next_len)) = next_char(text, index) {
            if !next.is_ascii_hexdigit() {
                break;
            }
            index += next_len;
        }
        if index > hex_start {
            return index;
        }
    }
    if ch.is_ascii_alphabetic() {
        while let Some((next, next_len)) = next_char(text, index) {
            if !next.is_ascii_alphanumeric() {
                break;
            }
            index += next_len;
        }
    }
    index
}

fn skip_directive(text: &str, start: usize) -> usize {
    start + directive_len(&text[start..])
}

fn is_atom_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '(' | ')' | '[' | ']' | '{' | '}' | '"' | ';' | '\'' | '`' | ',' | '|' | '#'
        )
}

fn skip_atom_tail(text: &str, start: usize) -> usize {
    let mut index = start;
    while let Some((ch, char_len)) = next_char(text, index) {
        if ch == '\\' {
            if let Some(length) = symbol_escape_len(&text[index..]) {
                index += length;
                continue;
            }
            index += char_len;
            continue;
        }
        if is_atom_delimiter(ch) {
            break;
        }
        index += char_len;
    }
    if index == start
        && start < text.len()
        && let Some((_, char_len)) = next_char(text, start)
    {
        return start + char_len;
    }
    index
}

fn skip_keyword(text: &str, start: usize) -> usize {
    let mut index = start + 2;
    if text[index..].starts_with('|') {
        return skip_pipe_symbol(text, index);
    }
    index = skip_atom_tail(text, index);
    index
}

enum SkipFrame {
    Datum,
    Container { depth: usize },
}

fn skip_datum_comment(text: &str, start: usize) -> Option<usize> {
    let mut index = start;
    let mut stack = vec![SkipFrame::Datum];
    while let Some(frame) = stack.pop() {
        if stack.len() > MAX_SKIP_DEPTH {
            return None;
        }
        match frame {
            SkipFrame::Datum => {
                let mut prefixes = 0usize;
                loop {
                    loop {
                        if index >= text.len() {
                            return Some(text.len());
                        }
                        let (ch, char_len) = next_char(text, index)?;
                        if ch.is_whitespace() {
                            index += char_len;
                            continue;
                        }
                        if ch == ';' {
                            index = skip_line_comment(text, index);
                            continue;
                        }
                        if text[index..].starts_with("#|") {
                            index = skip_block_comment(text, index);
                            continue;
                        }
                        if text[index..].starts_with("#!") {
                            index = skip_directive(text, index);
                            continue;
                        }
                        break;
                    }
                    if index >= text.len() {
                        return Some(text.len());
                    }
                    if text[index..].starts_with("#;") {
                        index += 2;
                        stack.push(SkipFrame::Datum);
                        stack.push(SkipFrame::Datum);
                        if stack.len() > MAX_SKIP_DEPTH {
                            return None;
                        }
                        break;
                    }
                    if let Some(length) = datum_prefix_len(&text[index..]) {
                        prefixes += 1;
                        if prefixes > MAX_SKIP_DEPTH {
                            return None;
                        }
                        index += length;
                        continue;
                    }
                    let before = index;
                    let (ch, char_len) = next_char(text, index)?;
                    match ch {
                        '"' => index = skip_string_literal(text, index),
                        '|' => index = skip_pipe_symbol(text, index),
                        '(' | '[' => {
                            index += char_len;
                            stack.push(SkipFrame::Container { depth: 1 });
                        }
                        ')' | ']' => index += char_len,
                        '#' => {
                            let rest = &text[index..];
                            if rest.starts_with("#\\") {
                                index = skip_char_literal(text, index);
                            } else if rest.starts_with("#(") {
                                index += 2;
                                stack.push(SkipFrame::Container { depth: 1 });
                            } else if rest.starts_with("#u8(") {
                                index += 4;
                                stack.push(SkipFrame::Container { depth: 1 });
                            } else if rest.starts_with("#vu8(") {
                                index += 5;
                                stack.push(SkipFrame::Container { depth: 1 });
                            } else if rest.starts_with("#:") {
                                index = skip_keyword(text, index);
                            } else if rest.starts_with("#|") {
                                index = skip_block_comment(text, index);
                            } else if rest.starts_with("#!") {
                                index = skip_directive(text, index);
                            } else if let Some(length) = datum_label_ref_len(rest) {
                                index += length;
                            } else {
                                index += 1;
                                index = skip_atom_tail(text, index);
                            }
                        }
                        _ => index = skip_atom_tail(text, index),
                    }
                    if index <= before {
                        index = before + char_len;
                    }
                    break;
                }
            }
            SkipFrame::Container { mut depth } => loop {
                if index >= text.len() {
                    return Some(text.len());
                }
                if stack.len() > MAX_SKIP_DEPTH {
                    return None;
                }
                let (ch, char_len) = next_char(text, index)?;
                if ch.is_whitespace() {
                    index += char_len;
                    continue;
                }
                match ch {
                    ';' => index = skip_line_comment(text, index),
                    '"' => index = skip_string_literal(text, index),
                    '|' => index = skip_pipe_symbol(text, index),
                    '\\' => {
                        if let Some(length) = symbol_escape_len(&text[index..]) {
                            index += length;
                        } else {
                            index += char_len;
                        }
                    }
                    '(' | '[' => {
                        depth += 1;
                        index += char_len;
                    }
                    ')' | ']' => {
                        depth -= 1;
                        index += char_len;
                        if depth == 0 {
                            break;
                        }
                    }
                    '#' => {
                        let rest = &text[index..];
                        if rest.starts_with("#|") {
                            index = skip_block_comment(text, index);
                        } else if rest.starts_with("#;") {
                            index += 2;
                            stack.push(SkipFrame::Container { depth });
                            stack.push(SkipFrame::Datum);
                            if stack.len() > MAX_SKIP_DEPTH {
                                return None;
                            }
                            break;
                        } else if rest.starts_with("#\\") {
                            index = skip_char_literal(text, index);
                        } else if rest.starts_with("#!") {
                            index = skip_directive(text, index);
                        } else if rest.starts_with("#(") {
                            depth += 1;
                            index += 2;
                        } else if rest.starts_with("#u8(") {
                            depth += 1;
                            index += 4;
                        } else if rest.starts_with("#vu8(") {
                            depth += 1;
                            index += 5;
                        } else {
                            index += 1;
                        }
                    }
                    _ => index += char_len,
                }
            },
        }
    }
    Some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached(buffer: &Buffer, focus: CharPos) -> (CachedWindow, WindowChoice) {
        let choice = choose_window(
            buffer,
            focus,
            CharPos::new((focus.get() + 1).min(buffer.source_len())),
            8,
        );
        let text = buffer.source_range_text(choice.range);
        let cache = CachedWindow::new(
            "scheme".to_string(),
            buffer.source_version,
            buffer.source_len(),
            choice,
            signature(&text),
        );
        (cache, choice)
    }

    #[test]
    fn cached_window_survives_inner_and_start_edits() {
        let text = "(define (f x) (+ x 1))\n".repeat(4000);
        let mut buffer = Buffer::from_text("test.scm", &text);
        let focus = CharPos::new(text.len() / 2 + 3);
        let (mut cache, choice) = cached(&buffer, focus);
        let start = choice.range.start;
        buffer.insert(CharPos::new(start.get() + 3), "x").unwrap();
        let reused = cache
            .try_reuse(
                &buffer,
                "scheme",
                buffer.source_version,
                CharPos::new(focus.get() + 1),
                CharPos::new(focus.get() + 2),
                8,
            )
            .expect("edit inside the signature keeps the window start");
        assert_eq!(reused.range.start, start);

        let mut fresh = Buffer::from_text("test.scm", &text);
        let (mut cache, choice) = cached(&fresh, focus);
        let start = choice.range.start;
        fresh.insert(start, "x").unwrap();
        let reused = cache
            .try_reuse(
                &fresh,
                "scheme",
                fresh.source_version,
                CharPos::new(focus.get() + 1),
                CharPos::new(focus.get() + 2),
                8,
            )
            .expect("insertion at the start shifts the cached window");
        assert_eq!(reused.range.start, CharPos::new(start.get() + 1));
        assert_eq!(reused.column_offset, choice.column_offset + 1);
    }

    #[test]
    fn deep_datum_comments_stay_bounded() {
        let mut text = "#;".repeat(140_000);
        text.push_str("(define (f) 1)\n");
        let buffer = Buffer::from_text("deep.scm", &text);
        let focus = CharPos::new(text.chars().count());
        let choice = choose_window(&buffer, focus, focus, 8);
        assert!(choice.range.len() <= TREE_WINDOW_HARD_CHARS);
    }
}
