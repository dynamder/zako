//! File and path primitives.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::parser::parser::{ParseError, Parser};
use steel::parser::tryfrom_visitor::{SyntaxObjectFromExprKind, TryFromExprKindForSteelVal};
use steel::primitives::ports::{
    eof, eof_objectp, peek_byte as port_peek_byte, read_char as port_read_char, would_block_objectp,
};
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;

use super::register::prim;
use super::{core_err, err, io_err, s, vector};
use crate::engine::MAX_EVAL_DEPTH;
use crate::runtime::Runtime;

fn absolute(path: &str, cwd: &Path) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%find-file", |rt| {
        move |path: String| -> Result<usize, SteelErr> {
            let path = absolute(&path, &rt.cwd);
            let id = rt.editor.lock().open_file(&path).map_err(core_err)?;
            Ok(key_to_u64(id) as usize)
        }
    });
    prim(engine, &rt, "%load-path-enter!", |rt| {
        move |path: String| -> String {
            let full = rt.resolve_load_path(&path);
            rt.push_load_path(full.clone());
            full.to_string_lossy().into_owned()
        }
    });
    prim(engine, &rt, "%load-path-leave!", |rt| {
        move || {
            rt.pop_load_path();
        }
    });
    prim(engine, &rt, "%expand-file-name", |rt| {
        move |path: String| -> String { absolute(&path, &rt.cwd).to_string_lossy().into_owned() }
    });
    prim(engine, &rt, "%getcwd", |rt| {
        move || -> String { rt.cwd.to_string_lossy().into_owned() }
    });
    prim(engine, &rt, "%workspace-root", |rt| {
        move || -> String {
            zako_platform::workspace_root(&rt.cwd)
                .to_string_lossy()
                .into_owned()
        }
    });
    engine.register_fn("%file-exists?", |path: String| -> bool {
        Path::new(&path).exists()
    });
    engine.register_fn("%read-file", |path: String| -> Result<String, SteelErr> {
        std::fs::read_to_string(&path).map_err(io_err)
    });
    engine.register_fn("%file-directory?", |path: String| -> bool {
        Path::new(&path).is_dir()
    });
    engine.register_fn(
        "%ensure-file-depth",
        |path: String| -> Result<bool, SteelErr> {
            crate::engine::ensure_file_depth(Path::new(&path)).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn(
        "%read-port-datum",
        |port: SteelVal| -> Result<SteelVal, SteelErr> { read_port_datum(port, false) },
    );
    engine.register_fn(
        "%read-port-syntax-object",
        |port: SteelVal| -> Result<SteelVal, SteelErr> { read_port_datum(port, true) },
    );
    engine.register_fn(
        "%make-directory",
        |path: String| -> Result<bool, SteelErr> {
            std::fs::create_dir_all(&path).map_err(io_err)?;
            Ok(true)
        },
    );
    prim(engine, &rt, "%read-directory", |rt| {
        move |path: String| -> Result<SteelVal, SteelErr> {
            let dir = if path.is_empty() {
                rt.cwd.clone()
            } else {
                absolute(&path, &rt.cwd)
            };
            let mut names: Vec<String> = Vec::new();
            let entries = std::fs::read_dir(&dir).map_err(io_err)?;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    names.push(format!("{name}/"));
                } else {
                    names.push(name);
                }
            }
            names.sort();
            Ok(vector(names.into_iter().map(s).collect()))
        }
    });
    engine.register_fn("%basename", |path: String| -> String {
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    engine.register_fn("%dirname", |path: String| -> String {
        Path::new(&path)
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    engine.register_fn("%current-time-ms", || -> usize {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as usize)
            .unwrap_or(0)
    });
}

fn port_read(port: &SteelVal) -> Result<Option<char>, SteelErr> {
    let SteelVal::PortV(port) = port else {
        return Err(err("read expects an input port"));
    };
    let value = port_read_char(port)?;
    if would_block_objectp(&value) {
        return Err(err("input port would block"));
    }
    if eof_objectp(&value) {
        return Ok(None);
    }
    match value {
        SteelVal::CharV(ch) => Ok(Some(ch)),
        _ => Err(err("read expects an input port")),
    }
}

fn is_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '(' | ')' | '[' | ']' | '{' | '}' | '"' | ';' | '\'' | '`' | ','
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    List,
    Prefix,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    Normal,
    Atom,
    String { escaped: bool },
    LineComment,
    BlockComment { depth: usize },
    EscapedIdent { escaped: bool },
}

struct DatumScan {
    text: String,
    stack: Vec<Frame>,
    mode: ScanMode,
    seen_datum: bool,
    started: bool,
    max_depth: usize,
    pushed: Option<char>,
}

impl Default for DatumScan {
    fn default() -> Self {
        Self {
            text: String::new(),
            stack: Vec::new(),
            mode: ScanMode::Normal,
            seen_datum: false,
            started: false,
            max_depth: 0,
            pushed: None,
        }
    }
}

impl DatumScan {
    fn peek(&mut self, port: &SteelVal) -> Result<Option<char>, SteelErr> {
        if let Some(ch) = self.pushed {
            return Ok(Some(ch));
        }
        let SteelVal::PortV(inner) = port else {
            return Err(err("read expects an input port"));
        };
        let byte = port_peek_byte(inner)?;
        if would_block_objectp(&byte) {
            return Err(err("input port would block"));
        }
        if eof_objectp(&byte) {
            return Ok(None);
        }
        if let SteelVal::IntV(byte) = byte
            && (0..128).contains(&byte)
        {
            return Ok(Some(byte as u8 as char));
        }
        let Some(ch) = port_read(port)? else {
            return Ok(None);
        };
        self.pushed = Some(ch);
        Ok(Some(ch))
    }

    fn take(&mut self, port: &SteelVal) -> Result<Option<char>, SteelErr> {
        let next = if let Some(ch) = self.pushed.take() {
            Some(ch)
        } else {
            port_read(port)?
        };
        if let Some(ch) = next {
            self.text.push(ch);
        }
        Ok(next)
    }

    fn push_frame(&mut self, frame: Frame) {
        self.stack.push(frame);
        self.max_depth = self.max_depth.max(self.stack.len());
    }

    fn finish_datum(&mut self) {
        while matches!(self.stack.last(), Some(Frame::Prefix)) {
            self.stack.pop();
        }
        if self.stack.is_empty() {
            self.seen_datum = true;
        }
    }

    fn check_depth(&self) -> Result<(), SteelErr> {
        if self.max_depth > MAX_EVAL_DEPTH {
            return Err(err(format!(
                "source nests {} levels deep; the editor accepts at most {MAX_EVAL_DEPTH}",
                self.max_depth
            )));
        }
        Ok(())
    }

    fn consume_hash(&mut self, port: &SteelVal) -> Result<(), SteelErr> {
        match self.peek(port)? {
            Some('|') => {
                self.take(port)?;
                self.mode = ScanMode::BlockComment { depth: 1 };
            }
            Some(';') => {
                self.take(port)?;
                self.started = true;
                self.push_frame(Frame::Prefix);
            }
            Some('\'') => {
                self.take(port)?;
                self.started = true;
                self.push_frame(Frame::Prefix);
            }
            Some('`') => {
                self.take(port)?;
                self.started = true;
                self.push_frame(Frame::Prefix);
            }
            Some(',') => {
                self.take(port)?;
                if self.peek(port)? == Some('@') {
                    self.take(port)?;
                }
                self.started = true;
                self.push_frame(Frame::Prefix);
            }
            Some('(') => {
                self.take(port)?;
                self.started = true;
                self.push_frame(Frame::List);
            }
            Some('\\') => {
                self.take(port)?;
                self.started = true;
                let _ = self.take(port)?;
                self.mode = ScanMode::Atom;
            }
            Some('u') | Some('U') => {
                self.take(port)?;
                let mut vector = false;
                if self.peek(port)? == Some('8') {
                    self.take(port)?;
                    if self.peek(port)? == Some('(') {
                        self.take(port)?;
                        self.push_frame(Frame::List);
                        vector = true;
                    }
                }
                if vector {
                    self.started = true;
                } else {
                    self.started = true;
                    self.mode = ScanMode::Atom;
                }
            }
            _ => {
                self.started = true;
                self.mode = ScanMode::Atom;
            }
        }
        Ok(())
    }

    fn step(&mut self, ch: char, port: &SteelVal) -> Result<(), SteelErr> {
        match self.mode {
            ScanMode::Normal => match ch {
                c if c.is_whitespace() => {
                    self.take(port)?;
                }
                ';' => {
                    self.take(port)?;
                    self.mode = ScanMode::LineComment;
                }
                '"' => {
                    self.take(port)?;
                    self.started = true;
                    self.mode = ScanMode::String { escaped: false };
                }
                '(' | '[' | '{' => {
                    self.take(port)?;
                    self.started = true;
                    self.push_frame(Frame::List);
                }
                ')' | ']' | '}' => {
                    self.take(port)?;
                    self.started = true;
                    if matches!(self.stack.last(), Some(Frame::List)) {
                        self.stack.pop();
                    }
                    self.finish_datum();
                }
                '\'' | '`' => {
                    self.take(port)?;
                    self.started = true;
                    self.push_frame(Frame::Prefix);
                }
                ',' => {
                    self.take(port)?;
                    if self.peek(port)? == Some('@') {
                        self.take(port)?;
                    }
                    self.started = true;
                    self.push_frame(Frame::Prefix);
                }
                '#' => {
                    self.take(port)?;
                    self.consume_hash(port)?;
                }
                '|' => {
                    self.take(port)?;
                    self.started = true;
                    self.mode = ScanMode::EscapedIdent { escaped: false };
                }
                _ => {
                    self.take(port)?;
                    self.started = true;
                    self.mode = ScanMode::Atom;
                }
            },
            ScanMode::Atom => {
                if is_delimiter(ch) {
                    self.mode = ScanMode::Normal;
                    self.finish_datum();
                } else if ch == '\\' {
                    self.take(port)?;
                    let _ = self.take(port)?;
                } else {
                    self.take(port)?;
                }
            }
            ScanMode::String { escaped } => {
                self.take(port)?;
                if escaped {
                    self.mode = ScanMode::String { escaped: false };
                } else if ch == '\\' {
                    self.mode = ScanMode::String { escaped: true };
                } else if ch == '"' {
                    self.mode = ScanMode::Normal;
                    self.finish_datum();
                }
            }
            ScanMode::LineComment => {
                self.take(port)?;
                if ch == '\n' {
                    self.mode = ScanMode::Normal;
                }
            }
            ScanMode::BlockComment { depth } => {
                if ch == '|' {
                    self.take(port)?;
                    if self.peek(port)? == Some('#') {
                        self.take(port)?;
                        if depth == 1 {
                            self.mode = ScanMode::Normal;
                        } else {
                            self.mode = ScanMode::BlockComment { depth: depth - 1 };
                        }
                    }
                } else if ch == '#' {
                    self.take(port)?;
                    if self.peek(port)? == Some('|') {
                        self.take(port)?;
                        self.mode = ScanMode::BlockComment { depth: depth + 1 };
                    }
                } else {
                    self.take(port)?;
                }
            }
            ScanMode::EscapedIdent { escaped } => {
                self.take(port)?;
                if escaped {
                    self.mode = ScanMode::EscapedIdent { escaped: false };
                } else if ch == '\\' {
                    self.mode = ScanMode::EscapedIdent { escaped: true };
                } else if ch == '|' {
                    self.mode = ScanMode::Normal;
                    self.finish_datum();
                }
            }
        }
        Ok(())
    }

    fn finish_eof(&mut self) -> Result<Option<String>, SteelErr> {
        self.check_depth()?;
        if !self.started
            && self.stack.is_empty()
            && matches!(
                self.mode,
                ScanMode::Normal | ScanMode::LineComment | ScanMode::BlockComment { .. }
            )
        {
            return Ok(None);
        }
        if self.mode == ScanMode::Atom {
            self.mode = ScanMode::Normal;
            self.finish_datum();
        }
        match parse_one(&self.text) {
            Ok(Some(())) => Ok(Some(self.text.clone())),
            Ok(None) => Ok(None),
            Err(error) => Err(err(format!("read: {error}"))),
        }
    }
}

fn parse_one(text: &str) -> std::result::Result<Option<()>, ParseError> {
    let mut parser = Parser::new_flat(text, None);
    match parser.next() {
        Some(Ok(_)) => Ok(Some(())),
        Some(Err(error)) => Err(error),
        None => Ok(None),
    }
}

fn scan_datum_text(port: &SteelVal) -> Result<Option<String>, SteelErr> {
    let mut scan = DatumScan::default();
    loop {
        if scan.mode == ScanMode::Normal && scan.stack.is_empty() && scan.seen_datum {
            scan.check_depth()?;
            match parse_one(&scan.text) {
                Ok(Some(())) => return Ok(Some(scan.text)),
                Ok(None) => scan.seen_datum = false,
                Err(ParseError::UnexpectedEOF(..)) => scan.seen_datum = false,
                Err(error) => return Err(err(format!("read: {error}"))),
            }
        }
        let Some(ch) = scan.peek(port)? else {
            return scan.finish_eof();
        };
        scan.step(ch, port)?;
    }
}

fn read_port_datum(port: SteelVal, syntax_object: bool) -> Result<SteelVal, SteelErr> {
    let Some(text) = scan_datum_text(&port)? else {
        return Ok(eof());
    };
    let mut parser = Parser::new_flat(&text, None);
    let Some(expr) = parser.next() else {
        return Ok(eof());
    };
    let expr = expr.map_err(|error| err(format!("read: {error}")))?;
    if syntax_object {
        SyntaxObjectFromExprKind::try_from_expr_kind(expr)
            .map_err(|error| err(format!("read: {error}")))
    } else {
        TryFromExprKindForSteelVal::try_from_expr_kind_quoted(expr)
            .map_err(|error| err(format!("read: {error}")))
    }
}
