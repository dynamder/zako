# 语言架构：tree-sitter、query/consumer 与 LSP

本文约束 zako 的语言子系统：机制与策略的分层、核心数据契约、Rust 原语与
Scheme 层的职责。

相关文档：

- [`architecture.md`](architecture.md)：Rust/Scheme 的总体职责边界；本文的“机制/策略”沿用其判据。
- [`design.md`](design.md)：用户可见编辑行为。

---

## 0. 一句话

**Rust 负责固定格式的机制（tree-sitter 解析、query 执行、LSP 协议），并把结果归一成 zako 概念；Scheme 负责任何语言相关的策略（grammar 引用、query 程序、capture 的用途、缩进规则、LSP server 绑定、命令与 UI）。**

其中最重要的一条分层是：

> **query 是 CST 的解释器，产出带名字的消息；highlight / indent / injection / textobject / fold / symbol 是这些消息的消费者。**

query 不是 highlight 的一部分，highlight 也不拥有 query。

### 术语

| 术语 | 含义 |
|---|---|
| CST | tree-sitter 产出的具体语法树；保留 token、节点名由 grammar 定义 |
| query | 对 CST 的模式程序（pattern + predicates + directives），产出 capture |
| capture | query 的输出消息：`(name, range, node?)`；名字由 query 作者定义 |
| consumer | 给 capture 名字赋予用途的组件：highlight/indent/injection/... |
| editor fact | consumer 的产物，zako 其余部分消费的稳定类型 |
| LanguageProfile | 语言级配置：grammar、queries、capture 解释、server 列表 |
| MajorMode | 引用 profile 的编辑模式：键位、命令、buffer-local 策略 |
| ServerSpec | 一个 LSP server 的启动与配置描述 |
| session | 一个 `(server, root)` 对应的运行中 LSP 连接 |

---

## 1. 目标与边界

### 1.1 目标

1. 加一门语言时，**不修改 tree-sitter/LSP 机制代码**：
   - grammar 以动态库形式提供；
   - query 以 Scheme 值或 `queries/<lang>/*.scm` 提供；
   - LSP server 以 Scheme 配置提供。
2. 同一套机制支持多种语言、每语言多个 query set、每语言多个 LSP server。
3. 高亮、缩进、结构导航、折叠、文本对象、注入语言共享同一个 query 引擎，而不是各写一套。
4. LSP 的能力协商、位置编码、文档同步、多会话由 Rust 保证正确；Scheme 只决定“绑哪个 server、结果怎么用”。
5. 失败软降级：任何 grammar/query/server 问题只关闭对应能力，并让用户看见原因；不 panic。

### 1.2 非目标

- 不做跨语言的通用 AST。tree-sitter 的 CST 与 LSP 的消息不是同一层，强行统一只会丢失语言信息。
- 不在 Scheme 里实现 tree-sitter query 引擎或 LSP JSON-RPC。
- 不把每一帧的每个 capture 都送进 Steel 求值。
- 不要求语言配置必须可序列化。Lisp 里“配置”可以包含闭包；真正要约束的是**契约**和**执行频率**。

### 1.3 已确定的关键决策

| 决策 | 结论 |
|---|---|
| grammar 由谁提供 | grammar 是编译产物（`.so/.dll`）；Scheme 提供引用/来源/加载策略，Rust 负责加载与 ABI 校验 |
| query 由谁提供 | Scheme 提供 query 程序（文本或文件）与 capture 的用途；Rust 编译/执行 query |
| LSP 语义由谁提供 | LSP server；Scheme 只提供 server 绑定、配置、结果解释与 UI |
| query 与 highlight 的关系 | query 是解释行为，highlight 是消费者；二者不同层 |
| 语言配置挂在哪 | LanguageProfile 是语言级；MajorMode 引用它，而不是各自复制一份 |
| LSP 会话粒度 | 按 `(server, root)` 复用，不按 buffer 重复起进程 |
| 位置表示 | core 内部 char index；tree-sitter 用 byte/Point；LSP 用 line/character + 协商编码 |
| 错误处理 | 所有机制原语返回 `Result`；按能力降级并上报，不 panic |

---

## 2. 总体设计原则

### 2.1 机制回答“是什么/能不能”，策略回答“应该怎样”

沿用 [`architecture.md`](architecture.md) §1.1 的三条判据：

- **决策归属**：Rust 只回答事实与能力；Scheme 决定默认值、失败策略、用户可见行为。
- **可表达性**：Scheme 能表达且不在热路径的，留在 Scheme；只有 FFI 生命周期、原子性、每帧/每键热路径才下沉。
- **原子性**：保存、undo/redo 这类“多步但不可分割”的操作由 Rust 拥有；语言策略不是事务。

语言子系统里的具体化：

- Rust **不认识** `"list"`、`"vector"`、`"@keyword"`、`"steel-language-server"`、`"scheme"`。
- Scheme **不处理** JSON-RPC framing、JSON 解析、LSP 位置换算、query 编译。
- 任何“按语言名/节点名/server 名分支”的代码，默认都是策略漏进了机制层。

### 2.2 query 与 consumer 分离

- **query**：一段对 CST 的模式程序（pattern + predicates + directives），把树投影成带名字的 capture。
- **capture**：`(name, range, node?)`，名字由 query 作者定义，没有跨语言标准。
- **consumer**：给 capture 名字赋予用途；同一个 query 可以有多个 consumer，同一个 consumer 也可以消费多个 query。
- **editor facts**：consumer 的产物，才是 zako 其余部分消费的东西。

这条原则的直接后果：

- `highlights.scm` 不是“高亮配置”，而是一个名为 `highlights` 的 query 程序；highlighter 是它的消费者。
- `injections.scm` 不是展示配置，而是 parser 管线的输入；injection consumer 会改变语言树。
- 不允许设计一个叫 `Highlighter` 的对象来“拥有 query”；query 引擎必须是独立层。

### 2.3 边界只传事实，不传原始树/JSON

- 不把裸 `Tree`、`Node` 指针暴露给 Scheme；使用 range、kind、capture 或版本化 `NodeId`。
- 不把 `serde_json::Value` 作为所有 LSP 结果的通用边界；已知方法归一成 zako 类型，未知方法才保留通用逃生口。
- 编辑器 display 坐标与语言层 source 坐标都以 char index 计；语言原语在 Scheme 边界换算成 display 坐标，source 只在语言/持久化内部使用；tree-sitter 的 byte/Point 与 LSP 的 line/character 是另外两个边界。

### 2.4 冷注册，热执行

- **冷路径**：模式激活时，Scheme 提交 language profile；Rust 加载 grammar、编译 query、建立 capture→face 表、启动 LSP session。只做一次。
- **热路径**：重绘/按键时，Rust 解析、执行 query、运行热 consumer，直接产出紧凑 facts。不逐 capture 回调 Scheme。
- **低频路径**：缩进可按行回调 Scheme；textobject/symbol 按命令触发；LSP 请求走异步任务。

### 2.5 LanguageProfile 是语言级，MajorMode 引用它

- `LanguageProfile` 描述“这门语言是什么”：grammar、queries、capture 解释、缩进规则、server 列表。
- `MajorMode` 描述“这个模式怎么编辑”：键位、命令、buffer-local 变量、UI。
- 多个 mode 可以共享一个 profile（例如 `scheme-mode` 与 `scm-mode`）；派生 mode 继承 profile。
- **不要**把 file-types、query 路径、server 命令复制到每个 mode。

