# zako 架构：边界、Model/View 与客户端

本文是 2026-12-09 重构的目标架构与迁移计划。它约束 Rust 与 Scheme 的职责、
显示的函数式性质、客户端消息模型，以及多客户端/多会话的底座设计。

现状与目标的差距在每节标注 **状态**；文末的迁移表记录进度。行为规范仍在
[`design.md`](design.md)，语言与测试细节在 [`language.md`](language.md)、
[`testing.md`](testing.md)。TUI/CLI 协作、私有 context buffer 与 daemon 传输的
最终方案见 [`collaboration.md`](collaboration.md)。

## 0. 一句话

zako 是一个 Scheme 解释器，Rust 提供原语：缓冲区、窗口、渲染、IO、任务。
UI（TUI / CLI）不是编辑器，而是**消息源 + 视图**；同一个会话的所有视图看到同一份
已提交状态。

## 1. 职责边界

### 1.1 三条判据

**A. 决策归属**：Rust 回答“是什么/能不能”，Scheme 回答“应该怎样”。
含“选哪个、默认值、失败后怎么办、给用户看什么”的操作是功能，不是原语。

**B. 可表达性**：能用已有原语加一个 Scheme 循环表达、且不在热路径上的，留在 Scheme。
只有三种情况下沉：Scheme 无法表达（借用、原子性、FFI 生命周期）、热路径
（每帧/每键/每字符）、纯函数且用 Scheme 写会变成大段位运算。

**C. 原子性**：Rust 可以拥有“多步但不可分割、失败时必须保持不变量”的操作，
例如保存（编码 + 写盘 + 清 modified）、undo/redo。这类是事务，不是组装。

### 1.2 原语的三种形态

| 形态 | 说明 | 例子 |
|---|---|---|
| 机制原语 | Rust 拥有状态，只做一步可命名的变更；不触发 hook/message/redisplay | `%buffer-insert!`、`%split-window`、`%lsp-start` |
| 纯函数 | 无状态、确定性，输入输出都是纯数据；“太繁琐”唯一允许的落点 | `%scan-sexps`、`%kbd`、`%buffer-display-col` |
| 策略表 | Scheme 填表，Rust 只查表执行，不在 Rust 写语义分支 | `%define-face` + severity→face 注册表、`DisplayOptions` |

`%redisplay` 不是原语，是**边界操作**（发布已提交视图）；`%next-event` 是唯一的
阻塞点。两者不计入编辑器原语。

### 1.3 边界审计（P2.5 后）

| 区域 | Rust | Scheme |
|---|---|---|
| buffer / window / frame | 存储、原子修改、几何 | 命令、默认值、错误文案 |
| 显示 | 几何、裁剪、face 解析 | mode-line 文本、severity→face 表 |
| 任务 | 线程、Condvar、结果枚举、中断标志 | 何时 spawn、await、完成后的动作 |
| LSP | 进程、JSON-RPC、请求参数构造 | 何时启动、结果怎么用 |
| 状态观测 | `SteelVal → JSON` 序列化、查询路径遍历 | `(zako-state)` 的文档形状 |
| 消息 | transport、队列、租约校验 | 消息语义的使用者 |

两条补充规则：

- `%task-await` 是机制：只等目标任务、不消费输入、检查中断。命令该不该等、等完做什么，在 Scheme。
- **Rust 不落库 `SteelVal`**。`%client-state-result!` 的入参在调用栈上临时序列化，
  序列化完即丢弃；任务结果用封闭枚举存，不存 Scheme 值。

### 1.3 禁止

- Rust 存 `SteelVal`、闭包、hook。
- Rust 回调 Scheme。
- 在 native 里组装多步功能流程（顺序、默认值、错误文案、模式切换）。
- 用“在 Scheme 里写太繁琐”为理由把流程下沉；只允许下沉纯函数。

## 2. Model / Update / View

### 2.1 形状

```
ClientMessage ──▶ update (Scheme, owner thread)
                      │
                      ▼
                 finalize (Rust)      归一化：scroll、derived cache、LSP drain
                      │
                      ▼
                 view(&Editor)        纯函数：Editor → FrameDisplay
                      │
                      ▼
                 publish              版本化快照给所有订阅者
```

- **Model** 是 `zako_core::Editor`：buffers、windows、frame、faces、display options，
  以及 `chrome`（minibuffer/echo 的可观测投影）。只有一个锁。
- **Update** 是 `lisp/core` 的命令循环与事件处理，运行在 owner 线程。
- **finalize** 是唯一允许在 view 之前改 model 的阶段。
- **View** 是 `zako_render::build_frame(&Editor) -> FrameDisplay`。

