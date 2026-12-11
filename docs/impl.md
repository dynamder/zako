# zako v0.1 实现记录（原型）

对应设计：[`design.md`](design.md)。这里是“实际怎么落地的、和设计差在哪、怎么验”。
实现日期：2026-12-08。本文主体记录 M0–M3 原型；M6 的 tree-sitter 高亮、LSP 和磁盘
Scheme core 已在同一日期落地；2026-12-09 的架构重构（P0–P4）记录在 §6.1–§6.6。
当前功能状态与命令以 [`README.md`](../README.md) 为准。

行为取舍以 [`design.md`](design.md) 0.1 为准：借 Emacs 概念，不照搬其语义；
遇到不直觉的 Emacs 行为，按 zako 的使用场景调整并记录偏离，而不是以“兼容 Emacs”
为由保留。

## 1. 范围与状态

| 里程碑 | 状态 | 说明 |
|---|---|---|
| M0 双线程骨架 | 完成 | UI 主线程 + owner 线程 + 通道 + `FrameDisplay` + 正常退出/C-g/panic cleanup |
| M1 Buffer / 编辑 | 完成 | ropey、grapheme 编辑、undo、marker/overlay、UTF-8/16/GBK、CRLF/BOM |
| M2 Scheme 核心 | 完成 | command-loop、keymap alias、`*scratch*`、eval-last-sexp、load-file、`*messages*` |
| M3 窗口与模式 | 完成 | split/delete/other-window、minibuffer、mode-line、major/minor mode、buffer-local、hooks；scm-mode 缩进/配对/注释/sexp/求值完成 |
| M4 搜索/编辑体验 | 部分 | isearch、query-replace 与 kill ring 已落地（见 [`isearch.md`](isearch.md)、[`query-replace.md`](query-replace.md)、[`kill-ring.md`](kill-ring.md)）；register、矩形操作等未做 |
| M5 TUI polish | 部分 | paste/focus/resize 事件已接通；鼠标捕获暂不开启（保留终端选择）；颜色按终端默认；无 emoji 宽度策略 |
| M6 高亮 / LSP | L0–L3 完成 | tree-sitter grammar/解析/高亮、通用缩进与结构导航、LSP 诊断/定义/hover；细节见 [`language.md`](language.md) |

不做：GUI、soft wrap、包管理器、多 frame、indirect buffer。语法高亮和 LSP 已在 M6
接入；scm-mode 的编辑语义（缩进、配对、注释、sexp 导航、求值）已完成，细节见
[`scheme-mode.md`](scheme-mode.md)。

## 2. 线程与渲染

- 主线程 = 客户端：crossterm 事件循环 + `TerminalGuard` + `ratatui` 绘制；只依赖
  `zako_protocol::Client`，不接触 `Editor`。
- owner 线程 = Steel `Engine` + `Editor`：创建 engine、注册 native、加载 Scheme core、
  跑 `(command-loop)`。
- `Editor` 放在 `Arc<parking_lot::Mutex<Editor>>`；只有 owner 线程 lock。
- 输入、查询、求值统一走 `ClientMessage`；`%next-event` 是唯一读取点和唯一阻塞点。
  TUI 与 `--cli` 共用同一套 message，进程内由 `LocalClient` 实现 transport。
- 快照走 `zako_render::RenderSlot`（`Mutex<Option<Arc<FrameDisplay>>> + Condvar`），
  latest-wins；owner 的 `publish` 永不阻塞。`LocalClient` 把帧转成
  `ServerMessage::Frame`。
- `build_frame(&Editor)` 是纯函数；`Chrome`（minibuffer/echo）存在 `Editor` 里，
  不再有第二个锁。`%next-event` 在阻塞前执行 finalize + publish；命令循环和
  minibuffer 已不再显式调 `%redisplay`（它只留给“长命令中途强制刷新”）。
- 终端清理：`TerminalGuard` + panic hook，严格按 design 5.2：
  `disable_raw_mode` → `LeaveAlternateScreen`（单独）→ `Show` → 分别关 mouse/paste/focus
  → `PopKeyboardEnhancementFlags` → 现代 ANSI 补 raw 序列 → 仅 WT `MoveTo`。
- `F10` / `Ctrl-Q` 是客户端兜底退出：`Client::quit()` 设置共享 quit、
  `ThreadStateController::interrupt()`、发送 `ClientMessage::Quit`；owner 卡住时 2 秒后
  客户端也会拆终端。
- `C-g`：客户端调用 `Client::interrupt()`，由 transport 判断 owner 是否空闲
  （空闲则不打断，只让 `C-g` 键事件走正常 keymap）；owner 顶层捕获
  `Interrupted by user` 后 `resume()` 并重进命令循环。

## 3. Crate 映射

