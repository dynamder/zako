# 协作模型：单会话、CLI 与私有 context buffer

这一章记录协作架构。Steel 保持 crates.io 0.8.3，不做 patch。

## 0. 一句话

一个 daemon 拥有唯一的 `Editor` 和 Steel `Engine`；TUI 和 CLI 都是客户端，所有操作
在 owner 线程串行执行。每个客户端有一个**真实但私有的 context buffer**，eval 与输入
默认作用在自己的 buffer 上；普通 buffer 共享。没有 writer lease、没有 COW、没有
capability，信任模型是“同一用户下的协作双方会沟通”。

## 1. 目标与非目标

### 目标

- 人和 AI 结对编辑同一个 session。
- 人走 TUI，AI 走 CLI。
- AI 通过 `Eval` 观测和操作编辑器，不为每个功能新增 CLI 专用命令。
- AI 的裸 `insert` / `point` 不会误伤人的当前 buffer。
- 人和 AI 各自有 scratch/工作区，互相不可见。
- 操作串行，无并发写。
- 自动化测试用 CLI eval + frame 快照表达；`.zkeys` 已删除。

### 非目标

- 不做 reader 纯函数保证。
- 不做 per-client 安全沙箱。
- 不做 version check、per-eval undo group、destructive command guard。
- 不做多 session；v1 只有 `SessionId(0)`。
- 不做多个 TUI；一个 session 最多一个 TUI。
- 不改 Steel；使用 crates.io `steel-core = 0.8.3`。

## 2. 拓扑

```text
zako daemon
 ├── Editor（唯一 Model）
 ├── Steel Engine（唯一）
 ├── RenderSlot（唯一发布点）
 ├── SessionId(0)
 │
 ├── TUI client（最多一个）
 └── CLI client(s)（任意数量，只 eval）
```

- daemon 进程持有 Editor/Engine，运行 owner 线程。
- TUI/CLI 是独立进程，通过本地 socket 或 named pipe 连接。
- 所有请求进入同一个串行队列。
- 没有 client 持有 `&mut Editor`；daemon 按消息执行。

## 3. 客户端模型

```rust
enum ClientRole {
    Tui,
    Cli,
}

struct ClientState {
    id: ClientId,
    role: ClientRole,
    context: BufferId,
    cwd: PathBuf,
}
```

- `ClientId` 由 daemon 分配，连接期间稳定。
- 一个 session 最多一个 `Tui`；第二个 TUI 连接被拒绝。
- CLI 可以多个。
- CLI 只允许 `Eval`、`Query`、`Probe`、`Detach`、`Interrupt`；`Input`（含 resize）
  被拒绝，编辑操作都通过 `Eval` 里的 Scheme 完成。
- TUI 允许 `Input`（键、鼠标、paste、focus、resize）、`Query`、`Probe`、
  `Interrupt`、`Detach`、`Quit`；`Eval` 被拒绝。
- 两种角色都可以 `Query`，但结果按可见性过滤。
- 未 `Attach` 的连接发出的 `Eval`/`Input`/`Quit`/`Query`/`Interrupt` 一律被拒绝
  （错误或 `Status`），不进入命令循环，也不影响 session。
- `Attach` 在一次附着中最多成功一次：已附着连接再次 `Attach` 返回 `Status` 并
  保持原角色与原 context buffer，不会创建新 buffer。
- TUI 冲突导致 `Attach` 被拒绝时先回 `Status`，随后关闭该连接；in-process 没有
  socket 可关时把 client 记为 rejected，之后的消息被忽略。
- `Detach` 只解绑，不关闭连接；同一连接可以再次 `Attach` 并拿到新的 context
  buffer。

## 4. 私有 context buffer

### 4.1 真实性

每个客户端连接时，在 `Editor` 中创建一个**真实 buffer**：

```text
 *client-<id>*
```

- 它是普通 `Buffer`，有 rope、point、mode、buffer-local。
- 它只作为该 client 的 eval 上下文存在，不出现在任何 window、`buffer-list`、补全或
  `(zako-state)` 中。
- 它不是临时字符串，也不是虚拟 buffer；`(buffer-string)`、`(insert ...)` 正常可用。
- 它在 client 断开时删除。

