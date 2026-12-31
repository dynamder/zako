# 测试策略：原语、命令与显示

需要人工确认的终端行为，见仓库里的 `docs/acceptance.md`；这份清单不嵌入手册。

## 0. 分工

| 层 | 位置 | 测什么 |
|---|---|---|
| 原语 | `cargo test`（各 crate 单测） | 编码、grapheme、undo、tree-sitter、终端解码、协议序列化 |
| 命令 | `lisp/tests/<feature>/*.scm`，经 `zako --load` 跑 | 编辑器行为：buffer、point、mark、窗口、face、命令返回值 |
| 集成 | `crates/zako/tests/headless/` | CLI、daemon、文件编码、LSP、core 查找 |
| TUI | `crates/zako/tests/tui/` | daemon + 真 PTY：挂载、CLI eval 推送、键盘/提示符/分屏、整屏快照、退出恢复 |
| 人工 | TUI | IME、鼠标捕获、拖拽 resize、手感 |

**命令语义仍由直接调用业务函数覆盖。** 命令就是函数，测试直接调用它并传参数；按键
只是快捷方式，由 `keymap.scm` 用 `lookup-key-exact` 断言绑定。

驱动 prompt/补全循环的脚本是例外：它们可以重绑 `%next-event` 喂入少量有界的按键
事件，但必须在结束时恢复原绑定。

TUI 端到端同样经 PTY 注入少量按键（字符、`C-q`、`C-x C-f`、`C-g`、`C-x 3`），
专门验证终端解码、keymap、命令和 paint 串起来的结果；其余 TUI 用例的输入仍通过
CLI eval 驱动。

## 1. 命令 API

每个交互命令由两部分组成：

```scheme
;; 业务函数：参数齐全，不做 I/O，缺参由调用方处理
(define (find-file path) ...)
(define (save-buffers-and-quit answer paths) ...)

;; 交互包装：只负责 prompt，然后调用业务函数
(define (find-file-interactive)
  (find-file (read-from-minibuffer "Find file: " "")))
```

约定：

- 业务函数不调用 `read-from-minibuffer` / `completing-read`。
- 缺参数是函数的错误返回，由调用方决定是否 prompt。
- 交互包装统一 `*-interactive`，在 `register-command!` 里注册。
- 测试调用业务函数，例如 `(find-file "x")`、`(write-file "p")`、
  `(save-buffers-and-quit "n" '())`。

需要“函数告诉调用方还差什么”的场景用返回值表达，例如
`save-buffers-and-quit` 返回 `'quit`、`'canceled`、`(needs-path BUFFER)` 或
`(stale BUFFER)`；交互包装看到 `needs-path` 才去 prompt，看到 `stale` 确认后
force 保存并重试。`kill-buffer` 对已修改 buffer 返回 `#f` 并保留 buffer，
`kill-buffer-force` 才真正删除。

isearch 是按这个约定拆的：`isearch-forward` / `isearch-backward`（以及
`isearch-forward-regexp` / `isearch-backward-regexp`）是读按键的交互循环；
`search-forward` / `search-backward`（以及 regexp 版本）是不回绕、不建 overlay 的
业务函数；`isearch-transition` 只读 buffer、返回新状态，供脚本直接断言。
真实按键路径由 TUI PTY 覆盖。

query-replace 同理：`query-replace` / `query-replace-regexp` 读按键并逐匹配提示；
`query-replace-all`、`query-replace-case-action`、`query-replace-expand-regexp` 是
可直接断言的非交互辅助函数。

## 2. 命令级脚本

### 2.0 目录与命名

`lisp/tests/` 本身就是编辑器行为测试根目录，功能目录直接放在这里；新增脚本放进
行为所属的功能目录：

