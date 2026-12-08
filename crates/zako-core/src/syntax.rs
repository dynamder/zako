//! S-expression scanning shared by editing modes.
//!
//! This is deliberately policy-free: it knows where strings, comments and
//! lists start and end, but nothing about indentation or key bindings. All
//! positions are char indices, matching the rest of `zako-core`.
//!
//! The scanner understands the subset of Scheme syntax zako itself uses:
//! line comments (`;`), nested block comments (`#| ... |#`), datum comments
//! (`#;`), strings with backslash escapes, character literals (`#\(`),
//! vectors (`#(` / `#u8(`), quoted symbols (`|...|`) and the quote family
//! (`'`, `` ` ``, `,`, `,@`).

/// Context at a point: enough for indentation, pairing and eval-defun.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseState {
    /// Number of unmatched opening delimiters.
    pub depth: i32,
    /// Position of the innermost unmatched opening delimiter.
    pub open: Option<usize>,
    /// Point is inside an unterminated string.
    pub in_string: bool,
    /// Point is inside a line comment or an unterminated block comment.
    pub in_comment: bool,
    /// Number of complete datums after the head of the innermost list.
    pub arg_index: usize,
    /// Position of the first argument after the head, if any.
    pub first_arg: Option<usize>,
    /// Symbol immediately after the innermost opening delimiter, if it is an
    /// atom. Empty for `(() ...)` or `(1 2 ...)`-style data.
    pub head: Option<String>,
    /// The head datum was a list, string or vector rather than a symbol.
    pub head_is_list: bool,
    /// First unmatched closing delimiter, if any.
    pub unmatched_close: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Open,
    Close,
    Atom(String),
    Str,
    Prefix,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    start: usize,
}

#[derive(Default)]
struct Ctx {
    open: usize,
    open_start: usize,
    head: Option<String>,
    head_is_list: bool,
    count: usize,
    first_arg: Option<usize>,
}

fn is_open(ch: char) -> bool {
    ch == '(' || ch == '['
}

fn is_close(ch: char) -> bool {
    ch == ')' || ch == ']'
}

/// Characters that end an atom. `|` is a delimiter so `|sym bol|` can be
/// lexed as one atom; it is extremely rare inside a plain identifier.
fn is_boundary(ch: char) -> bool {
    ch.is_whitespace()
        || is_open(ch)
        || is_close(ch)
        || matches!(ch, '"' | ';' | '\'' | '`' | ',' | '|')
}

fn skip_string(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut index = start + 1;
    let mut escaped = false;
    while index < end {
        let ch = chars[index];
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(index + 1);
        }
        index += 1;
    }
    None
}

fn skip_block_comment(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut index = start + 2;
    while index < end {
        if index + 1 < end && chars[index] == '#' && chars[index + 1] == '|' {
            depth += 1;
            index += 2;
        } else if index + 1 < end && chars[index] == '|' && chars[index + 1] == '#' {
            depth -= 1;
            index += 2;
            if depth == 0 {
                return Some(index);
            }
        } else {
            index += 1;
        }
    }
    None
}

/// Skip a character literal starting at `start`.
///
/// Handles the single-delimiter form (`#\(`) and the named form (`#\space`),
/// returning the index just past the literal.
fn skip_char_literal(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut index = start + 2;
    if index >= end {
        return Some(index);
    }
    if is_open(chars[index]) || is_close(chars[index]) || chars[index].is_whitespace() {
        return Some(index + 1);
    }
    while index < end && !is_boundary(chars[index]) {
        index += 1;
    }
    Some(index)
}