| crate | 内容 |
|---|---|
| `zako-core` | `buffer.rs` `chrome.rs` `grapheme.rs` `undo.rs` `marker.rs` `overlay.rs` `encoding.rs` `editor.rs` `window.rs` `frame.rs` `key.rs` `event.rs` `face.rs` `highlight.rs` `diagnostics.rs` `options.rs` `error.rs` `ids.rs` |
| `zako-lang` | `scheme.rs` grammar、`parse.rs`、`highlight.rs`、`indent.rs`、`nav.rs`、`sexp.rs`（tree-sitter 之上的 sexp 原语） |
| `zako-render` | `FrameDisplay` / `LineDisplay` / `TextLine`、`FaceTable`、`build_frame`、`RenderSlot` |
| `zako-protocol` | `ClientMessage` / `ServerMessage` / `Query`、`Client` trait、`LocalClient`、`RemoteClient`、本地传输 |
| `zako-tui` | `terminal.rs`（cleanup 契约）、`input.rs`（crossterm → canonical key）、`paint.rs`；纯客户端 |
| `zako-lisp` | `engine.rs`（core 装载）、`native/*`（100+ 个 primitive）、`runtime.rs`、`owner.rs`、`task.rs`、`lang.rs`、`frame_text.rs`、`extension.rs`（扩展宿主） |
| `zako-lsp` | stdio 传输、JSON-RPC framing、请求关联 |
| `zako-lsp-host` | LSP 扩展：会话、文档同步、诊断、`%lsp-*` 原语；由 `zako-lisp` 的 `Extension` 装载 |
| `zako-platform` | `paths.rs`：`STEEL_HOME`、配置目录、daemon endpoint |
| `zako` | CLI：TUI、`--cli`、`--daemon`、`--connect`、`--batch`、`--query`、`--eval`/`--load`、`--dump-frame[=ansi]/buffer`、`--init`、`--core`；`daemon.rs` 是单会话 daemon |
| `xtask` | `build` / `run` / `test` / `smoke` / `lsp-smoke` / `check` / `ci` / `fmt` / `doctor` |

Rust 侧不存 `SteelVal`；native 只做数据操作。`Editor` 里没有 Scheme 值。
所有 Scheme 执行都在 owner 线程的命令循环/嵌套 minibuffer 循环里，没有 Rust→Scheme 回调。

## 4. Buffer / 编辑

- 内部 UTF-8 + `\n`；`ropey` char index。
- 位置类型：`zako-core::pos::{CharPos, BytePos, CellPos}` 区分 buffer char、
  UTF-8 byte 和显示 cell；range 同理。tree-sitter 的 `byte_of`/`char_of` 是
  唯一允许的显式转换点，渲染的 `FaceRun` 用 `ByteRange`/`CellRange`。
- Buffer 的 `point`/`mark`/`rope` 私有；point/mark 只能经 `set_point`/`set_mark`
  写入并按 buffer 末尾 clamp。Window 字段私有，`start` 只能经
  `Editor::set_window_start` 写入（同样 clamp）；Editor 的 slotmap 与
  selected frame 只暴露访问器。
- 光标移动、`C-d`、`Backspace`、选区端点都按 grapheme cluster；组合字符/ZWJ 不拆。
- Undo 是逆操作日志；命令循环在命令前插 boundary，连续 self-insert 合并成一组。
- marker/overlay 保留插入/删除调整逻辑；overlay 已通过 `%overlay-add` /
  `%overlay-clear` 暴露给 Scheme，语法高亮走独立的 `HighlightLayer`。
- 文件读：BOM 检测 → UTF-8 校验 → chardetng 兜底；写回原编码/EOL/BOM。
  UTF-16 的编码是手写的（`encoding_rs` 只支持解码 UTF-16，不支持编码）。
  解码失败（非法字节序列）直接报错，不用替换字符打开；编码失败（目标编码
  无法表示某个字符）也不写文件，失败时保留 `modified`。
- 保存先编码到内存，再写同目录临时文件（pid + 时间 + 计数）、`sync_all` 后 rename
  覆盖目标；任何一步失败都删临时文件，目标保持原样。读取和每次成功写入都记录
  mtime + size，保存前不一致（含文件被删）返回 `CoreError::StaleFile`，不写盘也不清
  `modified`；只有显式 force 才覆盖。
- 保存后 `modified = #f`；`save-buffer` 对未关联文件的 buffer 走 `write-file` 提示。
  `save_as` 成功后由 `Editor` 重新做唯一命名，避免不同目录的同名文件产生重名 buffer。
- `kill-buffer` 拒绝已修改 buffer，交互包装确认后走 `kill-buffer-force`。

## 5. Scheme 用户态

`lisp/core` 按 `init.scm` 的 `require` 顺序加载：`util → faces → vars → messages →
events → hooks → keymap → buffer → window → undo → files → modes → minibuffer →
kill-ring → commands → tasks → state → scm → command-loop`；`init.scm` 本身由 Rust `load`
进全局环境。`lsp.scm` 不在这个 require 图里：它由 `zako-lsp-host` 扩展在 core
加载之后用 `Extension::load` 装载；扩展缺失时只是没有 LSP 命令，core 仍能启动。

- 命令表存 `(symbol doc function)`，`command-lookup` 优先返回闭包，缺函数时才回退到
  `(eval symbol)`；`define-command` 宏展开成 `(define (name) ...)` +
  `(register-command! 'name doc name)`。