**状态**：P0 已完成。`Chrome` 在 `Editor` 内，`build_frame(&Editor)` 是纯函数；
`Runtime` 拆成 `finalize` / `view` / `commit`，`%next-event` 在阻塞前 commit。

### 2.2 为什么不是完整 Elm

采纳 Elm 的循环纪律，不采纳三条教条：

| 不采纳 | 原因 |
|---|---|
| `update` 返回 `Cmd`、副作用从 update 消失 | natives 本身就是副作用；再套 effect 解释器会推倒现有原语体系 |
| 不可变 Model / 持久化数据结构 | 单写者 + 单调 `committed_version` 已提供快照语义 |
| 拍平嵌套输入循环 | `read-from-minibuffer` 是嵌在命令调用栈里的 modal 循环；拍平要求给所有会 prompt 的命令写 continuation，v0 不值得 |

嵌套循环是**受控例外**：prompt/input 写入 `Editor.chrome`，因此可被外部观测；
调用栈本身不可见、不可恢复。

### 2.3 渲染节拍

`%next-event` 在阻塞前执行 `finalize + publish`。于是“让出点 = 渲染点”：

- 命令循环与 minibuffer 循环都自动刷新，不依赖谁记得调 `%redisplay`；
- 每次发布都有 `committed_version`，客户端可以判断陈旧；
- 查询只读已提交快照，不推进状态。

`%redisplay` 保留为“强制立即 finalize + publish”，用于长命令中途显示进度。

## 3. 客户端与消息

### 3.1 客户端不是编辑器

TUI 与 CLI 都是 client：

- 发送 `ClientMessage`：`Input`、`Eval`、`Query`、`Interrupt`、`Resize`、租约操作；
- 接收 `ServerMessage`：`Frame`、`Reply`、`LeaseChanged`、`Status`。

TUI 不再接触 `Editor`，也不依赖 `zako-lisp`；进程内与跨进程使用同一套消息，
进程内只是换 transport 实现。

**状态**：P1 已完成。`zako-protocol` 定义消息与 `Client` trait，`LocalClient` 是
进程内实现，`zako-tui` 只依赖该 trait，`zako --cli` 是同一会话的另一个客户端。

### 3.2 查询

- `frame`：Rust 从已提交状态纯构建，可按 client 请求的尺寸构建，不改 model。
- `state`：作为 async 事件交给 Scheme 的 `(zako-state)` 生成，保持单一来源；
  在下一个让出点回答。长命令期间返回 `busy/stale`，不阻塞写者。
- `buffer/<id>/text`：按 opaque buffer id 取文本切片。
- 文档形状由 Scheme 决定，Rust 只做受限 `SteelVal → JSON` 与路径遍历。
- 查询永不触发 IO，也不推进版本。

### 3.3 任务

耗时工作（LSP 请求、未来的 IO）跑在 Rust 线程上，Scheme 只拿 id：

- `%task-await` 是 Emacs `accept-process-output` 语义：只等目标任务，不读键盘，
  输入留在队列里；C-g 可中止。
- 完成也会投递 `zako-task/done`，未 await 的任务由 Scheme 的 async handler 处理。
- 任务结果在 Rust 里是封闭枚举，转成 Scheme 向量；不存 `SteelVal`。

### 3.4 尺寸

canonical frame size 是会话属性，由写租约持有者设置，供 finalize 的
`ensure_point_visible` 使用。任何 client 都可以请求 `view(size)` 用自己的终端
尺寸渲染；因为 view 是纯的，这不会造成状态分叉。只读 TUI 因此是镜像，v1 不做
本地滚动覆盖。

## 4. 客户端上下文（2026-12-09 修订）

> 本节早期版本设计了 writer lease / read-only query。最终方案改为
> “单 session + 单 TUI + CLI eval + 每 client 私有 context buffer”，不做租约、
> 不做 reader namespace、不改 Steel。完整语义见
> [`collaboration.md`](collaboration.md)。下面保留租约讨论作为历史记录。

物理上没有任何 client 持有 `&mut Editor`：owner 线程永远独占。client 持有的是
**写租约**（capability），daemon 按租约拒绝越权消息。

| Rust 概念 | zako |
|---|---|
| `&mut Session` | 租约：`{ holder: ClientId, epoch: u64 }` |
| `&Session` | 版本化只读快照（MVCC，不是共享借用） |
| 借用检查 | daemon 校验 `(holder, epoch)` |
| 所有权转移 | `transfer`，epoch 自增，旧 epoch 消息被拒 |