| 目录 | 覆盖 |
|---|---|
| `editing/` | 插入/删除、移动、undo、mark/region、kill/yank、electric pair、注释 |
| `input/` | 终端输入、paste、CJK 输入路径 |
| `unicode/` | CJK、宽字符、组合字符、ZWJ、grapheme 边界 |
| `files/` | 打开、保存、write-as/stale、编码、load-file |
| `buffers/` | 创建、切换、kill、buffer 命名 |
| `windows/` | 分屏、删除、布局、mode-line |
| `display/` | 帧、face、高亮、滚动、光标、chrome |
| `diagnostics/` | 诊断列表、导航、过期与空状态 |
| `doc/` | 手册节点、导航、链接、分页教程与只读渲染 |
| `minibuffer/` | prompt、补全、`M-x`、messages |
| `scheme/` | eval、keymap、命令分发、task、process |
| `scm-mode/` | Scheme 模式的缩进、导航、求值、注释 |
| `search/` | isearch、query-replace |
| `session/` | 首帧、退出/保存、eval 错误与边界 |
| `lsp/` | LSP 会话、workspace edit、恶意/异常 server |
| `virtual/` | 虚拟文本、折叠、span 编辑 |
| `dish/` | Dish 目录列表、标记、排序、文件操作、导航与提示补全 |
| `issues/` | 按 issue 编号的回归脚本；由 `crates/zako/tests/issues_*.rs` 或专用测试目标加载 |

命名规则：

- 功能目录里的文件名是 `<subject>-<behavior>.scm`，全小写 kebab-case，描述行为而不是缺陷编号。
- 不用审计编号、里程碑字母或 `BUG` 前缀；缺陷已修好后它就是回归测试。
- `issues/` 是唯一例外：文件名按 `<issue>-<subject>-<behavior>.scm` 编号，便于对照 issue。
- 脚本里的 `(test-start "<id>")` 与文件名对应（`issues/` 用去掉编号前缀的 stem），日志可直接对应。
- 一个脚本只测一组相关行为；公共断言放在 `lisp/tests/harness.scm`。
- 跨功能的缺陷放进它所验证的功能目录，不另建“缺陷”或“审计”目录。

根目录的 `core-test.scm`、`scm-test.scm`、`lsp-smoke.scm` 是独立的 batch 入口，不由
行为 runner 执行。runner 只遍历功能子目录，并跳过 `fixtures/` 与 `snapshots/`；首行以
`;;; IGNORED:` 开头的脚本也跳过并打印原因，由对应的 `issues_*` 测试目标显式加载。

一个脚本是普通 Scheme 文件，测试前先加载 `harness.scm`：

```powershell
target\debug\zako.exe --load lisp/tests/harness.scm --load lisp/tests/editing/basic.scm
```

脚本在 CLI eval 的私有 context buffer 里执行。私有 context buffer 不进入共享窗口，
也不出现在 `buffer-list`/`find-buffer`/补全中。要观察真实窗口/帧，先切到一个 Shared
buffer（如 `*scratch*` 或 `(get-buffer-create ...)` 创建的 buffer），再用
`%session-focus-buffer!` 把它放进选中窗口；普通 `set-buffer` 只切换 eval context。

### 2.1 断言

| helper | 含义 |
|---|---|
| `check` | 通用相等断言 |
| `check-buffer` | 当前 buffer 全文 |
| `check-line` | 第 N 行（1 起） |
| `check-point` | point 的 1-based 行列 |
| `check-echo` / `check-echo-prefix` | echo area |
| `check-minibuffer` | `prompt + input` |
| `check-mode-line` | 选中窗口 mode-line（会先 `refresh-modelines`） |
| `check-window` | 窗口矩形、buffer、选中态 |
| `check-face` | 屏幕 1-based 行列的 face 名 |
| `check-cursor` | 屏幕光标 |
| `check-frame-row` | 渲染后第 N 行文本 |
| `file-text` | 读取文件到临时 buffer 后取文本 |

失败时 `error` 带实际值；CLI 退出码非 0，`headless/scheme.rs` 汇总失败脚本。

### 2.2 观察层

- 帧：`%frame-text`、`%frame-row`、`%frame-face`、`%frame-cursor`、
  `%frame-snapshot`。
- 窗口：`window-list`、`%window-rect`、`%window-modeline`。
- 私有 buffer：`%buffer-list` 只列出 Shared buffer；`%buffer-find` 只按名字找
  Shared buffer。

### 2.3 整屏快照

`check-snapshot` 把 `%frame-snapshot` 的文本和
`lisp/tests/snapshots/<name>.frame` 比较。基线是纯文本、可 diff：