- 命令历史：`run-command` 维护 `this-command` / `last-command`；M-x 嵌套执行时保留
  内层真正执行的命令。`self-insert` / paste 也记录，kill ring 用它判断连续 kill。
- 交互命令拆成业务函数和 `*-interactive` 包装：业务函数参数齐全、不做 prompt，
  包装只负责读 minibuffer 后调用业务函数；注册的是包装，测试调用业务函数。
- keymap：可变 vector `#(keymap ALIST)`；global + buffer-local，key 是 canonical
  chord 串（`"C-x C-s"`）；prefix 查询 local/global 取并集。
- `kbd` 走 Rust `%kbd`（`zako_core::key::parse_kbd`），TUI 与 `kbd` 共用同一套
  canonical 拼写：命名键保留自己的名字（`Enter`/`Tab`/`Esc`/`Backspace`），**不再**
  折叠成 `C-m`/`C-i`/`C-[`；只有 `C-Space`/`C-@` 归一成 `C-@`。
- minibuffer：普通 Scheme 循环，内部调 `%next-event`/`%redisplay`；支持 C-g、Backspace、
  TAB 公共前缀补全、paste、resize。
- buffer-local：显式表 + `define-buffer-local` / `setq-local` / `with-buffer-locals`。
- hooks：symbol → 函数列表；命令后跑 `post-command-hook`。
- 错误：`with-handler` 包住命令/ eval；错误进 echo area，不再杀命令循环。
- 热重载：`M-x load-file` 重跑文件；C-x C-e 在 scratch 里定义命令后 M-x 立即可见。

## 6. 与 design 的差异（已确认或实现性取舍）
1. **LineDisplay 用“已展开 tab、已裁剪的显示串 + face runs”**，不是 `chars: Range`。
   原因：tab 展开/hscroll 需要列宽，owner 侧算最稳；UI 仍不持锁不碰 Editor。
2. **`FrameDisplay` 增加 cursor 字段**（绝对 cell 坐标）。design 没列，但 UI 需要。
3. **scheme-mode 高亮**：M6 已接入 tree-sitter；`faces.scm` 定义语法/诊断面，
   Rust 侧只保留 modeline/minibuffer/echo 等内置 chrome 样式。
4. **Scheme core 完全从磁盘加载**；`ZAKO_CORE_DIR` 或 `--core DIR` 可覆盖搜索路径，
   开发时不用重编译就能改 Scheme。用户 `init.scm` 仍从 `%APPDATA%\zako\init.scm` 加载。
5. **单 frame；point 按 buffer 而不是按 window**。split 后两个窗口共享 point，
   这是原型范围（Emacs 是 per-window point）。
6. **kill ring 已从单槽升级为多条目 ring**：数据在 `kill-ring.scm`，命令在
   `commands.scm`；任意相邻 kill 命令按方向合并，`M-y` 循环。语义见
   [`kill-ring.md`](kill-ring.md)，实现取舍见 §6.9。
7. **补全只做公共前缀**，没有 `*Completions*` buffer。
8. **face 主题仍写在 `faces.scm` 里**，没有 `%set-face!` 这类运行时主题接口；
   等 font-lock 一起做。
9. **STEEL_HOME 初始化**：`zako` 在 `main` 里、任何线程启动前调用一次
   `init_steel_home`；`prepare_steel_home` 只负责建目录，不再改进程环境。
   候选顺序是 `STEEL_HOME`、`ZAKO_STEEL_HOME`、`%LOCALAPPDATA%\zako\steel`、
   `target/steel-home`。xtask 会把 `STEEL_HOME` 注入 `cargo test`/`run` 的子进程，
   所以测试不要自己 `set_var`。

### 6.1 P0 重构（2026-12-09）

- `Chrome` 从 `zako-render` 移到 `zako-core`，作为 `Editor.chrome`；模型只有一个锁。
- `build_frame(&Editor)` 不再接收 chrome，成为纯函数；`Runtime::view()` 只读。
- `Runtime` 拆成 `finalize` / `view` / `commit`：`finalize` 做水平滚动、derived cache
  刷新和 LSP drain（垂直起点已随 point 移动同步）；`commit` 才递增
  `committed_version` 并发布。
- `%next-event` 在阻塞前 commit，渲染节拍由 runtime 掌握；`%redisplay` 保留为强制发布。
- 每会话 `cwd` 进了 `Runtime`，文件与 LSP 原语不再读进程 cwd；`OwnerOptions.cwd`
  留出了 daemon 按会话指定工作目录的入口。
- 新增不变量测试：帧幂等、尺寸往返、`view` 不改 model、不推进版本。

### 6.2 P1 重构（2026-12-09）

- 新增 `zako-protocol`：`ClientMessage` / `ServerMessage` / `Query`、`Client` trait、
  `LocalClient`。消息带 `session` 信封且全部 `serde` 可往返，进程内不真正序列化。