### 2.6 多重来源必须显式仲裁

同一个能力可能有多个来源：

| 能力 | 来源 A | 来源 B | 仲裁 |
|---|---|---|---|
| 高亮 | tree-sitter query | LSP semanticTokens | TS 为主，LSP 叠加；策略在 Scheme |
| 折叠 | tree-sitter 节点/query | LSP foldingRange | 有 LSP 用 LSP，否则 TS |
| 符号 | tree-sitter tags query | LSP documentSymbol | 通用 `symbols`/`symbol-at` LSP 优先、TS fallback；imenu 只走 LSP documentSymbol（保留层级，无 TS fallback） |
| 诊断 | tree-sitter `ERROR`/`MISSING` | LSP diagnostics | LSP 为主，语法错误补充 |
| 缩进 | tree-sitter 结构/query | 无 | 只能本地计算；LSP formatting 不是 indent |

仲裁规则必须集中、可查，不能散落在各 consumer 里。

### 2.7 失败软降级，并且可见

- grammar 缺失：该语言无高亮/缩进，但文本编辑与 LSP 仍可用。
- query 编译失败：禁用对应的 consumer，保留其它能力。
- server 启动失败：状态行/消息说明；不阻塞编辑。
- server 崩溃：保留 buffer 内容与诊断清理策略；由 Scheme 决定是否重启。
- 所有错误都带上下文：语言、query 名、文件、server 名、LSP method。

### 2.8 单一事实源

- file-types → language 的映射只在 LanguageProfile。
- query 名与路径只在 LanguageProfile/queries 目录。
- server 命令/root/language-id 只在 ServerSpec。
- capture→face 只在 profile 的 consumer 配置。
- Rust 不维护第二份 `.scm/.ss/.sld` 列表，Scheme 不维护第二份 server 默认值。

### 2.9 Lisp 里代码/数据不是教条

`LanguageProfile` 可以包含 Scheme 闭包；query 可以是 s-expression 也可以是文件；缩进可以是函数也可以是表。判断标准不是“是否可序列化”，而是：

- 这个值在冷路径还是热路径？
- 它属于语言知识还是编辑器机制？
- 失败时谁负责解释和提示？

### 2.10 不造通用 AST

tree-sitter 给 CST，LSP 给消息；二者的共同点只有位置/范围/编辑这些编辑器事实。统一应发生在：

- 坐标系：char index；
- 编辑操作：`TextEdit`/`WorkspaceEdit` → editor transaction；
- 能力结果：`HighlightRun`、`Diagnostic`、`Location`、`Symbol` 等。

不要试图把 CST 和 LSP 结果塞进同一个 `Node` 树。

---

## 3. 分层模型

```text
                     ┌─────────────────────────────┐
text ──parse────────▶│ CST (tree-sitter Tree)      │
                     └──────────────┬──────────────┘
                                    │ query 程序
                                    ▼
                     ┌─────────────────────────────┐
                     │ QueryEngine                 │
                     │  QueryMatch / Capture       │
                     └──────────────┬──────────────┘
                                    │ 消息
          ┌─────────────────────────┼─────────────────────────┐
          ▼                         ▼                         ▼
  HighlightConsumer          InjectionConsumer        IndentConsumer
  TextObjectConsumer         FoldConsumer             SymbolConsumer
          │                         │                         │
          └─────────────────────────┼─────────────────────────┘
                                    ▼
                         editor facts（zako 概念）
                                    │
                                    ▼
                         Scheme / UI / commands

LSP ──JSON-RPC──▶ protocol + normalize ──▶ semantic facts ──▶ 同一组 consumer/合并策略
```

关键点：

- **CST 是唯一的语法事实源**；LSP 不提供 CST。
- **query 是 CST 的唯一通用投影机制**；不要为 highlight/indent 各写一套节点遍历。
- **consumer 可以有多个来源**；LSP 是 semantic facts 的来源，不是另一个 CST。
- **editor facts 是边界**；Scheme 和 UI 只消费 facts。

---

## 4. 核心数据契约

以下类型是目标形态，命名可调整，但语义应稳定。

### 4.1 坐标与版本

- display 坐标与 source 坐标都以 char index 计；buffer 存 display，语言层解析 source 投影。
- 语言原语（`%query-run`、`%parse-partial-sexp`、`%tree-node-*`、`%syntax-errors` 等）在 Scheme 边界接收和返回 display 坐标，内部保持 source 坐标，换算集中在 native 边界；`%folds` 例外，按 source 行号输出，由 `fold.scm` 映射。
- tree-sitter 边界：`byte offset` + `Point(row, byte column)`。
- LSP 边界：`line` + `character`，编码由 `positionEncoding` 协商（UTF-8/16/32，默认 UTF-16）。
- 每个 buffer 有 `version`；tree、query 结果、highlight layer 都绑定 version，版本变化即失效。

### 4.2 语法树与节点

```rust
pub struct SyntaxTree { /* opaque, owned by Rust */ }

pub struct NodeRange {
    pub start: CharPos,
    pub end: CharPos,
    pub kind: String,
}

pub struct NodeId { /* versioned handle, optional */ }
```

约束：

- `SyntaxTree` 不跨线程、不跨 buffer、不长期暴露给 Scheme。
- 如果向 Scheme 暴露 `NodeId`，必须带 tree version；编辑后旧 id 失效，原语返回 `None`/`Err`。
- 更简单的替代：只暴露 `NodeRange` 和按位置重新查询的原语。

### 4.3 QueryMatch / Capture

```rust
pub struct QueryMatch {
    pub pattern: u32,
    pub captures: Vec<Capture>,
    pub metadata: QueryMetadata,
}

pub struct Capture {
    pub name: String,       // 例如 "function", "injection.content"
    pub range: CharRange,
    pub node: Option<NodeId>,
}
```

- 必须保留 **match 级** 分组：injection 需要 `@injection.language` 与 `@injection.content` 在同一个 match；textobject 可能需要成对 capture。
- `metadata` 保存 query directive 产生的属性（如 `injection.language`、`priority`、`conceal`）。如果引擎暂不支持 directive，metadata 为空，但类型保留。
- capture 名不转成 enum；它是 Scheme/query 与 consumer 之间的字符串协议。

### 4.4 Query 定义

- 一个 query set 有名字：`highlights`、`indents`、`injections`、`textobjects`、`folds`、`symbols`、`locals`、`tags`。
- query 来源可以是：
  - `queries/<lang>/<name>.scm`（推荐，便于复用/继承）；
  - Scheme 字符串/s-expression（适合内联小 query）。
- query 文件首部注释支持继承：
  - `; inherits: a, b`：按顺序把 `a`、`b` 的同名 query 放在本 query 之前；只取同名 query，不跨 query set。
  - `; extends`：把本 profile 上一次注册的同名 query 放在前面；没有旧 query 时报错。
  - 指令只在第一个 pattern 之前的注释块里生效；继承在 profile 注册时展开一次，运行时引擎只看到扁平文本；`%query-run` 的 ad-hoc 文本在执行前按同一规则展开。
  - 父语言必须先注册；未知语言、自继承、父语言缺少同名 query、`; extends` 无旧 query 都返回带语言/query 名的错误。
  - 继承只复制 query 文本；`capture_faces`、servers 等策略仍由子 profile 自己声明。
- query 编译以 `(language_id, name, text)` 为键缓存；失败返回 `Result`，错误带行列。
- query 执行支持 range 限制；highlight 只查视口，indent/textobject 按需查。

