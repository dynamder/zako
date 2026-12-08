# zako

一个 Rust 内核 + Steel Scheme 用户态的终端编辑器原型。设计文档见
[`docs/design.md`](docs/design.md)，本轮实现记录见 [`docs/impl.md`](docs/impl.md)，
scm-mode 的细节见 [`docs/scheme-mode.md`](docs/scheme-mode.md)，手工验收清单见
[`docs/acceptance.md`](docs/acceptance.md)，自动化边界见 [`docs/testing.md`](docs/testing.md)。

当前状态：M0–M3 完成，M5 部分完成，M6 的 tree-sitter 高亮、LSP 客户端和磁盘、
Scheme core 已接入。可以打开/编辑/保存文件；`scm-mode` 支持缩进、electric pair、
注释、sexp/defun 导航和求值；`define-command` 定义命令、`M-x` 调用命令、`C-x C-e`
求值、`load-file` 重载命令。语法高亮由 tree-sitter 提供；LSP 支持诊断、`M-.`
跳转定义和 hover（需要另装 `steel-language-server`）。M4 的 isearch 和完整
kill ring 未做，当前 kill/yank 是单槽。

## 快速开始

```powershell
# 构建（Windows 首次构建会自动用 clang-cl 编译 tree-sitter）
cargo xtask build --release

# 打开 TUI（在 Windows Terminal / WezTerm / Alacritty 里）
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# 终端恢复测试：进 alternate screen 后故意 panic，退出后 shell 必须完好
target\release\zako.exe --panic

# 无终端验证
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-buffer
# 可选：把某个文件作为初始 buffer（headless 也可用）
target\release\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-frame path\to\file.scm

# 全量检查：rustfmt、clippy、Rust/Scheme/按键测试、LSP 端到端
cargo xtask ci
```

离线环境在命令后加 `--offline`，例如 `cargo xtask ci --offline`。

> 直接跑 `cargo build` 而不是 `cargo xtask build` 时，Windows 首次构建仍可能需要
> `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"`；xtask 会自动探测并设置。

`xtask` 的入口在 [`xtask/src/main.rs`](xtask/src/main.rs)，可用
`cargo xtask --help` 查看全部命令：

| 命令 | 作用 |
|---|---|
| `cargo xtask build [--release]` | 构建 `zako` 可执行文件 |
| `cargo xtask run [--release] [-- 参数]` | 运行编辑器；参数放在 `--` 后面 |
| `cargo xtask test [--release]` | `cargo test --workspace` |
| `cargo xtask smoke` | headless 端到端测试（zako 集成测试） |
| `cargo xtask lsp-smoke` | 用 fake LSP server 验证诊断/定义/hover |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `test` + `lsp-smoke` |
| `cargo xtask fmt` | 格式化整个工作区 |
| `cargo xtask doctor` | 打印工具链、clang-cl、Python、core 目录、运行中实例的诊断 |

## 默认键位

以下是常用键位节选，完整绑定见 `lisp/core/init.scm` 与 `lisp/core/scm.scm`。

| 键 | 命令 |
|---|---|
| `C-x C-f` / `C-x C-s` / `C-x C-w` | 打开 / 保存 / 另存 |
| `C-x C-c` | 保存并退出（`F10`、`Ctrl-Q` 兜底退出） |
| `C-x b` / `C-x k` | 切换 / 杀掉 buffer |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | 分屏 / 切窗口 / 关窗口 |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | 移动（grapheme 单位） |
| `C-v` / `M-v` / `M-<` / `M->` | 翻页 / 文件首尾 |
| `C-d` / `Backspace`（或 `C-h`）/ `C-k` | 删除 / 行尾 kill |
| `C-@` `C-w` `M-w` `C-y` | mark / kill / copy / yank |
| `C-x u` | undo（`C-/`、`C-_` 在不同终端会被改写成 `C-7`，故不绑） |
| `M-x` | 执行命令（支持前缀补全） |
| `C-x C-e` | eval-last-sexp |
| `M-.` | 跳到定义（需要先 `M-x lsp-start`） |
| `C-j` | scm-mode：换行并缩进（Enter 保持普通换行） |
| `M-;` | scm-mode：注释/取消注释 |
| `C-M-f/b` `C-M-k` | scm-mode：sexp 前后移动 / kill |
| `C-M-n` / `C-M-p` / `C-M-u` | 语法节点前进 / 后退 / 回到外层节点（命令通用，默认只在 scm-mode 绑定） |
| `C-M-a/e` `C-M-h` | scm-mode：defun 首尾 / mark defun |
| `C-M-x` / `C-c C-e` | scm-mode：eval-defun |
| `C-c C-r` / `C-c C-b` | scm-mode：eval-region / eval-buffer |
| `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | scm-mode：加载当前文件 / check-parens / 匹配括号 / 缩进 region |
| `C-c C-h` / `C-c C-d` | scm-mode：LSP hover / 诊断计数 |
| `C-g` | 取消前缀 / 中断 |

## 目录

```
crates/zako-core       rope buffer、grapheme、undo、marker、编码、window/frame
crates/zako-lang       tree-sitter grammar、解析、高亮、缩进与结构导航
crates/zako-lisp       Steel facade、native primitives、owner 线程、LSP 会话
crates/zako-lsp        LSP stdio 传输、JSON-RPC、请求关联
crates/zako-render     FrameDisplay 快照与构建器
crates/zako-tui        crossterm 终端守卫、按键规范化、绘制
crates/zako-platform   STEEL_HOME / 配置目录 / 剪贴板
crates/zako            CLI 入口
crates/zako-spike      历史 Steel/TUI spike，保留作终端行为回归参考
xtask                  构建/测试/CI 驱动
lisp/core              Scheme 用户态（命令循环、keymap、minibuffer、窗口、scm-mode、faces、lsp）
lisp/tests             Scheme 断言测试、按键脚本、fake LSP server
```

Scheme 核心不内嵌进二进制：运行时从磁盘加载 `lisp/core`（`ZAKO_CORE_DIR` → 当前目录
→ 可执行文件所在目录及其祖先）。`init.scm` 是组合根，每个文件自己 `require`/`provide`。
所以改 `lisp/core/*.scm` 不需要重新编译，重启即可；发布时 `lisp/` 要和二进制一起分发。

## 测试

```powershell
cargo xtask ci              # 推荐的完整检查
cargo xtask test            # 只跑 cargo test --workspace
cargo xtask smoke           # 只跑 headless 端到端
cargo xtask lsp-smoke       # 只跑 LSP 端到端（需要 Python）
```

`cargo xtask test` 覆盖 Rust 单元测试 + `zako --batch` 的 Scheme 断言 + 按键回放端到端。
`lisp/tests/sessions/*.zkeys` 是带断言的 session 脚本，`--keys` 会边执行边检查，
规则见 [`docs/testing.md`](docs/testing.md)。LSP 的 fake server 场景由
`cargo xtask lsp-smoke` 单独运行，避免普通测试依赖 Python。