- `zako-tui` 变成纯客户端：只做终端、输入解码、绘制；不再持有 `RenderSlot`、
  `waiting`、`quit` 或 `interrupt`，C-g / F10 通过 `Client` trait 下发。
- `Runtime` 的 `input: Receiver<InputEvent>` 换成 `mailbox: Receiver<ClientEnvelope>`；
  `%next-event` 是唯一读取点，`Query::Frame` / `Query::Version` 在 owner 线程直接回答，
  `Eval` 变成 `zako-client/eval` async 事件并由 Scheme 执行。
- 新增 `zako --cli`：本地会话的 REPL，支持 `:frame`、`:version`、`:eval`、
  `:quit`，裸行按 `eval` 处理；与 TUI 共用同一个 `LocalClient`。
- 命令循环与 minibuffer 不再显式调用 `%redisplay`，渲染只由 `%next-event` 的
  finalize + publish 驱动；`%redisplay` 保留给长命令中途强制刷新。
- 集成测试新增 `cli_queries_and_evals_the_local_session`。

### 6.3 P2 边界收敛（2026-12-09）

- mode-line 内容由 Scheme 生成：`window.scm` 的 `refresh-modelines` 写入
  `%set-window-modeline!`，Rust 只裁剪和上色；`Editor::modeline_text` 已删除。
  `command-loop` 在每条命令后刷新，`events.scm` 在 async 事件分发后刷新。
- severity → face 改成 Scheme 填表（`faces.scm` 调 `(%set-diagnostic-face! ...)`），
  Rust 只查 `DisplayOptions::diagnostic_faces`，不再出现 `"error"/"warning"/"info"`
  字符串分支。
- LSP 的 drain / 文档同步从 `finalize` 移到事件泵：`%next-event` 在 commit 前
  `poll_extensions`，`%redisplay` 也显式 poll；`view` / `commit` 不再有 I/O。
  LSP 本身现在是 `zako-lsp-host` 里的 `Extension`，宿主不再认识 `%lsp-*`。
- 新增 `(%check-interrupt)`：前端 interrupt 时 Runtime 置位，原生长循环可自查；
  owner 捕获 `Interrupted by user` 后清除。
- 异步 task 原语（`%task-spawn` / await）推迟到下一阶段：`next-event` 现在会吞掉
  async 事件，正确的 await 需要 `unread-event` 队列和 wake 事件，单独设计。

### 6.4 P2.5 异步任务（2026-12-09）

- 新增 `task.rs`：task 表 + per-task `Condvar`，worker 线程只存 RHS 结果，不碰 Scheme 值。
- Rust 原语：`%task-spawn-sleep`、`%task-spawn-lsp`、`%task-await`、
  `%task-take-result`、`%task-cancel`、`%task-list`。
- `%task-await` 参考 Emacs `accept-process-output`：只等目标任务，不读取键盘，
  输入留在队列里；每 10ms 检查 interrupt，C-g 可中止等待并把任务标记为 cancelled。
- 任务完成额外投递 `zako-task/done` async 事件；`tasks.scm` 处理未 await 的任务。
- `lsp-goto-definition` / `lsp-hover` 改成“spawn + await”：语义与之前同步一致，
  但 server 慢时 C-g 能生效，任务也出现在 `%task-list` 里。
- 新增 task 单元测试（完成、取消、中断）和 core-test 的 sleep/await 断言。

### 6.5 P3 状态投影与一次性 CLI（2026-12-09）

- `state.scm` 提供 `(zako-state)`：cwd、frame、buffers、windows、tasks、echo、
  minibuffer、lsp。对象用 `#(object key value ...)` 显式编码，空列表不会被误判成对象。
- 状态文档的 JSON 序列化与 version 属于 Rust 实现细节，不放进 Scheme；`Query::State`
  与 `QueryResult::Json` 已删除，状态用 `--eval "(zako-state)"` 读取。
- `--query PATH [--json]` 支持 `frame`、`version`、`buffer/ID/text`；`--eval SRC`
  一次性求值。REPL 只有 `:frame`、`:version`、`:eval`、`:quit`。
- 测试直接调用命令函数；prompt 由 `*-interactive` 包装负责。
- 重构回归用例：`p3-tasks`、`p3-cursor`、`p3-mark`、`p3-highlight`、
  `p3-minibuffer`、`p3-mode-line`；LSP 会话脚本增加 severity 1/2/3 的 face
  和“await 后 task 表为空”的断言。

### 6.6 P4 协作层与 daemon（2026-12-09）

- `ClientRole::{Tui, Cli}`、`Attach`、`ClientEnvelope.client` 与
  `ReplyRoutes`：回复按 client 路由，daemon 注册 sender，owner 在 `Attach` 时补齐角色。
- 每个 client 连接时创建真实的私有 context buffer（` *client-<id>*`）；
  eval 前把 `current_client` / 当前 buffer 切到该 client，结束后（含错误与 C-g）恢复。
- `BufferVisibility::{Shared, Private}`：`buffer-list`、`(zako-state)`、
  `switch-to-buffer`、`Query::BufferText` 按可见性过滤；断开时删除 context buffer。