### 4.5 编辑器事实

| 事实 | 字段 | 来源 |
|---|---|---|
| `HighlightRun` | `range`, `face` | TS highlight consumer / LSP semanticTokens / overlay |
| `IndentContext` | `open_column`, `first_arg_column`, `head`, `head_is_branch`, `completed_after_head`, `in_multiline_token` | TS 节点结构 |
| `IndentDecision` | `column` 或 `None`（不缩进） | Scheme 缩进函数 |
| `FoldRange` | `start_line`, `end_line`, `kind?` | TS / LSP |
| `TextObjectRange` | `range`, `object` | TS query |
| `InjectionRange` | `language`, `range` | TS injection consumer |
| `Diagnostic` | `range`, `severity`, `message`, `source`, `code?` | LSP / TS `ERROR` |
| `Location` | `path`, `range` | LSP |
| `Hover` | `text`, `range?` | LSP |
| `CompletionItem` | `label`, `detail?`, `kind?`, `edit?` | LSP |
| `Symbol` | `name`, `kind`, `range`, `selection_range?`, `children` | LSP / TS tags |
| `TextEdit` / `WorkspaceEdit` | `range/text` / 每文件编辑列表 | LSP / 编辑器 |

这些类型是 **zako 概念**，不是 tree-sitter 或 LSP 的原始类型。原始类型只在 Rust 边界内出现。

### 4.6 LanguageProfile

`LanguageProfile` 是语言级配置，字段至少包括：

| 字段 | 说明 |
|---|---|
| `id` | zako 语言 id（如 `scheme`） |
| `lsp_language_id` | 发给 LSP 的 languageId（如 `scheme`、`typescriptreact`） |
| `file_types` | 扩展名 + glob + 无扩展名文件名 |
| `grammar` | grammar 引用：名字、动态库路径、或 builtin id |
| `queries` | 命名 query set：highlights/indents/injections/textobjects/folds/symbols/locals/tags |
| `capture_faces` | highlight consumer 的 capture→face 表 |
| `indent` | 缩进函数或规则表 |
| `comment_tokens` | 行/块注释 token |
| `servers` | ServerSpec 列表 |
| `consumers` | 启用/禁用哪些 consumer，以及优先级 |

它是 Scheme 值，可以包含闭包。它不是必须序列化的 TOML/JSON；如果未来需要用户配置，可以在 Scheme 层读取 TOML，再构造 profile。

### 4.7 ServerSpec 与 SessionKey

| 字段 | 说明 |
|---|---|
| `name` | server 名，用于复用/状态 |
| `command` / `args` / `env` | 进程启动 |
| `language_id` | 覆盖 profile 的 `lsp_language_id` |
| `initialization_options` | 任意 JSON 可表示值 |
| `settings` | `workspace/configuration` 的应答源 |
| `capabilities_override` | 追加/覆盖 client capabilities |
| `features` | 该 server 负责哪些能力（only/except 或显式集合） |
| `timeout` | 单请求超时 |
| `auto_start` | 模式激活时是否自动启动（默认 true；`LspExtension::poll` 在后台消费） |

`SessionKey = (server_name, workspace_root)`。多个 buffer、多个 mode 可以共享同一个 session；同一语言可以绑定多个 ServerSpec。

`workspace_root` 是全局概念，不由 server 配置：取 zako 启动时的当前目录；如果该目录位于 git 仓库内，取最近的包含 `.git` 的祖先（`.git` 可以是文件，用于 worktree/submodule）；否则就是当前目录。该实现位于 `zako-platform::workspace_root`，LSP host 与 Scheme 原语 `%workspace-root` 共用它。

---

## 5. Rust 原语

### 5.1 tree-sitter

| 原语 | 输入 | 输出 | 备注 |
|---|---|---|---|
| `%syntax-ensure` | buffer id | `Result<()>` | 按 buffer version 增量解析；语言由 profile 决定 |
| `%query-run` | buffer id, query name/text, range? | `Result<Vec<QueryMatch>>` | 通用引擎；不解释 capture 用途 |
| `%node-at` | buffer id, position | `Result<Option<NodeRange>>` | 最小具名节点 |
| `%node-parent` | buffer id, position | `Result<Option<NodeRange>>` | |
| `%node-children` | buffer id, position | `Result<Vec<NodeRange>>` | 具名子节点 |
| `%indent-context` | buffer id, position | `Result<Option<IndentContext>>` | 通用结构事实 |
| `%syntax-errors` | buffer id | `Result<Vec<Diagnostic>>` | `ERROR`/`MISSING` |
| `%highlight` | buffer id, range | `Result<Vec<HighlightRun>>` | 热 consumer；用已注册的 capture→face 表 |
| `%injections` | buffer id | `Result<Vec<InjectionRange>>` | 热 consumer；驱动子 LanguageTree |
| `%folds` | buffer id | `Result<Vec<FoldRange>>` | `folds` query；按需调用 |
| `%textobjects` | buffer id, position? | `Result<Vec<TextObject>>` | `textobjects` query；`<object>.inner/.outer` |
| `%symbols` | buffer id | `Result<Vec<Symbol>>` | `symbols` query；`@symbol` + `@name` |

约束：

- **只有** `%query-run` 是通用 query 入口；`%highlight`/`%injections`/`%folds`/`%textobjects`/`%symbols` 是 consumer 专用原语，内部复用 query 引擎。
- `%folds`/`%symbols` 只描述 tree-sitter 来源；`languages.scm` 的 `folds`/`symbols`/`symbol-at` 先尝试 LSP source hook，hook 未安装、能力不支持或请求失败时回退 tree-sitter，失败信息可见。
- 不提供“按节点名分支”的原语（如 `%is-list`、`%is-string`）。
- query 编译失败返回错误；同一个 query 失败只提示一次，并禁用对应 consumer。
- 诊断事实原语：`%syntax-errors` 返回 tree-sitter `ERROR`/`MISSING` 行，`%buffer-diagnostics` 返回挂在 `Buffer.diagnostics` 上的完整行 `#(start end severity message source code)`（display 坐标、排序稳定）；`%buffer-version` 暴露 display 版本号。tree-sitter 语法错误不写入 `Buffer.diagnostics`，由 `diagnostics.scm` 在 Scheme 层与 LSP 诊断合并。

### 5.2 LSP

| 原语 | 输入 | 输出 | 备注 |
|---|---|---|---|
| `%lsp-start` | ServerSpec / profile | `Result<ServerId>` | 幂等；按 `(server, root)` 复用 |
| `%lsp-stop` | ServerId | `Result<()>` | 只停指定 session |
| `%lsp-status` | 可选 ServerId | `Status` | 运行/退出/错误/初始化中 |
| `%lsp-request` | ServerId, method, params | `Result<TaskId>` | 异步；完成投递事件 |
| `%lsp-notify` | ServerId, method, params | `Result<()>` | |
| `%lsp-capabilities` | ServerId | `CapabilitiesFact` | 暴露 `supports?` 查询 |
| `%lsp-supports?` | buffer id, method | `Result<bool>` | 无会话时报错；Scheme 包装成失败即 `#f` |
| `%lsp-folds` | buffer id | `Result<Vec<FoldRange>>` | `textDocument/foldingRange`；行号直接是 LSP 行号 |
| `%lsp-symbols` / `%lsp-symbol-at` | buffer id, position? | `Result<Vec<SymbolRow>>` / `Result<Option<Symbol>>` | `textDocument/documentSymbol`；兼容 hierarchical 与 flat 结果；`%lsp-symbols` 行追加 depth（顶层 0）与 parent（父行下标 / -1），`%task-spawn-lsp "symbols"` 在后台返回同一 row 形状 |
| `%lsp-diagnostics` | buffer id / path | `Vec<Diagnostic>` | 最近一次发布的诊断 |
| `%lsp-configuration` | buffer id, section | `Result<String>` | 从会话缓存的 settings 读取，返回 JSON；支持 `a.b` 路径 |