```powershell
target\debug\zako.exe --eval "(%frame-snapshot)" |
  Out-File -Encoding utf8 lisp\tests\snapshots\first-frame.frame
```

第一次生成时去掉输出末尾多余的空行；提交基线和脚本。快照只用于稳定、整屏的
用例（首帧），其余断言用 `check-frame-row` / `check-face` 更易定位。

### 2.4 夹具

- 纯文本 fixture 与三个 fake LSP server（`fake-lsp.py`、`hostile-lsp.py`、
  `echo-lsp.py`）放 `lisp/tests/fixtures/`。
- 二进制编码、超大文件由 Rust 测试先写进 `target/`，再调用对应脚本；
  脚本用 `file-exists?` 判断是否执行，这样单独跑整个目录也不会失败。
- 临时目录统一 `target/`，CI 不提交。
- 需要 workspace 外路径的夹具（如 LSP 越界写入用例）用 Rust 测试写进
  `ZAKO_HOST_TEMP` 指向的目录：`cargo xtask` 把 `TMP`/`TEMP` 钉在 `target/tmp`
  后仍在 workspace 内，所以另记原始临时目录；裸 `cargo test` 直接用系统临时目录。

### 2.5 LSP

`lisp/tests/lsp/session.scm` 和 `missing-server.scm` 检查
`ZAKO_LSP_COMMAND`；Rust 测试设置 `ZAKO_LSP_*` 后调用它们，没有环境变量时脚本
直接跳过。

其余 `lisp/tests/lsp/*.scm` 不靠这些变量：脚本用 `test-lsp-start` 定义语言 profile，
并把 `lisp/tests/fixtures/hostile-lsp.py` 当 server 拉起；server 的模式由脚本参数
决定（`bomb`、`seq-inserts`、`exfil`、`wipe`、`silent`、`deep` 等），行为记录到
脚本自己的 `target/tests/<case>/lsp.log`，断言直接读这个日志。Rust 测试负责设置
`ZAKO_TEST_PYTHON` / `ZAKO_TEST_SECRET_*`，没有 Python 时跳过 LSP 用例。

普通测试通过 Scheme 配置关闭自动启动：`lisp/tests/harness.scm`、`core-test.scm`、
`scm-test.scm` 设置 `(set-box! *lsp-auto-start* #f)` 并运行 `after-init-hook`，daemon 与
TUI 测试在隔离配置目录的 `init.scm` 中写入同样的 `set-box!`，避免普通脚本打开 `.scm`
buffer 时意外拉起真实语言服务器。自动启动用例默认开启，或显式写入
`(set-box! *lsp-auto-start* #t)`（`headless::lsp::lsp_auto_starts_without_manual_start`、
`headless::lsp::lsp_auto_start_can_be_disabled_in_scheme_init` 与
`issues_daemon_visibility::lsp_auto_start_publishes_diagnostics_while_idle`）。

## 3. 异步

`%next-event` 的顺序：

1. 已到达的 async 事件先返回；
2. 再处理 client mailbox；
3. 都没有就阻塞等待；100 ms tick 检查 quit、轮询扩展（自动启动/文档同步/LSP 通知），扩展报告模型变化时提交新帧。

`session/eval-barriers.scm` 直接调用 `%next-event` + `dispatch-async!`
验证顺序；不需要按键，也不需要 `sleep` 的固定窗口。

## 4. 集成测试（`headless/` 与 `tui/`）

`crates/zako/tests/headless/` 按功能分文件，进程与 daemon helper 在 `harness.rs`，
workspace 定位在共享的 `support.rs`：

| 文件 | 覆盖 |
|---|---|
| `cli.rs` | REPL、`:version`、一次性 `--eval` / `--query` |
| `core.rs` | core 查找、`--init`、`--panic` 边界 |
| `daemon.rs` | daemon 私有 context、client 隔离、中断恢复、生命周期（无 daemon、重复 daemon、握手超时、session 退出） |
| `display.rs` | 大文件关闭高亮、`--dump-frame=ansi` |
| `files.rs` | CRLF / GBK / UTF-16LE 字节级往返 |
| `lsp.rs` | Python fake server、缺失 server |
| `scheme.rs` | `core-test.scm`、`scm-test.scm`、遍历功能子目录中的脚本 |
| `session.rs` | 退出保存、CLI 私有 context buffer |
| `tui/` | 真 PTY 下的 TUI 端到端（见 4.1） |

