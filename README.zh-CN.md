# zako

[![CI](https://github.com/dynamder/zako/actions/workflows/ci.yml/badge.svg)](https://github.com/dynamder/zako/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/dynamder/zako.svg)](LICENSE)

[English](README.md) | **简体中文**

zako 是一个以 Rust 为内核、Steel Scheme 为用户态的终端文本编辑器。它借用 Emacs 的
buffer、window、mode、keymap 等概念，但使用自己的 Scheme 扩展模型，不以兼容 Emacs
Lisp 为目标。

## 项目动机

Emacs 展示了编辑器如何在运行过程中被扩展和重塑，但它在 Windows 上存在不少环境与
包性能方面的问题。Neovim 的编辑体验很出色，但自定义时的反馈循环没有那么直接。
zako 希望提供一个 Emacs 风格、对新手友好、便于快速定制，并在 Windows 和 Linux 上
使用舒适的编辑器。

在架构上，zako 是一个带有编辑领域原语的 Steel Scheme 解释器。Rust 负责缓冲区、
文本布局、渲染、文件 I/O 和平台集成；命令循环、keymap、mode、minibuffer、窗口
以及大多数面向用户的行为都用 `lisp/core` 下的 Scheme 实现，可以直接修改。

## 当前状态

zako 当前版本为 0.3.0，仍在积极开发中。Windows 和 Linux 是受支持并通过 CI 测试的
平台；macOS 目前尚未测试。

目前可用的功能包括：

- 基于 rope 的编辑：按 grapheme cluster 移动和删除、undo/redo、marker 与 overlay、
  region 高亮，以及保留 BOM 和换行符的 UTF-8/UTF-16/GBK 文件读写。
- 字面量与 regexp isearch、query-replace、多条目 kill ring、`scm-mode`、
  tree-sitter 高亮与缩进、折叠、可编辑虚拟内容，LSP 诊断、跳转定义、hover、
  workspace edit，`M-g i` imenu 大纲，以及类 dired 的目录编辑器 `dish`（`C-x d`）。
- 无终端的 CLI、batch、eval 和 query 模式，以及实验性的单会话 daemon（由一个 TUI
  和若干只做 eval 的 CLI 客户端共享）。

尚未实现：register、矩形操作、多 frame、soft wrap 和鼠标编辑。LSP 服务器（默认是 `steel-language-server`）会在
`auto_start` 启用时随匹配文件自动启动；编辑停止 250 ms 后才会发送文档变更并刷新诊断。

## 安装

### 预编译版本

从[发布页面](https://github.com/dynamder/zako/releases)下载对应平台的压缩包。压缩包
解压后包含一个名为 `zako-v<版本>-<目标平台>` 的顶层目录，其中有可执行文件、`lisp/`、
`docs/`、两份 README 和 `LICENSE`。

Windows（PowerShell）：

```powershell
Expand-Archive zako-v0.3.0-x86_64-pc-windows-msvc.zip -DestinationPath .
.\zako-v0.3.0-x86_64-pc-windows-msvc\zako.exe
```

Linux：

```sh
tar -xzf zako-v0.3.0-x86_64-unknown-linux-gnu.tar.gz
./zako-v0.3.0-x86_64-unknown-linux-gnu/zako
```

请把 `lisp/` 放在可执行文件旁边；核心是按可执行文件位置查找的，因此压缩包不需要
Rust 或源码目录。如果核心位于别处，把 `ZAKO_CORE_DIR` 指向含 `init.scm` 的目录，
或传入 `--core DIR`。Windows 二进制静态链接 C 运行时，不需要 Microsoft Visual C++
Redistributable。

### 使用 xtask 安装

在源码 checkout 中运行 `cargo xtask install` 会构建 release 二进制，并把安装包放到
平台数据目录：

- Windows：`%LOCALAPPDATA%\zako\app`
- Unix：`$XDG_DATA_HOME/zako/app` 或 `~/.local/share/zako/app`

它还会在 `~/.local/bin` 写入命令入口（Windows 上是 `zako.cmd` 和 `zako`，Unix 上是
`zako`）。如果该目录不在 `PATH` 中，请把它加入 `PATH`。

## 快速开始

从源码构建需要 Rust 1.90+ 和现代终端（例如 Windows Terminal、WezTerm 或 Alacritty）。
下面的命令使用 Windows PowerShell；在 Linux 上把 `target\release\zako.exe` 换成
`target/release/zako` 即可。

```powershell
# 构建。Windows 首次构建可能用 clang-cl 编译 tree-sitter；
# xtask 会自动找到它。
cargo xtask build --release

# 打开 TUI
target\release\zako.exe
target\release\zako.exe path\to\file.scm

# 附着在本地会话上的无终端 CLI（TUI 与 CLI 共用同一套会话模型）
target\release\zako.exe --cli
target\release\zako.exe --cli path\to\file.scm
# :frame、:version、:eval (+ 1 2)、:quit；裸行按 eval 处理

# 让一个 TUI、多个 CLI 客户端和一次性命令共享同一会话（实验性）。
# daemon 持有唯一的 Editor/Engine；客户端通过本地 socket 或 named pipe 附着。
# 先在一个终端起 daemon，再从其他终端附着：
target\release\zako.exe --daemon
target\release\zako.exe --connect            # TUI 附着到 daemon
target\release\zako.exe --cli --connect      # CLI 附着到 daemon
target\release\zako.exe --eval "(zako-state)" --connect
# daemon 与 TUI 必须是同一版本；升级后先重启 daemon 再附着
# 用 ZAKO_ENDPOINT 覆盖端点（例如 tcp://127.0.0.1:47831）

# 给脚本和工具用的一次性观测与求值
target\release\zako.exe --eval "(zako-state)"
target\release\zako.exe --query version              # 应用版本
target\release\zako.exe --query snapshot-version     # 快照计数器
target\release\zako.exe --size 120x40 --query frame
target\release\zako.exe --query frame --json         # 紧凑 JSON 帧
target\release\zako.exe --eval "(+ 1 2)"

# 终端恢复测试：进 alternate screen 后故意 panic，退出后 shell 必须完好
target\release\zako.exe --panic

# 无终端运行
target\release\zako.exe --batch lisp\tests\core-test.scm
target\release\zako.exe --batch lisp\tests\scm-test.scm
target\release\zako.exe --load lisp\tests\harness.scm --load lisp\tests\input\typing.scm
target\release\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi

# 全量检查：rustfmt、clippy、文档是否最新、Rust/Scheme 测试、LSP 端到端
cargo xtask ci
```

离线环境给 xtask 命令加 `--offline`。

> 直接跑 `cargo build` 而不是 `cargo xtask build` 时，Windows 首次构建仍可能需要
> `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"`；`cargo xtask build` 会自动设置。

## 功能

- **编辑**——基于 rope 的 buffer、按 grapheme cluster 移动和删除、undo/redo、
  marker 与 overlay、带高亮的 region（mode line 显示选中字符数），以及保留
  CRLF/BOM 的 UTF-8/UTF-16/GBK 检测。保存尽可能通过同目录临时文件完成，并保留符号
  链接、硬链接、文件权限和 Windows ACL。
- **虚拟内容与折叠**——可进入、可编辑、可搜索并显式写回 source 的显示文本层
  （`C-c v ...`），以及建立在虚拟 span 上、保留 source 原文的折叠（`C-c C-f`）。
- **搜索**——字面量与 regexp 增量搜索（`C-s` / `C-r`、`C-M-s` / `C-M-r`），支持
  smart-case、回绕、失败/非法模式提示，并高亮可见范围内全部匹配（当前匹配更亮，
  其余灰色）；交互和配色在 Scheme 侧，Rust 只负责找匹配和当前可见区间。
- **替换**——`query-replace` / `query-replace-regexp`（`M-%` / `C-M-%`），逐匹配
  键位、literal 大小写保持、`\&`/`\N` 展开，整次替换会话共享一个 undo 组。
- **Dish**——类 dired 的目录编辑器（`C-x d`；`find-file` 打开目录时也会进入）：
  文件属性显示、标记与删除旗标、批量复制/重命名/删除、创建目录、排序、刷新，以及
  目录导航与返回记录。
- **窗口与模式**——分屏、通用补全框架（providers、前缀/子串过滤、公共前缀、选择循环、
  接受/取消、历史、命令/buffer/文件路径/文本对象/手册节点/LSP 来源，以及可替换的
  候选列表载体）驱动的 minibuffer：候选列表默认显示在提示行下方（minibuffer window
  内），带 `cur/total` 计数、左右两列、默认 17 行候选上限、长输入换行；位置可配置为
  `below-prompt`（默认）、`above-minibuffer`、`at-point` 或返回 rect 的自定义函数
  （后三者使用浮窗）。另有 mode line、major/minor mode、hook 和 buffer-local 变量，
  全部在 Scheme 侧实现。
- **Scheme 运行时**——由可编辑的 Scheme core 驱动的命令循环；命令、keymap、mode 都在
  `lisp/core`，不在 Rust 里。扩展宿主支持在启动时注册原生扩展，例如内置的 LSP 扩展。
- **scm-mode**——缩进、electric pair 与 electric indent、注释切换、
  sexp/defun/textobject/symbol 导航、`eval-region` / `eval-defun` / `eval-buffer`、
  `check-parens`、括号匹配、折叠，以及 LSP hover/诊断命令。
- **语言**——语言 profile 在 Scheme 侧注册，包含 tree-sitter grammar、query、
  capture 到 face 的映射和 LSP server 列表。内置 Scheme 的高亮、缩进、折叠、结构导航
  和 text object；其他语言可以通过加载 tree-sitter grammar 动态库添加。
- **LSP**——stdio JSON-RPC 客户端，支持诊断、跳转定义、hover、workspace edit、
  document symbol（`M-g i` imenu 大纲）和 folding range，并能报告崩溃的语言服务器。
- **终端**——crossterm 后端，严格处理清理和 panic 路径（alternate screen、bracketed
  paste、focus 和 resize 事件），针对 Windows 终端调优。鼠标捕获保持关闭，以便继续
  使用终端原生选择。
- **观测**——`--eval "(zako-state)"` 从 TUI 正在渲染的同一会话读取 buffer、窗口、
  任务、echo 和 LSP 状态；`--query` 支持 `version`、`snapshot-version`、`frame`
  和 buffer 文本。
- **协作**——实验性的单会话 daemon，支持本地 socket/named pipe（或 `tcp://`）传输；
  一个 TUI 加任意多个只做 eval 的 CLI 客户端共享编辑器，每个 client 有私有 context
  buffer。
- **无终端**——`--cli` REPL、`--batch`、`--load`、彩色帧 dump，以及直接调用命令、
  断言 buffer/窗口/face/光标的 Scheme 测试；这些测试不模拟按键。
- **文档**——内置文档（`C-c h i`）包含两份分页、可边读边动手的教程：新手教程
  （`C-c h t`）和 Steel Scheme 入门（`C-c h s`），以及便于速查的手册（原语、
  命令、Scheme API、功能指南），和 `describe-command`、`describe-key`、`apropos`、
  键位绑定帮助。文档由 `docs/*.md` 生成，随 `lisp/doc` 分发。

## 配置

Scheme core 不内嵌进二进制。启动时 zako 按以下顺序解析 core 目录：`--core DIR`、
`ZAKO_CORE_DIR`、当前目录下的 `lisp/core`，然后是可执行文件所在目录及其祖先下的
`lisp/core`。`init.scm` 是组合根，每个文件自己 `require`/`provide` 模块。改
`lisp/core/*.scm` 只需要重启。发布时 `lisp/` 要和二进制一起分发。

内置文档数据在 `lisp/doc`。改 `docs/*.md` 后运行 `cargo xtask docs`；
`cargo xtask docs --check` 校验生成物是否最新。

用户配置在 core 加载完成后从平台配置目录读取：

- Windows：`%APPDATA%\zako\init.scm`
- Unix：`$XDG_CONFIG_HOME/zako/init.scm` 或 `~/.config/zako/init.scm`

配置文件不存在时忽略；加载出错时在 echo area 报告。无终端模式支持用
`--init FILE` 加载其他 init 文件。

不带文件参数启动时默认打开只读欢迎页 `*Welcome*`，其中列出内置手册、教程和帮助
入口。想启动后直接停在 `*scratch*`，在用户 init 中加入
`(set-welcome-page-enabled! #f)`。语言服务器默认自动启动；在用户 init 中加入
`(set-box! *lsp-auto-start* #f)` 可关闭自动启动。

打开超过 128 MB 的文件会被拒绝，报错里带实际大小和上限。`ZAKO_MAX_FILE_MB`
可以改上限，设为 `0` 表示不限制。

环境变量：

| 变量 | 作用 |
|---|---|
| `ZAKO_CORE_DIR` | 含 Scheme core（`init.scm`）的目录；`--core` 优先。 |
| `ZAKO_MAX_FILE_MB` | 打开文件的大小上限（MiB）；默认 128，`0` 表示不限制。 |
| `ZAKO_ENDPOINT` | daemon 端点；除默认的本地 socket 或 named pipe 外，也支持 `tcp://host:port`。 |
| `STEEL_HOME` / `ZAKO_STEEL_HOME` | Steel 包目录；默认为 `<数据目录>/steel`。 |
| `ZAKO_LSP_COMMAND` / `ZAKO_LSP_ARGS` | 语言 profile 未配置 server 时使用的兜底语言服务器命令和以空白分隔的参数。 |

## 默认键位

常用键位节选。全局键位在 `lisp/core/init.scm`；isearch、query-replace、minibuffer、
doc、dish 和 scm-mode 各自维护局部 map（`isearch.scm`、`query-replace.scm`、
`minibuffer.scm`、`doc.scm`、`dish.scm`、`scm.scm`），改哪个功能的键就去对应文件。

| 键 | 命令 |
|---|---|
| `C-s` / `C-r` | 向前 / 向后增量搜索（`Enter` 接受，`C-g` 取消） |
| `C-M-s` / `C-M-r` | 向前 / 向后 regexp 增量搜索（兜底：`M-x isearch-forward-regexp`） |
| `M-%` / `C-M-%` | literal / regexp query-replace（`y`/`n`/`!`/`.`/`q`，兜底：`M-x query-replace`） |
| `C-x C-f` / `C-x C-s` / `C-x C-w` / `C-x i` | 打开 / 保存 / 另存为 / 插入文件 |
| `C-x C-c` | 保存并退出；丢弃未保存的 buffer 需要确认（`F10`、`Ctrl-Q` 连按两次强退） |
| `C-x b` / `C-x k` | 切换 / 杀掉 buffer |
| `C-x d` | 打开 Dish 目录列表（`m` 标记、`d` 标记删除、`x` 删除、`C` 复制、`R` 重命名、`+` 建目录） |
| `C-x 2` / `C-x 3` / `C-x o` / `C-x 0` / `C-x 1` | 分屏 / 切窗口 / 关窗口 |
| `C-f` `C-b` `C-n` `C-p` `C-a` `C-e` `M-f` `M-b` | 按 grapheme 移动；方向键对应移动 |
| `C-v` / `M-v` / `M-<` / `M->` / `C-l` | 翻页 / 文件首尾 / 当前行居中（重复按在中间/顶部/底部间循环） |
| `Enter` / `C-j` / `Tab` | 换行 / 换行并缩进 / 缩进当前行 |
| `C-d` / `Backspace`（`C-h`）/ `C-k` | 删除 / 行尾 kill |
| `M-d` / `M-Backspace` | 杀到下一个词尾 / 向前杀到上一个词首 |
| `C-@` `C-w` `M-w` `C-M-w` `C-y` `M-y` | mark / kill / copy / append-next-kill / yank / yank-pop |
| `C-x u` / `C-x U` | undo / redo |
| `M-x` | 执行命令（支持补全） |
| `C-g`（`Esc`） | 取消前缀 / 中断 |
| `C-x C-e` | eval-last-sexp |
| `M-.` | 跳到定义（匹配文件会自动启动 LSP） |
| `C-c C-j` | 在 point 处补全（LSP；需要关联文件且 LSP 会话运行中） |
| `C-c C-f` | 折叠或展开位置处的代码 |
| `C-c v i` / `C-c v v` / `C-c v r` / `C-c v t` / `C-c v d` | 插入 / 虚拟化 / 写回 / 切换 / 删除虚拟内容 |
| `C-c v n` / `C-c v p` | 下一个 / 上一个虚拟 region |
| `C-c v C-f/C-b/C-n/C-p/M-f/M-b`、`C-c v C-SPC` | 跨 region 移动 / 在位置处切换 region |
| `C-c h i` / `C-c h t` / `C-c h s` | 打开手册（按 `n` 进新手教程） / 打开新手教程 / 打开 Steel Scheme 入门 |
| `C-c h f` / `C-c h k` / `C-c h a` / `C-c h b` | describe-command / describe-key / apropos / 键位绑定 |
| `C-c h h` / `F1` | 显示帮助 |
| scm-mode：`C-j` / `M-;` | 换行并缩进 / 注释或取消注释 |
| scm-mode：`C-M-f` `C-M-b` `C-M-k` | sexp 前进 / 后退 / kill |
| scm-mode：`C-M-a` `C-M-e` `C-M-h` `C-M-SPC` | defun 首尾 / mark defun / mark sexp |
| scm-mode：`C-M-n` / `C-M-p` / `C-M-u` | 语法节点前进 / 后退 / 回到外层节点 |
| scm-mode：`C-M-x` / `C-c C-e` | eval-defun |
| scm-mode：`C-c C-r` / `C-c C-b` | eval-region / eval-buffer |
| scm-mode：`C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | 加载当前文件 / check-parens / 匹配括号 / 缩进 region |
| scm-mode：`C-c C-t` / `C-c C-s` | mark text object / mark symbol |
| scm-mode：`C-c C-f` | 折叠或展开位置处的代码 |
| `M-g n` / `M-g p` | 下一条 / 上一条诊断 |
| `M-g i` | 当前 buffer 的符号大纲（imenu，来自 LSP） |
| scm-mode：`C-c C-h` / `C-c C-d` | LSP hover / 诊断列表 |

## 开发

`xtask` 是构建和 CI 驱动，入口在 [`xtask/src/main.rs`](xtask/src/main.rs)，
`cargo xtask --help` 可查看全部命令。

| 命令 | 作用 |
|---|---|
| `cargo xtask build [--release]` | 构建 `zako` 可执行文件 |
| `cargo xtask run [--release] [-- 参数]` | 运行编辑器；编辑器参数放在 `--` 后面 |
| `cargo xtask test [--release]` | 运行 `cargo test --workspace` |
| `cargo xtask smoke` | headless 端到端测试（zako 集成测试） |
| `cargo xtask lsp-smoke` | 用 fake LSP server 验证诊断/定义/hover |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `docs --check` + `test` + `lsp-smoke` |
| `cargo xtask docs [--check]` | 生成 / 校验内置手册 |
| `cargo xtask dist` | 在 `dist/` 下构建发行归档 |
| `cargo xtask install` | release 构建并安装到本地用户目录，附带命令入口 |
| `cargo xtask version` | 打印工作区版本 |
| `cargo xtask fmt` | 格式化整个工作区 |
| `cargo xtask doctor` | 打印工具链、clang-cl、Python、core 目录、运行中实例的诊断 |

CI 在 Windows 和 Linux 上对 push `main`、PR 和手动触发运行
`cargo xtask ci --locked`。另有一个 MSRV job 用 Rust 1.90 运行
`cargo check --workspace --locked`。推送 `v<版本>` tag 会触发发布流程：tag 必须和
工作区版本一致，`cargo xtask ci --locked` 必须通过，随后在 Windows 和 Linux 上执行
`cargo xtask dist` 构建并冒烟测试归档，再把压缩包和 `SHA256SUMS` 发到 GitHub
Releases，发布说明取自 `CHANGELOG.md` 中对应版本的章节。每个归档包含二进制、
`lisp/`（不含 `lisp/tests`）、`docs/`、两份 README 和许可证。

`cargo xtask test` 覆盖 Rust 单元测试、通过无终端 `--batch`/`--load` 模式运行的
Scheme 断言，以及 `lisp/tests/<feature>/**/*.scm` 里的编辑器回归。Scheme 测试直接
调用命令，断言 buffer/point/光标/窗口/face 或整屏快照，keymap 绑定用
`lookup-key-exact` 断言。`crates/zako/tests/tui` 下的 TUI 测试运行在真实 PTY/ConPTY
上，注入少量按键以覆盖终端解码、keymap 查找、命令和绘制的联动。规则见
[`docs/testing.md`](docs/testing.md)。用 `--dump-frame=ansi` 查看颜色。fake LSP
server 场景由 `cargo xtask lsp-smoke` 单独运行，避免普通测试依赖 Python。

## 目录

```
crates/zako-core      rope buffer、grapheme、undo、marker、overlay、编码、window/frame
crates/zako-lang      tree-sitter grammar 注册表、解析、高亮、缩进、折叠与结构导航
crates/zako-lisp      Steel facade、native primitives、owner 线程运行时、扩展宿主
crates/zako-lsp-host  LSP 扩展：会话、文档同步、诊断、定义、hover、workspace edit
crates/zako-lsp       LSP stdio 传输、JSON-RPC、请求关联
crates/zako-render    FrameDisplay 快照与构建器
crates/zako-protocol  client/server 消息、查询与传输契约
crates/zako-tui       crossterm 终端守卫、按键规范化、绘制
crates/zako-platform  平台路径、数据/配置目录、daemon 端点、Steel home 解析
crates/zako           CLI 入口、参数解析、daemon 与会话接线
crates/zako-spike     历史 Steel/TUI spike，保留作终端行为回归参考
xtask                 构建/测试/CI/文档/发布驱动
docs                  手册与文档源文件
lisp/core             Scheme 用户态（命令循环、keymap、minibuffer、窗口、scm-mode、faces、LSP、手册阅读器）
lisp/doc              生成的手册数据（来自 docs/*.md）
lisp/tests            按功能分组的 Scheme 行为脚本、fixture、fake LSP server
```

## 文档

在 zako 里按 `C-c h i` 打开内置手册。第一页按 `n` 进入分页、可边读边操作的新手
教程（也可直接按 `C-c h t`）；按 `C-c h s` 打开 Steel Scheme 入门教程。每页只讲
一小步，`PageDown`/`PageUp`（或 `M-n`/`M-p`）翻页，`C-c q` 退出。其余部分是
原语、命令、Scheme API 和功能指南的速查参考，以及设计、架构、测试和协作章节。文档
源是 `docs/manual.md` 和它链接的各章文件，`cargo xtask docs` 把它们编译到
`lisp/doc`。

- 教程：[新手教程](docs/tutorial.md)（在编辑器里按 `C-c h i` 后按 `n`，或直接按
  `C-c h t` 打开）和 [Steel Scheme 入门](docs/scheme-tutorial.md)（或按
  `C-c h s`）
- 参考：[原语](docs/reference-primitives.md)、[命令](docs/reference-commands.md)、
  [Scheme API](docs/reference-scheme-api.md)
- 功能指南：[搜索](docs/isearch.md)、[替换](docs/query-replace.md)、
  [kill ring](docs/kill-ring.md)、[虚拟内容](docs/virtual-content.md)、
  [Dish](docs/dish.md)、[scm-mode](docs/scheme-mode.md)
- 架构与实现：[设计](docs/design.md)、[架构](docs/architecture.md)、
  [语言架构](docs/language-architecture.md)、[测试](docs/testing.md)、
  [协作模型与 daemon](docs/collaboration.md)
- 实现说明：[搜索](docs/isearch-internals.md)、
  [替换](docs/query-replace-internals.md)、
  [kill ring](docs/kill-ring-internals.md)、
  [虚拟内容](docs/virtual-content-internals.md)、
  [scm-mode](docs/scm-mode-internals.md)
- [更新日志](CHANGELOG.md)
- [手工验收清单](docs/acceptance.md)

`docs/` 下的文档目前以中文撰写。

## 贡献

欢迎通过 [GitHub Issues](https://github.com/dynamder/zako/issues) 和 pull request
报告问题、提出功能建议或提交改动。

提交改动前：

- 阅读 `docs/` 下的设计、架构和测试说明（目前以中文撰写）。
- 运行 `cargo xtask ci`（离线环境加 `--offline`）。
- 行为变化需要添加或更新测试，用户可见的变化需要同步更新文档。
- 保持提交聚焦，并使用 `feat:`、`fix:`、`docs:` 等 conventional commit 格式。

## 许可证

MIT — 见 [`LICENSE`](LICENSE)。