- 角色约束：第二个 TUI 的 `Attach` 被拒绝（只回 `Status`）；CLI 的 `Input` 被拒绝，
  TUI 的 `Eval` 被拒绝。CLI 只做 eval/query。`Quit` 只应来自 TUI/owner。
- 传输：`zako-protocol::transport` 提供 Unix socket、Windows named pipe 和显式的
  `tcp://` 端点；帧格式是 little-endian `u32` 长度 + JSON。端点用 `ZAKO_ENDPOINT`
  覆盖，默认 Windows 为 `\\.\pipe\zako-<user>`、Unix 为数据目录下的 `zako.sock`。
- 进程模型：listener 接收连接并为每个 client 起 reader/writer 线程；owner 线程仍是
  唯一执行 Scheme 的地方；frame publisher 把最新帧推给唯一 TUI。
- CLI 新增 `--connect`（REPL/一次性 eval 连已有 daemon）；TUI 也支持
  `zako --connect`。`--daemon` 启动单会话 daemon，不自动 spawn。
- 测试迁移：`.zkeys` 解析器、`--keys`、`Source::Steps`、`SnapshotMode` 已删除；
  全部编辑器回归改为 `lisp/tests/collab/*.scm`，直接调用命令并断言
  buffer/window/frame/face/cursor。诊断：`--eval "(zako-state)"`。
- 已知边界：同一时刻只有一个 `pending_eval`；TUI 端到端已由
  `crates/zako/tests/tui/` 用真 PTY 覆盖；Windows named pipe 在受限沙箱下被
  拒绝，相关单测标 `#[ignore]`，daemon 与 TUI 测试用 `tcp://` 替代。
- 2026-12-10 修复中断早于 eval 分发的丢回复竞态：`%client-eval-begin!` 返回
  bool，`fail_interrupted_eval` 对 pending 请求补错误回复，`events.scm` 忽略
  对应的 stale async event。新增 runtime 单测覆盖。

### 6.7 isearch（2026-12-10）

- `crates/zako-lisp/src/search.rs` 是纯匹配：`SearchMode::{Literal, Regexp}`，
  literal 先 `regex::escape`，regexp 直接编译，大小写用
  `RegexBuilder::case_insensitive`；对外只暴露 char 位置。`native/search.rs` 注册
  `%buffer-search-forward` / `-backward` / `-regexp-forward` / `-regexp-backward`，
  返回 `#(start end)` 或 `#()`；非法 regexp 返回 `Invalid regexp: ...` 的 Steel
  错误，由 Scheme 捕获。`find_all_in` 是可见范围高亮用的批量版本：
  `%buffer-search-all` / `%buffer-search-regexp-all` 返回
  `#(#(start end) ...)`，非重叠、只取 `START <= start < END`、跳过零宽、按
  `LIMIT` 限制检查的匹配数。新增 `%overlay-remove` 用于精确清理搜索高亮。
- 可见范围：`Editor::visible_range` 读当前 `window.start` + `text_rows`，返回
  行对齐 char 区间；`native/window.rs` 暴露 `%window-visible-range`。为了让这个
  原语在 `goto-char` 之后就是真当前值，`%set-buffer-point!` 调用
  `Editor::follow_point`，只同步选中窗口的垂直起点；`ensure_point_visible` 与
  `follow_point` 共用 `vertical_start`，水平滚动仍留在 `finalize`。
- `lisp/core/isearch.scm` 用 9 字段状态向量
  `#(mode direction query origin match failing wrapped error status)`；嵌套循环消费
  `next-event`，策略（方向、回绕、smart-case、提示、失败/非法保留）都在 Scheme。
  `isearch-apply!` 每步先清旧 overlay、移动 point，再用可见区间重算 lazy/active
  overlay，并调 `refresh-modelines`；overlay id 列表存 box 供异常清理。
  mode-line 的 `Lx:y` 随搜索实时更新。
- smart-case 用 `(not (string=? query (string-downcase query)))` 判定；大小写折叠
  由 `regex = 1.13.2` 负责。字面量与 regexp 各自保存上次查询。
  `C-s`/`C-r`、`C-M-s`/`C-M-r` 绑定在 `init.scm`，face 在 `faces.scm`
  （`isearch` 亮黄、`isearch-lazy` 灰底、`isearch-fail` 红底）。
- 零宽匹配：向前重复从匹配位置的下一个字符继续；backward 原语忽略正好落在
  `START` 上的零宽匹配；零宽匹配不绘制 overlay。
- 业务函数 `search-forward` / `search-backward` / `search-forward-regexp` /
  `search-backward-regexp` 不回绕、不建 overlay；向前停在匹配 end、向后停在匹配
  start，便于连续调用。它们与交互循环的 point 落点不同；regexp 版本遇到非法模式
  直接抛错。
- 已记录的取舍：非重叠推进、其他键忽略、Esc 取消、Rust regexp 语法、零宽规则、
  可见范围高亮上限 1000（见 [`design.md`](design.md) 偏离表）；`[Wrapped]` 是
  瞬时提示，下一键清除。