fn skip_balanced_forward(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut index = start + 1;
    while index < end {
        match chars[index] {
            '"' => {
                index = skip_string(chars, index, end)?;
            }
            ';' => {
                while index < end && chars[index] != '\n' {
                    index += 1;
                }
            }
            '#' if index + 1 < end && chars[index + 1] == '|' => {
                index = skip_block_comment(chars, index, end)?;
            }
            '#' if index + 1 < end && chars[index + 1] == '\\' => {
                index = skip_char_literal(chars, index, end)?;
            }
            '#' if index + 1 < end && chars[index + 1] == '(' => {
                depth += 1;
                index += 2;
            }
            '#' if index + 3 < end
                && chars[index + 1] == 'u'
                && chars[index + 2] == '8'
                && chars[index + 3] == '(' =>
            {
                depth += 1;
                index += 4;
            }
            '(' | '[' => {
                depth += 1;
                index += 1;
            }
            ')' | ']' => {
                depth -= 1;
                index += 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => index += 1,
        }
    }
    None
}

/// Lex until `to`. Returns tokens, plus whether `to` ended inside a string or
/// a comment (unterminated at the cut point).
fn lex(text: &str, to: usize) -> (Vec<Token>, bool, bool) {
    let chars: Vec<char> = text.chars().collect();
    let end = to.min(chars.len());
    let mut tokens = Vec::new();
    let mut in_string = false;
    let mut in_comment = false;
    let mut index = 0usize;

    while index < end {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == ';' {
            let mut next = index + 1;
            while next < end && chars[next] != '\n' {
                next += 1;
            }
            if next >= end {
                in_comment = true;
            }
            index = next;
            continue;
        }
        if ch == '#' && index + 1 < end {
            match chars[index + 1] {
                '|' => match skip_block_comment(&chars, index, end) {
                    Some(next) => {
                        index = next;
                        continue;
                    }
                    None => {
                        in_comment = true;
                        break;
                    }
                },
                ';' => {
                    let next = skip_datum_forward(&chars, index + 2, end);
                    match next {
                        Some(next) => {
                            index = next;
                            continue;
                        }
                        None => break,
                    }
                }
                '\\' => {
                    let next = skip_char_literal(&chars, index, end).unwrap_or(end);
                    tokens.push(Token {
                        kind: TokenKind::Atom(chars[index..next].iter().collect()),
                        start: index,
                    });
                    index = next;
                    continue;
                }
                '(' => {
                    tokens.push(Token {
                        kind: TokenKind::Open,
                        start: index + 1,
                    });
                    index += 2;
                    continue;
                }
                'u' if index + 3 < end && chars[index + 2] == '8' && chars[index + 3] == '(' => {
                    tokens.push(Token {
                        kind: TokenKind::Open,
                        start: index + 3,
                    });
                    index += 4;
                    continue;
                }
                _ => {}
            }
        }
        if ch == '"' {
            match skip_string(&chars, index, end) {
                Some(next) => {
                    tokens.push(Token {
                        kind: TokenKind::Str,
                        start: index,
                    });
                    index = next;
                }
                None => {
                    in_string = true;
                    break;
                }
            }
            continue;
        }
        if is_open(ch) {
            tokens.push(Token {
                kind: TokenKind::Open,
                start: index,
            });
            index += 1;
            continue;
        }
        if is_close(ch) {
            tokens.push(Token {
                kind: TokenKind::Close,
                start: index,
            });
            index += 1;
            continue;
        }
        if ch == '\'' || ch == '`' || ch == ',' {
            let mut next = index + 1;
            if ch == ',' && next < end && chars[next] == '@' {
                next += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Prefix,
                start: index,
            });
            index = next;
            continue;
        }
        if ch == '|' {
            let mut next = index + 1;
            let mut closed = false;
            let mut escaped = false;
            while next < end {
                let current = chars[next];
                if escaped {
                    escaped = false;
                } else if current == '\\' {
                    escaped = true;
                } else if current == '|' {
                    closed = true;
                    next += 1;
                    break;
                }
                next += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Atom(chars[index..next].iter().collect()),
                start: index,
            });
            if !closed {
                break;
            }
            index = next;
            continue;
        }

        let start = index;
        while index < end && !is_boundary(chars[index]) {
            index += 1;
        }
        if index == start {
            // Defensive: always make progress on odd input.
            index += 1;
        }
        tokens.push(Token {
            kind: TokenKind::Atom(chars[start..index].iter().collect()),
            start,
        });
    }

    (tokens, in_string, in_comment)
}

fn complete(ctx: &mut Ctx, start: usize, atom: Option<&str>) {
    if ctx.head.is_none() && !ctx.head_is_list {
        match atom {
            Some(text) => ctx.head = Some(text.to_string()),
            // A list/string as the first element means this is a data list,
            // not a call: align following elements one column past the open.
            None => ctx.head_is_list = true,
        }
        return;
    }
    if ctx.first_arg.is_none() {
        ctx.first_arg = Some(start);
    }
    ctx.count += 1;
}

