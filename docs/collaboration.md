# zako 协作模型：单会话、单 TUI、CLI eval 与私有 context buffer

本文记录 2026-12-09 确认的协作架构。它取代之前“reader/writer 租约 + COW
namespace”的方案；Steel 保持 crates.io 0.8.3，不做 patch。

## 0. 一句话

一个 daemon 拥有唯一的 `Editor` 和 Steel `Engine`；TUI 和 CLI 都是客户端，所有操作
在 owner 线程串行执行。每个客户端有一个**真实但私有的 context buffer**，eval 与输入
默认作用在自己的 buffer 上；普通 buffer 共享。没有 writer lease、没有 COW、没有
capability，信任模型是“同一用户下的协作双方会沟通”。

### 0.1 实施状态（2026-12-09）

已完成：

- `ClientRole`、`Attach`、`ClientEnvelope.client`；
- `BufferVisibility::{Shared, Private}` 与 `Editor::create_client_buffer`；
- `Runtime` 的 client registry、eval context、`%current-buffer` / `%focus-buffer` /
  `%buffer-list` 过滤；
- CLI 删除 `:keys` / `:state` / `:tasks`，只保留 eval；
- 私有 context buffer 的 CLI 回归测试；
- per-client reply 路由（`ReplyRoutes`）；
- daemon 骨架：`--daemon`、listener、reader/writer、frame publisher；
- 本地传输：Unix socket / Windows named pipe，u32 长度前缀 JSON；
- `RemoteClient`、`--cli --connect`、`--eval --connect`、TUI `--connect`；
- `--eval` / `--load` 的 remote 版本；
- `--load` 可重复，按顺序拼成一个 `(begin ...)`；
- `lisp/tests/collab/harness.scm`：Scheme 断言，测试直接调用命令函数；
- 全部编辑器回归迁移到 `lisp/tests/collab/`（80 个脚本 + harness）；
- frame/face/cursor/mode-line/window/minibuffer 的 Scheme 断言；
- prompt 命令拆成业务函数 + `*-interactive` 包装，测试不经过按键；
- keymap 绑定用 `lookup-key-exact` 断言；
- `.zkeys` 解析器、`--keys`、`Source::Steps`、`SnapshotMode` 已删除；
- `collab_scheme_tests_pass` 在 CI 中跑全部 collab 脚本；
- TUI 端到端 daemon 测试：真 PTY、`tcp://`、CLI eval 驱动、整屏快照
  （`crates/zako/tests/tui/`，基线在 `crates/zako/tests/tui/snapshots/`）。

未完成：

- named pipe 在非沙箱环境复测。

已知环境问题：Windows named-pipe transport 测试在当前 DSH 沙箱下被
`CreateFileW` 拒绝（access denied），`local_transport_round_trip` 标为 ignored；
daemon 的 accept 循环在沙箱下也会持续报 access denied。daemon 的端到端测试因此
使用 `tcp://` loopback 端点；需要在非沙箱环境复测 named pipe。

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
- CLI 只允许 `Eval`、`Query`、`Detach`、`Interrupt`；`Input`（含 resize）被拒绝，
  编辑操作都通过 `Eval` 里的 Scheme 完成。
- TUI 允许 `Input`（键、鼠标、paste、focus、resize）、`Query`、`Interrupt`、
  `Detach`、`Quit`；`Eval` 被拒绝。
- 两种角色都可以 `Query`，但结果按可见性过滤。

## 4. 私有 context buffer

### 4.1 真实性

每个客户端连接时，在 `Editor` 中创建一个**真实 buffer**：

```text
 *client-<id>*
```

- 它是普通 `Buffer`，有 rope、point、mode、buffer-local。
- 它默认不出现在任何 window 中，只能由 owner 通过 `switch-to-buffer` 打开。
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
- 当前 client 只能看到：
  - `Shared` buffer；
  - 自己的 `Private` buffer。
- 其他 client 的 `Private` buffer：
  - 不出现在 `buffer-list`；
  - 不出现在 `zako-state`；
  - 不出现在补全/切换候选；
  - `switch-to-buffer` 按名字/ID 访问被拒绝；
  - `Query::BufferText` 拒绝。
- 这是可见性规则，不是安全边界；同一用户下不防恶意客户端。

### 4.3 生命周期

- `Attach` 时创建。
- client 断开时删除；如果实现上需要保留历史，可改为 hidden，但 v1 删除。
- 名字冲突不会发生；用 `ClientId` 唯一化。

## 5. 执行上下文

### 5.1 Eval

CLI 的 `Eval`：

1. 保存 session 当前 buffer。
2. 将当前 buffer 设为该 client 的 context buffer。
3. 设置当前 client（供可见性过滤使用）。
4. 执行 `eval`。
5. 恢复当前 buffer 和当前 client；错误/C-g 也恢复。

因此：

- 裸 `(insert "x")` 写进自己的 context buffer；
- 裸 `(point)` 读自己的 context buffer；
- 要操作共享文件必须显式 `set-buffer` / `with-buffer` / 传 buffer id；
- eval 中 `set-buffer` 到别处不会改变 session 的当前 buffer（外层恢复）。

### 5.2 TUI Input

- TUI 的输入使用 session 的当前 buffer，与现有行为一致。
- 只有一个 TUI，所以不需要 per-client window/selected buffer。
- 人切 buffer 会改变 session 当前 buffer；CLI eval 结束后恢复到它。

### 5.3 可见性上下文

`buffer-list`、`zako-state`、`switch-to-buffer`、`Query::BufferText` 需要一个
“当前 client”：

- owner 线程维护 `Runtime.current_client: Option<ClientId>`；
- 处理某个 client 的消息时设置，处理完恢复；
- native 读取该值做过滤。

这是 zako 侧状态，不需要 Steel patch。