- 覆盖：搜索模块 21 个 Rust 单测（含 query-replace 的捕获组与 `find_all_in`）、
  `editor.rs` 的 `follow_point` / `visible_range` 单测、`core-test.scm` 原语断言、
  `lisp/tests/collab/isearch.scm` 状态机断言、7 个 TUI PTY 用例
  （接受/前进、C-g 取消、失败与回绕、regexp 非法恢复、`C-M-s` 解码、
  可见匹配 active/lazy 配色、跨视口滚动重算）。

### 6.8 query-replace（2026-12-10）

- 语义以本机 Emacs 31 的 batch 探针为基准：literal 只在 FROM 全小写时保持大小写；
  匹配全大写 → `upcase`，全词首大写 → `upcase-initials`，其余原样；regexp 替换
  不做大小写保持。`\&`/`\N`/`\\`/`\?` 按 Emacs `replace-match` 展开，其他 `\x`
  报错。
- `lisp/core/query-replace.scm` 用嵌套 `next-event` 循环；逐匹配键位为
  `y`/`SPC`、`n`/`DEL`/`Backspace`、`!`、`.`、`q`/`RET`、`?`、`C-l`。
  point 在匹配 end 提示，`q` 后停在当前匹配末尾。`\&`/`\N` 的捕获组由新增的
  `%buffer-regexp-groups` 提供。
- undo：每个交互提示前 `undo-boundary`，一次替换自成一组；`!` 的自动批量替换
  整批一组。TUI 用例验证 `y y q` 后 `C-x u` 只回退最后一个替换。
- 不支持 `,`、`^`、`u`/`U`、`e`/`E`、`C-r`、`C-w`、`d`；遇到时提示
  `Key not supported`。其他键退出并丢弃（Emacs 会重放）。
- 覆盖：`search.rs` 15 个 Rust 单测（含 groups）、
  `lisp/tests/collab/query-replace.scm`、3 个 TUI PTY 用例
  （literal + undo、regexp 分组、skip + act-and-exit）。

### 6.9 kill ring（2026-12-10）

- `lisp/core/kill-ring.scm` 只管数据：list 队首最新、上限 120（box 可调）、
  `kill-do-not-save-duplicates`（默认 `#f`）、版本号、`kill-new` / `kill-append` /
  `kill-ring-ref`；不依赖 buffer。语义以本机 Emacs 31 的 `simple.el` 为准。
- 命令历史由 `commands.scm` 的 `*last-command*` / `*this-command*` 提供。
  `run-command` 结束时把 `last-command` 设为 `this-command`，所以 M-x 内层真正执行的
  命令会成为历史；`self-insert` 与 paste 走 `record-command!`。
- kill 链按 Emacs 的方式实现：`kill-text` 写 ring 后把 `this-command` 归一为
  `kill-region`，下一条命令只看 `last-command = kill-region`，因此**任意**两条相邻
  kill 命令都会 append（`C-k` 接 `M-d`、`M-d` 接 `C-M-k` 等），方向由 mark/point
  决定前插还是后接。`kill-store` 是不改写命令历史的底层写入，`copy-region` 用它：
  `M-w` 在前一条是 kill 时接上，但自身不延续链。`C-M-w`（`append-next-kill`）只把
  `this-command` 设成 `kill-region`，所以下一条 kill 一定会接上；下一条不是 kill 时
  自然失效。
- `kill-region` 用 `(mark)` 与 point 的先后决定方向；`kill-line` / `kill-word` /
  `kill-sexp` 固定向前，`backward-kill-word` 固定向后。`kill-word` /
  `backward-kill-word` 分别复用 `forward-word` / `backward-word`，中间的空白一并
  杀掉；到 buffer 边界时报 `End of buffer` / `Beginning of buffer`（空串不入 ring，
  Emacs 会留下空条目）。
- `kill-line` 按 Emacs 规则：其后只有空格/tab 时连换行一起杀；行尾原先只删换行不存
  ring 的 bug 本轮一并修复。
- `yank` 在插入前把 mark 设在起点，point 落在终点；`yank-pop` 同样重置 mark。
  yank 会话是 `#(buffer start end index text version)`；`yank-pop` 同时校验位置、
  文本和 ring 版本，过期时报 `Previous command was not a yank`（Emacs 会退化到
  `yank-from-kill-ring`，本轮不实现）。
- undo：`run-command` 对 `yank-pop` 跳过 `undo-boundary`，使 `C-y M-y` 属于同一组；
  其他 kill 命令仍各自一组。M-x 调用的 `yank-pop` 会被外层 boundary 切开，已知边界。
- 覆盖：`lisp/tests/collab/kill-ring.scm`（顺序、连续 C-k、C-k 接 M-d、M-d 连杀、
  M-Backspace 前插与跨命令合并、M-w 链、`C-M-w` 强制合并与非 kill 后失效、反向前插、
  重复项 option、上限、行尾空白 C-k、回绕、失效、单次 undo、跨 buffer、键位路径）、
  `kill-line.scm`（行尾换行可 yank）。