/// Parse from the start of `text` to char index `to`.
pub fn parse_partial(text: &str, to: usize) -> ParseState {
    let (tokens, in_string, in_comment) = lex(text, to);
    let mut stack: Vec<Ctx> = Vec::new();
    let mut unmatched_close = None;

    for token in tokens {
        match token.kind {
            TokenKind::Open => stack.push(Ctx {
                open: token.start,
                open_start: token.start,
                ..Ctx::default()
            }),
            TokenKind::Close => {
                if let Some(child) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        complete(parent, child.open_start, None);
                    }
                } else if unmatched_close.is_none() {
                    unmatched_close = Some(token.start);
                }
            }
            TokenKind::Atom(text) => {
                if let Some(ctx) = stack.last_mut() {
                    complete(ctx, token.start, Some(&text));
                }
            }
            TokenKind::Str => {
                if let Some(ctx) = stack.last_mut() {
                    complete(ctx, token.start, None);
                }
            }
            TokenKind::Prefix => {}
        }
    }

    let last = stack.last();
    ParseState {
        depth: stack.len() as i32,
        open: last.map(|ctx| ctx.open),
        in_string,
        in_comment,
        arg_index: last.map(|ctx| ctx.count).unwrap_or(0),
        first_arg: last.and_then(|ctx| ctx.first_arg),
        head: last.and_then(|ctx| ctx.head.clone()),
        head_is_list: last.map(|ctx| ctx.head_is_list).unwrap_or(false),
        unmatched_close,
    }
}