协议层职责：

- JSON-RPC framing、id 关联（支持 number/string id）、请求取消、超时。
- `initialize`/`initialized`、capabilities 合并、`positionEncoding` 协商。
- 文档同步：按 server 的 `textDocumentSync` 选择 full/incremental；`didOpen`/`didChange`/`didClose`/`didSave`。
- server→client 请求：`workspace/configuration`、`workspace/applyEdit`、`workspace/workspaceFolders`、`client/registerCapability`、`window/showMessageRequest` 等；协议级默认处理在 Rust，可由 Scheme 覆盖策略。
  - `workspace/applyEdit` 不自动回包，而是作为 `Event::Request` 带 typed `ServerRequestId` 交给 host；host 应用文本编辑后回 `{applied:true}` 或 `{applied:false, failureReason}`。

Workspace edit 规则：

- 只接受 `changes` 或 `documentChanges` 中的 `TextDocumentEdit`；两者同时出现报错；`CreateFile`/`RenameFile`/`DeleteFile` 暂不支持并回 `applied:false`。
- `textDocument.version` 存在且与 buffer version 不一致时拒绝，避免把编辑应用到更新后的文本。
- 未打开文件先在后台加载，不切换窗口；不自动保存，只标 dirty。
- 所有文件的 range 先统一校验（编码换算、边界、非重叠），全部通过后才写入 buffer；每个 buffer 的整批编辑是一个 undo group。
- LSP 的 `range` 在 host 边界转成 `CharRange`；`zako-core::TextEdit` 只持有 char 坐标和 replacement text。
- 通知归一：`publishDiagnostics`、`showMessage`、`logMessage`、`$/progress`；未知通知进入通用事件。

异步模型：

- `%lsp-request` 不阻塞 owner 线程；返回 `TaskId`。
- 完成/失败/取消通过事件或 task 结果投递。
- Scheme 命令可以 `await`，但等待必须可被 C-g 中断。
- `%task-spawn-lsp` 的 `"symbols"` 在后台请求 `textDocument/documentSymbol`（不需要 position），imenu 用 `%task-await` 等待并在应用前校验 `%buffer-version`。
- 诊断/进度等通知在事件边界泵入，不在 view 里做 I/O。

---

## 6. Scheme 层

### 6.1 LanguageProfile 注册

当前 API 是位置参数（避免在 Rust 侧再实现一套关键字参数解析）：

```scheme
(define-language
  "scheme"                         ; zako language id
  "scheme"                         ; languageId sent to servers
  "scheme"                         ; builtin name, or a .so/.dll/.dylib path
  '("scm" "ss" "sld" "sls")
  '(("highlights" . "queries/scheme/highlights.scm")
    ("indents"    . "queries/scheme/indents.scm"))
  '((keyword  . keyword)
    (string   . string)
    (comment  . comment)
    (number   . number)
    (function . function))
  (list
    ;; #(name command args language-id [auto-start timeout settings-json
    ;;   initialization-options-json])
    (vector "steel" "steel-language-server" '() "scheme")))
```

要点：

- `capture-faces` 是 highlight consumer 的配置，不是 query 本身。
- `queries` 的值可以是文件路径，也可以是 s-expression/字符串；以 `.scm` 结尾的路径相对会话目录读取。
- query 源可以以 `; inherits: parent` 复用父语言的同名 query，或以 `; extends` 追加到本语言上一次注册的同名 query；父语言需先注册。
- 注入 query 里的语言名先按 profile id、再按显式 alias、最后按 `lsp_language_id` 解析；alias 用 `(define-language-alias "short" "full-id")` 注册。
- `servers` 是列表；一个语言可以多个 server。settings/initializationOptions 以 JSON 字符串传入。
- 缩进函数仍属于 mode（`indent-line-function`），它消费 `IndentContext`，不塞进 profile。
- profile 是 Rust 侧数据；它不要求可序列化，也不保存语法树或进程。

### 6.2 MajorMode 引用 profile

```scheme
(define-derived-mode scm-mode prog-mode "Scheme"
  (setq-local comment-start ";")
  (%set-buffer-language! (current-buffer) "scheme")
  (run-hooks 'scm-mode-hook))
```

- mode 只负责键位、命令、buffer-local 变量、UI；语言事实全部来自 profile。
- 当前用 `%set-buffer-language!` 显式绑定 profile；`use-language` 是后续更顺手的包装。
- `auto-mode` 映射查询 `%language-for-path`（profile 的 file-types），`auto-mode-alist` 只决定“哪个 mode”，不维护第二份后缀表。

### 6.3 Consumer 配置

每个 consumer 的配置属于 profile 或 mode：

- **highlight**：capture→face、来源优先级（TS/LSP/overlay）、是否启用。
- **indent**：缩进函数，或 `indents` query 的解释规则。
- **injection**：`@injection.language` → grammar/language 的映射。
- **textobject**：capture 名 → 选择语义。
- **fold**：优先 LSP 还是 TS；折叠范围合并规则。
- **symbol**：通用 `symbols`/`symbol-at` LSP 优先、TS fallback；imenu 只走 LSP documentSymbol（保留 depth/parent，无能力/无会话显式报错），kind 使用 LSP 1–26 字符串映射。

当前 fold/symbol 的仲裁：`languages.scm` 默认用 tree-sitter，`lsp.scm` 在扩展加载时安装 LSP source hook；server 支持对应能力时先取 LSP，缺少会话/能力或请求失败则回退。
- **diagnostic**：`diagnostics.scm` 合并 `%buffer-diagnostics` 与 `%syntax-errors`，按 display 坐标排序并提供 `*Diagnostics*` 列表、`next-error`/`previous-error`（`M-g n`/`M-g p`）与带版本校验的跳转；tree-sitter 语法错误不写入 `Buffer.diagnostics`，`%buffer-set-diagnostics!` 尚未实现。

当前 typed consumer 的 query 协议（不是固定枚举，query 作者可扩展对象/kind）：

- **folds**：`@fold` 或 `@fold.<kind>`，按行输出。
- **textobjects**：`@<object>.inner` / `@<object>.outer`；只有 outer 时 inner 命令回退到 outer。
- **symbols**：`@symbol` 或 `@symbol.<kind>` 表示定义范围，`@name` 可选表示名字；没有 `@name` 时取定义首行。内置 `queries/scheme/symbols.scm` 用 `@name` 取定义处的名字（如 `define` 的符号名或函数简写 `(define (f ...))` 的 `f`）。

### 6.4 LSP 命令