## 7. 实测

- `cargo xtask test --offline` 全绿：Rust 单元测试 + Scheme core-test + collab 命令级测试。
- release（磁盘 core，含进程启动）：热缓存约 200–205 ms，冷启动一次约 750 ms；
  debug 约 228 ms（`steel-core` 在 dev 下 `opt-level = 2`）。
- collab 测试覆盖：CJK 输入、grapheme 删除、undo、isearch/regexp 状态机、
  query-replace 大小写/展开/全量替换、kill ring 合并/回绕/失效、命令分发、文件保存、
  分屏、CRLF/GBK/UTF-16LE 往返。
- CRLF 往返：`one\r\ntwo\r\n` + 追加 → 仍全 CRLF；GBK/UTF-16LE+BOM 保持原编码。

## 8. 已知问题 / 下一轮

1. **终端交互项需要真人验收**：alternate screen 恢复、panic、IME、paste、鼠标、缩放。
   完整清单见 [`acceptance.md`](acceptance.md) A–L 组；panic 恢复用
   `zako --panic`（进 alternate screen 画完首帧后故意 panic）触发。
2. **C-g 与 `%next-event` 的竞争**：UI 判断“owner 空闲”与 native 真正进入等待之间有
   微秒级窗口；极小概率 C-g 键事件被 VM safepoint 吞掉。下一轮可以加 pending-key
   槽位或把 busy 标记前移。2026-12-10 已修复远端中断早于 eval 分发时的丢回复
   变体（见 §6.6）；窗口本身仍在。
3. **emoji ZWJ 宽度**：仍按 `unicode-width`（2 列）；WezTerm 实际约 8 列，和设计一致
   接受视觉偏差。
4. **删除操作的 undo 不合并**：连续 Backspace 是一组一个 boundary；M4 再优化。
5. **register / 矩形操作**仍未做；kill ring、isearch 与 query-replace 已落地
   （M4 其余项）。
6. **`C-x C-c` 对未命名 buffer 会询问保存路径**；用户取消路径则中止退出，
   不再静默放弃。
7. **owner panic 时**：`QuitOnDrop` 会通知 UI 退终端；但如果 panic 发生在 native 持锁
   期间，`parking_lot::Mutex` 不会 poison，后续无人再访问，安全。
8. **Steel 跨编译单元重定义**：`load` 新单元不会更新旧单元已编译的调用点；改
   helper/macro 仍需重启进程。命令表改为**存函数闭包**（`register-command!` 的第三
   参数），因为模块内的绑定带 mangling，从 `vars.scm` 里 `eval` 符号拿不到。`load`
   会重跑顶层注册，所以"改命令定义后重新 load"仍然有效；单独 `eval` 一个已注册命令
   的 `define` 不会再刷新命令表。
9. **core 完全从磁盘加载**（M6-0）：23 个 core 文件都是 `require` 模块，各自声明
    `require`/`provide`；`init.scm` 是组合根（require 其余 21 个；`lsp.scm` 由 LSP
    扩展加载），被 Rust `load` 后
    把其余模块拉进全局环境。二进制不再内嵌 Scheme，必须能找到 `lisp/core`
    （`ZAKO_CORE_DIR`、当前目录或可执行文件祖先），找不到会明确报错。模块缓存意味着
    `C-c C-l` 重载 core 文件只在首次生效——热重载语义待单独设计，见
    [`language.md`](language.md) 4.5。
10. **发布布局**：由于 core 在磁盘上，发布时 `lisp/` 必须和二进制一起分发（放在
    二进制旁边即可被找到）。打包/首次解压策略尚未决定。
11. **大文件高亮（暂缓，后续专项处理）**：文件超过 500k 字符时关闭语法高亮。实测
    （release）：509 KiB 每次按键重解析 13 ms、2.1 MiB 73 ms；成本来自 tree-sitter
    对整篇文档的词法扫描（`tree.edit` 只省子树构造，不省扫描），可视区查询本身只有
    3–11 ms 且只在滚动时发生。500k 是按「13 ms/键仍在手感临界点」定的保守值，不是
    硬性技术边界；debug 构建大约再慢 3–4 倍。后续两条路：`Parser::set_included_ranges`
    只解析可视区（需要一套降级模式，此时结构导航/缩进不可用），或把解析挪到后台线程。
    等 L2 落地、有大文件真实用例后再评估，见 [`language.md`](language.md) 6.4。
12. **LSP 请求等待会阻塞 owner，但可被 C-g 中止**：LSP 扩展里的 `M-.` / hover 跑在 task 线程上，
    owner 用 `%task-await` 等待（3 s 超时）；等待期间仍不处理键盘输入，但 C-g 会打断。
    真正的非阻塞 UI 需要“spawn 后立即返回 + 完成事件更新界面”，留到需要时再做。
13. **LSP 启动会先等 server 索引工作区**（steel-language-server 在 initialize 之前
    遍历 cwd 下所有 `.scm`），大仓库启动慢；超时 15 s。默认不自动启动，`M-x lsp-start`。