“真实”意味着 AI 可以在这个 buffer 里维护 scratch 状态、定义 helper、做原型调整；
这些内容不会被其他 client 看到或误改。

### 4.2 可见性

- `Buffer` 增加归属信息：

```rust
enum BufferVisibility {
    Shared,
    Private(ClientId),
}
```

- 普通 buffer 是 `Shared`。
- context buffer 是 `Private(owner)`。
- 共享 frame 只显示 `Shared` buffer；`Private` context buffer 永远不进入任何 window，
  `%set-window-buffer!`、`%session-focus-buffer!` 会拒绝它。
- `Private` context buffer 不属于用户可见的 buffer 命名空间：
  - 不出现在 `buffer-list`、`buffer-names`、`(zako-state)`；
  - 不出现在补全/切换候选；
  - `find-buffer`/`switch-to-buffer` 按名字找不到它；
  - 不参与共享 `unique_buffer_name`，杀最后一个共享 buffer 的 `*scratch*`
    回退仍能得到可被 `find-buffer` 找到的共享 `*scratch*`。
- owner 在 Eval 内仍通过 `(current-buffer)` 和接收 buffer id 的普通原语访问自己的
  context buffer；其他 client 按 id 访问任何 buffer 原语都按不存在处理，
  `Query::BufferText` 也拒绝。
- LSP 原语（`%lsp-start`、`%lsp-request` 等）只接受 `Shared` buffer，私有 context
  即使是 owner 自己的也按不存在处理；LSP 绑定、自动 adopt、文档同步、诊断落地与
  关闭只处理 `Shared` buffer；私有 context 不进入共享会话，也不被共享会话写入诊断。
- 这是可见性规则，不是安全边界；同一用户下不防恶意客户端。

### 4.3 生命周期

- `Attach` 时创建。
- `Attach` 不会重复创建；重复 `Attach` 被拒绝。
- client 断开时删除；如果实现上需要保留历史，可改为 hidden，但 v1 删除。
- context buffer 不允许通过 `%buffer-kill` 删除；它承载 client 的 eval 上下文，
  删掉会让后续 eval 指向一个已死的 buffer。
- 名字冲突不会发生；用 `ClientId` 唯一化。

## 5. 执行上下文

### 5.1 Eval

CLI 的 `Eval`：

1. Rust 把请求和一次性事件 token 放进 pending 队列，源码留在 Rust 侧。
2. 内部事件泵（`next-event` 闭包捕获的生命周期原语，不从全局 Scheme 暴露）
   用 token 调用 `begin_client_eval`；它要求当前没有激活的 eval 上下文。
3. `Runtime` 把 `EvalContext` 压入栈：token、请求、client、context buffer。
   不在 owner 事件路径上的消息不会留下 client viewer；eval 外
   `current_viewer()` 恒为 `None`。
4. 执行 `eval-string`；结果/错误用 token 完成对应的激活上下文。
5. `end_client_eval(token)` 校验栈顶 token 并弹出；错误、C-g 也恢复到无
   viewer。未消费的 eval 事件在外层 eval 结束时重新投递，不会丢失。

因此：

- 裸 `(insert "x")` 写进自己的 context buffer；
- 裸 `(point)` 读自己的 context buffer；
- 要操作共享文件必须显式 `set-buffer` / `with-buffer` / 传 buffer id；
- eval 中 `set-buffer` 到别处不会改变 session 的当前 buffer（外层恢复）。
- daemon 中 CLI 的 eval 调用 `%quit!` / `save-buffers-and-quit` 返回
  `quit is TUI-only`，不会结束 session 或跳过 TUI 的保存/确认流程；CLI 注册的
  async handler 在派发时同样处于非 TUI 范围，调用退出原语也被拒绝；进程内临时
  session 仍允许脚本调用。
- 全局任务记录发起时的 viewer（`ClientId` 或 `None`）；`%task-list` /
  `%task-await` / `%task-take-result` / `%task-cancel` 只对同一 viewer 可见。
  只有在派发真实 `zako-task/done` 完成事件时才为该事件临时打开 owner 的任务可见
  范围；伪造的 async 事件没有 owner 范围，其他 client 的 eval 也不受影响。

### 5.2 TUI Input