## 6. 协议

在现有 `ClientMessage` / `ServerMessage` 上扩展：

```rust
enum ClientMessage {
    Attach { role: ClientRole, cwd: PathBuf, name: String },
    Input(InputEvent),              // TUI only
    Resize { width: u16, height: u16 }, // TUI only
    Eval { id: u64, source: String },   // CLI only
    Query { id: u64, query: Query },
    Interrupt,
    Detach,
}

enum ServerMessage {
    Attached { client: ClientId, session: SessionId },
    Frame(Arc<FrameDisplay>),
    Reply { id: u64, result: QueryResult },
    Status(String),
    Detached,
}
```

- `ClientEnvelope` 增加 `client: Option<ClientId>`：`Attach` 前为 `None`，之后必须匹配连接。
- `SessionId` 保留，v1 恒为 `SessionId(0)`。
- `Frame` 推送给 TUI；CLI 用 `Query::Frame` 拉取。
- 错误用 `Reply { result: QueryResult::Error }`；协议错误可关闭连接。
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

- listener 只负责 accept 和握手。
- owner 线程仍是唯一执行 Scheme 的地方。
- 每个 client 一个 reply sender；`Runtime` 持有 `ClientId -> Sender<ServerMessage>`。
- 断开时从 registry 移除，并删除 context buffer（通过 owner 队列执行）。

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

### 7.3 启动

- `zako --daemon`：启动 daemon，持有 session，监听默认端点；`ZAKO_ENDPOINT` 可覆盖
  端点（含测试用的 `tcp://`）。
- `zako`（TUI）：默认在本进程内起一个 session；`zako --connect` 附着到运行中的 daemon。
- `zako --cli`：默认在本进程内起一个 session；`--cli --connect` 附着到 daemon。
- `zako --eval` / `--load` / `--query`：一次性 client；加 `--connect` 时请求发给
  daemon，否则在进程内起临时 session。`--connect` 不接受 `--init` 或 FILE。

## 8. CLI

CLI 是 eval 客户端，不是编辑器前端：

- `zako --cli`：REPL，裸行 = eval。
- `zako --eval SRC`：一次性 eval。
- `zako --load FILE`：读取文件内容后作为 Eval 发送（不调用 Scheme `load`）。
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
- 私有 context buffer 不应出现在其他 client 的 frame/state 中。

### 9.4 删除 `.zkeys`

已完成：覆盖迁移到 `lisp/tests/collab/` 后，`session` 解析器、`Source::Steps`、
`--keys`、`--bless`、`SnapshotMode` 与全部 `.zkeys` 已删除。

## 10. 不做 Steel patch

最终决定：`steel-core = "=0.8.3"` 来自 crates.io。

之前评估的 `Env` COW、`Compiler` COW、capability 表全部不做：

- 没有 reader purity 需求；
- 串行执行消除了并发写；
- 私有 buffer 解决误写上下文；
- 信任模型接受其余风险。

`vendor/steel-core` 和 `[patch.crates-io]` 已移除。

## 11. 实施阶段

P1–P6 已全部落地；仍未完成的只有 named pipe 沙箱外复测，见 §0.1。

### P1：协议与 client 身份

- `ClientRole`、`Attach`、`ClientId` 进入 protocol。
- in-process 多 client 测试。
- 一个 TUI 限制、CLI 角色限制。

### P2：私有 buffer 与可见性

- `BufferVisibility`、context buffer 创建/删除。
- `buffer-list` / `switch-to-buffer` / `zako-state` 过滤。
- `Query::BufferText` 可见性检查。

### P3：运行时上下文与多 client 回复

- `Runtime.current_client`。
- Eval 前后 current-buffer/current-client 切换与恢复。
- `ClientId -> reply sender` 路由。
- TUI Frame 推送、CLI Query。

### P4：daemon 与传输

- 本地 socket / named pipe。
- listener、reader/writer、握手、断开清理。
- `--daemon`、`--cli`、`--eval`、`--load`。

### P5：测试迁移

- Scheme 断言/runner。
- keymap 绑定断言（`lookup-key-exact`）；不做按键回放。
- frame 快照。
- 删除 `.zkeys`。

### P6：清理

- 删除旧 session/keys 路径与 `Query::State`。
- 文档更新。
- 性能与稳定性检查。

## 12. 风险

| 风险 | 影响 | 缓解 |
|---|---|---|
| 多 client 回复路由漏改 | 回复发给错 client/丢回复 | 每个请求带 id + client；in-process 双 client 测试 |
| 私有 buffer 泄漏到列表/状态 | AI 看到人的 scratch | 统一用 `visible_to(client)` 过滤；测试覆盖 buffer-list/state/frame |
| eval 切 buffer 后未恢复 | 人的当前 buffer 被改 | RAII guard；错误/C-g 路径测试 |
| TUI/CLI 同时操作 | 人的输入打到 AI buffer | one TUI + CLI eval-only；Input 角色校验 |
| daemon 传输复杂 | 平台差异、断连清理 | 先 socket/pipe；长度前缀 JSON；单 session |
| 测试迁移覆盖下降 | 回归漏测 | 命令级测试 + keymap 断言；parser 最后删 |
| 私有 buffer 污染 buffer-list | 用户困惑 | 只对 owner 可见；命名带前导空格；state 过滤 |

## 13. 决策记录

- 一个 session 最多一个 TUI。
- CLI 只 eval，不发 Input。
- 每个 client 一个真实私有 context buffer；其他 client 不可访问。
- 无 writer lease / COW / capability。
- 无 Steel patch。
- 传输先本地 socket + named pipe。
- 不做按键回放；keymap 绑定与命令行为分开断言。
- 测试目标：CLI eval + frame 快照；`.zkeys` 已删除。
