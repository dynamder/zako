# zako

[![CI](https://github.com/dynamder/zako/actions/workflows/ci.yml/badge.svg)](https://github.com/dynamder/zako/actions/workflows/ci.yml)

[English](README.md) | **简体中文**

一个 Rust 内核 + Steel Scheme 用户态的终端编辑器。借 Emacs 的 buffer / window /
mode / keymap 词汇，但不兼容 Elisp 语义。

## 为什么做 zako

Windows 上的 Emacs 总有一堆奇奇怪怪的环境小问题，一些包在 Windows 上也有明显的
性能问题。但 Emacs 的自定义方式和流程能让你很快地把玩、hack 编辑器，立刻验证自己
想要的效果。编辑器运行的同时还能持续演化，正是我们想要的工作方式。

另外，Emacs 有时会有一些反直觉的行为，对初学者来说不太容易理解。

你可能会问，那为什么不用 Neovim？它用起来确实舒服，但自定义时的反馈就是不够快。

所以有了 zako，它想成为 Emacs 风格、对初学者友好、简单又让人乐于折腾的替代品。
它本质上是一个 Steel Scheme 解释器，外加文本编辑领域的特定扩展。

zako 主要面向 Windows 和 Linux，会尽量让 macOS 也能用（反正我也没有 macOS 设备）。

## 当前状态

zako 还是早期原型。编辑、文件与编码、窗口与 mode-line、字面量与 regexp isearch
（`C-s`/`C-r`、`C-M-s`/`C-M-r`）、query-replace（`M-%`、`C-M-%`）、多条目 kill ring
（`M-y`）、scm-mode、tree-sitter 高亮，以及 LSP 诊断/跳转定义/hover 都已可用。
单会话 daemon 和远程 TUI/CLI 客户端是实验性功能，目前已经可用。

尚未实现：imenu、补全、register、矩形操作、多 frame、soft wrap。真正使用 LSP
需要安装 `steel-language-server`。

## 安装（预编译）

从 releases 页面下载对应平台的压缩包，解压后直接运行：

```powershell
Expand-Archive zako-v0.1.0-x86_64-pc-windows-msvc.zip -DestinationPath zako
.\zako\zako.exe
```

压缩包里是二进制、`lisp/`、`docs/`、两份 README 和许可证，不需要 Rust 或源码。
`zako` 要和 `lisp/` 放在同一目录，core 是按可执行文件位置查找的。core 在别处时，
把 `ZAKO_CORE_DIR` 指向含 `init.scm` 的目录。Windows 二进制使用静态 C 运行时，
不需要 VC++ redistributable。

从源码 checkout 可用 `cargo xtask install` 做 release 构建并安装到用户数据目录（Windows 为 `%LOCALAPPDATA%\zako\app`，其他平台为 `~/.local/share/zako/app`），并在 `~/.local/bin` 放一个 `zako` 命令入口。

下面的快速开始是从源码构建。

## 快速开始

需要 Rust 1.90+ 和现代终端（Windows Terminal、WezTerm 或 Alacritty）。

```powershell
# 构建。Windows 首次构建可能用 clang-cl 编译 tree-sitter，xtask 会自动找到它。
cargo xtask build --release

# 打开 TUI
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# 无终端 CLI，附着在本地会话上（TUI 与 CLI 共用同一套会话模型）
target\release\zako.exe --cli
target\release\zako.exe --cli path\to\file.scm
# :frame、:version、:eval (+ 1 2)、:quit；裸行按 eval 处理

# 让编辑器和 CLI 客户端共享一个会话（实验性）
# daemon 持有唯一的 Editor/Engine，客户端通过本地 socket/pipe 附着
# 先在一个终端起 daemon，再从其他终端附着
target\release\zako.exe --daemon
target\release\zako.exe --connect            # TUI 附着到 daemon
target\release\zako.exe --cli --connect      # CLI 附着到 daemon
target\release\zako.exe --eval "(zako-state)" --connect
# 用 ZAKO_ENDPOINT 覆盖端点（例如 tcp://127.0.0.1:47831）

# 给脚本和 AI 用的一次性观测
target\release\zako.exe --eval "(zako-state)"
target\release\zako.exe --query version              # 应用版本
target\release\zako.exe --query snapshot-version     # 快照计数器
target\release\zako.exe --size 120x40 --query frame
target\release\zako.exe --eval "(+ 1 2)"

# 终端恢复测试：进 alternate screen 后故意 panic，退出后 shell 必须完好
target\release\zako.exe --panic

# 无终端运行
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --load lisp\tests\harness.scm --load lisp\tests\input\typing.scm
target\release\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi

# 全量检查：rustfmt、clippy、Rust/Scheme 测试、LSP 端到端
cargo xtask ci
```

离线环境给 xtask 命令加 `--offline`。

> 直接跑 `cargo build` 而不是 `cargo xtask build` 时，Windows 首次构建仍可能需要
> `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"`；`cargo xtask build` 会自动设置。

## 功能

- **编辑**——基于 rope 的 buffer、按 grapheme cluster 移动和删除、undo、marker/overlay、
  带高亮的 region（mode-line 显示选中字符数）、UTF-8/UTF-16/GBK 检测并保留 CRLF/BOM。
- **搜索**——字面量与 regexp 增量搜索（`C-s` / `C-r`、`C-M-s` / `C-M-r`），支持
  smart-case、回绕、失败/非法模式提示，并高亮可见范围内全部匹配（当前匹配更亮，
  其余灰色）；交互和配色在 Scheme 侧，Rust 只负责找匹配和当前可见区间。
- **替换**——`query-replace` / `query-replace-regexp`（`M-%` / `C-M-%`），逐匹配
  键位、literal 大小写保持、`\&`/`\N` 展开，并按每个替换划分 undo 组。
- **窗口**——分屏、minibuffer、mode line、major/minor mode、hook、buffer-local 变量，
  全部在 Scheme 侧实现。
- **Scheme 运行时**——由可编辑的 Scheme core 驱动的命令循环；命令、keymap、mode 都在
  `lisp/core`，不在 Rust 里。
- **scm-mode**——缩进、electric pair、注释切换、sexp/defun 导航、
  `eval-region` / `eval-defun` / `eval-buffer`、`check-parens`、括号匹配。
- **语言**——目前提供 Scheme 的 tree-sitter 高亮，以及通用的缩进和结构导航。
- **LSP**——stdio JSON-RPC 客户端，支持诊断、跳转定义和 hover。
- **终端**——crossterm 后端，严格处理清理和 panic 路径（alternate screen、paste、
  focus、resize），针对 Windows 终端调优。
- **观测**——`--eval "(zako-state)"` 从 TUI 正在渲染的同一会话读取 buffer、窗口、
  任务、echo 和 LSP 状态；`--query` 支持 frame、version 和 buffer 文本。
- **协作**——可选的单会话 daemon 与本地 socket/pipe 传输；一个 TUI 加任意多个
  只做 eval 的 CLI 客户端共享编辑器，每个 client 有私有 context buffer。
- **无终端**——`--cli` REPL、`--batch`、彩色帧 dump，以及直接调用命令、断言
  buffer/窗口/face/光标的 Scheme 测试；不模拟按键。
- **文档**——内置文档（`C-c h i`）分为面向新手的教程和便于速查的手册（原语、
  命令、Scheme API、功能规则），以及 `describe-command`、`describe-key`、
  `apropos`、键位绑定帮助。文档由 `docs/*.md` 生成，随 `lisp/doc` 分发。

## 配置

Scheme core 不内嵌进二进制。启动时 zako 按顺序查找 `lisp/core`：`ZAKO_CORE_DIR` →
当前目录 → 可执行文件所在目录及其祖先。`init.scm` 是组合根，每个文件自己
`require`/`provide` 模块。改 `lisp/core/*.scm` 只需要重启。发布时 `lisp/` 要和
二进制一起分发。

内置文档数据在 `lisp/doc`。改 `docs/*.md` 后运行 `cargo xtask docs`；
`cargo xtask docs --check` 校验生成物是否最新。

用户配置在平台配置目录：

- Windows：`%APPDATA%\zako\init.scm`
- 其他平台：`$XDG_CONFIG_HOME/zako/init.scm` 或 `~/.config/zako/init.scm`

打开超过 128 MB 的文件会被拒绝，报错里带实际大小和上限。`ZAKO_MAX_FILE_MB`
可以改上限，设为 `0` 表示不限制。

## 默认键位

常用键位节选。全局键位在 `lisp/core/init.scm`；isearch、query-replace、minibuffer、
doc 和 scm-mode 各自维护局部 map（`isearch.scm`、`query-replace.scm`、
`minibuffer.scm`、`doc.scm`、`scm.scm`），改哪个功能的键就去对应文件。

| 键 | 命令 |
|---|---|
| `C-s` / `C-r` | 向前 / 向后增量搜索（`Enter` 接受，`C-g` 取消） |
| `C-M-s` / `C-M-r` | 向前 / 向后 regexp 增量搜索（兜底：`M-x isearch-forward-regexp`） |
| `M-%` / `C-M-%` | literal / regexp query-replace（`y`/`n`/`!`/`.`/`q`，兜底：`M-x query-replace`） |
| `C-x C-f` / `C-x C-s` / `C-x C-w` | 打开 / 保存 / 另存为 |
| `C-x C-c` | 保存并退出；丢弃未保存的 buffer 需要确认（`F10`、`Ctrl-Q` 连按两次强退） |
| `C-x b` / `C-x k` | 切换 / 杀掉 buffer |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | 分屏 / 切窗口 / 关窗口 |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | 按 grapheme 移动 |
| `C-v` / `M-v` / `M-<` / `M->` | 翻页 / 文件首尾 |
| `C-d` / `Backspace`（`C-h`）/ `C-k` | 删除 / 行尾 kill |
| `M-d` | 杀到下一个词尾 |
| `M-Backspace` | 向前杀到上一个词首 |
| `C-@` `C-w` `M-w` `C-M-w` `C-y` `M-y` | mark / kill / copy / append-next-kill / yank / yank-pop |
| `C-x u` | undo |
| `M-x` | 执行命令（支持前缀补全） |
| `C-c h i` / `F1` | 打开手册 / 显示帮助 |
| `C-c h f` / `C-c h k` / `C-c h a` / `C-c h b` | describe-command / describe-key / apropos / 键位绑定 |
| `C-x C-e` | eval-last-sexp |
| `M-.` | 跳到定义（需要先 `M-x lsp-start`） |
| `C-j` | scm-mode：换行并缩进 |
| `M-;` | scm-mode：注释/取消注释 |
| `C-M-f/b` `C-M-k` | scm-mode：sexp 前后移动 / kill |
| `C-M-n` / `C-M-p` / `C-M-u` | 语法节点前进 / 后退 / 回到外层节点 |
| `C-M-a/e` `C-M-h` | scm-mode：defun 首尾 / mark defun |
| `C-M-x` / `C-c C-e` | scm-mode：eval-defun |
| `C-c C-r` / `C-c C-b` | scm-mode：eval-region / eval-buffer |
| `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | scm-mode：加载当前文件 / check-parens / 匹配括号 / 缩进 region |
| `C-c C-h` / `C-c C-d` | scm-mode：LSP hover / 诊断计数 |
| `C-g` | 取消前缀 / 中断 |

## 开发

`xtask` 是构建和 CI 驱动，入口在 [`xtask/src/main.rs`](xtask/src/main.rs)，
`cargo xtask --help` 可查看全部命令。

| 命令 | 作用 |
|---|---|
| `cargo xtask build [--release]` | 构建 `zako` 可执行文件 |
| `cargo xtask run [--release] [-- 参数]` | 运行编辑器；编辑器参数放在 `--` 后面 |
| `cargo xtask test [--release]` | `cargo test --workspace` |
| `cargo xtask smoke` | headless 端到端测试（zako 集成测试） |
| `cargo xtask lsp-smoke` | 用 fake LSP server 验证诊断/定义/hover |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `test` + `lsp-smoke` |
| `cargo xtask docs [--check]` | 生成 / 校验内置手册 |
| `cargo xtask dist` | release 构建并打包发行归档到 `dist/` |
| `cargo xtask install` | release 构建并安装到用户数据目录，附带本地 `zako` 命令 |
| `cargo xtask version` | 打印工作区版本 |
| `cargo xtask fmt` | 格式化整个工作区 |
| `cargo xtask doctor` | 打印工具链、clang-cl、Python、core 目录、运行中实例的诊断 |

CI 在 Windows 和 Linux 上跑 `cargo xtask ci --locked`（push `main` 和 PR 都跑）。
推送 `v<版本>` tag 会重跑同一套检查，然后在 Windows 和 Linux 上执行
`cargo xtask dist`，把压缩包和 `SHA256SUMS` 发到 GitHub Releases；tag 必须和
工作区版本一致。压缩包包含二进制、`lisp/`（不含 `lisp/tests`）、`docs/`、
两份 README 和许可证，上传前会解压并冒烟测试。

`cargo xtask test` 覆盖 Rust 单元测试、通过 `--batch` 跑的 Scheme 断言，以及
`lisp/tests/<feature>/**/*.scm` 里的编辑器回归：脚本直接调用命令，断言 buffer/point/
光标/窗口/face 或整屏快照。测试不模拟按键，keymap 绑定用 `lookup-key-exact` 断言。
规则见 [`docs/testing.md`](docs/testing.md)。fake LSP server 场景由
`cargo xtask lsp-smoke` 单独运行，避免普通测试依赖 Python。

## 目录

```
crates/zako-core      rope buffer、grapheme、undo、marker、编码、window/frame
crates/zako-lang      tree-sitter grammar、解析、高亮、缩进与结构导航
crates/zako-lisp      Steel facade、native primitives、owner 线程运行时、扩展宿主
crates/zako-lsp-host  LSP 扩展：会话、文档同步、诊断
crates/zako-lsp       LSP stdio 传输、JSON-RPC、请求关联
crates/zako-render    FrameDisplay 快照与构建器
crates/zako-protocol  client/server 消息、查询与 Client trait
crates/zako-tui       crossterm 终端守卫、按键规范化、绘制
crates/zako-platform  STEEL_HOME、配置目录、daemon endpoint
crates/zako           CLI 入口
crates/zako-spike     历史 Steel/TUI spike，保留作终端行为回归参考
xtask                 构建/测试/CI 驱动
lisp/core             Scheme 用户态（命令循环、keymap、minibuffer、窗口、scm-mode、faces、LSP、手册阅读器）
lisp/doc              生成的手册数据（来自 docs/*.md）
lisp/tests            按功能分组的 Scheme 行为脚本、fixture、fake LSP server
```

## 文档

在 zako 里按 `C-c h i` 打开内置文档。文档分两部分：教程从“没用过终端编辑器”
讲到能用 Scheme 扩展 zako；手册用于速查原语、命令、Scheme API、功能规则，以及
设计与实现说明。文档源是 `docs/manual.md` 和各章文件，`cargo xtask docs` 把它们
编译到 `lisp/doc`。

- 教程：[开始使用](docs/tutorial-start.md)、[核心编辑](docs/tutorial-editing.md)、
  [Scheme 与扩展](docs/tutorial-extend.md)
- 参考：[原语](docs/reference-primitives.md)、[命令](docs/reference-commands.md)、
  [Scheme API](docs/reference-scheme-api.md)
- [搜索](docs/isearch.md)
- [替换](docs/query-replace.md)
- [kill ring](docs/kill-ring.md)
- [虚拟内容](docs/virtual-content.md)
- [scm-mode](docs/scheme-mode.md)
- [设计](docs/design.md)
- [架构与边界](docs/architecture.md)
- [语言架构](docs/language-architecture.md)
- [测试](docs/testing.md)
- [协作模型与 daemon](docs/collaboration.md)
- 实现说明：[搜索](docs/isearch-internals.md)、
  [替换](docs/query-replace-internals.md)、
  [kill ring](docs/kill-ring-internals.md)、
  [虚拟内容](docs/virtual-content-internals.md)、
  [scm-mode](docs/scm-mode-internals.md)
- [更新日志](CHANGELOG.md)
- [手工验收清单](docs/acceptance.md)

文档目前以中文撰写。

## 许可证

MIT — 见 [`LICENSE`](LICENSE)。
