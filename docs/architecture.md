# zako 架构：边界、Model/View 与客户端

本文是 2026-12-09 重构后的现行架构与迁移记录。它约束 Rust 与 Scheme 的职责、
显示的函数式性质、客户端消息模型，以及多客户端/多会话的底座设计。

每节末尾的 **状态** 标注该部分是否已落地；文末的迁移表记录整体进度。行为规范仍在
[`design.md`](design.md)，语言架构在 [`language-architecture.md`](language-architecture.md)，
M6 实现细节在 [`language.md`](language.md)，测试细节在 [`testing.md`](testing.md)。
TUI/CLI 协作、私有 context buffer 与 daemon 传输的最终方案见
[`collaboration.md`](collaboration.md)。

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
| LSP（扩展） | 进程、JSON-RPC、请求参数构造 | 何时启动、结果怎么用 |
| 状态观测 | 无（协议不传状态文档） | `(zako-state)` 的文档形状，CLI 用 eval 读取 |
| 消息 | transport、队列、client 注册 | 消息语义的使用者 |

补充规则：

- 具体外部服务不进入 `zako-lisp`：语言服务器、formatter、debugger 都是 `Extension`
  的实现，宿主只提供注册、Scheme 加载、事件泵和状态查询。
- `%task-await` 是机制：只等目标任务、不消费输入、检查中断。命令该不该等、等完做什么，在 Scheme。
- **Rust 不落库 `SteelVal`**。任务结果用封闭枚举存，不存 Scheme 值；状态文档的
  序列化不进入协议。

### 1.4 禁止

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
                 finalize (Rust)      归一化：水平滚动、derived cache（垂直起点已随 point
                                      移动同步；LSP 在事件泵里 poll）
                      │
                      ▼
                 view(&Editor)        纯函数：Editor → FrameDisplay
                      │
                      ▼
                 publish              版本化快照给所有订阅者
