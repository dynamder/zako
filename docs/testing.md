# 测试策略：headless 能测什么（Emacs 调研）

对应验收：[`acceptance.md`](acceptance.md)。本文回答三件事：Emacs 怎么做无显示测试、
zako 现在能测什么、哪些行为永远只能人测。

调研部分基于本机 Emacs 31.1 的实测（`-batch -Q`），不是只读文档。

## 0. 结论

1. Emacs 在 `--batch` 里跑的是**真的 Emacs**：同一套 keymap、命令循环、undo、窗口模型，
   只是没有显示。它不模拟编辑器，而是**给编辑器喂事件**。zako 的 `--keys` 同样跑真
   命令循环，现在也能喂 resize / mouse / focus / eval，并在任意步骤上观察完整帧。
2. 测试仍是三层：**命令层**（按键/命令回放）、**环境层**（确定性 buffer、窗口尺寸、
   夹具）、**观察层**（buffer/point/echo/窗口矩形/face/整屏快照）。三层都在 `.zkeys`
   里表达，不再需要单独的 Rust 测试框架。
3. batch 下**窗口内部变量不可靠**（2.3 实测），断言要打在**渲染结果**上。zako 的
   `FrameDisplay` 正好是这个东西：`window`、`face`、`cursor` 和 `snapshot` 都从它来。
4. 真终端恢复、IME 预编辑、真实鼠标捕获、拖拽 resize 抖动仍然只能人测（第 8 节）。

## 1. Emacs 的三层

### 1.1 命令层

- 入口：`emacs -batch -l ert -l my-tests.el -f ert-run-tests-batch-and-exit`，
  失败非零退出（实测退出码 1）。
- `execute-kbd-macro`：把键序列喂给真实命令循环，因此测的是**绑定**，不是函数。
- `ert-simulate-keys`：把键塞进 `unread-command-events`，并追加 3 个 `C-g` 兜底、
  设置 `executing-kbd-macro`，避免 minibuffer 在 batch 里读 stdin。
- `ert-play-keys`（Emacs 31 新增）：`(funcall (kmacro keys))`，配合选中 buffer 使用。
- `ert-simulate-command`：按命令循环的语义跑一个命令（pre/post-command-hook、
  `this-command`/`last-command`），不经过按键。

### 1.2 环境层

- `ert-with-test-buffer (:selected t)`：确定性 buffer + 选中窗口。
- `set-frame-size`：batch 里也生效。
- `ert-with-temp-directory` / `ert-resource-file`：临时目录与固定夹具。

### 1.3 观察层

- 直接断言 buffer/point：`(should (equal (buffer-string) "..."))`。
- echo area：`ert-with-message-capture` 把 `message` 输出收进字符串。
- 错误：`should-error`。
- 可见区：`window-start` / `window-end` / `pos-visible-in-window-p`——但见 2.3。
- 终端解码：`xt-mouse-tests.el` 把 SGR 鼠标转义序列塞进 `unread-command-events`，
  再 `read-key`，直接测"字节 → 事件"这一层。

## 2. 本机实测（Emacs 31.1）

### 2.1 环境

| 项 | 结果 |
|---|---|
| frame / body | 80x25 / 80x23（body = frame 减去 mode-line 与 echo area） |
| `(set-frame-size nil 100 30)` | 生效，body 变 100x28 |
| `ert-play-keys` / `ert-with-test-buffer` / `ert-simulate-keys` / `ert-with-message-capture` | 均可用（需 `require 'ert-x`） |
| `execute-kbd-macro` 在 temp buffer 打 `hello C-a C-f` | text=`"hello"`，point=2 |
| 失败测试的批处理退出码 | 1 |

### 2.2 滚动的语义（100 行、body 28 行）

| 操作 | window-start 行 | point 行 |
|---|---|---|
| 初始 | 1 | 1 |
| `C-v` | 22 | 22 |
| `C-v` ×2 | 32 | 32 |
| `M-v` | 1 | 23 |