其余覆盖点：

| 测试 | 覆盖 |
|---|---|
| `scheme::behavior_scripts_pass` | 遍历 `lisp/tests/<feature>/**/*.scm` |
| `session::cli_eval_uses_a_private_context_buffer` | 多 client 私有 context |
| `daemon::daemon_serves_private_context_to_remote_clients` | daemon、`tcp://`、私有 buffer、Detach |
| `daemon::private_buffers_are_not_reachable_from_other_clients` | 按 id 猜私有 buffer 不可读/改/杀 |
| `lsp::*` / `core::*` / `files::*` | 见上表 |

### 4.1 TUI 端到端（PTY）

`crates/zako/tests/tui/` 是唯一依赖真终端的自动化测试，`main.rs` 只放用例，
`harness.rs` 负责 daemon/PTY/屏幕：

- 起 `zako --daemon`，端点用 `tcp://127.0.0.1:0`；daemon 通过
  `Listener::local_endpoint()` 打印实际端口，测试从 daemon 日志读回后再启动
  TUI/CLI，避免先探测空闲端口再交给 daemon 的竞争导致连到别的 daemon；
- `portable-pty` 以 80x24 起 `zako --connect`，`vt100` 把 ANSI 流还原成整屏；
- 测试用 `zako --eval SRC --connect` 改动共享 buffer，轮询屏幕直到内容出现；
- 快照用 `insta::assert_snapshot!`，基线在
  `crates/zako/tests/tui/snapshots/tui__*.snap`；快照体是归一化纯文本（去掉行尾
  空格和末尾空行），光标位置单独断言，不写进快照；
- TUI 输入只注入固定按键：字符、`C-q`、`C-x C-f`、`C-g`、`C-x 3`、`C-s` / `C-r`、
  `C-M-s` / `C-M-r`、`M-%`、`Enter`、`Backspace`；
- 退出时断言进程成功、原始流包含 `?1049l`（离开 alternate screen）和
  `?25h`（恢复光标）。

| 用例 | 固定的行为 |
|---|---|
| `tui_shows_the_session_startup` | 首帧 mode line、echo、光标在 1:1、alternate screen |
| `cli_eval_opens_the_file_in_the_tui` | CLI eval 打开文件并推送到 TUI，私有 context 不泄漏 |
| `cli_eval_edits_the_shared_buffer` | CLI 修改共享 buffer 后 TUI 文本、dirty `*`、point 同步 |
| `tui_typing_updates_the_frame` | 字符输入、keymap、self-insert、dirty mode line |
| `tui_typing_does_not_reach_the_cli_context` | TUI 输入进入 session buffer，CLI 私有 context 仍为空 |
| `tui_find_file_prompt_cancels_with_c_g` | `C-x C-f` 提示符、光标位置、`C-g` 取消并回到 buffer |
| `tui_isearch_finds_and_accepts` | `C-s` 增量输入、Enter 接受、重复搜索前进 |
| `tui_isearch_highlights_visible_matches` | 可见匹配 active/lazy 两种底色、Enter 清除、失败只留 fail |
| `tui_isearch_lazy_highlights_follow_scrolling` | 重复 `C-s` 滚动后新视口的 active/lazy 底色正确 |
| `tui_isearch_cancels_with_c_g` | 搜索中 point 跟随匹配，`C-g` 回到起点 |
| `tui_isearch_survives_a_concurrent_edit` | 搜索期间 buffer 被 CLI 截短：过期 match/overlay 被丢弃，`C-g` 正常退出，重新搜索仍可用 |
| `tui_isearch_reports_failure_and_wrap` | `[Wrapped]` 瞬时提示、失败提示与光标保持 |
| `tui_isearch_regexp_recovers_from_an_invalid_pattern` | regexp 入口、非法模式提示、Backspace 恢复、重复命中 |
| `tui_isearch_regexp_binding_starts_regexp_mode` | `C-M-s` 的终端解码与 keymap |
| `tui_query_replace_asks_and_undoes_one_replacement` | `M-%`、y/y/q、大小写保持、一次 undo 撤销整次会话 |
| `tui_query_replace_regexp_expands_groups` | regexp 替换、`\2\1` 展开、`!` |
| `tui_query_replace_skips_and_exits_on_dot` | `n` 跳过、`.` 替换并退出 |
| `tui_splits_windows_with_c_x_3` | `C-x 3` 分屏后出现两个 mode line |
| `tui_quit_restores_the_terminal` | `C-q` 退出码、离开 alternate screen、恢复光标 |