- 命令层调用 Rust 原语，不在 Scheme 里拼 JSON-RPC。
- 常用请求有 typed 原语与命令：`%lsp-definition`/`%lsp-hover`/`%lsp-completion`/`%lsp-references`/`%lsp-prepare-rename`/`%lsp-rename`/`%lsp-format`/`%lsp-format-range`/`%lsp-symbols`，Scheme 侧对应 `lsp-goto-definition`、`lsp-hover`、`lsp-completion`、`lsp-references`、`lsp-rename`、`lsp-format`、`lsp-format-range` 与 imenu 命令；rename 与格式化结果复用 workspace edit / `%buffer-apply-edits!` 事务，不泄漏裸 JSON。
- completion/references/symbols 同时支持 `%task-spawn-lsp` 的后台任务版本（C-g 可取消）；imenu 只用 LSP documentSymbol（`%task-spawn-lsp "symbols"` + `%task-await`，应用前校验 %buffer-version）；其他新功能仍可先用通用 `%lsp-request`，结果需要频繁使用或复杂归一化时再下沉为 typed 原语。
- `workspace/configuration` 的应答在 session 启动时缓存；配置变更显式更新。

---

## 7. 管线与调度

### 7.1 一次编辑后的管线

1. 编辑提交，buffer version++。
2. `%syntax-ensure` 增量解析；旧 tree/query 结果失效。
3. `injections` consumer 运行；为嵌入语言建立/更新子 LanguageTree。
4. 视口内高亮：对主语言和子语言分别跑 `highlights`，合并成 `HighlightRun`。
5. LSP 文档同步按 version 入队；不阻塞当前帧。首次 `didOpen` 立即发送，之后的 `didChange` 在最后一次编辑后 250 ms 无新变更才发送，并把连续更新合并为最新版本。
6. 缩进只在用户按 Tab/回车或显式命令时按行计算。
7. textobject/symbol 按命令触发。
8. 诊断/进度在事件边界泵入；`%next-event` 的空闲 100 ms tick 也会 poll 扩展，模型变化时提交新帧，因此空闲时诊断也会出现。

### 7.2 频率与线程

| 工作 | 频率 | 线程/位置 |
|---|---|---|
| parse | 每次编辑 | owner 线程（未来可后台） |
| injection | 每次 parse | owner 线程 |
| highlight | 每帧/滚动 | owner 线程，视口限定 |
| indent | 每行/命令 | owner 线程，可回调 Scheme |
| textobject/fold/symbol | 命令/按需 | owner 线程 |
| LSP 请求 | 命令 | 后台线程 + task |
| LSP 通知 | 事件边界与空闲 tick | 传输线程 → 事件泵 |

### 7.3 嵌入语言

- `injections` query 产出 `(language, range)`；Rust 为每个语言建立子 tree，范围可重叠/嵌套。
- 子语言的 highlight/indent/textobject 使用自己的 profile。
- LSP 可按子语言绑定不同 server；同一 buffer 可以有多个 languageId 区域（需要 server 支持或按范围路由；首期可只对主语言启动）。
- 必须设置嵌套深度/范围数上限，避免恶意/异常 grammar 导致解析爆炸。

---

## 8. 生命周期

### 8.1 模式激活

1. 解析 `use-language`，取 profile。
2. 加载 grammar（`Result`）；失败则禁用语法 consumer 并提示，不阻止 LSP。
3. 编译 query；失败则只禁用对应 consumer。
4. 注册 consumer 配置（capture→face、indent、injection 映射）。
5. `LspExtension::poll` 在后台线程自动启动 `auto_start` 为真的 ServerSpec（profile 的 `servers` 为空时回退到 `ZAKO_LSP_COMMAND` 兜底 server；全局开关是 Scheme box 变量 `*lsp-auto-start*`，默认开启，可在 init 中 `(set-box! *lsp-auto-start* #f)`）；session 按 `(server, root)` 复用，同一 key 只自动尝试一次，失败可见且不阻塞编辑。
6. 发送 `didOpen`（首次）或 `didChange`；后者经过 250 ms 静默窗口并合并连续更新。

### 8.2 buffer 语言变化

1. 旧语言：`didClose` 所有相关 session 中的该文档。
2. 失效 tree、query 缓存、highlight layer。
3. 新 profile：重新加载/编译。
4. 新语言：`didOpen`，languageId 使用新 profile 的 `lsp_language_id`。
5. 重新计算 diagnostics/highlight；旧诊断清理策略由 profile 决定。

### 8.3 buffer 关闭 / 模式退出

- detach 该 buffer 的 LSP 文档；清空该 buffer 的诊断/高亮。
- 没有 buffer 再使用某个 `(server, root)` 时，stop session（可配置延迟/常驻）。
- 不因为一个 buffer 关闭就杀掉其它 buffer 共用的 server。

### 8.4 server 退出/崩溃

- Rust 标记 session 状态，清空该 server 的诊断（或标记 stale）。
- 投递事件；echo/`lsp-status` 报告退出原因并清除该 source 的诊断。
- 不自动重启：自动启动按 `(server, root)` 只尝试一次；需要重启时显式 `lsp-start`。重启/退避策略仍待补。

### 8.5 配置变更

- 重新加载 profile；重新编译 query；使 highlight/tree 缓存失效。
- server 配置变化：重启或 `workspace/didChangeConfiguration`；由 ServerSpec 决定。
- 变更应可回滚：新配置失败时保留旧 profile/旧 session。

---

## 9. 错误处理与可观测性

### 9.1 原则

- 每个机制原语返回 `Result`；错误带上下文。
- 按能力降级：grammar 缺失只影响语法；query 失败只影响对应 consumer；server 失败只影响语义。
- 错误只提示一次，避免每帧刷屏；状态行/日志保留最近错误。
- panic 只用于违反内部不变量；用户输入/外部数据导致的错误必须可恢复。

### 9.2 建议的 `:health` 等价物

提供 `language-health` 命令，列出：

- 当前 buffer 的 language profile；
- grammar 加载状态/ABI；
- 每个 query 的编译状态与错误；
- 每个 server 的状态、root、capabilities、position encoding；
- 最近一次 LSP 错误/stderr 摘要。

### 9.3 不静默

以下情况必须在 UI 可见：

- 找不到 grammar；
- query 编译失败；
- server 命令不存在；
- `initialize` 被拒绝/超时；
- workspace root 不存在或不可读；
- 位置编码不支持/回退；
- 文档同步失败。

---

## 10. 性能模型

### 10.1 热路径预算

