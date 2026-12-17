# Changelog

Notable changes to zako, newest first. Versions match `Cargo.toml`; a release
tag is `v<version>`.

## [0.1.1] - 2026-12-18

### Added

- Startup `*Welcome*` page with links to the manual, tutorials and help keys;
  disable it with `(set-welcome-page-enabled! #f)`.
- Diagnostics list and navigation: `diagnostics-list` merges LSP diagnostics
  with tree-sitter syntax errors, and `next-error` / `previous-error` (`M-g n`
  / `M-g p`) jump through them with staleness checks.
- LSP servers start automatically in the background for matching files, and
  diagnostics are displayed while idle without further input. Auto-start is
  controlled by the Scheme box variable `*lsp-auto-start*`; edits send
  `didChange` after a 250 ms quiet window with coalesced versions.

### Fixed

- Windows verbatim paths (`\\?\`) are stripped when converting files to LSP
  URIs, so diagnostics and document sync reach the matching buffer.

## [0.1.0] - 2026-12-17

First public prototype.

### Added

- Rope-backed buffers with grapheme-aware editing, undo, markers, overlays and
  region highlighting; UTF-8/UTF-16/GBK round-trips that keep BOM and line endings.
- Windows, splits, mode lines, minibuffer, major/minor modes and hooks implemented
  in the Steel Scheme userspace, with a native-primitive core.
- Literal and regexp isearch, query-replace, and a multi-entry kill ring.
- Editable virtual content and source-preserving folds, exposed through `C-c v`
  and `C-c C-f`.
- scm-mode indentation, electric pairs, comment toggling, sexp navigation and
  eval-region / eval-defun / eval-buffer.
- tree-sitter highlighting plus LSP diagnostics, definition, hover and workspace
  edits, with a small stdio JSON-RPC client.
- Built-in manual and paginated beginner and Steel Scheme tutorials (`C-c h i`,
  `C-c h t`, `C-c h s`), generated from `docs/*.md`.
- `--cli`, `--batch`, `--eval`, `--load`, `--query` and an experimental
  single-session daemon shared by TUI and CLI clients.
- Windows and Linux release archives that bundle the binary, `lisp/`, `docs/`,
  both READMEs and the license.

### Fixed

- Saving preserves symlinks, file mode bits and Windows ACLs instead of replacing
  the inode.
- Invalid UTF-8/UTF-16 input is rejected instead of being silently rewritten.
- LSP file URIs are percent-encoded as UTF-8, so non-ASCII paths receive
  diagnostics and definition targets.
- A crashed language server is reported in the echo area and `lsp-status`, with
  its recent stderr retained.
- Missing scripts, oversized files and `--panic` misuse fail with a message that
  names the path or the reason.