fn skip_ws_comments_forward(chars: &[char], mut index: usize, end: usize) -> Option<usize> {
    loop {
        while index < end && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= end {
            return None;
        }
        if chars[index] == ';' {
            while index < end && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if chars[index] == '#' && index + 1 < end && chars[index + 1] == '|' {
            index = skip_block_comment(chars, index, end)?;
            continue;
        }
        if chars[index] == '#' && index + 1 < end && chars[index + 1] == ';' {
            index = skip_datum_forward(chars, index + 2, end)?;
            continue;
        }
        return Some(index);
    }
}

/// Skip one complete datum starting at or after `index`.
fn skip_datum_forward(chars: &[char], mut index: usize, end: usize) -> Option<usize> {
    loop {
        index = skip_ws_comments_forward(chars, index, end)?;
        match chars[index] {
            '\'' | '`' => index += 1,
            ',' => {
                index += 1;
                if index < end && chars[index] == '@' {
                    index += 1;
                }
            }
            _ => break,
        }
    }

    match chars[index] {
        '(' | '[' => skip_balanced_forward(chars, index, end),
        ')' | ']' => Some(index + 1),
        '"' => skip_string(chars, index, end),
        '#' if index + 1 < end && chars[index + 1] == '\\' => skip_char_literal(chars, index, end),
        '#' if index + 1 < end && chars[index + 1] == '(' => {
            skip_balanced_forward(chars, index + 1, end)
        }
        '#' if index + 3 < end
            && chars[index + 1] == 'u'
            && chars[index + 2] == '8'
            && chars[index + 3] == '(' =>
        {
            skip_balanced_forward(chars, index + 3, end)
        }
        '#' if index + 1 < end && chars[index + 1] == '|' => {
            let next = skip_block_comment(chars, index, end)?;
            skip_datum_forward(chars, next, end)
        }
        _ => {
            let start = index;
            while index < end && !is_boundary(chars[index]) {
                index += 1;
            }
            if index == start {
                index += 1;
            }
            Some(index)
        }
    }
}

fn is_escaped(chars: &[char], index: usize) -> bool {
    let mut backslashes = 0usize;
    let mut cursor = index;
    while cursor > 0 && chars[cursor - 1] == '\\' {
        backslashes += 1;
        cursor -= 1;
    }
    backslashes % 2 == 1
}

fn string_start_backward(chars: &[char], quote: usize) -> Option<usize> {
    let mut index = quote;
    while index > 0 {
        index -= 1;
        if chars[index] == '"' && !is_escaped(chars, index) {
            return Some(index);
        }
    }
    None
}

/// Find the opening `#|` of the block comment ending at `end`.
///
/// `end` is the index just past a `|#` terminator; nested comments are
/// balanced backwards.
fn find_block_comment_start(chars: &[char], end: usize) -> Option<usize> {
    if end < 2 {
        return None;
    }
    let mut depth = 1usize;
    let mut index = end - 2;
    while index > 0 {
        index -= 1;
        if index + 1 < end && chars[index] == '|' && chars[index + 1] == '#' {
            depth += 1;
        } else if index + 1 < end && chars[index] == '#' && chars[index + 1] == '|' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn matching_open_backward(chars: &[char], close: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut index = close;
    while index > 0 {
        index -= 1;
        // A character literal such as `#\(` must not count as a delimiter.
        if index >= 2 && chars[index - 1] == '\\' && chars[index - 2] == '#' {
            index -= 2;
            continue;
        }
        match chars[index] {
            '"' => {
                index = string_start_backward(chars, index)?;
            }
            '|' if index + 1 < chars.len() && chars[index + 1] == '#' => {
                index = find_block_comment_start(chars, index + 2)?;
            }
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_ws_comments_backward(chars: &[char], mut index: usize) -> Option<usize> {
    loop {
        while index > 0 && chars[index - 1].is_whitespace() {
            index -= 1;
        }
        if index == 0 {
            return Some(0);
        }
        let line_start = {
            let mut cursor = index;
            while cursor > 0 && chars[cursor - 1] != '\n' {
                cursor -= 1;
            }
            cursor
        };
        let mut first = line_start;
        while first < index && chars[first].is_whitespace() {
            first += 1;
        }
        if first < index && chars[first] == ';' {
            index = line_start;
            continue;
        }
        if index >= 2 && chars[index - 2] == '|' && chars[index - 1] == '#' {
            index = find_block_comment_start(chars, index).unwrap_or(0);
            continue;
        }
        return Some(index);
    }
}

fn include_prefix_backward(chars: &[char], mut start: usize) -> usize {
    if start > 0 && chars[start - 1] == '@' && start > 1 && chars[start - 2] == ',' {
        start -= 2;
    } else if start > 0 && matches!(chars[start - 1], '\'' | '`' | ',') {
        start -= 1;
    }
    if start > 0 && chars[start - 1] == '#' && chars[start] == '(' {
        start -= 1;
    }
    start
}

fn skip_datum_backward(chars: &[char], pos: usize) -> Option<usize> {
    let index = skip_ws_comments_backward(chars, pos)?;
    if index == 0 {
        return None;
    }
    let last = chars[index - 1];
    if is_close(last) {
        // `#\)` and friends are character literals, not delimiters.
        if index >= 3 && chars[index - 2] == '\\' && chars[index - 3] == '#' {
            return Some(index - 3);
        }
        return matching_open_backward(chars, index - 1)
            .map(|start| include_prefix_backward(chars, start));
    }
    if is_open(last) && index >= 3 && chars[index - 2] == '\\' && chars[index - 3] == '#' {
        return Some(index - 3);
    }
    if last == '"' {
        return string_start_backward(chars, index - 1)
            .map(|start| include_prefix_backward(chars, start));
    }

    let mut start = index;
    while start > 0 && !is_boundary(chars[start - 1]) {
        start -= 1;
    }
    if start == index {
        return None;
    }
    Some(include_prefix_backward(chars, start))
}

/// Move over `count` sexps. Negative counts move backward.
pub fn scan_sexps(text: &str, from: usize, count: isize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let end = chars.len();
    let mut pos = from.min(end);
    if count >= 0 {
        for _ in 0..count {
            pos = skip_ws_comments_forward(&chars, pos, end)?;
            pos = skip_datum_forward(&chars, pos, end)?;
        }
    } else {
        for _ in 0..(-count) {
            pos = skip_ws_comments_backward(&chars, pos)?;
            pos = skip_datum_backward(&chars, pos)?;
        }
    }
    Some(pos)
}

/// Matching delimiter for `pos`, or `None`.
pub fn matching_paren(text: &str, pos: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    if pos >= chars.len() {
        return None;
    }
    let ch = chars[pos];
    if is_open(ch) {
        return skip_balanced_forward(&chars, pos, chars.len()).map(|end| end - 1);
    }
    if is_close(ch) {
        return matching_open_backward(&chars, pos);
    }
    if ch == '#' && pos + 1 < chars.len() && chars[pos + 1] == '(' {
        return skip_balanced_forward(&chars, pos + 1, chars.len()).map(|end| end - 1);
    }
    None
}

/// Bounds of the top-level form at `pos`. If `pos` is between forms, the next
/// form is returned; after the last form, the last one is returned.
pub fn defun_bounds(text: &str, pos: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let end = chars.len();
    let mut index = 0usize;
    let mut last = None;
    loop {
        let start = match skip_ws_comments_forward(&chars, index, end) {
            Some(start) if start < end => start,
            _ => break,
        };
        let stop = match skip_datum_forward(&chars, start, end) {
            Some(stop) => stop,
            None => break,
        };
        if pos <= stop {
            return Some((start, stop));
        }
        last = Some((start, stop));
        index = stop;
    }
    last
}

/// The datum immediately before `pos` (ignoring trailing whitespace and
/// comment-only lines), as a char range.
pub fn sexp_before(text: &str, pos: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let end = skip_ws_comments_backward(&chars, pos.min(chars.len()))?;
    if end == 0 {
        return None;
    }
    let start = skip_datum_backward(&chars, end)?;
    if start >= end {
        None
    } else {
        Some((start, end))
    }
}

/// `Err(position)` for the first unbalanced delimiter.
pub fn check_parens(text: &str) -> Result<(), usize> {
    let state = parse_partial(text, text.chars().count());
    if let Some(pos) = state.unmatched_close {
        return Err(pos);
    }
    if state.depth > 0 {
        if let Some(open) = state.open {
            return Err(open);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, needle: &str) -> usize {
        text.find(needle).unwrap()
    }

    #[test]
    fn parses_head_and_args() {
        let text = "(foo bar\n  baz)";
        let state = parse_partial(text, at(text, "baz"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.open, Some(0));
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(5));
        assert!(!state.in_string);
        assert!(!state.in_comment);
    }

    #[test]
    fn strings_and_comments_do_not_count() {
        let text = "(foo \")\" ; )\n  #| ) |# bar\n  baz)";
        let state = parse_partial(text, at(text, "baz"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 2);
        assert_eq!(state.first_arg, Some(5));
    }

    #[test]
    fn detects_open_string_and_comment() {
        let text = "(foo \"abc";
        let state = parse_partial(text, text.chars().count());
        assert!(state.in_string);
        assert!(!state.in_comment);

        let text = "(foo #| abc";
        let state = parse_partial(text, text.chars().count());
        assert!(state.in_comment);

        let text = "(foo ; abc";
        let state = parse_partial(text, text.chars().count());
        assert!(state.in_comment);
    }

    #[test]
    fn datum_comments_skip_the_next_form() {
        let text = "(foo #;(bar baz) qux)";
        let state = parse_partial(text, text.chars().count() - 1);
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(at(text, "qux")));
    }

    #[test]
    fn bracket_and_vector_delimiters() {
        let text = "(a [b c]\n d)";
        let state = parse_partial(text, text.chars().count() - 1);
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);

        let text = "(a #(1 2)\n b)";
        let state = parse_partial(text, text.chars().count() - 1);
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);
    }

    #[test]
    fn scans_forward_and_backward() {
        let text = "(a b) c";
        assert_eq!(scan_sexps(text, 0, 1), Some(5));
        assert_eq!(scan_sexps(text, 5, 1), Some(7));
        assert_eq!(scan_sexps(text, 7, -1), Some(6));
        assert_eq!(scan_sexps(text, 6, -1), Some(0));
        assert_eq!(scan_sexps("'foo", 0, 1), Some(4));
        assert_eq!(scan_sexps("'foo", 4, -1), Some(0));
    }

    #[test]
    fn matches_parens_through_strings() {
        let text = "(a \"(\" b)";
        assert_eq!(matching_paren(text, 0), Some(8));
        assert_eq!(matching_paren(text, 8), Some(0));
    }

    #[test]
    fn defun_bounds_around_point() {
        let text = "(define (a) 1)\n\n(define (b)\n  2)\n";
        let (start, end) = defun_bounds(text, at(text, "  2")).unwrap();
        assert_eq!(&text[start..end], "(define (b)\n  2)");
    }

    #[test]
    fn sexp_before_point() {
        let text = "(a b)   ";
        let (start, end) = sexp_before(text, text.len()).unwrap();
        assert_eq!(&text[start..end], "(a b)");
    }

    #[test]
    fn check_parens_reports_imbalance() {
        assert!(check_parens("(a (b) c)").is_ok());
        assert!(check_parens("(a (b)").is_err());
        assert!(check_parens("(a))").is_err());
    }
}