- TUI 的输入使用 session 的当前 buffer，与现有行为一致。
- 只有一个 TUI，所以不需要 per-client window/selected buffer。
- 人切 buffer 会改变 session 当前 buffer；CLI eval 结束后恢复到它。

### 5.3 可见性上下文

`buffer-list`、`zako-state`、`switch-to-buffer`、`Query::BufferText` 与扩展
原语需要“当前 client”：

- buffer 可见性的 viewer 只由激活的 `Runtime.eval_contexts` 栈顶推导；不在 eval
  中时为 `None`（只可见共享 buffer）；任务原语在 eval 外额外读取当前真实任务完成
  事件携带的 owner 范围（见 §5.1），但不会影响 buffer 可见性；
- 消息处理不再写全局 `current_client`，异步 handler 在 eval 外不会继承任何
  client 的 buffer viewer；
- 可见性解析统一在 `Runtime::visible_buffer_id`，`zako-lisp` 与 `zako-lsp-host`
  的按 id 入口都走它；私有 id 对不可见 client 与不存在 id 返回同一种
  `no such buffer` 错误。

这是 zako 侧状态，不需要 Steel patch。

## 6. 协议

在现有 `ClientMessage` / `ServerMessage` 上扩展：

```rust
enum ClientMessage {
    Attach { role: ClientRole, cwd: PathBuf, name: String },
    Input(InputEvent),                  // TUI only（含 resize）
    Eval { id: u64, source: String },   // CLI only
    Query { id: u64, query: Query },
    Interrupt,
    Probe,
    Detach,
    Quit,                               // TUI only
}

enum ServerMessage {
    Attached { client: ClientId, session: SessionId },
    Frame(Arc<FrameDisplay>),
    Reply { id: u64, result: QueryResult },
    Status(String),
    Pong { pid: u32 },
    Detached,
}
```

- `ClientEnvelope` 增加 `client: Option<ClientId>`：`Attach` 前为 `None`，之后必须匹配连接。
- `SessionId` 保留，v1 恒为 `SessionId(0)`。
- `Frame` 推送给 TUI；CLI 用 `Query::Frame` 拉取。
- 错误用 `Reply { result: QueryResult::Error }`；协议错误可关闭连接。
- `Quit` 只接受已附着的 TUI；它中断正在运行的 eval 并结束 session。CLI 或未附着
  连接的 `Quit` 被拒绝。已附着 CLI 在 `Eval` 里调用 Scheme 退出原语同样被拒绝。
- 未附着连接的 `Interrupt` 返回 `Status("attach before interrupting")`。
- `Query::State` 删除；状态用 `--eval "(zako-state)"` 观测，不把序列化搬进 Scheme。
- `Query::BufferText` 保留，用于大文本；按可见性检查。

## 7. Daemon 与传输

### 7.1 进程模型

```text
listener thread
    accept -> per-client reader thread -> mailbox
owner thread
    Engine + Editor -> command loop -> per-client reply senders
    Frame publish -> TUI sender
per-client writer thread
    reply/frame -> socket/pipe
```

- listener 只负责 accept，per-client reader 直接回答 `Probe`（`Pong { pid }`）和
  初次 `Attach` 握手（预占角色并回 `Attached`，`Attach` 仍入队交给 owner 创建
  context buffer，owner 不再重复回复），所以 owner 忙时仍能证明 daemon 活着、
  也能让迟到的 TUI 附着。第二个 TUI 的 `Attach` 由 reader 直接回 `Status` 并关闭
  连接。`Detach` 由 reader 立即释放角色并发回 `Detached` 后再入队，owner 只清理
  context；同一连接 Detach→Attach 以及旧 TUI Detach 未处理时的新 TUI Attach 不会
  被 owner 的旧 `clients` 表误判冲突，也不会重复或乱序回复握手。
- owner 线程仍是唯一执行 Scheme 的地方。
- 每个 client 一个 reply sender；`Runtime` 持有 `ClientId -> Sender<RouteMessage>`
  （`Message` 走 socket，`Close` 由 writer 关闭连接）。
- 断开时从 registry 移除，并删除 context buffer（通过 owner 队列执行）。
- 写端失败（连接断开或 frame 超过传输上限）时关闭该连接并移除 route；超过上限的
  `Reply` 会先换成一个小的协议错误发回，client 不会无声挂住。
