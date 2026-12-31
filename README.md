# zako

[![CI](https://github.com/dynamder/zako/actions/workflows/ci.yml/badge.svg)](https://github.com/dynamder/zako/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/dynamder/zako.svg)](LICENSE)

**English** | [简体中文](README.zh-CN.md)

zako is a terminal text editor built around a Rust core and a Steel Scheme userspace.
It adopts Emacs concepts such as buffers, windows, modes, and keymaps, while using its
own Scheme extension model rather than aiming for Emacs Lisp compatibility.

## Motivation

Emacs shows how an editor can be extended and reshaped while it is running, but its
Windows experience has a long tail of environment and package-performance issues.
Neovim offers an excellent editing experience, though its customization feedback loop is
less immediate. zako aims to provide an Emacs-style editor that is approachable for
newcomers, quick to customize, and comfortable to use on Windows and Linux.

Architecturally, zako is a Steel Scheme interpreter with editor-specific primitives.
Rust implements buffers, text layout, rendering, file I/O, and platform integration.
The command loop, keymaps, modes, minibuffer, windows, and most user-facing behavior
are implemented in Scheme under `lisp/core` and can be modified directly.

## Status

zako is at version 0.3.0 and is under active development. Windows and Linux are
supported and tested in CI; macOS is currently untested.

The following functionality is usable today:

- Rope-backed editing with grapheme-cluster cursor movement and deletion, undo, redo,
  markers and overlays, region highlighting, and UTF-8/UTF-16/GBK file handling that
  preserves BOMs and line endings.
- Literal and regexp isearch, query-replace, a multi-entry kill ring, `scm-mode`,
  tree-sitter highlighting and indentation, folding, editable virtual content, LSP
  diagnostics, go-to-definition, hover, workspace edits, the `M-g i` imenu outline, and
  a dired-like directory editor (`dish`, `C-x d`).
- Headless CLI, batch, eval, and query modes, plus an experimental single-session daemon
  shared by a TUI and eval-only CLI clients.

Not yet implemented: registers, rectangle operations, multiple frames,
soft wrap, and mouse-driven editing. LSP servers (by default `steel-language-server`)
start automatically for matching files when `auto_start` is enabled; document
diagnostics are sent after 250 ms of edit inactivity.

## Installation

### Prebuilt releases

Download the archive for your platform from the
[releases page](https://github.com/dynamder/zako/releases). Each archive extracts to a
top-level directory named `zako-v<version>-<target>` containing the binary, `lisp/`,
`docs/`, both READMEs, and `LICENSE`.

Windows (PowerShell):

```powershell
Expand-Archive zako-v0.3.0-x86_64-pc-windows-msvc.zip -DestinationPath .
.\zako-v0.3.0-x86_64-pc-windows-msvc\zako.exe
```

Linux:

```sh
tar -xzf zako-v0.3.0-x86_64-unknown-linux-gnu.tar.gz
./zako-v0.3.0-x86_64-unknown-linux-gnu/zako
```

Keep `lisp/` next to the binary; the core is located relative to the executable, so the
archive does not need Rust or the source tree. If the core lives elsewhere, set
`ZAKO_CORE_DIR` to the directory containing `init.scm`, or pass `--core DIR`. The Windows
binary links the C runtime statically and does not require the Microsoft Visual C++
Redistributable.

### Installing with xtask

From a source checkout, `cargo xtask install` builds the release binary and installs the
bundle under the platform data directory:

- Windows: `%LOCALAPPDATA%\zako\app`
- Unix: `$XDG_DATA_HOME/zako/app` or `~/.local/share/zako/app`

It also writes command shims to `~/.local/bin` (`zako.cmd` and `zako` on Windows, `zako`
on Unix). Add that directory to `PATH` if it is not already present.

## Quick start

Building from source requires Rust 1.90 or newer and a modern terminal (for example
Windows Terminal, WezTerm, or Alacritty). The commands below use PowerShell on Windows;
on Linux, replace `target\release\zako.exe` with `target/release/zako`.

```powershell
# Build. On Windows the first build may compile tree-sitter with clang-cl;
# xtask locates it automatically.
cargo xtask build --release

# Open the TUI
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# Headless CLI over a local session (TUI and CLI share one session model)
target\release\zako.exe --cli
target\release\zako.exe --cli path\to\file.scm
# :frame, :version, :eval (+ 1 2), :quit; a bare line is evaluated

# Share one session between a TUI, CLI clients, and one-shot commands (experimental).
# The daemon owns the single Editor/Engine; clients attach over a local socket or named
# pipe. Start the daemon in one terminal, then attach from others:
target\release\zako.exe --daemon
target\release\zako.exe --connect            # TUI attached to the daemon
target\release\zako.exe --cli --connect      # CLI attached to the daemon
target\release\zako.exe --eval "(zako-state)" --connect
# The daemon and TUI must be the same version; restart the daemon after upgrading
# Set ZAKO_ENDPOINT to override the endpoint (for example tcp://127.0.0.1:47831)

# One-shot observation and evaluation for scripts and tooling
target\release\zako.exe --eval "(zako-state)"
target\release\zako.exe --query version              # the application version
target\release\zako.exe --query snapshot-version     # the commit counter
target\release\zako.exe --size 120x40 --query frame
target\release\zako.exe --query frame --json         # compact JSON frame
target\release\zako.exe --eval "(+ 1 2)"

# Terminal recovery check: panic inside the alternate screen; the shell must survive
target\release\zako.exe --panic

# Headless runs
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --load lisp\tests\harness.scm --load lisp\tests\input\typing.scm
target\release\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi

# Full check: rustfmt, clippy, docs freshness, Rust/Scheme tests, LSP end-to-end
cargo xtask ci
```

Add `--offline` to any xtask command when building without network access.

> A plain `cargo build` may still need
> `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"` on the first Windows build;
> `cargo xtask build` sets it for you.

## Features

- **Editing** — rope-backed buffers, grapheme-cluster cursor movement and deletion,
  undo/redo, markers and overlays, a highlighted region with its size in the mode line,
  and UTF-8/UTF-16/GBK detection with CRLF/BOM preservation. Saves use a same-directory
  temporary file where possible and preserve symlinks, hard links, file permissions, and
  Windows ACLs.
- **Virtual content and folding** — editable display-only spans that can be entered,
  edited, searched, and explicitly realized into source (`C-c v ...`), plus
  source-preserving folds created over them (`C-c C-f`).
- **Search** — incremental literal and regexp isearch (`C-s` / `C-r`, `C-M-s` / `C-M-r`)
  with smart-case, wrapping, failure/invalid-pattern feedback, and visible matches
  highlighted (the active match brighter, the rest in gray). Scheme owns the interaction
  and colors; Rust only finds matches and reports the current viewport.
- **Replace** — `query-replace` / `query-replace-regexp` (`M-%` / `C-M-%`) with
  Emacs-style per-match keys, literal case preservation, `\&`/`\N` expansion, and
  one undo group per replacement session.
- **Dish** — a dired-like directory editor (`C-x d`, also used by `find-file` on a
  directory) with file metadata, marks and deletion flags, batch copy/rename/delete,
  directory creation, sorting, refresh, and a navigation/return stack.
- **Windows and modes** — splits, a general completion framework (providers,
  prefix/substring filtering, common prefix, selection cycling, accept/cancel,
  history, and a swappable candidate-list carrier) used by commands, buffers, file
  paths, text objects, manual entries and LSP; the candidate list renders below the
  prompt inside the minibuffer window with a `cur/total` counter, two columns, a
  17-row default candidate limit, long-input wrapping, and a configurable position
  (`below-prompt` by default, `above-minibuffer`, `at-point`, or a custom rect
  function that uses a floating window), plus mode line, major/minor modes, hooks,
  and buffer-local variables implemented in Scheme.
- **Scheme runtime** — a command loop driven by an editable Scheme core; commands,
  keymaps, and modes live in `lisp/core`, not in Rust. The extension host supports
  native extensions registered at startup, such as the bundled LSP extension.
- **scm-mode** — indentation, electric pairs and electric indent, comment toggling,
  sexp/defun/text-object/symbol navigation, `eval-region` / `eval-defun` / `eval-buffer`,
  `check-parens`, paren matching, folding, and LSP hover/diagnostic commands.
- **Languages** — language profiles are registered from Scheme with tree-sitter grammars,
  queries, capture-to-face mappings, and LSP server lists. Scheme is bundled with
  highlighting, indentation, folding, structural navigation, and text objects; other
  languages can be added by loading a tree-sitter grammar library.
- **LSP** — stdio JSON-RPC client with diagnostics, go-to-definition, hover, workspace
  edits, document symbols (`M-g i` imenu outline), and folding ranges, with
  crashed-server reporting.
- **Terminal** — crossterm backend with a strict cleanup and panic path (alternate
  screen, bracketed paste, focus and resize events), tuned for Windows terminals.
  Mouse capture is left disabled so terminal-native selection keeps working.
- **Observability** — `--eval "(zako-state)"` exposes buffers, windows, tasks, echo and
  LSP status from the same session the TUI renders; `--query` supports `version`,
  `snapshot-version`, `frame`, and buffer text.
- **Collaboration** — an experimental single-session daemon with a local socket/named
  pipe (or `tcp://`) transport; one TUI plus any number of eval-only CLI clients share
  the editor, and each client gets a private context buffer.
- **Headless** — `--cli` REPL, `--batch`, `--load`, colored frame dumps, and
  command-level Scheme tests that assert buffers, windows, faces and cursors without key
  simulation.
- **Documentation** — built-in docs (`C-c h i`) include two paginated, hands-on
  tutorials: a beginner editor tutorial (`C-c h t`) and a Steel Scheme tutorial
  (`C-c h s`), plus a quick-reference manual (primitives, commands, Scheme APIs,
  feature guides), `describe-command`, `describe-key`, `apropos` and key-binding help.
  The docs are generated from `docs/*.md` and shipped in `lisp/doc`.

## Configuration

The Scheme core is not embedded in the binary. At startup zako resolves the core
directory in this order: `--core DIR`, `ZAKO_CORE_DIR`, `lisp/core` under the current
directory, then `lisp/core` beside the executable and its ancestors. `init.scm` is the
composition root, and every file `require`s/`provide`s its own modules. Editing
`lisp/core/*.scm` needs only a restart. When distributing zako, ship `lisp/` next to the
binary.

The built-in docs live in `lisp/doc`. Edit `docs/*.md`, then run `cargo xtask docs`;
`cargo xtask docs --check` verifies the generated files are current.

User configuration is loaded from the platform config directory after the core:

- Windows: `%APPDATA%\zako\init.scm`
- Unix: `$XDG_CONFIG_HOME/zako/init.scm` or `~/.config/zako/init.scm`

A missing init file is ignored; an error while loading it is reported in the echo area.
Headless modes accept `--init FILE` to load a different init file.

Launching without a file argument opens the read-only `*Welcome*` page, which points to
the manual, tutorials and help keys. Add `(set-welcome-page-enabled! #f)` to your init
file to start in `*scratch*` instead. Language servers auto-start by default; add
`(set-box! *lsp-auto-start* #f)` to disable that.

Files above 128 MB are refused when opening, with the size and the limit in the error.
`ZAKO_MAX_FILE_MB` overrides the limit; `0` removes it.

Environment variables:

| Variable | Effect |
|---|---|
| `ZAKO_CORE_DIR` | Directory containing the Scheme core (`init.scm`); `--core` takes precedence. |
| `ZAKO_MAX_FILE_MB` | Maximum file size in MiB when opening files; default 128, `0` disables the limit. |
| `ZAKO_ENDPOINT` | Daemon endpoint; supports `tcp://host:port` in addition to the default local socket or named pipe. |
| `STEEL_HOME` / `ZAKO_STEEL_HOME` | Steel package directory; defaults to `<data dir>/steel`. |
| `ZAKO_LSP_COMMAND` / `ZAKO_LSP_ARGS` | Fallback language server command and whitespace-separated arguments when a language profile has no server list. |

## Key bindings

Common bindings. Global keys live in `lisp/core/init.scm`; each feature keeps its own map
(`isearch.scm`, `query-replace.scm`, `minibuffer.scm`, `doc.scm`, `dish.scm`, and
scm-mode in `scm.scm`), so edit the file that owns the binding.

| Key | Command |
|---|---|
| `C-s` / `C-r` | incremental search forward / backward (`Enter` accept, `C-g` cancel) |
| `C-M-s` / `C-M-r` | incremental regexp search forward / backward (fallback: `M-x isearch-forward-regexp`) |
| `M-%` / `C-M-%` | query-replace literal / regexp (`y`/`n`/`!`/`.`/`q`, fallback: `M-x query-replace`) |
| `C-x C-f` / `C-x C-s` / `C-x C-w` / `C-x i` | open / save / save as / insert file |
| `C-x C-c` | save and exit; discarding unsaved buffers needs confirmation (`F10`, `Ctrl-Q`: press twice to force quit) |
| `C-x b` / `C-x k` | switch / kill buffer |
| `C-x d` | open the Dish directory listing (`m` mark, `d` flag delete, `x` delete, `C` copy, `R` rename, `+` mkdir) |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | split / select / delete window |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | move by grapheme; arrow keys map to motion |
| `C-v` / `M-v` / `M-<` / `M->` / `C-l` | page / buffer start or end / recenter current line (cycles middle, top, bottom) |
| `Enter` / `C-j` / `Tab` | newline / newline and indent / indent current line |
| `C-d` / `Backspace` (`C-h`) / `C-k` | delete / kill to end of line |
| `M-d` / `M-Backspace` | kill to end of next word / kill back to start of previous word |
| `C-@` `C-w` `M-w` `C-M-w` `C-y` `M-y` | mark / kill / copy / append-next-kill / yank / yank-pop |
| `C-x u` / `C-x U` | undo / redo |
| `M-x` | run command (completion) |
| `C-g` (`Esc`) | cancel prefix / interrupt |
| `C-x C-e` | eval-last-sexp |
| `M-.` | go to definition (LSP starts automatically for matching files) |
| `C-c C-j` | complete at point (LSP; requires a file buffer and a running server) |
| `C-c C-f` | fold or unfold at point |
| `C-c v i` / `C-c v v` / `C-c v r` / `C-c v t` / `C-c v d` | insert / virtualize / realize / toggle / delete virtual content |
| `C-c v n` / `C-c v p` | next / previous virtual region |
| `C-c v C-f/C-b/C-n/C-p/M-f/M-b`, `C-c v C-SPC` | move across regions / switch region at point |
| `C-c h i` / `C-c h t` / `C-c h s` | open the manual (`n` starts the beginner tutorial) / open the beginner tutorial / open the Steel Scheme tutorial |
| `C-c h f` / `C-c h k` / `C-c h a` / `C-c h b` | describe command / key / apropos / bindings |
| `C-c h h` / `F1` | show help |
| scm-mode: `C-j` / `M-;` | newline and indent / toggle comment |
| scm-mode: `C-M-f` `C-M-b` `C-M-k` | forward/backward sexp, kill sexp |
| scm-mode: `C-M-a` `C-M-e` `C-M-h` `C-M-SPC` | defun start/end, mark defun, mark sexp |
| scm-mode: `C-M-n` / `C-M-p` / `C-M-u` | forward / backward / up syntax node |
| scm-mode: `C-M-x` / `C-c C-e` | eval-defun |
| scm-mode: `C-c C-r` / `C-c C-b` | eval-region / eval-buffer |
| scm-mode: `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | load file / check parens / match paren / indent region |
| scm-mode: `C-c C-t` / `C-c C-s` | mark text object / mark symbol |
| scm-mode: `C-c C-f` | fold or unfold at point |
| `M-g n` / `M-g p` | next / previous diagnostic |
| `M-g i` | imenu outline of the current buffer's symbols (LSP) |
| scm-mode: `C-c C-h` / `C-c C-d` | LSP hover / diagnostics list |

## Development

`xtask` is the build and CI driver (`xtask/` in a source checkout); run `cargo xtask
--help` for all commands.

| Command | Purpose |
|---|---|
| `cargo xtask build [--release]` | build the `zako` binary |
| `cargo xtask run [--release] [-- args]` | run the editor; editor args go after `--` |
| `cargo xtask test [--release]` | run `cargo test --workspace` |
| `cargo xtask smoke` | headless end-to-end test (`zako` integration tests) |
| `cargo xtask lsp-smoke` | diagnostics/definition/hover against a fake LSP server |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `docs --check` + `test` + `lsp-smoke` |
| `cargo xtask docs [--check]` | generate / verify the in-editor manual |
| `cargo xtask dist` | build release archives under `dist/` |
| `cargo xtask install` | build release and install the bundle plus command shims locally |
| `cargo xtask version` | print the workspace version |
| `cargo xtask fmt` | format the whole workspace |
| `cargo xtask doctor` | toolchain, clang-cl, Python, core directory, running instances |

CI runs `cargo xtask ci --locked` on Windows and Linux for every push to `main`, every
pull request, and manual workflow dispatches. A separate MSRV job runs `cargo check
--workspace --locked` with Rust 1.90. Pushing a `v<version>` tag runs the release
workflow: the tag must match the workspace version, `cargo xtask ci --locked` must pass,
and `cargo xtask dist` builds and smoke-tests archives on Windows and Linux. The archives
and `SHA256SUMS` are published to GitHub Releases with notes from the matching
`CHANGELOG.md` section. Each archive holds the binary, `lisp/` (without `lisp/tests`),
`docs/`, both READMEs and the license.

`cargo xtask test` covers Rust unit tests, Scheme assertions run through the headless
`--batch`/`--load` modes, and the editor regressions in `lisp/tests/<feature>/**/*.scm`.
The Scheme tests call commands directly and assert buffer, point, cursor, window, and
face state or whole-frame snapshots; keymap bindings are checked with
`lookup-key-exact`. The TUI suite under `crates/zako/tests/tui` runs against a real
PTY/ConPTY and injects a small set of keystrokes to cover terminal decoding, keymap
lookup, commands, and painting together. The rules live in [`docs/testing.md`](docs/testing.md).
Inspect colors with `--dump-frame=ansi`. The fake LSP server scenario runs separately
via `cargo xtask lsp-smoke` so that ordinary tests do not depend on Python.

## Project layout

```
crates/zako-core      rope buffer, grapheme, undo, markers, overlays, encoding, window/frame
crates/zako-lang      tree-sitter grammar registry, parsing, highlighting, indent, folds, navigation
crates/zako-lisp      Steel facade, native primitives, owner-thread runtime, extension host
crates/zako-lsp-host  LSP extension: sessions, document sync, diagnostics, definitions, hover, workspace edits
crates/zako-lsp       LSP stdio transport, JSON-RPC, request correlation
crates/zako-render    FrameDisplay snapshots and builder
crates/zako-protocol  client/server messages, queries and transport contracts
crates/zako-tui       crossterm terminal guard, key normalization, painting
crates/zako-platform  platform paths, data/config directories, daemon endpoints, Steel home resolution
crates/zako           CLI entry point, argument parsing, daemon and session wiring
crates/zako-spike     historical Steel/TUI spikes, kept as terminal regression harnesses
xtask                 build/test/CI/docs/release driver
docs                  manual and documentation sources
lisp/core             Scheme userspace (command loop, keymap, minibuffer, windows, scm-mode, faces, LSP, manual reader)
lisp/doc              generated manual data (from docs/*.md)
lisp/tests            feature-grouped Scheme behavior scripts, fixtures, fake LSP servers
```

## Documentation

In zako, `C-c h i` opens the built-in manual. Press `n` on the first page to start the
paginated, hands-on beginner tutorial (or press `C-c h t` directly); press `C-c h s` for
the Steel Scheme tutorial. Each tutorial teaches one small step per page;
`PageDown`/`PageUp` (or `M-n`/`M-p`) turn pages and `C-c q` exits. The rest of the
manual is a reference for primitives, commands, Scheme APIs, and feature guides, plus
chapters on design, architecture, testing, and collaboration. The source is
`docs/manual.md` plus the chapter files; `cargo xtask docs` compiles them into
`lisp/doc`.

- Tutorials: [beginner tutorial](docs/tutorial.md) (press `C-c h i` then `n` in the
  editor, or `C-c h t` directly) and
  [Steel Scheme tutorial](docs/scheme-tutorial.md) (or `C-c h s`)
- Reference: [primitives](docs/reference-primitives.md),
  [commands](docs/reference-commands.md),
  [Scheme API](docs/reference-scheme-api.md)
- Feature guides: [search](docs/isearch.md), [replace](docs/query-replace.md),
  [kill ring](docs/kill-ring.md), [virtual content](docs/virtual-content.md),
  [dish](docs/dish.md), [scm-mode](docs/scheme-mode.md)
- Architecture and internals: [design](docs/design.md),
  [architecture](docs/architecture.md),
  [language architecture](docs/language-architecture.md),
  [testing](docs/testing.md), [collaboration and the session daemon](docs/collaboration.md)
- Implementation notes: [search](docs/isearch-internals.md),
  [replace](docs/query-replace-internals.md),
  [kill ring](docs/kill-ring-internals.md),
  [virtual content](docs/virtual-content-internals.md),
  [scm-mode](docs/scm-mode-internals.md)
- [Changelog](CHANGELOG.md)
- [Manual acceptance checklist](docs/acceptance.md)

All files under `docs/` are currently written in Chinese.

## Contributing

Bug reports, feature proposals, and pull requests are welcome through
[GitHub Issues](https://github.com/dynamder/zako/issues) and pull requests.

Before submitting a change:

- Read the design, architecture, and testing notes under `docs/` (currently written in
  Chinese).
- Run `cargo xtask ci` (use `--offline` when building without network access).
- Add or update tests for behavior changes and keep documentation in sync with
  user-facing changes.
- Keep commits focused and use conventional commit messages such as `feat:`, `fix:`,
  and `docs:`.

## License

MIT — see [`LICENSE`](LICENSE).