规则：

- 读不阻塞写；读者可能陈旧，用 `version` / `stale` 标注。
- `Input`、`Eval`、`Resize`、`Interrupt` 需要租约；`Query`、`View` 不需要。
- 只读 client **不能** `eval`：无法证明副作用为空；观测走 `query`。
- 断开即释放，epoch 自增。断在 minibuffer 中时会话停在 `WaitingForInput`，
  新租约持有者可继续输入或 `C-g` 取消。
- 默认不静默抢占；`--force` 是显式操作，并通知原持有者。

**状态**：P1 引入消息与退化租约（单 client 自动持有）；P4 实现 daemon 仲裁。

## 5. 多客户端与多会话（设计记录，不在本次范围）

### 5.1 多客户端

一个会话可挂多个 TUI/CLI，读数不限，写者唯一。所有视图读同一 `committed_version`；
每个 client 可以按自己的尺寸请求纯 view。

### 5.2 多会话

一个 daemon 可以有多个会话；会话是独立的 owner 线程 + Engine + Editor + Runtime +
cwd + LSP。已确认可行，但**本次不实现**，只保证基础设施不阻碍它：

- 消息信封从第一天带 `session` 字段；
- `Runtime` 持有 `cwd`，文件/LSP 原语不读进程 cwd；
- daemon 注册表、`sessions/list|new|close` 留到后续阶段；
- 若同进程多 Engine 压测不稳定，兜底是 supervisor + 每会话 worker 进程，
  协议不变。

默认启动仍是单进程；`--server` 才监听。daemon 不自动 spawn。

### 5.3 资源与隔离

每会话一个 Engine（Steel `Engine` 是 `!Send`，在 owner 线程创建/使用/销毁）。
需关注：并发 `Engine::new()` 的启动竞争、LSP 子进程回收、panic 隔离
（`catch_unwind` + 会话标记 `Dead`）、每会话日志。

## 6. 不变量

1. `view` 是纯函数：重复调用结果相同，不修改 `committed_version`、point、window.start。
2. `view(A) → view(B) → view(A)` 首尾相等。
3. 所有消息可 serde 往返，即使进程内不序列化。
4. 查询不改状态、不触发 IO。
5. 同一消息序列在 TUI 与 CLI 下产生相同帧与 StateDoc。
6. 单写者：旧 epoch 消息被拒；并发 acquire 只有一个成功。
7. 多会话隔离（后续）：cwd、buffer、version 不串。

## 7. 迁移阶段

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | Chrome 下沉 `Editor`；`build_frame(&Editor)` 纯化；Runtime 拆 finalize/view/publish；`%next-event` 发布；每会话 cwd | 完成 |
| P1 | `zako-protocol`；进程内消息化；TUI 变纯 renderer；`--cli` | 完成 |
| P2 | modeline / severity / LSP 调度归 Scheme；`%check-interrupt` | 完成 |
| P2.5 | 异步 task 原语；`%task-await`（accept-process-output 语义）；LSP hover/definition 任务化 | 完成 |
| P3 | `(zako-state)` + 查询路径 + 一次性 CLI；`.zkeys` 统一延后 | 完成 |
| P4 | daemon + SocketTransport + 租约仲裁 + 单会话注册表 | 未开始 |
| P5 | 多会话启用与压测（本次只记录设计） | 未开始 |

## 8. 已记录的偏差

| 行为 | 常见做法 | zako | 理由 |
|---|---|---|---|
| 输入循环 | 拍平成状态机（Elm） | 保留嵌套 Scheme 循环，prompt 状态进 model | 拍平要为所有 prompt 命令写 continuation，v0 不值得 |
| 渲染时机 | update 返回值驱动 | runtime 在让出点发布 | 嵌套循环下统一刷新，且查询可复用已提交快照 |
| 副作用 | update 返回 Cmd | native 直接执行 | 编辑器是解释器，natives 就是 effect |
| daemon | 默认常驻 | 可选，默认单进程 | 降低日常启动复杂度；协议只是恰好能跨进程 |

## 9. 后续要单独设计的点

- 多 frame（每 client 一个 frame）与 per-window point。
- `recursive-edit`、isearch 等需要真正状态机的交互。
- `unread-command-events` 式的输入回放：isearch / 复杂 modal 交互需要；task await 不需要，因为它不消费输入。
- `.zkeys` 执行器迁移到客户端消息：checks 是测试专用，等 daemon 阶段一起收口。
- 确定性重放（消息日志 + 副作用录制）。
- daemon 崩溃后的会话恢复 / autosave。