- session 退出（已附着 TUI 的 `ClientMessage::Quit`，或 TUI/进程内 Scheme 的
  `C-x C-c`）结束 daemon 进程：连接关闭后所有客户端都看到 EOF 并停止，不会等
  永远不会到来的帧。
- TUI 的 `Quit` 由 reader 线程直接置 quit 并中断 owner，因此正在自旋的 eval 不会
  把整个 session 拖住；`%sleep-ms` 等可中断 native 等待也响应中断。reader 还会
  启动 3 s 宽限兜底，owner 被无法中断的 native 卡住时也会结束进程释放端点。
  owner 在启动 eval 前也会重新检查 quit，避免处理 Eval 消息期间到达的 `Quit` 被
  漏掉。
- 协议 `Eval`、动态 `eval`/`eval-string`、`%raw-eval-string`/`%raw-load`、
  `load`/`load-scheme-file` 以及可静态解析的 `require`/嵌套 `load` 目标文件在
  编译前检查嵌套深度；括号/方括号与读取器前缀（`'`、`` ` ``、`,`、`,@`、`#'`、
  `#;`）均计入，超过 1024 层返回普通错误，不会因栈溢出中断 owner。构造出来的
  深层 Scheme 值在 `eval`/`expand!` 等入口也用深度守卫拒绝。
- 所有内置模块（含 `steel/base`、`steel/meta`）里的 `eval`/`eval-string`/`load`/
  `eval!`/`read!`/`run!`/`expand!`/`emit-expanded`/`load-expanded`/
  `Engine::add-module`/`#%expand` 以及对应的全局绑定和 `#%prim.*`/前缀别名都替换
  为带守卫的包装或移除；`#%private/steel/reader` 不再导出解析函数，全局
  `reader.*` 别名被移除。`read`/`read-syntax-object` 按需从端口逐个字符读取一个
  datum（保留多端口与流式语义，不预读后续数据，也不因端口后部的深层 form 拒绝浅层
  读取），在扫描过程中计数嵌套深度并在构造值前校验。
- `eval!` 与 `Engine::new` 保持可用：`eval!` 对传入的源码字符串同样做深度检查；
  但通过动态拼接源码或在新建 Engine 中执行的内层代码不会被宿主额外拦截，
  调用方/插件需自行保证输入深度符合预期。
- `%load-path-enter!`/`%load-path-leave!` 等内部生命周期原语在 core 加载后从全局
  环境移除，只存在于 `load`/async 派发闭包内；每个 client eval 结束/中断时清理
  load path 栈，避免跨 eval 或跨 client 污染相对 `load` 解析。
- 客户端 `--load --connect` 在发送前按客户端文件目录递归校验嵌套 `require` 与
  `load`（不依赖空白/换行的文本快速路径）；Scheme `load` 相对当前加载文件目录解析，
  顶层交互 eval 的相对路径按当前 client cwd（无 viewer 时按 session cwd）解析，
  与客户端校验一致。
- 绑定是独占的：Unix 端点先 connect 探测，还活着就拒绝；Windows 的 bind 实例带
  `FILE_FLAG_FIRST_PIPE_INSTANCE`。第二个 `--daemon` 打印
  `daemon already running (pid …)` 后退出。
- owner 线程结束（正常退出或 panic）时整个 daemon 退出，不留一个空转的 listener。

### 7.2 传输

v1 支持：

- Unix domain socket；
- Windows named pipe。

另外提供显式的 `tcp://127.0.0.1:PORT` 端点，仅用于测试/受限沙箱验证；默认
endpoint 仍是本地 socket / named pipe。认证依赖：

- socket 目录 0700；
- named pipe 默认 ACL；
- 同一用户。

帧格式：**u32 长度前缀 + JSON**。避免换行转义，便于二进制/大 frame。

- 空闲连接等待下一帧首字节时不超时；一旦帧头开始，后续读取必须在
  `ZAKO_TRANSPORT_READ_TIMEOUT_MS`（默认 2000 ms）内继续推进，慢速/部分帧
  会被关闭并释放已读缓冲。
- 并发连接上限由 `ZAKO_MAX_CONNECTIONS`（默认 32）控制；超限连接立即关闭。
- 全部连接的在途帧 body 共用 `ZAKO_MAX_INFLIGHT_BYTES`（默认 64 MiB）预算，
  超过预算的连接关闭；单帧仍受 64 MiB `MAX_FRAME` 上限约束。