- 高亮：只查视口；query 编译一次；capture→face 表编译成数组；不逐 capture 回调 Scheme。
- 解析：增量；大文件上限可配置；未来可把 parse 移到后台。
- 大 buffer 窗口：超过 `FULL_TREE_CHARS`（256K chars）的 buffer 上，点查询（缩进、导航、`%parse-partial-sexp` 等）和视口高亮解析 focus 所在顶层 form 的有界窗口，不保留整文件语法树。普通窗口最多 16K chars；focus 在字面量内且需要覆盖其起点时硬上限 32K chars；无法锚定的超大单个顶层 form/字面量降级为以 focus 为起点、始终包含 focus 的约 1K chars 窗口，并覆盖 required range 的前段。窗口起点由对齐 tree-sitter-scheme 词法规则的扫描器选定：跳过字符串、块/行/数据注释（行注释终止符含 `\r`、U+0085、U+2028、U+2029）、`#\`、`|...|`、`#:` keyword dispatch（含 `#:|...|`）、符号 `\x..;` 转义、`#vu8(`/`#u8(`/`#1=` 等 dispatch 前缀和 `#;` 数据注释；`#;` 跳过使用显式栈并限制深度。窗口保留 opener 所在行前缀的列偏移供缩进使用；列偏移按实际 source 行内容和 grapheme/tab 显示宽度计算，缓存复用时随版本重算（含等长编辑）。窗口按 buffer version 缓存，起点校验使用完整前缀签名，编辑落在窗口内时复用并按编辑量校验/调整起点；缓存未命中才扫描一次 source 前缀并复制窗口文本。视口高亮按每个窗口的可见行与显示列逐行裁剪（与 renderer 一样按 grapheme/tab 宽度），多个窗口或非相邻可见区段分别处理、不跨越 gap 合并；大 buffer 视口超出一个解析窗口时用连续的有界窗口覆盖完整可见区段，并按版本/语言缓存各视口的 source 覆盖范围，已覆盖的视口不重复解析或扫描前缀；窗口模式跳过注入高亮。不超过硬上限的顶层 form 会完整落入窗口；更大的 form 会在硬上限处截断，降级窗口中的跨窗口字面量不再保留字面量上下文。`%tree-node-parent` 对窗口树的 `program` 根映射为完整文档范围。
- 整 buffer 查询：`%query-run`、`%check-parens`、`%syntax-errors`、`%injections`、`%folds`/`%symbols`/`%textobjects` 等按需解析临时的完整树；峰值内存随 buffer 大小增长，但树不保留。视口内存上界只约束点查询与高亮，不约束这些整文件解析。
- 位置转换：`CharIndex` 按行记录起点，单行多字节文本在首次访问时建立 64-char checkpoint 缓存，避免逐节点从行首重扫；不预建整文件 char boundary 表。
- 注入：限制嵌套深度/范围数；大文件降级为只高亮主语言。
- LSP：请求后台化；诊断/进度批量泵入；不阻塞 view。

### 10.2 缓存

- `SyntaxTree` 按 `(buffer, version)`。
- query 编译按 `(language, name, text)`。
- highlight layer 按 `(buffer, version, range)`；覆盖范围可复用。
- LSP session 按 `(server, root)`；文档版本避免重复 `didChange`。
- 淘汰：buffer 关闭时清 tree/query/highlight；长期无用的 session 可停。

### 10.3 失败预算

- 单次 query 失败后，该 consumer 对该语言禁用，直到配置/query 变化。
- 单次 LSP 请求超时后，返回错误给命令层；不重试无幂等请求。
- 反复崩溃的 server 进入退避状态，避免循环重启。

---

## 11. 扩展路径

### 11.1 加一门语言

1. 提供 grammar 动态库（或 builtin grammar id）。
2. 写 `queries/<lang>/{highlights,indents,injections,textobjects,folds,symbols,locals,tags}.scm`（按需）。
3. 在 Scheme 定义 LanguageProfile：file-types、grammar、queries、capture-faces、indent、servers。
4. 定义 MajorMode（或复用通用 prog-mode）并 `use-language`。
5. 把 mode 加入 auto-mode 映射；映射来自 profile 的 file-types。

验收：不改 `zako-lang`/`zako-lsp` 的机制代码。

### 11.2 加一个 query consumer

1. 定义 query set 名与 query 程序。
2. 定义 consumer：订阅哪些 query/capture、产出什么 editor fact、在哪个频率运行。
3. 如果 consumer 在热路径或需要树/范围操作，Rust 实现；否则 Scheme 实现。
4. 在 profile 中启用/配置。

### 11.3 加一个 LSP server

1. 在 Scheme 增加 ServerSpec。
2. 绑定到语言/模式的 `servers`。
3. 如需特殊初始化/配置，加 `initialization_options`/`settings`。
4. 如需特殊结果解释，加 Scheme 命令/处理器；协议仍由 Rust 处理。

验收：不改 `zako-lsp` 传输/协议代码。

### 11.4 加一个 LSP 功能

1. 优先用通用 `%lsp-request` + Scheme 命令。
2. 如果结果需要频繁使用/复杂归一，再加 typed 原语。
3. capability 检查由 Rust 暴露，Scheme 决定是否显示命令/给出提示。

### 11.5 加嵌入语言

1. 在 host profile 的 `queries/injections` 中声明 language + content capture。
2. 给嵌入语言单独 profile/queries。
3. 决定 LSP 策略：只主语言、或按范围路由到多个 server（首期可只支持主语言）。

---

## 12. 明确不做 / 反模式

1. **通用 AST**：tree-sitter CST 与 LSP 消息不是同一层；统一在 facts，不统一在树。
2. **Scheme query 引擎**：query 编译/执行必须在 Rust；Scheme 只提供 query 程序。
3. **把裸 Tree/Node 指针传给 Scheme**：生命周期、FFI、陈旧引用都不可控。
4. **每 capture 回调 Scheme**：高亮会变成解释器瓶颈。
5. **query = highlight**：query 是解释器，highlight 是消费者；不要设计 `Highlighter` 拥有 query。
6. **一个 mode 一个 server 写死**：session 按 `(server, root)`；一个语言可多 server。
7. **Rust 认识节点名/capture 名/server 名**：这是策略泄漏。
8. **panic 处理 grammar/query 错误**：必须 Result + 降级 + 提示。
9. **静态语言表 + 重编译加语言**：可以作为最小路径，但不能作为“任意扩展”的终点。
10. **LSP 提供缩进**：LSP formatting 不是 per-line indent；缩进必须本地算。
11. **所有 LSP 结果都漏 JSON 给 Scheme**：常用结果 typed 化；通用 JSON 只做逃生口。
12. **静默失败**：缺 grammar/query/server 必须可见。

---

## 13. 当前实现