关键不是数字，而是**方向**：`C-v` 移动的是窗口，point 只在被甩出视口时才跟着走。
zako 已经按这个语义实现，并用 `d5-scroll.zkeys` 固定。

### 2.3 caveat：batch 的窗口变量不可信

同一轮实测里 `window-end` **恒为 buffer 末尾**（101），即使 `(window-end nil t)`
强制更新；`window-start` 的跳变也不符合"一屏减重叠"的预期；`pos-visible-in-window-p`
会返回 nil 而 point 明明在视口内。batch 没有真正的 redisplay，窗口簿记是近似的。

zako 直接断言 `FrameDisplay`：`--dump-frame` 出来就是屏幕上那几行，另外还能断言
`expect-window`、`expect-cursor`、`expect-face` 和整屏 `snapshot`。

## 3. 映射到 zako

| Emacs | zako 现状 | 说明 |
|---|---|---|
| `-batch` | `--batch` / `--keys` | `--batch` 跑纯 Scheme 测试；`--keys` 跑 session |
| `execute-kbd-macro` | `.zkeys` 裸 chord / `text:` | 走真 keymap |
| `ert-play-keys` + 选中 buffer | `open:` / `eval: (find-file ...)` | 可在时间线任意位置打开 |
| `set-frame-size` | `size:` / `resize:` | 走真实 `Resize` 事件与 relayout |
| `should` 断言 | `expect-*` / `assert` 式 `eval:` | 见第 4 节 |
| `ert-with-message-capture` | `expect-echo` / `expect-minibuffer` | 来自 `Chrome` |
| `window-start` / `pos-visible-in-window-p` | `expect-frame-row` / `expect-cursor` / `snapshot` | 断言渲染结果，不碰视口簿记 |
| `ert-with-temp-directory` | `eval: (make-directory ...)` / 夹具 | 脚本里直接建 |
| 终端原始解码 | `zako-tui::input` 单测 | 不经过 `.zkeys` |

## 4. `.zkeys` 语法（已实现）

脚本逐行解析，空行和 `#` 注释忽略。每一行是一个**步骤**，按书写顺序执行：

- 事件：按键 / `text:` / `paste:` / `resize:` / `mouse:` / `focus:`
- 动作：`open:` / `eval:` / `sleep:`
- 断言：`expect-*` / `snapshot:`

断言在它出现的位置求值，不按"第几个事件"计数。`eval:` 占用一个步骤位，后面的断言
一定在它执行完之后才跑。

### 4.1 输入与动作

| 指令 | 含义 |
|---|---|
| `text: "abc"` | 逐字符送 key press（等价于输入法上屏的 ASCII 文本） |
| `paste: "a\nb"` | 送一次 `Paste` 事件；支持 `\n` `\t` `\\` `\"` |
| `C-v` / `M-x` / `C-x C-f` | 裸 chord，`kbd` 语法，一行可写多个 chord |
| `size: 100x30` | 初始尺寸；实现为时间线上的 `Resize` 事件 |
| `resize: 40x20` | 运行中改尺寸，立即 relayout |
| `mouse: X Y kind` | `kind` 为 `down/up/drag/move/scroll-up/scroll-down/scroll-left/scroll-right`；X/Y 从 1 开始 |
| `focus: in` / `focus: out` | 焦点事件 |
| `open: PATH` | `(visit-file PATH)` + `(set-auto-mode)`，可在任意位置出现 |
| `eval: "(expr)"` | 在命令循环屏障处执行一个 Scheme 表达式；错误带脚本行号 |
| `sleep: 50` | 等 50 ms；也接受 `50ms` |

CLI 侧还有 `--init FILE`：在命令循环前加载用户 init（`--keys`/`--batch`）。
init 的错误会进 echo area，但不会阻止启动，和 TUI 一致。

