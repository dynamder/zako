# zako

[![CI](https://github.com/dynamder/zako/actions/workflows/ci.yml/badge.svg)](https://github.com/dynamder/zako/actions/workflows/ci.yml)

**English** | [简体中文](README.zh-CN.md)

A terminal editor with a Rust core and a Steel Scheme userspace. It borrows Emacs's
buffer / window / mode / keymap vocabulary, but not its Elisp semantics.

## Why zako

Emacs on Windows is a long tail of small, strange environment problems, and some
packages are noticeably slow there. But Emacs's customization model and
workflow let you quickly play with and hack the editor to test what you want.
Evolving the editor while it runs is exactly the way we want to work.

Also sometimes Emacs has some unintuitive behavior and hard to understand by a beginner.

You might think why not neovim? Well it's pleasant to use it, but for customization the feedback is just not so quick.

So zako is here and try to be an Emacs Style, beginner friendly, easy and delight to hack around alternative.
It is basically a Steel Scheme Interpreter with specific extension in text edit domain.

Zako will mainly target Windows and Linux, and try my best to make macos work(I don't have an macos device, anyway).

## Status

zako is an early prototype. Milestones M0–M3 are complete, M5 is partially done, and the
M6 work (tree-sitter highlighting, LSP client, on-disk Scheme core) has landed, though
L4/L5 are incomplete (imenu, completion). M4 is partially done: literal and regexp
`isearch` (`C-s`/`C-r`, `C-M-s`/`C-M-r`) and `query-replace` (`M-%`, `C-M-%`) work;
the kill ring keeps several entries, merges consecutive kills, and supports
`M-y` (`yank-pop`). A single-session daemon with remote TUI/CLI clients is
experimental but already usable.

What works today: open, edit, and save files; incremental literal and regexp search
with smart-case, wrapping, and failure/invalid-pattern highlighting; interactive
literal/regexp replacement with Emacs-style case preservation and undo groups;
`scm-mode` with indentation, electric pairs,
comments, sexp/defun navigation, and evaluation; user commands via `define-command`,
`M-x`, `C-x C-e`, and `load-file`; tree-sitter highlighting; LSP diagnostics,
go-to-definition (`M-.`), and hover. Real LSP features require
`steel-language-server` to be installed.

## Quickstart

You need Rust 1.85+ and a modern terminal (Windows Terminal, WezTerm, or Alacritty).

```powershell
# Build. On Windows the first build may compile tree-sitter with clang-cl;
# xtask locates it automatically.
cargo xtask build --release

# Open the TUI
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# Headless CLI attached to a local session (TUI and CLI share one session model)
target\release\zako.exe --cli
target\release\zako.exe --cli path\to\file.scm
# :frame, :version, :eval (+ 1 2), :quit; a bare line is eval

# Share one session between an editor and CLI clients (experimental).
# The daemon owns the only Editor/Engine; clients attach over a local socket/pipe.
# Start the daemon in one terminal, then attach from others:
target\release\zako.exe --daemon
target\release\zako.exe --connect            # TUI attached to the daemon
target\release\zako.exe --cli --connect      # CLI attached to the daemon
target\release\zako.exe --eval "(zako-state)" --connect
# Set ZAKO_ENDPOINT to override the endpoint (e.g. tcp://127.0.0.1:47831)

# One-shot observation for scripts and AI
target\release\zako.exe --eval "(zako-state)"
target\release\zako.exe --query version
target\release\zako.exe --size 120x40 --query frame
target\release\zako.exe --eval "(+ 1 2)"

# Terminal recovery check: panic inside the alternate screen; the shell must survive
target\release\zako.exe --panic

# Headless runs
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --load lisp\tests\collab\harness.scm --load lisp\tests\collab\typing.scm
target\release\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi

# Full check: rustfmt, clippy, Rust/Scheme tests, LSP end-to-end
cargo xtask ci
```

Add `--offline` to any xtask command when building without network access.

> A plain `cargo build` may still need
> `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"` on the first Windows build;
> `cargo xtask build` sets it for you.

## Features

- **Editing** — rope-backed buffers, grapheme-cluster cursor movement and deletion,
  undo, markers/overlays, UTF-8/UTF-16/GBK detection with CRLF/BOM preserved.
- **Search** — incremental literal and regexp isearch (`C-s` / `C-r`,
  `C-M-s` / `C-M-r`) with smart-case, wrapping, failure/invalid-pattern feedback, and
  visible matches highlighted (the active match brighter, the rest in gray);
  Scheme owns the interaction and colors, Rust only finds matches and reports the
  current viewport.
- **Replace** — `query-replace` / `query-replace-regexp` (`M-%` / `C-M-%`) with
  Emacs-style per-match keys, literal case preservation, `\&`/`\N` expansion, and
  per-replacement undo groups.
- **Windows** — splits, minibuffer, mode line, major/minor modes, hooks, and
  buffer-local variables implemented in Scheme.
- **Scheme runtime** — a command loop driven by an editable Scheme core; commands,
  keymaps, and modes live in `lisp/core`, not in Rust.
- **scm-mode** — indentation, electric pairs, comment toggle, sexp/defun navigation,
  `eval-region` / `eval-defun` / `eval-buffer`, `check-parens`, paren matching.
- **Languages** — tree-sitter highlighting for Scheme today, with generic indentation
  and structural navigation.
- **LSP** — stdio JSON-RPC client with diagnostics, go-to-definition, and hover.
- **Terminal** — crossterm backend with a strict cleanup and panic path (alternate
  screen, paste, focus, resize), tuned for Windows terminals.
- **Observability** — `--eval "(zako-state)"` exposes buffers, windows, tasks, echo and
  LSP status from the same session the TUI renders; `--query` handles frame/version.
- **Collaboration** — an optional single-session daemon with a local socket/pipe
  transport; one TUI plus any number of eval-only CLI clients share the editor, and
  each client gets a private context buffer.
- **Headless** — `--cli` REPL, `--batch`, colored frame dumps, and command-level
  Scheme tests that assert buffers, windows, faces and cursors, without key simulation.

## Configuration

The Scheme core is not embedded in the binary. At startup zako searches for
`lisp/core` in this order: `ZAKO_CORE_DIR`, the current directory, then the
executable's directory and its ancestors. `init.scm` is the composition root, and
every file `require`s/`provide`s its own modules. Editing `lisp/core/*.scm` needs
only a restart. When distributing zako, ship `lisp/` next to the binary.

User configuration lives in the platform config directory:

- Windows: `%APPDATA%\zako\init.scm`
- elsewhere: `$XDG_CONFIG_HOME/zako/init.scm` or `~/.config/zako/init.scm`

## Keybindings

Common bindings; the full set lives in `lisp/core/init.scm` and `lisp/core/scm.scm`.

| Key | Command |
|---|---|
| `C-s` / `C-r` | incremental search forward / backward (`Enter` accept, `C-g` cancel) |
| `C-M-s` / `C-M-r` | incremental regexp search forward / backward (fallback: `M-x isearch-forward-regexp`) |
| `M-%` / `C-M-%` | query-replace literal / regexp (`y`/`n`/`!`/`.`/`q`, fallback: `M-x query-replace`) |
| `C-x C-f` / `C-x C-s` / `C-x C-w` | open / save / save as |
| `C-x C-c` | save and exit (`F10`, `Ctrl-Q` as fallback) |
| `C-x b` / `C-x k` | switch / kill buffer |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | split / select / delete window |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | move by grapheme |
| `C-v` / `M-v` / `M-<` / `M->` | page / buffer start or end |
| `C-d` / `Backspace` (`C-h`) / `C-k` | delete / kill to end of line |
| `M-d` | kill to end of the next word |
| `M-Backspace` | kill back to the start of the previous word |
| `C-@` `C-w` `M-w` `C-M-w` `C-y` `M-y` | mark / kill / copy / append-next-kill / yank / yank-pop |
| `C-x u` | undo |
| `M-x` | run command (prefix completion) |
| `C-x C-e` | eval-last-sexp |
| `M-.` | go to definition (start LSP with `M-x lsp-start` first) |
| `C-j` | scm-mode: newline and indent |
| `M-;` | scm-mode: toggle comment |
| `C-M-f/b` `C-M-k` | scm-mode: forward/backward sexp, kill sexp |
| `C-M-n` / `C-M-p` / `C-M-u` | forward / backward / up syntax node |
| `C-M-a/e` `C-M-h` | scm-mode: defun start/end, mark defun |
| `C-M-x` / `C-c C-e` | scm-mode: eval-defun |
| `C-c C-r` / `C-c C-b` | scm-mode: eval-region / eval-buffer |
| `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | scm-mode: load file / check parens / match paren / indent region |
| `C-c C-h` / `C-c C-d` | scm-mode: LSP hover / diagnostic count |
| `C-g` | cancel prefix / interrupt |

## Development

`xtask` is the build and CI driver. Its entry point is
[`xtask/src/main.rs`](xtask/src/main.rs); run `cargo xtask --help` for all commands.

| Command | Purpose |
|---|---|
| `cargo xtask build [--release]` | build the `zako` binary |
| `cargo xtask run [--release] [-- args]` | run the editor; editor args go after `--` |
| `cargo xtask test [--release]` | `cargo test --workspace` |
| `cargo xtask smoke` | headless end-to-end test (`zako` integration tests) |
| `cargo xtask lsp-smoke` | diagnostics/definition/hover against a fake LSP server |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `test` + `lsp-smoke` |
| `cargo xtask dist` | build a release archive under `dist/` |
| `cargo xtask version` | print the workspace version |
| `cargo xtask fmt` | format the whole workspace |
| `cargo xtask doctor` | toolchain, clang-cl, Python, core directory, running instances |

CI runs `cargo xtask ci --locked` on Windows and Linux for every push to `main`
and every pull request. Pushing a `v<version>` tag reruns the same checks, then
builds `cargo xtask dist` on Windows and Linux and publishes the archives plus
`SHA256SUMS` to GitHub Releases. The tag must match the workspace version. Each
archive holds the binary, `lisp/`, the README, and the license.

`cargo xtask test` covers Rust unit tests, Scheme assertions run through `--batch`, and
the editor regressions in `lisp/tests/collab/*.scm`, which call commands directly and
assert buffer/point/cursor/window/face state or a whole-frame snapshot. Tests never
simulate key presses; keymap bindings are checked with `lookup-key-exact`. The rules
live in [`docs/testing.md`](docs/testing.md). Inspect colors with `--dump-frame=ansi`.
The fake LSP server scenario runs separately via `cargo xtask lsp-smoke` so that
ordinary tests do not depend on Python.

## Project layout

```
crates/zako-core      rope buffer, grapheme, undo, markers, encoding, window/frame
crates/zako-lang      tree-sitter grammar, parsing, highlighting, indent, navigation
crates/zako-lisp      Steel facade, native primitives, owner-thread runtime, extension host
crates/zako-lsp-host  LSP extension: session, document sync, diagnostics
crates/zako-lsp       LSP stdio transport, JSON-RPC, request correlation
crates/zako-render    FrameDisplay snapshots and builder
crates/zako-protocol  client/server messages, queries and the Client trait
crates/zako-tui       crossterm terminal guard, key normalization, drawing
crates/zako-platform  STEEL_HOME, config dirs, daemon endpoint
crates/zako           CLI entry point
crates/zako-spike     historical Steel/TUI spikes, kept as terminal regressions
xtask                 build/test/CI driver
lisp/core             Scheme userspace (command loop, keymap, minibuffer, windows, scm-mode, faces, LSP)
lisp/tests            Scheme assertion scripts, fixtures, fake LSP server
```

## Documentation

- [Design](docs/design.md)
- [Architecture and boundaries](docs/architecture.md)
- [Implementation notes](docs/impl.md)
- [Collaboration and the session daemon](docs/collaboration.md)
- [scm-mode](docs/scheme-mode.md)
- [Language architecture and design principles](docs/language-architecture.md)
- [Language support and LSP (M6 implementation record)](docs/language.md)
- [Manual acceptance checklist](docs/acceptance.md)
- [Testing](docs/testing.md)

The design and implementation notes are currently written in Chinese.

## License

MIT — see [`LICENSE`](LICENSE).