| 项 | 实现 |
|---|---|
| LanguageProfile / Registry | `zako-lang::profile`；builtin Scheme + Scheme 端 `define-language` / `%register-language` |
| 动态 grammar | `Grammar::Builtin/Dynamic`；`libloading` 加载 `.so/.dll/.dylib`，文件名推导符号或 `path|symbol`，ABI 范围校验；库句柄随 profile 存活 |
| 通用 query 引擎 | `zako-lang::query::QueryEngine`，cache key 为 `(language, name, source hash)`；`QueryMatch` 保留 match 分组与 directive metadata |
| query 继承 | 文件首部 `; inherits: a, b` 按顺序展开父语言同名 query；`; extends` 追加本语言上一版同名 query；注册时展开，未知父/自继承/缺同名 query 均报错 |
| Highlight consumer | `Highlighter` 只做 capture→face→runs；capture 表来自 profile |
| 显示坐标 | 语言原语在 native 边界做 display↔source 换算；`%folds` 保持 source 行号，由 `fold.scm` 映射 |
| 大 buffer 窗口 | 超过 `FULL_TREE_CHARS` 的 buffer 上点查询/高亮解析锚定顶层 form 的有界窗口（普通 16K，字面量硬上限 32K，降级窗口以 focus 为起点且始终包含 focus）并按版本缓存；窗口起点用完整前缀签名校验并重算实际 source 行列偏移；视口高亮按每窗口可见行列裁剪，多个不相交视口分别缓存覆盖，超出单窗口的可见区段用连续有界窗口覆盖；整 buffer 原语解析临时完整树 |
| Document 语言失效 | `Document` 记录 language id；buffer 切换语言时重建 parser/tree |
| 错误传播 | parse/query 返回 `LanguageError`；`language-health` 暴露 `language:consumer` 错误；无生产路径 `expect` |
| 通用 query 原语 | `%query-run`、`%injections`、`%syntax-errors`、`%language-health`、`%language-profiles`、`%language-id`、`%language-for-path` |
| injection 事实 | `%injections` 返回 `(language, range)`；match 分组保证 language/content 成对 |
| injection 子语言树 | 按注入范围建立子 `Document`，递归消费子语言自己的 injections；偏移逐层换算回父 buffer 后合并主语言高亮；总范围上限 64 |
| injection 语言别名 | 按 profile id → `define-language-alias` 显式别名 → `lsp_language_id` 解析 |
| typed consumers | `%folds` / `%textobjects` / `%symbols`；`folds`、`textobjects`、`symbols` query；Scheme 提供 `mark-textobject`、`mark-symbol`、`show-folds`、`show-symbols` |
| auto-mode 单一来源 | `auto-mode-alist` 按 profile 的 file-types 选择 mode，不再维护第二份后缀表 |
| LSP ServerSpec | `zako-lang::profile::ServerSpec`；按 profile.servers 启动，空列表回退 `ZAKO_LSP_COMMAND`/`ZAKO_LSP_ARGS`（默认 `steel-language-server`） |
| LSP 自动启动与空闲诊断 | `LspExtension::poll` 扫描共享带文件 buffer，后台线程按 `auto_start` 自动启动（Scheme box 变量 `*lsp-auto-start*` 经 `%lsp-set-auto-start!` 同步控制总开关，默认开启）；同一 `(server, root)` 手动或自动只尝试一次，`lsp-stop` 取消进行中的启动且不触发重启；`%next-event` 100 ms 空闲 tick 轮询并提交变化帧；`didOpen`/`didSave`/`didClose` 立即发送，`didChange` 在 250 ms 静默窗口后合并为最新版本发送 |
| 多会话 | `LspState` 按 `(server name, root)` 复用；同语言 buffer 自动共享会话 |
| capabilities / encoding | 读取 `InitializeResult`；协商 UTF-8/16/32，默认 UTF-16；按 `textDocumentSync` 选择 full/incremental；缓存 17 元能力向量（hover/definition/documentSymbol/references/foldingRange 及 completion/rename/formatting/rangeFormatting/codeAction/signatureHelp/inlayHint/semanticTokens/workspaceSymbol/documentLink），`initialize` 声明对应 client capabilities（含 `workspace.workspaceEdit.documentChanges`）；`%lsp-supports?` 对常见 method 按缓存判断，未知 method 仍返回 `#t` 作为通用请求逃生口 |
| 文档生命周期 | `didOpen`/`didChange`/`didSave`/`didClose`；语言切换时 close+open；buffer 消失时 close；窗口路径中的 Windows verbatim 前缀在 URI 转换时剥离 |
| 服务端请求 | `workspace/configuration` 从 ServerSpec settings 应答；`workspace/applyEdit` 以 typed `ServerRequestId` 交给 host，应用 `changes` / `documentChanges` 文本编辑后回包；文件操作暂拒绝；string id 正确回显 |
| diagnostics 合并 | 按来源替换，多个 server 的诊断共存；`%buffer-diagnostics` 暴露完整 display 行；`diagnostics.scm` 合并 LSP 诊断与 tree-sitter 语法错误，提供诊断列表 `*Diagnostics*`、`next-error`/`previous-error` 与版本校验跳转 |
| LSP fold/symbol | `%lsp-folds`、`%lsp-symbols`、`%lsp-symbol-at`；Scheme 的 `folds`/`symbols`/`symbol-at` 按 server 能力选 LSP，否则回退 tree-sitter；imenu 只走 LSP documentSymbol（`%task-spawn-lsp "symbols"` 后台任务，保留层级，不回退） |
| LSP configuration | `%lsp-configuration` 从会话 settings 读取 section，支持 flat key 与 `a.b` 路径；Scheme `lsp-configuration` 返回 JSON |
| 编辑事务 | `zako-core::TextEdit`；`Buffer::check_edits` 做边界/重叠校验，`apply_edits` 逆序应用并合并为单个 undo group；`%buffer-apply-edits!` 暴露 display 坐标批量事务，要求所有区间落在 real 文本（不触碰 virtual span），整批校验通过后一次提交 |
| workspace edit | `workspace/applyEdit` 作为 typed request 交给 host；支持 `changes`/`documentChanges` 文本编辑，后台加载目标文件，版本不符或文件操作则回失败 |
| workspace root | 由 `zako-platform::workspace_root` 提供，LSP 与 `%workspace-root` 共用；取 `rt.cwd`，位于 git 仓库内时取最近含 `.git` 的祖先；不再由 ServerSpec root markers 决定 |
| 通用 LSP 请求 | `%lsp-request` + Scheme `lsp-request`；typed hover/definition 仍保留 |
| 验收覆盖 | `core-test.scm` 第二个 profile canary + 坏 query health；LSP 单元/集成测试覆盖 UTF-16、string id、configuration、workspace/applyEdit、didSave/didClose、多来源诊断、无手动启动的自动启动、空闲 tick 发布诊断与 250 ms 空闲去抖合并 |

## 14. 调研参考

调研时本机版本：Emacs 31.1、Neovim 0.12.6、Helix 25.07.1。以下结论用于本文的设计取舍。

### 14.1 Emacs

**tree-sitter**