14. **LSP 二进制可选**：没装 `steel-language-server` 时 `lsp-start` 报错，其余功能
    不受影响；LSP 扩展缺失或 `lisp/core/lsp.scm` 加载失败只会在 echo area 报错，
    核心编辑器仍可用。`ZAKO_LSP_COMMAND` / `ZAKO_LSP_ARGS` / `ZAKO_LSP_HOME` 可覆盖。
15. **多 client eval 串行排队**：`Runtime` 用 FIFO 队列保存 `pending_eval`，
    每个请求在 `begin_client_eval` 时绑定自己的 client/context；没有并发执行，
    但不会再覆盖前一个请求。
16. **查询在 owner 忙碌时被推迟**：`Query` 只在 `%next-event` 的让出点被读取，
    长命令执行期间 CLI 查询会等待；`busy/stale` 标注尚未实现。
17. **`--query` 的 stdout 是结果本身**：如果用户 init 里 `displayln`，会污染 JSON。
    AI 场景建议保持 init 安静；后续可加 `--quiet-init` 或把结果写到文件描述符。
18. **命令级测试不再模拟按键**：命令是函数，测试传参直接调用；只有 keymap 用
    `lookup-key-exact` 断言。TUI 端到端层保留少量真实按键，验证终端解码到 paint
    的整条链路。
19. **daemon 的客户端边界**：一个 session 最多一个 TUI、可以有多个 CLI；第二个 TUI 的
    `Attach` 只收到 `Status`。CLI 只能 eval/query，TUI 不能 eval。TUI ↔ daemon 的端到端
    测试需要真实 tty，目前没有自动化覆盖。
20. **Windows named pipe 在受限沙箱不可用**：`CreateFileW` 被拒绝，`local_transport_round_trip`
    在 Windows 上标 `#[ignore]`；daemon 的集成测试用 `tcp://127.0.0.1` 端点，named pipe
    需要在非沙箱环境复测。

## 8.1 构建注意（Windows / tree-sitter）

tree-sitter 的 grammar 是 C 代码，由 `cc` crate 编译。本机 MSVC 的 `cl.exe` 会失败：

```
cl: 命令行 error D8050 :无法执行 c1.dll: 未能将命令行放入调试记录中
```

`clang-cl` 与 MSVC ABI 兼容，链接仍用 MSVC 的 `link.exe`。`cargo xtask build` 会在
`CC` 未设置时自动探测 `clang-cl`；直接跑 `cargo build` 则需手动设置：

```powershell
$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"
cargo build --offline -p zako
```

产物会缓存，之后不需要再设置。详见 [`language.md`](language.md) 6.5，或用
`cargo xtask doctor` 检查探测结果。

`target\<profile>\zako.exe` 正在运行时，cargo 无法删除/覆盖它，会报 `os error 5`
（拒绝访问；执行中的镜像）或 `os error 32`（普通文件锁）。这不是权限问题——关掉编辑器
再构建。`cargo xtask doctor` 会列出运行中的 PID，构建失败时 `xtask` 也会补一句提示。

受限的 Windows 会话可能拒绝写系统临时目录（`os error 5`）。两处都避开了：

- `cargo xtask` 把子进程的 `TMP`/`TEMP` 钉在 `target/tmp/`——rustdoc 的 doctest
  临时目录（`rustdoctestXXXXXX`）、rustc 与 cargo 的中间文件都走这里；原始临时
  目录另记在 `ZAKO_HOST_TEMP`，因为钉住的目录在 workspace 内，而越界写入用例
  需要 workspace 外的夹具；
- `cargo xtask` 同时给 `cargo` 子进程注入 `STEEL_HOME=target/steel-home`，
  测试进程因此不需要在运行时 `set_var`；
- 单元测试自己的临时目录固定在 `target/test-tmp/`，见
  `crates/zako-core/src/test_support.rs`。

直接跑裸 `cargo test` 不受这层保护（rustdoc 会用系统 `%TEMP%`，Steel 也会用
默认 home），用 `cargo xtask test` / `cargo xtask ci`。

## 9. 验证命令

```powershell
cargo xtask ci --offline
cargo xtask test --offline
cargo xtask smoke --offline
cargo xtask lsp-smoke --offline
cargo xtask run -- --batch lisp\tests\core-test.scm
cargo xtask run -- --load lisp\tests\collab\harness.scm --load lisp\tests\collab\typing.scm
```

协作层冒烟（先在一个终端起 daemon，再从另一个终端用 `--connect` 操作同一会话）：

```powershell
target\debug\zako.exe --daemon
target\debug\zako.exe --eval "(zako-state)" --connect
target\debug\zako.exe --cli --connect
```

`ZAKO_ENDPOINT` 可覆盖端点；受限沙箱里可用 `tcp://127.0.0.1:47831` 这类显式端点。

手工验收（TUI）：见 [`acceptance.md`](acceptance.md)。那份清单按 A–L 分组，
每条给了操作、期望和回填位置，验收结果直接记在文件里。