`open:` 之前 `%find-file` 只建 buffer，`set-auto-mode` 才会按扩展名启用 major mode。
需要更复杂的 setup 时直接 `eval:`，比如：

```text
eval: "(make-directory \"target/tmp\")"
eval: "(%set-display-option! \"truncate-lines\" 1)"
```

`eval:` 一次只读一个表达式；多条用 `(begin ...)`。它通过
`InputEvent::Async { topic: "zako-session/eval" }` 交给 Scheme 处理器执行，因此
不会在 Steel 已经执行命令时重入引擎。

### 4.2 断言

| 指令 | 含义 |
|---|---|
| `expect-buffer: "..."` | 当前 buffer 全文 |
| `expect-line: N "..."` | 第 N 行（1 起），不含换行 |
| `expect-point: L:C` | point 的行列，和 mode-line 一致 |
| `expect-cursor: COL:ROW` | 光标在屏幕上的 1-based 单元（列:行） |
| `expect-frame-row: N "..."` | 渲染后第 N 行的文本；左右分屏会拼成一行 |
| `expect-mode-line: "..."` | 选中窗口的 mode-line |
| `expect-echo: "..."` | echo area；`""` 表示没有消息 |
| `expect-echo-prefix: "..."` | echo area 的前缀，用于带路径/错误详情的消息 |
| `expect-minibuffer: "..."` | `prompt + input`；`""` 表示没打开 |
| `expect-window: ...` | 窗口矩形、buffer、选中状态 |
| `expect-face: R C NAME` | 屏幕第 R 行第 C 列（1 起）的 face 名 |
| `snapshot: NAME` | 整屏基线比较/生成 |

`expect-window` 语法：

```text
expect-window: INDEX X:Y WxH "buffer-name" [selected|unselected]
```

例如 `expect-window: 2 41:1 40x23 "*scratch*" selected`。窗口按 `FrameDisplay`
里的顺序编号，X/Y 从 1 开始；`selected` 省略时只比较矩形和 buffer。

`expect-face` 对 buffer 文本、mode-line、echo、minibuffer 都有效。例如：

```text
expect-face: 1 1 delimiter
expect-face: 1 2 keyword
expect-face: 23 1 mode-line
expect-face: 24 1 echo
```

`snapshot` 的文件位置是脚本同目录下的
`snapshots/<脚本名>.<名字>.frame`，例如
`lisp/tests/sessions/snapshots/ui-layout.narrow.frame`。可以用 `--snapshots DIR`
覆盖目录。

### 4.3 快照与 `--bless`

`.frame` 是纯文本、可 diff 的语义快照：

```text
# zako frame snapshot v1
size 40x20
cursor 1 10
window 1 1:1 40x9 unselected "*scratch*"
window 2 1:10 40x10 selected "*scratch*"
row 9 " *scratch*  Scheme  L1:1  -"
face 9 1 27 mode-line-inactive
...
```

- 首次生成或有意修改：`zako --keys script.zkeys --bless`
- CI / 日常：`zako --keys script.zkeys`，基线不一致退出码 1
- 只有一个 `snapshot:` 不够时，可以在一份脚本里写多个不同名字。

`--bless` 只写显式指定的快照，不会碰 inline `expect-*`。基线应当和脚本一起提交；
CI 从不使用 `--bless`。

### 4.4 失败现场

断言失败时：

- 错误信息带 `脚本:行:`，以及期望/实际；
- 完整帧写到 `target/zako-sessions/<脚本名>/actual.frame`（快照格式）和
  `actual.txt`（带行号）；`failure.txt` 是错误文本；
- 终端里会打印 `完整帧: ...` 路径。

`eval:` 错误的格式是 `脚本:行: eval: 消息`；`open:` 失败也走这里。

### 4.5 人类检查

不需要开 TUI 也能看颜色：

```powershell
target\debug\zako.exe --keys lisp\tests\sessions\ui-faces.zkeys --dump-frame=ansi
```