- grammar 是动态库，运行时加载；搜索路径 `treesit-extra-load-path` → `~/.emacs.d/tree-sitter/` → 系统路径；`treesit-install-language-grammar` 负责编译安装；ABI 不匹配报 `version-mismatch`。
  - [Language Grammar](https://www.gnu.org/software/emacs/manual/html_node/elisp/Language-Grammar.html)
- major mode 用 `treesit-font-lock-rules`、`treesit-simple-indent-rules`、`treesit-defun-type-regexp`、`treesit-simple-imenu-settings`，最后 `treesit-major-mode-setup` 一次接线。
  - [Tree-sitter Major Modes](https://www.gnu.org/software/emacs/manual/html_node/elisp/Tree_002dsitter-Major-Modes.html)
- 多语言用 `treesit-primary-parser` + `treesit-range-settings` + local parser。
  - [Multiple Languages](https://www.gnu.org/software/emacs/manual/html_node/elisp/Multiple-Languages.html)
- query 通常内嵌在 mode Elisp 里，没有全局 query 目录/继承；capture 常直接是 face 名。
  - [treesit.el](https://github.com/emacs-mirror/emacs/blob/master/lisp/treesit.el)

**LSP**

- Eglot：`eglot-server-programs` 按 major mode 映射 server，支持 `:language-id`、`eglot-alternatives`；项目根用 project.el；一个 project + 一组 mode 一个连接。
  - [Setting Up LSP Servers](https://www.gnu.org/software/emacs/manual/html_node/eglot/Setting-Up-LSP-Servers.html)
- Eglot 明确不支持同一 buffer 多 server，建议外接 multiplexer。
  - [Multi-server support](https://www.gnu.org/software/emacs/manual/html_node/eglot/Multi_002dserver-support.html)
- 扩展用 `cl-defmethod` 扩 `eglot-client-capabilities`/`eglot-handle-request`/`eglot-handle-notification`。
  - [Extending Eglot](https://www.gnu.org/software/emacs/manual/html_node/eglot/Extending-Eglot.html)
- Eglot 声明 UTF-32/8/16，并按 server 返回的 `positionEncoding` 切换位置函数。
  - [eglot.el](https://github.com/emacs-mirror/emacs/blob/master/lisp/progmodes/eglot.el)
- lsp-mode：`lsp-language-id-configuration` + `lsp-register-client`/`lsp--client`；`add-on?` 支持同一 buffer 多 server，`multi-root` 支持多根。
  - [Adding new language](https://emacs-lsp.github.io/lsp-mode/page/adding-new-language/)、[lsp-mode.el](https://github.com/emacs-lsp/lsp-mode/blob/master/lsp-mode.el)

**借鉴**：`treesit-major-mode-setup` 的“一个通用 setup + mode 提供数据”；Eglot 的 `:language-id` 与位置编码协商。
**不借鉴**：query 内嵌 Elisp（不利于共享/继承）；Eglot 的单 buffer 单 server 限制。

### 14.2 Neovim

**tree-sitter**

- parser 是 runtimepath 里的 `parser/<lang>.so`；`language.add(lang, {path, symbol_name})` 动态加载；`language.register` 做 filetype 映射；ABI 由 C 侧检查。
  - [treesitter docs](https://neovim.io/doc/user/treesitter.html)
  - [language.lua](https://github.com/neovim/neovim/blob/master/runtime/lua/vim/treesitter/language.lua)
- query 是 `queries/<lang>/*.scm`；`; inherits:` 递归继承，`; extends` 追加，`query.set` 完全覆盖；`after/queries` 需要 `; extends`。
  - [query.lua](https://github.com/neovim/neovim/blob/master/runtime/lua/vim/treesitter/query.lua)
- 核心消费 highlights/injections/folds；indent 由 nvim-treesitter 插件提供；textobjects 独立插件；`locals` 仅兼容保留。
- nvim-treesitter `master` 已冻结，提供模块系统；`main` 重写为“装 parser + 发 query”，把高亮/折叠/注入还给核心。
  - [main README](https://github.com/nvim-treesitter/nvim-treesitter/blob/main/README.md)
  - [master README](https://github.com/nvim-treesitter/nvim-treesitter/blob/master/README.md)
  - [textobjects](https://github.com/nvim-treesitter/nvim-treesitter-textobjects)

**LSP**

- `vim.lsp.start`：按 name + root/workspace folders 复用；`capabilities` 与默认深合并；`settings` 是 `workspace/configuration` 应答源；`get_language_id` 可覆盖 languageId；多 server 天然支持。
  - [lsp docs](https://neovim.io/doc/user/lsp.html)
  - [lsp.lua](https://github.com/neovim/neovim/blob/master/runtime/lua/vim/lsp.lua)
  - [client.lua](https://github.com/neovim/neovim/blob/master/runtime/lua/vim/lsp/client.lua)
- 0.11+ 用 `vim.lsp.config`/`vim.lsp.enable`，合并顺序 `'*'` → `lsp/<name>.lua` → `after/lsp/<name>.lua` → `vim.lsp.config()`；`root_markers` 顺序即优先级。
- nvim-lspconfig 已退化为 `lsp/*.lua` 数据仓库，旧 `require('lspconfig')` 框架废弃。
  - [nvim-lspconfig](https://github.com/neovim/nvim-lspconfig)

**借鉴**：query 目录 + 继承/覆盖；parser 动态加载；`vim.lsp.config` 的合并顺序；session 按 name+root 复用；多 server。
**不借鉴**：`root_markers` 自动探测；zako 的 workspace root 固定为 cwd 或 git root。
**不借鉴**：老 nvim-treesitter 把 highlight/indent 放进插件的模块系统（与核心/ABI 双重耦合）。

### 14.3 Helix

- `languages.toml` 的 `[[language]]` 覆盖 file-types（含 glob）、language-id、roots、comment tokens、grammar、indent、servers 等；内置配置编进二进制，用户/workspace 配置按 name 合并。
  - [Languages](https://docs.helix-editor.com/languages.html)
  - [config.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-loader/src/config.rs)
  - [syntax/config.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-core/src/syntax/config.rs)
- grammar 是运行时加载的 `runtime/grammars/<name>.so`；`hx --grammar fetch/build` 按 `source.git/rev` 编译；ABI 校验 13..=15。
  - [grammar.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-loader/src/grammar.rs)
  - [Adding languages](https://docs.helix-editor.com/master/guides/adding_languages.html)
- query 在 `runtime/queries/<lang>/`；`; inherits:` 文本替换；用户文件整文件覆盖，不能按规则合并。
- LSP：`[language-server]` + `language-servers`（only/except features）；`config` 同时用于 initializationOptions、`workspace/didChangeConfiguration`、`workspace/configuration`；session 按 `(server, root)` 复用；支持多 server。
  - [helix-lsp/src/lib.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-lsp/src/lib.rs)
  - [client.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-lsp/src/client.rs)
  - [application.rs](https://github.com/helix-editor/helix/blob/25.07.1/helix-term/src/application.rs)
- 没有插件系统；LSP 功能是 Rust 枚举 + 大 match，加功能必须改核心。

**借鉴**：LanguageProfile 的字段设计；运行时 grammar 加载；`config` 三点复用；`(server, root)` 复用；only/except feature。
**不借鉴**：LSP feature 写死枚举；命令/UI 全在 Rust；静默失败。

### 14.4 规范与通用参考

- tree-sitter parser API / 节点与增量解析：
  - [Using Parsers](https://tree-sitter.github.io/tree-sitter/using-parsers/)
- tree-sitter query 语法、predicates、directives：
  - [Query Syntax](https://tree-sitter.github.io/tree-sitter/using-parsers/queries/1-syntax.html)
- LSP 3.17 规范（Position/Range/Diagnostic/TextEdit/SemanticTokens/PositionEncoding）：
  - [LSP Specification](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)

---

## 15. 未决问题

1. **动态 grammar 的信任边界**：是否允许从 workspace 加载 `.so`？Helix 对 workspace 配置有 trust 门禁；zako 需要定义自己的策略。
2. **ABI 固定策略**：runtime 的 tree-sitter 版本升级时，旧 grammar 如何处理？是否需要内置 ABI 区间和重编译提示。
3. **多 server 的 UI 仲裁**：多个 server 都返回 hover/definition/诊断时，谁优先、如何展示来源；0.2.0 的会话解析与 imenu 仍取第一个绑定，仲裁未定。
4. **通用 `%lsp-request` 的 JSON 表示**：completion 与 documentSymbol 的范围已定案为 typed 原语/后台任务（`%lsp-completion` + `lsp-completion`、`%lsp-symbols` + `lsp-symbols-source`、imenu 的 `%task-spawn-lsp "symbols"`），不依赖通用请求的 JSON 表示；通用 `%lsp-request` 的 JSON 表示如何与 Scheme 值互转仍待定。
5. **query directive 支持**：是否支持 `#set!` 元数据（injection.language/priority/conceal）；不支持则 Helix/Neovim 风格 query 不能直接复用。
6. **parse 线程**：何时把 parse 移出 owner 线程；移动后 tree/版本一致性如何保证。
7. **workspace root**：已定案为 zako 启动 cwd；在 git 仓库内取 git root。暂不支持多 root。
8. **嵌入语言的 LSP**：按范围路由到不同 server，还是首期只对主语言启动。
9. **打包**：grammar 动态库随二进制分发，还是首次运行下载/编译；与离线环境的关系。
10. **Scheme API 形态**：`define-language` 是宏还是函数；profile 是 plist/alist/struct；如何做局部 override 与继承。

这些问题不影响当前实现，但会影响后续扩展的设计；实现前应逐项定案。
