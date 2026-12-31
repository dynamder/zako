# Changelog

Notable changes to zako, newest first. Versions match `Cargo.toml`; a release
tag is `v<version>`.

## [0.3.0] - 2026-12-29

### Added

- The minibuffer is a real window backed by an internal `*minibuffer*` buffer
  with its own primitives (`%minibuffer-window`, `%minibuffer-buffer`,
  `%minibuffer-height`, `%set-minibuffer-height!`, `%minibuffer-content`,
  `%set-minibuffer-content!`, `%set-minibuffer-active!`); it stays outside the
  split layout and `buffer-list`, and floating windows are clamped above it.
- Completion candidates render in the minibuffer like vertico: the prompt line
  followed by one candidate per row in two columns (a command's first global
  key binding in the left column), a `cur/total` counter prefix, a 17-row
  default candidate limit configurable with `(set-completion-candidate-limit!
  N)`, and a configurable position via `(set-completion-popup-position! ...)`:
  `below-prompt` (default), `above-minibuffer`, `at-point`, or a function
  returning a rect for a floating window.
- Long prompt lines wrap at display-column width once the input point reaches
  80% of the minibuffer window width and the line overflows, on every
  minibuffer path (plain prompts and all completion carriers). Wrapping counts
  display columns and does not split wide characters; unlike Emacs vertico's
  character-position `(point)`, this is an intentional deviation, so CJK long
  input can wrap at a different character count than Emacs.

### Fixed

- The right candidate column's truncation ellipsis stays on screen, including
  on 80-column and narrower frames.
- `completion-popup-rect` reports the real candidate-region geometry, tracking
  in-session candidate-limit changes, external minibuffer height changes and
  zero-candidate states.
- `%minibuffer-state` reads the prompt correctly when it wraps after the count
  prefix, and the cursor follows the wrapped prompt line.
- Every minibuffer prompt line, plain prompts and all completion carriers
  included, shares the same wrapping rule.

### Compatibility

- `FrameDisplay` renamed its `minibuffer` field to `minibuffer_window` without
  a protocol version check, so an older daemon with a newer TUI silently drops
  the minibuffer. The daemon and TUI must be the same version and both
  restarted after an upgrade.

## [0.2.0] - 2026-12-28

### Added

- General completion framework with providers, filtering, common prefix,
  selection cycling, accept/cancel, history, and a swappable candidate-list
  carrier; prompts for commands, buffers, file paths, text objects, manual
  nodes and LSP completion use it, with a floating popup as the default carrier.
- Generic floating windows in the core, renderer and TUI, with Scheme wrappers
  in `lisp/core/float.scm`.
- `M-g i` imenu: an LSP `documentSymbol` outline in a locked `*Imenu*` buffer
  with hierarchy, selectionRange-first jumps, symbols fetched in a background
  task (interruptible with `C-g`, stale results discarded when the buffer
  version changed) and explicit errors, without a tree-sitter fallback.
- Redo is bound to `C-x U` by default; `C-/` and `C-_` stay unbound.
- `recenter` (`C-l`) cycles through middle, top and bottom on consecutive
  calls; any other command resets the cycle.
- `%buffer-apply-edits!` applies a list or vector of `#(start end replacement)`
  display edits as one undo group, validating the whole batch first and
  rejecting invalid, overlapping or virtual-content ranges without modifying
  the buffer.
- LSP capability negotiation declares and caches completion, rename,
  formatting, range formatting, code actions, signature help, inlay hints,
  semantic tokens, workspace symbols and document links; `lsp-capabilities`
  and `%lsp-capabilities` report the 17-entry set, and `%lsp-supports?` checks
  each method while unknown methods still pass through to `%lsp-request`.
- LSP completion, references, rename and formatting commands (`lsp-completion`,
  `lsp-references`, `lsp-rename`, `lsp-format`, `lsp-format-range`) with their
  `%lsp-*` primitives; references list in a read-only `*References*` buffer,
  rename applies workspace edits, formatting runs as one undo group, and the
  `insert-spaces` display option controls indentation.
- Process primitives (`%process-start`, `%process-write`, `%process-kill`,
  `%process-list`, `%task-spawn-process`) with viewer-scoped stdout, stderr and
  exit async events, plus `%workspace-root` shared with LSP session roots.

### Fixed

- `C-v` and `M-v` keep the point column on the target line, clamped to the line
  end.
- `query-replace` reverts a whole session with one undo instead of one boundary
  per replacement.
- The `*messages*` log limit now applies to error messages too; errors still
  echo.
- The Scheme symbols query captures the defined name instead of `define`.
- The minibuffer closes its completion carrier and propagates cancellation and
  provider errors instead of letting the handler swallow them.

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