`--dump-frame` 仍然输出纯文本；`--dump-frame=ansi` 用 TestBackend 重放 `paint`，
所以颜色/背景和真终端一致。

## 5. 异步与时序

这是这一轮最重要的结构改动。

### 5.1 旧行为

`run_headless` 曾把脚本事件**一次性**灌进同一个 channel，`%post-async` 也发到
同一个 channel。于是 LSP 诊断永远排在所有剩余按键后面，`sleep` 也救不回来。

### 5.2 现在

- 脚本步骤保存在 `Session` 游标里，不再预灌 channel；
- `Runtime` 有两条来源：TUI 输入 `input`、后台事件 `async_rx`；
- `%next-event` 的顺序：
  1. 先取一条已到达的 async 事件（交回 Scheme 的 `next-event` 分发）；
  2. 推进一个脚本步骤；`Check` 立即求值，`Sleep` 睡完让出，`Eval` 变成 async
     eval 事件，`Event` 返回给命令循环；
  3. 脚本结束且存在 session 时返回 `Quit`；
  4. TUI 没有 session，就在 `input`/`async` 上 `select!`，100 ms tick 检查 quit。
- 因此断言总能看到"到此刻为止已经到达的 async 全部被分发之后"的状态。
  `sleep: N` 是给后台线程留的确定性窗口。

一次完整的异步用例：

```text
eval: "(on-async 'ping (lambda (payload) (message (string-append \"got \" payload))))"
eval: "(%post-async \"ping\" \"pong\")"
expect-echo: "got pong"
sleep: 5
expect-echo: "got pong"
```

`wait-until:` 还没有做；需要等条件时用 `sleep:` + 断言，或直接 `eval:` 写循环。
整脚本超时也还没加，长命令仍靠 `C-g`/外部超时。

## 6. 实现位置

- 解析：`crates/zako-lisp/src/session/parse.rs`
- 断言求值：`crates/zako-lisp/src/session/check.rs`
- Session 游标与快照路径：`crates/zako-lisp/src/session.rs`
- 屏幕合成 / face 查找 / 快照文本：`crates/zako-lisp/src/session/frame.rs`
- 步骤游标、快照读写、失败产物：`crates/zako-lisp/src/runtime.rs`
- 事件泵与双 channel：`crates/zako-lisp/src/native/events.rs`
- headless 入口：`crates/zako-lisp/src/owner.rs`（`run_headless`）
- CLI：`crates/zako/src/main.rs`
- 渲染文本/ANSI：`crates/zako-tui/src/lib.rs`
- 端到端测试：`crates/zako/tests/headless.rs`，遍历 `lisp/tests/sessions/*.zkeys`

`cargo xtask test` 会跑全部 session 脚本，并给子进程注入
`STEEL_HOME=target/steel-home`；直接 `cargo test` 没有这层保护。`cargo xtask
smoke` 只跑 `zako` 的 headless 集成测试。

## 7. 覆盖对照（2026-12-09）

截至本轮：**68 个 session 脚本、27 个 Rust headless 集成测试、9 份整屏 `.frame` 快照**。
`lisp/tests/sessions/*.zkeys` 覆盖验收清单的这些项：