### 7.3 启动

- `zako --daemon`：启动 daemon，持有 session，监听默认端点；`ZAKO_ENDPOINT` 可覆盖
  端点（含测试用的 `tcp://`）。
- `zako`（TUI）：默认在本进程内起一个 session；`zako --connect` 附着到运行中的 daemon。
- `zako --cli`：默认在本进程内起一个 session；`--cli --connect` 附着到 daemon。
- `zako --eval` / `--load` / `--query`：一次性 client；加 `--connect` 时请求发给
  daemon，否则在进程内起临时 session。`--connect` 不接受 `--init` 或 FILE。
- 没有 daemon 时 `--connect` 立刻报 `no running daemon …; start one with zako
  --daemon`；连上后 3 s 内等不到 `Attached` 则报 `daemon busy (owner did not
  answer in 3s)`。正常附着由 reader 直接回复，owner 忙不会触发该超时。

## 8. CLI

CLI 是 eval 客户端，不是编辑器前端：

- `zako --cli`：REPL，裸行 = eval。
- `zako --eval SRC`：一次性 eval。
- `zako --load FILE`：客户端先按文件路径递归校验嵌套深度，再把
  `(load "绝对路径")`（多个文件合并为一个 `(begin ...)`）作为 Eval 发送；相对路径
  由 Scheme `load` 按文件所在目录解析。
- `:frame`、`:version` 可保留为 display/transport 查询。
- 删除 `:state`、`:tasks`、`:keys` 专用命令；状态走 `(zako-state)`、`(task-list)`。
- CLI 不发 `Input`；按键回放已删除，keymap 绑定用 `lookup-key-exact` 断言。

## 9. 测试

### 9.1 CLI eval

- 逻辑、命令、编辑、文件、LSP 测试用 Scheme 脚本 + CLI `--eval`/`--load`。
- 断言/runner 用 Scheme 写；失败退出码非 0。
- 测试可以用 in-process client 加速，也可以跑真实 daemon。

### 9.2 命令与按键

- 测试直接调用命令函数的业务形式，例如 `(find-file "x")`、`(write-file "p")`。
- prompt 只在 `*-interactive` 包装里出现，测试不进入 prompt 循环。
- keymap 绑定用 `lookup-key-exact` 断言；命令级测试不模拟按键。
- TUI 端到端是例外：经 PTY 注入少量真实按键（字符、`C-q`、`C-x C-f`、`C-g`、
  `C-x 3`）验证终端解码 + keymap + paint 的整条链路。
- Rust 单测覆盖 `zako-tui::input` 的终端解码。

### 9.3 显示测试

- 命令级 frame 断言：固定 size，用 `%frame-row` / `%frame-face` /
  `%frame-snapshot` / `%frame-cursor`，不依赖真实终端。
- TUI 端到端：`crates/zako/tests/tui/` 用 `portable-pty` + `vt100` 捕获真实
  终端，cli eval 与 tui 快照在同一 daemon 上完成。harness 作为终端仿真器还要
  应答光标位置查询（`ESC[6n`），否则 Windows ConPTY 会阻塞在启动时的查询上。
- 私有 context buffer 不出现在任何 frame/state 中，也不会出现在 buffer 列表或补全里。

## 10. 不做 Steel patch

最终决定：`steel-core = "=0.8.3"` 来自 crates.io。

之前评估的 `Env` COW、`Compiler` COW、capability 表全部不做：

- 没有 reader purity 需求；
- 串行执行消除了并发写；
- 私有 buffer 解决误写上下文；
- 信任模型接受其余风险。

`vendor/steel-core` 和 `[patch.crates-io]` 已移除。

## 11. 决策记录

- 一个 session 最多一个 TUI。
- CLI 只 eval，不发 Input。
- 每个 client 一个真实私有 context buffer；其他 client 不可访问。
- 无 writer lease / COW / capability。
- 无 Steel patch。
- 传输先本地 socket + named pipe。
- 不做按键回放；keymap 绑定与命令行为分开断言。
- 测试目标：CLI eval + frame 快照；`.zkeys` 已删除。
