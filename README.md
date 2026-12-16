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

zako is an early prototype. Editing, files and encodings, windows and mode-lines,
literal/regexp `isearch` (`C-s`/`C-r`, `C-M-s`/`C-M-r`), `query-replace`
(`M-%`, `C-M-%`), a multi-entry kill ring (`M-y`), scm-mode, tree-sitter
highlighting, and LSP diagnostics/definition/hover are usable. A single-session
daemon with remote TUI/CLI clients is experimental but already usable.

Not implemented: imenu, completion, registers, rectangle operations, multiple
frames, and soft wrap. Real LSP features require `steel-language-server`.

## Install (prebuilt)

Download the archive for your platform from the releases page, unpack it, and run
the binary from the unpacked directory:

```powershell
Expand-Archive zako-v0.1.0-x86_64-pc-windows-msvc.zip -DestinationPath zako
.\zako\zako.exe
```

The archive holds the binary, `lisp/`, `docs/`, both READMEs and the license; it
does not need Rust or the source tree. Keep `zako` next to `lisp/`, because the
core is found relative to the executable. If the core lives elsewhere, set
`ZAKO_CORE_DIR` to the directory containing `init.scm`. The Windows binary uses
the static C runtime, so the VC++ redistributable is not required.

From a source checkout, `cargo xtask install` builds the release binary and installs the bundle under the per-user data directory (`%LOCALAPPDATA%\zako\app` on Windows, `~/.local/share/zako/app` elsewhere), with a `zako` command shim in `~/.local/bin`.

The quickstart below builds from source.

## Quickstart

You need Rust 1.90+ and a modern terminal (Windows Terminal, WezTerm, or Alacritty).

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
target\release\zako.exe --query version              # the app version
target\release\zako.exe --query snapshot-version     # the commit counter
target\release\zako.exe --size 120x40 --query frame
target\release\zako.exe --eval "(+ 1 2)"

# Terminal recovery check: panic inside the alternate screen; the shell must survive
target\release\zako.exe --panic

# Headless runs
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --load lisp\tests\harness.scm --load lisp\tests\input\typing.scm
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
  undo, markers/overlays, a highlighted region with its size in the mode line,
  UTF-8/UTF-16/GBK detection with CRLF/BOM preserved.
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
  LSP status from the same session the TUI renders; `--query` handles frame,
  version and buffer text.
- **Collaboration** — an optional single-session daemon with a local socket/pipe
  transport; one TUI plus any number of eval-only CLI clients share the editor, and
  each client gets a private context buffer.
- **Headless** — `--cli` REPL, `--batch`, colored frame dumps, and command-level
  Scheme tests that assert buffers, windows, faces and cursors, without key simulation.
- **Documentation** — built-in docs (`C-c h i`) split into a beginner tutorial and a
  quick-reference manual (primitives, commands, Scheme APIs, feature guides), plus
  `describe-command`, `describe-key`, `apropos` and key-binding help. The docs are
  generated from `docs/*.md` and shipped in `lisp/doc`.

## Configuration

The Scheme core is not embedded in the binary. At startup zako searches for
`lisp/core` in this order: `ZAKO_CORE_DIR`, the current directory, then the
executable's directory and its ancestors. `init.scm` is the composition root, and
every file `require`s/`provide`s its own modules. Editing `lisp/core/*.scm` needs
only a restart. When distributing zako, ship `lisp/` next to the binary.

The built-in docs live in `lisp/doc`. Edit `docs/*.md`, then run `cargo xtask docs`;
`cargo xtask docs --check` verifies the generated files are current.

User configuration lives in the platform config directory:

- Windows: `%APPDATA%\zako\init.scm`
- elsewhere: `$XDG_CONFIG_HOME/zako/init.scm` or `~/.config/zako/init.scm`

Files above 128 MB are refused when opening, with the size and the limit in the
error. `ZAKO_MAX_FILE_MB` overrides the limit; `0` removes it.

## Keybindings

Common bindings. Global keys live in `lisp/core/init.scm`; each feature keeps its own
map (`isearch.scm`, `query-replace.scm`, `minibuffer.scm`, `doc.scm`, and scm-mode in
`scm.scm`), so edit the file that owns the binding.