| 验收项 | 脚本 |
|---|---|
| A1 首帧 | `a1-first-frame.zkeys` |
| A2 退出前询问 / 放弃 / 保存 | `a2-quit-modified-prompt.zkeys`、`a2b-quit-discard.zkeys`；保存路径见 Rust `quit_prompt_can_save_a_modified_file` |
| A5 `--panic` 的边界 | Rust `panic_requires_a_real_terminal`、`panic_is_rejected_in_headless_modes` |
| B1 CJK 输入 | `b1-cjk-input.zkeys` |
| B2/B7 emoji / ZWJ / ambiguous width | `b2-width.zkeys` |
| B3 组合字符 | `b3-combining-cluster.zkeys` |
| B4 删除 cluster | `b4-delete-zwj.zkeys` |
| B5 移动单位 | `b5-movement.zkeys`、`movement.zkeys` |
| B6 超长行 hscroll | `b6-hscroll.zkeys`、`b6b-scroll-back.zkeys` |
| C3 粘贴换行 / 撤销 | `paste.zkeys`、`paste-cjk.zkeys` |
| C4 方向键 / 鼠标管线 | `c4-arrow-keys.zkeys`、`mouse-focus.zkeys` |
| C5 focus 事件管线 | `mouse-focus.zkeys` |
| C6 resize | `ui-layout.zkeys`、`minibuffer-edit.zkeys` |
| C7 `C-g` 取消 | `c7-cg-cancel.zkeys` |
| D1 自插入 / 换行 / Tab | `editing-basic.zkeys`、`fundamental-tab.zkeys`、`scm-newline.zkeys` |
| D2 undo / redo | `undo.zkeys`、`undo-redo.zkeys` |
| D3 kill / yank / region | `d3-mark.zkeys`、`region-copy.zkeys`、`kill-line.zkeys`、`kill-yank.zkeys` |
| D4 mark 语义 | `d4-mark-reverse.zkeys`、`mark-cleared.zkeys` |
| D5 翻页与首尾 | `d5-scroll.zkeys` |
| D6 recenter | `recenter.zkeys` |
| E1 打开 UTF-8 | `e1-open-file.zkeys` |
| E2 修改标志与保存 | `files-save.zkeys` |
| E3 CRLF 往返 | `lisp/tests/encoding/crlf.zkeys` + Rust `crlf_roundtrip_keeps_line_endings` |
| E4 GBK 往返 | `lisp/tests/encoding/gbk.zkeys` + Rust `gbk_roundtrip_keeps_encoding` |
| E5 UTF-16LE+BOM 往返 | `lisp/tests/encoding/utf16.zkeys` + Rust `utf16le_bom_roundtrip_keeps_encoding` |
| E6 未命名 buffer 保存 | `files-untitled-save.zkeys` |
| E7 `C-x C-w` 另存 | `files-write-as.zkeys` |
| E8 打开不存在的路径 | `files-open-missing.zkeys` |
| E9 `C-x b` / `C-x k` | `buffers-switch-kill.zkeys` |
| E10 写权限 / 写失败 | `files-write-error.zkeys` |
| F1 分屏 | `f1-split.zkeys`、`ui-layout.zkeys`、`ui-side-by-side.zkeys` |
| F2 切窗口 | `ui-layout.zkeys`、`ui-side-by-side.zkeys` |
| F3 关窗口 | `f1-split.zkeys`、`window-delete.zkeys` |
| F4 窄终端 | `ui-layout.zkeys` |
| F5 mode-line 内容 / 选中态 face | `mode-line.zkeys`、`mode-line-cjk.zkeys`、`p3-mode-line.zkeys` |
| G1 补全 | `g1-mx-completion.zkeys`、`completion-errors.zkeys` |
| G2 `M-x view-messages` | `messages.zkeys` |
| G3 未知命令 | `minibuffer-echo.zkeys` |
| G4 取消 | `c7-cg-cancel.zkeys`、`minibuffer-cancel.zkeys` |
| G5 minibuffer 编辑 / 可观测状态 | `ui-chrome.zkeys`、`minibuffer-edit.zkeys`、`p3-minibuffer.zkeys` |
| G6 求值错误 | `eval-error.zkeys` |
| H1 `C-x C-e` | `h1-eval-last-sexp.zkeys` |
| H2 `define-command` | `messages.zkeys` |
| H3 `load-file` / `C-c C-l` | `load-file.zkeys`、`load-current.zkeys` |
| H5 `*messages*` | `messages.zkeys` |
| H6 用户 init 文件 | `lisp/tests/init/init-loaded.zkeys`、`init-error.zkeys` + Rust `init_file_is_loaded_in_headless_mode`、`init_errors_are_visible_and_do_not_stop_startup` |
| I1 自动启用 scm-mode | `e1-open-file.zkeys`、`ui-faces.zkeys` |
| I2 缩进规则 | `scm-newline.zkeys`、`scm-indent-region.zkeys`、`scm-test.scm` |
| I3 Enter / `C-j` | `scm-newline.zkeys` |
| I4 electric pair | `i2-electric-pair.zkeys`、`i4-electric-pair.zkeys` |
| I5 注释 | `i3-comment.zkeys`、`scm-comment.zkeys` |
| I6 sexp / defun 导航 | `scm-sexp.zkeys`、`scm-defun.zkeys` |
| I7 节点导航 | `scm-nodes.zkeys` |
| I8 check-parens | `scm-parens.zkeys` |
| I9 match-paren | `scm-parens.zkeys` |
| I10 indent-region | `scm-indent-region.zkeys` |
| I11 求值命令 | `scm-eval-keys.zkeys` |
| J1 配色 | `ui-faces.zkeys`、`p3-highlight.zkeys` |
| J3 滚动稳定 | `scroll-stable.zkeys` |
| J4 大文件阈值 | `lisp/tests/big/big.zkeys` + Rust `large_files_disable_highlighting` |
| J5 语法边界 | `highlight-edges.zkeys` |
| K1/K2/K3/K4/K7 LSP（含 severity 1/2/3 与 task 表） | `lisp/tests/lsp/lsp-session.zkeys` + Rust `lsp_session_covers_diagnostics_definition_and_hover` |
| K5 未安装 server | `lisp/tests/lsp/missing-server.zkeys` + Rust `missing_lsp_server_is_reported` |
| L1 exe + `lisp/` 分发 | Rust `distributed_binary_finds_core_next_to_itself` |
| L2 缺 core | Rust `missing_core_is_a_clear_error` |
| L3 `ZAKO_CORE_DIR` / `--core` 覆盖 | Rust `core_override_is_used` |
| 帧 / mode-line / minibuffer / echo | `frame.zkeys`、`mode-line.zkeys`、`minibuffer-echo.zkeys`、`ui-chrome.zkeys` |
| 异步 / eval / in-band open | `session-eval.zkeys` |
| 同步/异步任务、取消、完成状态 | `p3-tasks.zkeys` |
| 光标移动 + 宽字符显示列 | `p3-cursor.zkeys` |
| mark / region / yank | `p3-mark.zkeys` |