重新生成基线：

```powershell
cargo insta test --accept -- -p zako --test tui
```

只跑测试、把差异写成 `.snap.new` 再人工审阅：

```powershell
cargo insta test -- -p zako --test tui
cargo insta review
```

`.snap.new` 已在 `.gitignore` 中；直接覆盖基线也可以用
`$env:INSTA_UPDATE = "always"` + `cargo test -p zako --test tui`。

daemon 和 TUI 的 `APPDATA` / `XDG_CONFIG_HOME` / `LOCALAPPDATA` /
`XDG_DATA_HOME` / `STEEL_HOME` 都指向 `target/tui-env-<pid>-<n>`，避免用户 init
和共享 Steel 缓存影响快照。等待一律是带超时的轮询，不用固定 sleep。
harness 会从子进程环境移除 `NO_COLOR`：crossterm 在检测到它时会关闭颜色，
否则 `vt100` 读不到 cell 底色。

一个测试独占一个 daemon；`Daemon::eval` 取 `&mut self`，所以同一测试不会并发
发起 eval。owner 线程会把多个 client 的 eval 串行执行，但到达顺序不是测试契约：
不要让两个测试共享 daemon，也不要在同一个 daemon 上并发 eval 后再断言 TUI 帧。

## 5. 手工验收

```powershell
target\debug\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi
```

`--dump-frame=ansi` 用 TestBackend 重放 paint，颜色与真终端一致。
IME、鼠标拖拽和 panic 后的终端状态仍需人工；alternate screen 的正常进出已由
`tui_quit_restores_the_terminal` 覆盖。

## 6. 实现位置

- 断言与 harness：`lisp/tests/harness.scm`
- 按功能分组的命令级脚本：`lisp/tests/<feature>/`
- 快照：`lisp/tests/snapshots/`
- 测试夹具与 fake LSP server：`lisp/tests/fixtures/`
- 搜索匹配：`crates/zako-lisp/src/search.rs`、`crates/zako-lisp/src/native/search.rs`
- 搜索交互：`lisp/core/isearch.scm`
- 替换交互：`lisp/core/query-replace.scm`
- 帧快照：`crates/zako-lisp/src/frame_text.rs`
- 帧查询原语：`crates/zako-lisp/src/native/display.rs`
- 事件泵：`crates/zako-lisp/src/native/events.rs`
- 进程与进程树：`crates/zako-lisp/src/process.rs`、`crates/zako-platform/src/process.rs`
- headless 入口：`crates/zako-lisp/src/owner.rs`
- 集成测试：`crates/zako/tests/headless/`、`crates/zako/tests/tui/`
- TUI 快照：`crates/zako/tests/tui/snapshots/tui__*.snap`

`cargo xtask test` 会跑行为脚本并注入 `STEEL_HOME=target/steel-home`；
直接 `cargo test` 没有这层保护。TUI 测试会用自己的 per-test `STEEL_HOME`。
`cargo xtask smoke` 只跑 headless 集成测试。

## 7. 仍然只能人测

- panic 后的终端状态（`--panic`）；
- IME 候选框与预编辑；
- 真实鼠标捕获（当前 mouse 事件是 no-op）；
- 拖拽 resize 抖动、字体/emoji 偏差；
- 连续输入与 LSP 等待的可感知延迟。

## 参考

- [ERT: Running Tests in Batch Mode](https://www.gnu.org/software/emacs/manual/html_node/ert/Running-Tests-in-Batch-Mode.html)
- [ERT: Helper Functions](https://www.gnu.org/software/emacs/manual/html_node/ert/Helper-Functions.html)