```

- **Model** 是 `zako_core::Editor`：buffers、windows、frame、faces、display options，
  以及 `chrome`（minibuffer/echo 的可观测投影）。只有一个锁。slotmap 与
  selected frame 是私有状态，外部只能通过访问器读写；buffer point / window start
  由方法维护不变量（不允许越界或悬垂窗口）。
- **Update** 是 `lisp/core` 的命令循环与事件处理，运行在 owner 线程。
- **finalize** 是 view 之前最后的归一化阶段；垂直窗口起点在 update 期间由
  `%set-buffer-point!` 同步，finalize 仍负责水平滚动与兜底。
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

- 发送 `ClientMessage`：`Attach`、`Input`（仅 TUI）、`Eval`（仅 CLI）、`Query`、
  `Interrupt`、`Detach`、`Quit`；
- 接收 `ServerMessage`：`Attached`、`Frame`、`Reply`、`Status`、`Detached`。

TUI 不再接触 `Editor`，也不依赖 `zako-lisp`；进程内与跨进程使用同一套消息，
进程内只是换 transport 实现。

**状态**：P1 已完成。`zako-protocol` 定义消息与 `Client` trait，`LocalClient` 是
进程内实现，`zako-tui` 只依赖该 trait，`zako --cli` 是同一会话的另一个客户端。

### 3.2 查询

- `frame`：Rust 从已提交状态纯构建，不修改 model。
- `version`：最近一次提交的单调版本号。
- `buffer/<id>/text`：按 opaque buffer id 取文本切片，按 client 可见性校验。
- 状态不走查询：由 Scheme 的 `(zako-state)` 生成，CLI 用 `--eval` 读取。
- 查询永不触发 IO，也不推进版本；owner 忙碌时，查询要到下一个让出点才被回答。

### 3.3 任务

耗时工作（LSP 请求、未来的 IO）跑在 Rust 线程上，Scheme 只拿 id：

- `%task-await` 是 Emacs `accept-process-output` 语义：只等目标任务，不读键盘，
  输入留在队列里；C-g 可中止。
- 完成也会投递 `zako-task/done`，未 await 的任务由 Scheme 的 async handler 处理。
- 任务结果在 Rust 里是封闭枚举，转成 Scheme 向量；不存 `SteelVal`。

### 3.4 扩展点

`zako-lisp` 只认一个 `Extension` trait：

```rust
fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>);
fn load(&self, engine: &mut Engine, core_dir: &Path) -> Result<(), String>;
fn poll(&self, editor: &mut Editor);
fn status(&self) -> Option<String>;
```

- `register` 在 core 之前注册 native；
- `load` 在 core 之后加载扩展自己的 Scheme 层，失败只在 echo area 报错，不阻止会话；
- `poll` 只在 `%next-event` 的事件边界调用，`view`/`commit` 不碰 I/O；
- `status` 供 `(zako-state)` 一类通用观测使用。

LSP 是第一个实现，位于 `zako-lsp-host`；它注册 `%lsp-*`、加载
`lisp/core/lsp.scm`、在事件边界泵会话。完整的扩展框架（多服务依赖、热重载、
权限边界）与 LSP 的后续设计单独记录；本轮只保证新增服务不需要改 `zako-lisp`。

### 3.5 尺寸

canonical frame size 是会话属性：TUI 收到终端 resize 后发送 `InputEvent::Resize`，
Scheme 调 `%resize-frame!` 更新 frame；`relayout` 与 `finalize` 的
`ensure_point_visible` 使用同一尺寸，并在 relayout 后同步选中窗口的垂直起点。
`Query::Frame` 返回 `view()`，所以所有 client 看到同一个 canonical 尺寸；
“按 client 自己的终端尺寸渲染”尚未实现，v1 不做本地滚动覆盖。

## 4. 客户端上下文（2026-12-09 修订）

物理上没有任何 client 持有 `&mut Editor`：owner 线程永远独占。早期版本设计过
writer lease / read-only query / COW namespace，最终全部放弃，改为：

- 一个会话最多一个 TUI，CLI 可以有多个；
- 每个 client 连接时得到一个**真实但私有**的 context buffer（` *client-<id>*`），
  `Eval` 默认作用在它上面；TUI 的输入仍作用于 session 当前 buffer；普通 buffer 共享；
- `BufferVisibility::Private(ClientId)` 的 buffer 对其他 client 不可见：
  `buffer-list`、`(zako-state)`、`switch-to-buffer`、`Query::BufferText` 统一过滤；
- 不做租约、不做 capability、不做 per-client 安全沙箱；信任模型是“同一用户下的
  协作双方会沟通”。

角色限制由 owner 侧校验：第二个 TUI 的 `Attach` 只收到 `Status` 并被忽略；CLI 的
`Input` 回 `Status`，`Eval` 只接受 CLI。完整语义与生命周期见
[`collaboration.md`](collaboration.md)。

**状态**：已完成。`Runtime` 维护 client registry、`current_client`、per-client eval
context 与 `ReplyRoutes` 回复路由；client 断开时删除其 context buffer。

## 5. 多客户端与多会话（多会话不在本次范围）

### 5.1 多客户端

一个会话可挂一个 TUI 和多个 CLI。所有视图读同一 `committed_version`：TUI 接收
推送的帧，CLI 用 `Query::Frame` 拉取。第二个 TUI 会被拒绝。

### 5.2 多会话

一个 daemon 可以有多个会话；会话是独立的 owner 线程 + Engine + Editor + Runtime +
cwd + LSP。已确认可行，但**本次不实现**，只保证基础设施不阻碍它：

- 消息信封从第一天带 `session` 字段；
- `Runtime` 持有 `cwd`，文件/LSP 原语不读进程 cwd；
- daemon 注册表、`sessions/list|new|close` 留到后续阶段；
- 若同进程多 Engine 压测不稳定，兜底是 supervisor + 每会话 worker 进程，
  协议不变。

默认启动仍是单进程；`--daemon` 才监听。daemon 不自动 spawn，TUI/CLI 用
`--connect` 连已有会话。

### 5.3 资源与隔离

每会话一个 Engine（Steel `Engine` 是 `!Send`，在 owner 线程创建/使用/销毁）。
需关注：并发 `Engine::new()` 的启动竞争、LSP 子进程回收、panic 隔离
（`catch_unwind` + 会话标记 `Dead`）、每会话日志。

## 6. 不变量

1. `view` 是纯函数：重复调用结果相同，不修改 `committed_version`、point、window.start。
2. `view(A) → view(B) → view(A)` 首尾相等。
3. 所有消息可 serde 往返，即使进程内不序列化。
4. 查询不改状态、不触发 IO。
5. 同一消息序列在 TUI 与 CLI 下产生相同帧与 `(zako-state)` 结果。
6. 单写者：只有 owner 线程修改 model；同一时刻只有一个 client eval 在途。
7. 多会话隔离（后续）：cwd、buffer、version 不串。

## 7. 迁移阶段

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | Chrome 下沉 `Editor`；`build_frame(&Editor)` 纯化；Runtime 拆 finalize/view/publish；`%next-event` 发布；每会话 cwd | 完成 |
| P1 | `zako-protocol`；进程内消息化；TUI 变纯 renderer；`--cli` | 完成 |
| P2 | modeline / severity / LSP 调度归 Scheme；`%check-interrupt` | 完成 |
| P2.5 | 异步 task 原语；`%task-await`（accept-process-output 语义）；LSP hover/definition 任务化 | 完成 |
| P3 | `(zako-state)` + 查询路径 + 一次性 CLI | 完成 |
| P4 | daemon + 本地传输（socket / named pipe / tcp）+ 私有 context buffer + 回复路由 + `--connect` | 完成；TUI 端到端已由 PTY 测试覆盖，named pipe 沙箱外复测待做 |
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
- 扩展框架：服务依赖、生命周期、热重载；LSP 的设计作为单独文档。
- `recursive-edit` 等需要真正状态机的交互；isearch 与 query-replace 已用嵌套
  Scheme 循环落地，见 [`isearch.md`](isearch.md)、
  [`query-replace.md`](query-replace.md)。
- `unread-command-events` 式的输入回放：复杂 modal 交互需要；isearch 用嵌套循环
  避开，task await 不需要，因为它不消费输入。
- 测试迁移到命令级 Scheme 脚本；`.zkeys` 执行器已删除。
- 确定性重放（消息日志 + 副作用录制）。
- daemon 崩溃后的会话恢复 / autosave。