| Key | Command |
|---|---|
| `C-s` / `C-r` | incremental search forward / backward (`Enter` accept, `C-g` cancel) |
| `C-M-s` / `C-M-r` | incremental regexp search forward / backward (fallback: `M-x isearch-forward-regexp`) |
| `M-%` / `C-M-%` | query-replace literal / regexp (`y`/`n`/`!`/`.`/`q`, fallback: `M-x query-replace`) |
| `C-x C-f` / `C-x C-s` / `C-x C-w` | open / save / save as |
| `C-x C-c` | save and exit; discarding unsaved buffers needs confirmation (`F10`, `Ctrl-Q`: press twice to force quit) |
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
| `C-c h i` / `F1` | open the manual / show help |
| `C-c h f` / `C-c h k` / `C-c h a` / `C-c h b` | describe command / key / apropos / bindings |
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

`xtask` is the build and CI driver (`xtask/` in a source checkout); run
`cargo xtask --help` for all commands.

| Command | Purpose |
|---|---|
| `cargo xtask build [--release]` | build the `zako` binary |
| `cargo xtask run [--release] [-- args]` | run the editor; editor args go after `--` |
| `cargo xtask test [--release]` | `cargo test --workspace` |
| `cargo xtask smoke` | headless end-to-end test (`zako` integration tests) |
| `cargo xtask lsp-smoke` | diagnostics/definition/hover against a fake LSP server |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `test` + `lsp-smoke` |
| `cargo xtask docs [--check]` | generate / verify the in-editor manual |
| `cargo xtask dist` | build a release archive under `dist/` |
| `cargo xtask install` | build release and install the bundle plus a `zako` command locally |
| `cargo xtask version` | print the workspace version |
| `cargo xtask fmt` | format the whole workspace |
| `cargo xtask doctor` | toolchain, clang-cl, Python, core directory, running instances |

CI runs `cargo xtask ci --locked` on Windows and Linux for every push to `main`
and every pull request. Pushing a `v<version>` tag reruns the same checks, then
builds `cargo xtask dist` on Windows and Linux and publishes the archives plus
`SHA256SUMS` to GitHub Releases. The tag must match the workspace version. Each
archive holds the binary, `lisp/` (without `lisp/tests`), `docs/`, both READMEs and
the license, and is unpacked and smoke-tested before it is uploaded.

`cargo xtask test` covers Rust unit tests, Scheme assertions run through `--batch`, and
the editor regressions in `lisp/tests/<feature>/**/*.scm`, which call commands directly and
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
lisp/core             Scheme userspace (command loop, keymap, minibuffer, windows, scm-mode, faces, LSP, manual reader)
lisp/doc              generated manual data (from docs/*.md)
lisp/tests            feature-grouped Scheme behavior scripts, fixtures, fake LSP servers
```

## Documentation

In zako, `C-c h i` opens the built-in docs. They have two parts: a tutorial that
starts from "never used a terminal editor" and ends with extending zako in Scheme,
and a manual for quick lookup of primitives, commands, Scheme APIs, feature rules,
and the Hacking section on design, architecture, testing, and collaboration. The
source is `docs/manual.md` plus the chapter files; `cargo xtask docs` compiles
them into `lisp/doc`.

- Tutorial: [start](docs/tutorial-start.md), [core editing](docs/tutorial-editing.md),
  [Scheme and extensions](docs/tutorial-extend.md)
- Reference: [primitives](docs/reference-primitives.md),
  [commands](docs/reference-commands.md),
  [Scheme API](docs/reference-scheme-api.md)
- [Search](docs/isearch.md)
- [Replace](docs/query-replace.md)
- [Kill ring](docs/kill-ring.md)
- [Virtual content](docs/virtual-content.md)
- [scm-mode](docs/scheme-mode.md)
- [Design](docs/design.md)
- [Architecture and boundaries](docs/architecture.md)
- [Language architecture](docs/language-architecture.md)
- [Testing](docs/testing.md)
- [Collaboration and the session daemon](docs/collaboration.md)
- Implementation notes: [search](docs/isearch-internals.md),
  [replace](docs/query-replace-internals.md),
  [kill ring](docs/kill-ring-internals.md),
  [virtual content](docs/virtual-content-internals.md),
  [scm-mode](docs/scm-mode-internals.md)
- [Changelog](CHANGELOG.md)
- [Manual acceptance checklist](docs/acceptance.md)

The design, architecture, and testing docs are currently written in Chinese.

## License

MIT — see [`LICENSE`](LICENSE).
