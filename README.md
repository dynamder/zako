# zako

一个 Rust 内核 + Steel Scheme 用户态的终端编辑器原型。设计文档见
[`docs/design.md`](docs/design.md)，本轮实现记录见 [`docs/impl.md`](docs/impl.md)，
scm-mode 的细节见 [`docs/scheme-mode.md`](docs/scheme-mode.md)。

当前状态：M0–M2 完整 + M3 骨架。可以打开/编辑/保存文件；`scm-mode` 支持缩进、
electric pair、注释、sexp/defun 导航和求值；Scheme 里 `M-x` 定义命令、`C-x C-e`
求值、`load-file` 重载命令。没有 GUI、没有语法高亮（后续 tree-sitter）、
没有 isearch/kill-ring（M4）。

## 快速开始

```powershell
# 依赖已经缓存时可离线构建
cargo build --offline --release -p zako

# 打开 TUI（在 Windows Terminal / WezTerm / Alacritty 里）
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# 无终端验证
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-buffer
# 可选：把某个文件作为初始 buffer（headless 也可用）
target\release\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-frame path\to\file.scm
cargo test --workspace --offline
```

## 默认键位

| 键 | 命令 |
|---|---|
| `C-x C-f` / `C-x C-s` / `C-x C-w` | 打开 / 保存 / 另存 |
| `C-x C-c` | 保存并退出（`F10`、`Ctrl-Q` 兜底退出） |
| `C-x b` / `C-x k` | 切换 / 杀掉 buffer |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | 分屏 / 切窗口 / 关窗口 |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | 移动（grapheme 单位） |
| `C-d` / `Backspace` / `C-k` | 删除 / 行尾 kill |
| `C-@` `C-w` `M-w` `C-y` | mark / kill / copy / yank |
| `C-/` `C-_` / `C-x u` | undo |
| `M-x` | 执行命令（支持前缀补全） |
| `C-x C-e` | eval-last-sexp |
| `C-j` | scm-mode：换行并缩进（`C-m`/Enter 保持普通换行） |
| `M-;` | scm-mode：注释/取消注释 |
| `C-M-f/b` `C-M-k` | scm-mode：sexp 前后移动 / kill |
| `C-M-a/e` `C-M-h` | scm-mode：defun 首尾 / mark defun |
| `C-M-x` / `C-c C-e` | scm-mode：eval-defun |
| `C-c C-r` / `C-c C-b` | scm-mode：eval-region / eval-buffer |
| `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | scm-mode：加载当前文件 / check-parens / 匹配括号 / 缩进 region |
| `C-g` | 取消前缀 / 中断 |

## 目录

```
crates/zako-core       rope buffer、grapheme、undo、marker、编码、window/frame
crates/zako-lisp       Steel facade、native primitives、owner 线程
crates/zako-render     FrameDisplay 快照与构建器
crates/zako-tui        crossterm 终端守卫、按键规范化、绘制
crates/zako-platform   STEEL_HOME / 配置目录 / 剪贴板
crates/zako            CLI 入口
lisp/core              Scheme 用户态（命令循环、keymap、minibuffer、窗口、scm-mode）
lisp/tests             Scheme 断言测试与按键脚本
```

## 测试

```powershell
cargo test --workspace --offline
.\scripts\smoke.ps1
```

`cargo test` 覆盖 Rust 单元测试 + `zako --batch` 的 Scheme 断言 + 按键回放端到端。