### Rust 集成测试

`crates/zako/tests/headless.rs` 还直接覆盖了这些无法只靠 `.zkeys` 表达的场景：

| 测试 | 覆盖 |
|---|---|
| `panic_requires_a_real_terminal` / `panic_is_rejected_in_headless_modes` | A5 的 CLI 边界 |
| `quit_prompt_can_save_a_modified_file` | A2 的保存分支 |
| `crlf_roundtrip_keeps_line_endings` / `gbk_roundtrip_keeps_encoding` / `utf16le_bom_roundtrip_keeps_encoding` | E3/E4/E5 的字节级往返 |
| `large_files_disable_highlighting` | J4 的 500k 阈值 |
| `lsp_session_covers_diagnostics_definition_and_hover` | K1-K4、K7，需要 Python fake server |
| `missing_lsp_server_is_reported` | K5 |
| `distributed_binary_finds_core_next_to_itself` / `missing_core_is_a_clear_error` / `core_override_is_used` | L1-L3 |
| `snapshot_bless_then_compare` / `check_failure_writes_an_artifact` | 快照与失败产物 |

### 写用例时顺手修掉的 bug

- **C4**：方向键完全没绑定——终端把滚轮翻译成方向键时，echo 刷 `Up is undefined`。
  现在 `Up/Down/Left/Right` 绑到移动命令。
- **C7**：`(error "Quit")` 经 `%value->string` 变成 `Error: Generic:  Quit`，
  与 `"Quit"` 比较失配，echo 里出现错误串。现在格式化时剥掉 Steel 的
  `Error: <Kind>: ` 头。
- **D5**：`C-v`/`M-v` 现在是滚动视图（保留 2 行重叠），point 只在被甩出视口时
  才夹进来。
- **B6**：两处。hscroll 向左对齐到 grapheme 起点；point 回到视口时放得下就归零，
  放不下就居中。
- **A2**：退出前会询问未保存 buffer（`save-buffers-kill-emacs`）。未命名 buffer
  在用户答 `y` 后必须输入保存路径；路径为空则取消退出。自动测试：
  `a2-quit-modified-prompt.zkeys`、`a2b-quit-discard.zkeys`、
  `a2c-quit-save-unnamed-cancel.zkeys`、`a2d-quit-save-unnamed.zkeys`。
- **I3**：Enter 在未闭合字符串/注释里仍会缩进。`scm-indent-column` 现在先问
  `%parse-partial-sexp`（由 tree-sitter 的 `string`/`comment` 节点和 ERROR 里的
  未闭合 opener 判定），字符串/注释里的 Enter、C-j、Tab、indent-region 都不再动缩进。
- **语法导航**：手写 `zako-core::syntax` 已删除；`scan-sexps`、`matching-paren`、
  `defun-bounds`、`sexp-before`、`check-parens` 全部基于 tree-sitter。回归：
  `scm-test.scm` 里的 trailing comment / `#;` 用例，以及 `zako-lang::sexp` 单测。
- **E10**：`C-x C-w` 写失败时会把 buffer 改名为目标路径。`save_as` 现在写成功后才
  更新 `file/name`，失败保持原名。
- **K7**：`lsp-stop` 后诊断仍留在 buffer。现在 stop 会清空所有 buffer 的诊断。

### 还没自动化的

- **H4** `load-current-file` 的模块缓存语义：Steel 已加载模块不会重复求值，这是
  已知限制，不希望用测试把它固化。
- 真终端 / IME / 鼠标行为 / 性能，见第 8 节。

## 8. 永远只能人测的

- alternate screen 进入/退出、panic 之后的真实终端状态（`--panic` 只能由人看）；
- IME 候选框位置与预编辑；
- 真实鼠标捕获：当前编辑器对 `mouse` 事件仍是 no-op，`mouse:` 只固定“不崩、不误触”
  的管线；点击/拖拽选区是另一个 feature；
- 拖拽 resize 的抖动、字体/emoji 宽度偏差；
- 输入手感与性能（大文件连续输入、LSP 同步等待的可感知延迟）。

## 9. 后续

1. `wait-until: "<expr>" timeout: N`：条件轮询，替代固定 `sleep`。
2. 整脚本超时：`--timeout`，防止 `eval:` 死循环把 CI 挂死。
3. 多行 `eval:` 块（heredoc 风格），减少 `(begin ...)`。
4. 录制：`--record` 把一次 TUI 会话存成 `.zkeys`，降低写 UI 用例的成本。
5. 覆盖率：新验收项继续落成 session；目前明确剩下 H4 的模块缓存语义和真终端项。

## 参考

- [ERT: Running Tests in Batch Mode](https://www.gnu.org/software/emacs/manual/html_node/ert/Running-Tests-in-Batch-Mode.html)
- [ERT: Helper Functions](https://www.gnu.org/software/emacs/manual/html_node/ert/Helper-Functions.html)
- [ert-x.el 源码](https://raw.githubusercontent.com/emacs-mirror/emacs/master/lisp/emacs-lisp/ert-x.el)
- [xt-mouse-tests.el](https://raw.githubusercontent.com/emacs-mirror/emacs/master/test/lisp/xt-mouse-tests.el)
- [Frame Size](https://www.gnu.org/software/emacs/manual/html_node/elisp/Frame-Size.html)
