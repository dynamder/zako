# 语言功能设计：tree-sitter + LSP

> 本文是 M6 阶段的实现记录与当时取舍。目标架构、总体设计原则与调研参考见
> [`language-architecture.md`](language-architecture.md)；两者冲突时以后者为准。
>
> 后续通用化进展：`LanguageProfile`/`LanguageRegistry`、独立 `QueryEngine`、
> 按 `(buffer, language)` 失效的 `Document`、`Result` 错误传播，以及 LSP 的
> `ServerSpec`、多会话、能力/位置编码协商、`didOpen/didChange/didSave/didClose`
> 已落地。当前实现状态见架构文档 §13.4；本文以下内容保持 M6 原貌。
>
> 虚拟内容（inlay hint / 折叠所需的可编辑文本层）的设计见
> [`virtual-content.md`](virtual-content.md)，尚未实现。

本文是 M6 阶段的详细设计。决策输入见对话记录：tree-sitter 作为**唯一语法源**；
grammar 采用「静态核心 + 动态扩展」，当前只做 Scheme；LSP 首期做**诊断 + 跳转 + hover**；
`lisp/core` 从 `load` 平铺命名空间改为 **`require` 模块**（热重载问题后续单独处理）。

## 0. 结论摘要

| 项 | 决策 |
|---|---|
| 语法期（高亮/缩进/结构） | tree-sitter + `tree-sitter-scheme`，静态链接 |
| 语义期（诊断/跳转/hover/符号） | `steel-language-server 0.8.3`（与 `steel-core` 同 pin） |
| 两者关系 | 不重叠：server 的 `semanticTokens` 返回 `None`，高亮只能靠 tree-sitter |
| Rust/Scheme 边界 | 不变：Rust 不存 Scheme 值、不回调 Scheme；LSP 结果一律走异步事件 |
| 位置表示 | core 内部 char index；tree-sitter byte；LSP 协商 **UTF-8** 后也是 byte |
| 新 crate | `zako-lang`（tree-sitter）、`zako-lsp`（协议/进程） |
| 不依赖新 crate 的第一步 | L0（face 通路 + 异步事件） |

## 1. 目标与非目标

**目标**

- 打开 `.scm` 就有语法高亮；`C-j` 缩进由 AST 决定而不是手写扫描器。
- 结构化移动：`forward-node` / `parent` / `expand-region`，不再依赖 `scm-mode` 私有实现。
- 诊断（未定义标识符、未使用变量、静态 arity）以 overlay 形式显示。
- `M-.` 跳转定义、hover 显示文档、imenu 列出顶层定义。

**非目标（本轮明确不做）**

- 多语言：语言表保留结构，但只有 `scheme` 一条真实记录。
- 动态加载 grammar（`dlopen`）：只留 loader trait。
- 补全浮层 popup：L5 之前补全走 minibuffer。
- inlay hints 留待后续；折叠已通过虚拟内容（`Replace` span）落地，见
  `docs/virtual-content.md`。
- 多 workspace / 远程 LSP。

## 2. 现状与需要打通的接缝

> 下表是 L0 改造**之前**的基线，用来解释每项接缝的动机；S1–S6 已在 §5/§6/§8 落地。

| # | 位置 | 现状 | 需要 |
|---|---|---|---|
| S1 | `zako-render/src/layout.rs:26` | 每帧 `FaceTable::default()`，`LineDisplay.faces` 恒空 | 从 Editor 取真实 face 表并合并 run |
| S2 | `zako-render/src/face.rs` | `FaceId` 是 6 成员枚举 | 名字→id 注册表，支持「每语言一个高亮面」 |
| S3 | `zako-core/src/overlay.rs` | `Overlay.face: u16` 已预留但无人消费 | 接到 S1 的合成里 |
| S4 | `zako-core/src/event.rs` | `InputEvent` 无异步变体 | 增加 `Async`，让 LSP 通知能进 owner 事件流 |
| S5 | `zako/src/main.rs:143` | `tx` 只传给 UI 线程 | Runtime 保留一份 Sender 供后台线程使用 |
| S6 | `zako-lisp/src/engine.rs:14` | core 用 `(load ...)` 平铺加载 | 改 `require` 模块（M6-0） |

S1–S5 不引入任何新依赖，是 L0 的全部内容；S6 是 L1 之前的前置改造。

## 3. 职责划分

| 能力 | tree-sitter | LSP |
|---|---|---|
| 语法高亮 | ✅ 唯一来源 | ❌（`semantic_tokens_full` 返回 `None`） |
| 缩进 / 结构导航 / 折叠 | ✅ | ❌ |
| 诊断 | ❌ | ✅ `publishDiagnostics` 推送 |
| 定义 / 引用 / 重命名 | ❌ | ✅（rename 仅单文件） |
| hover / documentSymbol | ❌ | ✅ |
| 补全 | 后补语法级 | ✅ 语义级（触发字符 `(`） |
| 格式化 | ❌ | ❌（server 未实现，不做） |

Rust 负责机制（解析、查询、传输、位置换算、缓存），Scheme 负责策略（语言表、主题、
命令、UI 表现、server 配置）。沿用 `docs/design.md` 的两条硬边界。

## 4. M6-0：`lisp/core` 模块化

### 4.1 依赖图（已核实）

按现有加载顺序 `util → vars → messages → hooks → keymap → buffer → window → undo →
files → modes → minibuffer → commands → scm → command-loop → init`，跨文件引用全部向后，
**无环**。因此每个文件在头部显式 `require` 其直接依赖即可，不需要重构文件边界。

### 4.2 形态

```scheme
;;; lisp/core/buffer.scm
(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")

(define (buffer-insert ...) ...)

(provide buffer-insert buffer-delete buffer-string ...)
```

- 提供列表显式枚举，不用通配；`provide` 漏了会在编译期就有 "free identifier"，正好替代
  一部分 LSP 诊断的作用。
- 入口收敛为单一 `init.scm`：`load_core` 只 `(load "<core>/init.scm")`，Rust 侧没有
  `CORE_FILES` 文件表，也不嵌入 Scheme 源码；core 目录在运行时发现。
- **宏必须由模块提供（`require` 进来），不能来自全局 `load` 作用域的宏。** 实测：全局宏在
  模块内展开出的 `define` 无法被该模块 `provide`（报 free identifier）；改成模块提供后
  整条链可用（spike 4.4-7）。因此 `define-buffer-local` / `setq-local` /
  `with-buffer-locals` / `define-command` / `define-derived-mode` / `define-minor-mode`
  全部随 `vars.scm` 变成模块提供，所有消费者显式 `require "vars.scm"`。
- `provide` 普通宏即可，**不需要** `(for-syntax ...)`；`define-syntax (name args)` 这种
  template 写法在 0.8.3 不支持，统一用 `syntax-rules`。
- 相对 `require` 以**发起 require 的文件**为基准解析（已实测），所以模块内写
  `(require "util.scm")`，不必拼接绝对路径。

### 4.3 可变状态（已实测，结论：必须装箱）

spike 结果：**对导入绑定 `set!` 只改导入方自己的副本，定义方看不到。**

```
;; state.scm: (define counter 0) (define (read-counter) counter)
(initial 0 0)
(after-set 100 0)      ; 导入方 set! 后，定义方 read-counter 仍是 0
(after-bump 100 5)     ; 定义方内部 set! 生效，导入方仍读到 100
```

两边的 cell 相互独立，所以不能靠 `set!` 共享状态。但**装箱可以**：

```scheme
;; 定义方
(define counter (box 0))
(define (read-counter) (unbox counter))
(provide counter read-counter)
;; 导入方
(set-box! counter 100)   ; 定义方立刻看到 100
```

因为 `require` 复制的是绑定而不是 box 对象本身，`set-box!` 改的是同一个 box。

实际改造范围比预想小得多。全仓 25 处 `set!` 里只有 **11 处跨模块**，集中在 3 个变量：

| 变量 | 定义处 | 跨模块写 |
|---|---|---|
| `*key-prefix*` | keymap.scm | commands ×5、command-loop、init |
| `*kill-ring*` | kill-ring.scm | 无；写入口是 `kill-new` / `kill-append`，scm 通过 API 调用 |
| `*running*` | commands.scm | init |

kill ring 是多条目共享状态，后来从 `commands.scm` 迁到 `kill-ring.scm`，写入口收敛到
`kill-new` / `kill-append`；上表只反映 M6-0 当时的状态。

其余 14 处都在定义方自己的模块内（`*commands*`、`*buffer-locals*`、
`*buffer-local-defaults*`、`*messages*`、`*hooks*`），保持 `set!` 即可。

落地方式：这 3 个变量改成 box，定义方额外提供访问器，调用方只看见函数、不看见 box：

```scheme
(define *key-prefix* (box '()))
(define (key-prefix) (unbox *key-prefix*))
(define (set-key-prefix! v) (set-box! *key-prefix* v))
(provide key-prefix set-key-prefix!)
```

### 4.4 spike 结果（2026-12-08，release 构建）

| # | 问题 | 结果 |
|---|---|---|
| 1 | Windows 绝对路径 `require` | ✅ 可用 |
| 2 | 相对 `require` | ✅ 以发起文件为基准 |
| 3 | `provide` 值 / 函数 / 宏 | ✅ 都可用，宏不需要 `for-syntax` |
| 4 | 对导入绑定 `set!` | ❌ 两边独立 cell |
| 5 | `box` / `set-box!` 跨模块 | ✅ 可见 |
| 6 | 模块缓存（二次 `require`） | ✅ 只执行一次（热重载回归确认） |
| 7 | 模块提供的宏生成 `define` 并被 `provide` | ✅ 可用 |
| 8 | 全局 `load` 作用域的宏生成 `define` 并被 `provide` | ❌ free identifier |
| 9 | 拼错 `provide` 名字 | ✅ 报错带文件行列（路径显示为 `\\?\D:\...`） |

`--batch` 冷启动（含 `Engine::new` + `load` 全部 core）：约 193–204ms。

### 4.5 已知回归

`require` 有模块缓存（spike 6），同一文件第二次 `require` 不重新执行，所以
`C-c C-l` 重载 core 文件的旧语义会失效。本轮只保证「启动时正确加载」，热重载的重定义
时机与缓存失效策略留到后续单独设计，先记录在 `docs/impl.md` 的偏离表里。

### 4.6 最终形态（已完成）

**所有 Scheme 都从磁盘加载，没有任何内嵌副本或 Rust 侧文件表。**

- 23 个 core 文件全部是模块：头部 `(require "...")` 声明依赖，尾部
  `(provide ...)` 声明导出。
- `lisp/core/init.scm` 是唯一的组合根：它 `require` 其余 21 个文件，并做启动接线
  （默认键位、初始 mode、`(zako-init)`）；`lsp.scm` 由 LSP 扩展加载。
- Rust 侧只剩两条信息：core 目录和入口文件名 `init.scm`。`engine.rs` 里的
  `CORE_FILES`、`MODULE_FILES`、`core_source()` 全部删除，`core_cache.rs` 也已删除。
- 入口用 `load` 而不是 `require`：被 `require` 的模块，其导出只落在**导入方**的作用
  域；入口自身被 `load` 时作用域就是全局环境，因此它 `require` 进来的 21 个模块的
  导出都成为全局绑定。用户 `eval`、`--batch` 测试脚本、以及 Rust 按名字调用的
  `command-loop` 才能看到完整 core。
- core 目录查找顺序：`ZAKO_CORE_DIR` → 当前目录下 `lisp/core` → 可执行文件所在目录
  及其 8 层祖先下的 `lisp/core`（覆盖 `target/debug/build/<crate>/<hash>/out` 这类
  测试可执行文件，也覆盖把 `lisp/` 放在二进制旁边的发布布局）。找不到就明确报错，
  不回退到任何内嵌副本。

| 改动 | 说明 |
|---|---|
| 23 个 `.scm` | 各自的 `require`/`provide`，依赖由实际使用分析生成后人工核对 |
| `init.scm` | 组合根：require 全部 core + 启动接线 |
| `core_dir()` | `zako-platform` 新增发现逻辑，替代 `core_dev_dir()` |
| `load_core` | 从「按表逐个 load」变成「load 入口文件」 |
| 3 个共享变量 | `*key-prefix*` / `*running*` / `*kill-ring*` 装箱 |
| 命令表 | 存闭包（见 4.7-2） |

验证：`core-test`、`scm-test`、`collab/typing.scm`、`cargo xtask test` 全绿；
从仓库外的目录启动也能通过可执行文件相对路径找到 core。

### 4.7 迁移中踩到的规则

1. **`fn` 是 Steel 保留字。** 参数或 rest 绑定叫 `fn` 会得到
   `lambda expects an identifier for the arguments, found: lambda`，位置指向 `define`
   行，完全看不出是名字问题。命名避开 `fn`。
2. **命令表必须存闭包，不能存符号再 `eval`。** 模块内的函数带 mangling，从
   `vars.scm` 里 `eval` 符号拿不到；闭包由注册点直接传入。`load` 会重跑顶层注册，
   所以重新 `load` 定义文件仍然有效；`define-command` 的命令名因此不需要 `provide`。
3. **共享状态的"读"也要走访问器。** 导入方拿到的是 `require` 时刻的绑定副本，定义方
   之后 `set!` 的新值它看不到——与写侧对称。`*messages*` 这类会被重建的状态一律
   `provide` 一个 `(messages-list)` 这样的包装。真正需要双向共享的 4 个变量用
   `box` + `set-box!`，因为 `require` 复制的是绑定而不是 box 对象。
4. **模块只能 `require` 模块。** 不能让模块去 `require` 一个 `load` 脚本取定义，
   所以迁移必须按依赖顺序推进（现有加载顺序天然满足）。
5. **入口必须 `load`，不能 `require`。** 否则所有导出只落在入口的模块作用域，全局环境
   里什么都没有，`eval` 和测试脚本会大面积 free identifier。
6. **把裸变量换成函数时，`cond` 子句要补括号。** `(cond (running? body))` 和
   `(cond ((running?) body))` 语义相反：前者被 Steel 当成 3 参数调用且不报错，事件
   循环因此不再递归，重复求值会挂死。

### 4.8 剩余事项

1. 热重载：`require` 的模块缓存仍在，`C-c C-l` 重载 core 文件只在首次生效。语义待
   单独设计，见 4.5。
2. 发布打包：二进制现在依赖 `lisp/` 目录，需要决定随包分发还是首次运行解压；当前按
   「放在二进制旁边」实现。

## 5. L0：face 通路 + 异步事件（已实现）

### 5.1 face 注册表

`Face` / `Color` / `FaceTable` 从 `zako-render` 移入 `zako-core`，render 只做 re-export。

```rust
// zako-core/src/face.rs
pub struct FaceId(pub u16);          // 新增类型，带保留常量
impl FaceId {
    pub const DEFAULT / MODE_LINE / MODE_LINE_INACTIVE / MINIBUFFER /
              MINIBUFFER_PROMPT / ECHO / ECHO_ERROR;
    pub const BUILTIN_COUNT: u16 = 7;
}
pub struct FaceTable { faces: Vec<Face>, names: HashMap<String, u16> }
impl FaceTable {
    pub fn define(&mut self, name: &str, face: Face) -> FaceId; // 重定义保 id
    pub fn id(&self, name: &str) -> Option<FaceId>;
    pub fn get(&self, id: FaceId) -> Face;                     // 越界回落 default
}
```

- 0..=6 保留给框架自身的面，名字固定；用户面从 7 开始按需分配。
- 重定义同名面**保留 id**，已绘制的 overlay 不会指错槽位。
- `Editor` 持有 `faces: FaceTable`；`build_frame` 克隆进 `Arc<FaceTable>` 快照，
  UI 线程只读，不需要锁。
- Scheme 侧：`(%define-face name fg bg bold italic underline dim)` 返回 id，
  `(%face-id name)` 查询；颜色接受 `""`/`default`、颜色名、`#rrggbb`。
  语法高亮面名约定：`keyword` `string` `comment` `number` `constant` `function`
  `operator` `delimiter` `type`，没定义的回落到 default。`variable` 仍由
  `highlights.scm` 标注，但 `faces.scm` 故意不定义，因此是 no-op。

### 5.2 overlay → FaceRun

`build_lines` 对每一行取 `buffer.overlays.overlapping(line_start, line_end)`，交给
`render_line`：

1. 逐 grapheme 输出显示文本，同时记录 `(buffer char 范围, 输出字节范围, 显示 cell 范围)`；
   tab 展开、横向滚动裁剪都在这一步发生。
2. 按 syntax → diagnostic → overlay 的顺序把每条 range 画进 cell 槽位（后写覆盖先写，
   二分定位第一条可能相交的 grapheme）。
3. 相邻同 face 的 cell 合并成 `FaceRun`，同时带上字节范围。

必须走这张逐 grapheme 映射表：overlay 的坐标是 buffer char，`FaceRun` 的坐标是渲染后的
display cell + 字节范围，两者在 tab 和宽字符处会错开。`FaceRun` 不做第二次 char→cell
换算：paint 直接按字节切片、按 cell 定位。测试 `overlays_become_face_runs` 覆盖 tab 展开
（`a\tbc`，overlay 落在 `bc` 上 → run 从显示列 8 开始），`wide_glyphs_map_to_their_cells`
覆盖 CJK。

### 5.3 合成顺序（L1/L3 接入时生效）

```
region / isearch overlay      (Scheme 写入的 overlay，最高)
diagnostic underline          (LSP，L3)
syntax capture                (tree-sitter，L1)
default face
```

同一区间多层叠加按固定顺序覆盖：syntax capture → diagnostic → overlay，
实现在 `render_line` 的单行合并里。

### 5.4 异步事件

```rust
pub enum InputEvent {
    Key(KeyInput), Mouse { .. }, Resize(u16, u16), Paste(String), Focus(bool), Quit,
    Async { topic: String, payload: String },
}
```

- `Runtime` 现在同时持有 `input: Receiver` 和 `input_tx: Sender`；
  `Runtime::post(topic, payload)` 可以从任意线程注入（LSP 传输线程就走这里）。
- native：`%post-async`；`%next-event` 把 `Async` 编码成
  `#("async" topic payload)`。
- Scheme 侧新增 `lisp/core/events.scm`：

```scheme
(on-async 'lsp/diagnostics handler)   ; topic 可以是 symbol 或 string
(dispatch-async! topic payload)       ; 未注册的 topic → message 提示
(next-event)                          ; 阻塞点：跳过并分派 async，直到拿到真实输入
```

- **topic 归一化**：Rust 发的是字符串，Scheme 写的是符号，`events.scm` 在
  `on-async` / `off-async` / `dispatch-async!` 三处统一 `string->symbol`。
  不做这层，`(on-async 'ping ...)` 收不到 `"ping"`，且失败是静默的。
- `command-loop.scm` 和 `minibuffer.scm` 都改用 `(next-event)`，所以 async 事件
  在等待按键和等待 minibuffer 输入时都会被及时分派，不会饿死输入。

### 5.5 验收

- `zako-core`：`FaceTable` 的保留 id、重定义保 id、未知 id 回落。
- `zako-render`：overlay → `FaceRun`（含 tab 展开）。
- `zako-lisp`：`runtime.post("test-topic", "42")` 后 `(%next-event)` 能取到；
  `core-test.scm` 覆盖 handler 分发与未注册 topic 的提示。
- 全量 `cargo xtask test --offline` 与 `core-test` / `scm-test` / collab 测试全绿。

`--dump-frame=ansi` 和 `check-face` 都能从命令行确认 `FaceRun`；
`--dump-frame` 纯文本仍只输出字符。`zako-render` 的单测继续覆盖 overlay → run 的
底层映射。


## 6. L1：tree-sitter 高亮（已实现）

### 6.1 crate 形态

```
crates/zako-lang/
  queries/scheme/highlights.scm   从 tree-sitter-scheme 0.25 拷来；`variable` 规则保留但默认无 face
  src/lib.rs                      Language 描述符 + 注册表（按扩展名/按 id 查找）
  src/parse.rs                    Document：Parser + Tree + 上次文本，做增量解析
  src/highlight.rs                Highlighter：编译 query，产出 HighlightRun
```

依赖只有 `tree-sitter = 0.26.13` 和 `tree-sitter-scheme = 0.25.0`（静态链接，编译期
把 grammar 的 C 代码编进来）。语言是**数据**：`Language { id, extensions, grammar,
highlights }`，加语言只需要在 `LANGUAGES` 里加一条。

`zako-core` 不认识 tree-sitter：它只定义 `HighlightRun { start, end, face }` 和
`HighlightLayer { runs, version, covered }`，由 `zako-lang` 填、`zako-render` 读。

### 6.2 流水线

1. `Runtime::redisplay` 先调 `LangState::refresh(&mut editor)`。
2. 每个可见 buffer 算出**可视字符区间**（窗口起始行到末行 + 1 行余量，多窗口取并集）。
3. 若 `layer.version == buffer.version` 且 `layer.covers(range)` 直接返回——滚动到
   同一版本的另一段时才重新查询。
4. 否则取 `Arc` 外的文本快照 `rope.to_string()`，按版本走 `Document::reparse`，
   再用 `Highlighter::runs(..., Some(range))` 只查询可视区间。
5. 结果写回 `Buffer.highlight`，渲染时与 overlay 叠加。

**增量解析**：`Document` 保存上次文本，用最长公共前后缀算出
`(start_byte, old_end_byte, new_end_byte)`，调用 `Tree::edit` 后
`parser.parse(text, Some(&old_tree))`。单字符编辑不再全量重解析。

这里踩过一个坑：不调用 `Tree::edit` 就把旧树交给 parser，tree-sitter 会按位置复用
子树。`"(define x 1)"` 删空后再解析 `""`，根节点仍是 `0..12`，随后 query 的
`#match?` 谓词按节点范围切文本直接 panic（`range end index 1 out of range for slice
of length 0`）。现在有双保险：正确调用 `Tree::edit`，且解析结果若
`root.end_byte() > text.len()` 就退回冷解析。

**性能**（release，`timing_probe`）：

| 文件大小 | 冷解析 | 每次编辑重解析 | 可视区查询 |
|---|---|---|---|
| 27 KiB | 3.4 ms | 0.4 ms | 0.5 ms |
| 115 KiB | 14.6 ms | 2.0 ms | 0.9 ms |
| 509 KiB | 68.8 ms | 13.1 ms | 2.9 ms |
| 2.1 MiB | 288 ms | 73 ms | 10.8 ms |

结论要分开说：

- **查询**是可视区限定的，确实与文件大小解耦（2.1 MiB 文件也只花 10.8 ms，且只在
  滚动到新区域时发生）。
- **解析**不是：tree-sitter 每次拿到新文本仍要扫一遍，实测约 20 ms/MB（release，
  单字符编辑也一样，因为 `tree.edit` 只省下子树构造，不省词法扫描）。
- 所以 500k 字符上限是**按"每次按键的解析开销"定的**：0.5 MiB ≈ 13 ms/键，已经在手感
  临界点；2 MiB 的 73 ms 完全不可用。超过上限时关闭整个 buffer 的高亮（仍保留结构
  解析给 L2 用）。这是保守值，不是硬性技术边界。
- 真要支持大文件，正解是 `Parser::set_included_ranges` 只解析可视区，或把解析挪到
  后台线程；两者都留到 L2 之后再评估。

### 6.3 面与语言绑定

- capture 名 → face 名映射写在 `zako-lang::highlight::face_name`（`keyword`、`string`、
  `comment`、`number`、`constant`、`function`、`operator`、`delimiter`、`type`）。
  没定义的 face 就跳过——`variable` 故意不定义，所以普通符号保持默认色。
- 颜色在 `lisp/core/faces.scm`（纯 Scheme，`%define-face` 调用）。换主题只改这个文件。
- buffer 用哪门语言：major mode 调 `(%set-buffer-language! buffer "scheme")`
  （`scm-mode` 里设置）；显式语言优先，否则按文件扩展名推断。
- 渲染时先铺语法 run，再铺 overlay：同一字符后者覆盖前者。

### 6.4 已知限制

1. 只有 Scheme 一门语言。加语言需要新的 grammar 依赖，语言表已就位。
2. 每次按键的**解析**成本与文件大小线性相关（约 20 ms/MB，release），500k 字符上限
   就是按这个定的：0.5 MiB ≈ 13 ms/键，2 MiB ≈ 73 ms/键。上限是保守值，不是硬边界；
   大文件的专项方案（可视区 `set_included_ranges` / 后台解析）留到 L2 之后，
   记录在 [`impl.md`](impl.md) 第 8 节第 12 条。
3. 多窗口只取各自的可视区间并集；offscreen 的 buffer 不保留高亮。
4. 折叠、indent、结构导航仍归 L2。

### 6.5 Windows 构建注意

MSVC 的 `cl.exe` 在本机编译 tree-sitter 的 C 代码会失败：

```
cl: 命令行 error D8050 :无法执行 c1.dll: 未能将命令行放入调试记录中
```

`/Z7`、`/Zi`、`CFLAGS=/Z0` 都不行，换 `clang-cl` 可以（ABI 兼容、链接用 MSVC 的
link.exe）。`cargo xtask build` 会在 `CC` 未设置时自动探测；直接跑 `cargo build`
则需手动设置 `$env:CC = "C:\Program Files\LLVM\bin\clang-cl.exe"`。产物会缓存，
之后普通 `cargo build` 不再需要这个变量。`cargo xtask doctor` 会打印探测结果。


## 7. L2：AST 缩进与结构导航（已实现）

**实现是语言无关的。** Rust 侧不知道 `define`/`let` 是什么，也不认识任何 grammar 的
节点名；它只回答「包围这个位置的分支节点长什么样」「下一个具名节点在哪」。语法策略
（哪些 head 算 body 形式、缩进几列）留在 major mode 里。

### 7.1 缩进：通用上下文 + 模式策略

`zako-lang::indent::context` 返回一个纯结构描述：

```rust
pub struct IndentContext {
    pub open_column: Option<usize>,      // 包围分支的起始显示列
    pub first_arg_column: Option<usize>, // 第二个子节点若与分支同行，其起始列
    pub head: String,                    // 第一个子节点是叶子时的文本
    pub head_is_branch: bool,            // 第一个子节点本身有子节点
    pub completed_after_head: usize,     // 该位置之前已结束的、head 之后的子节点数
    pub in_multiline_token: bool,        // 位于跨行的字符串/注释内部
}
```

几条通用规则：

- 位置正好落在某个分支节点起点时，包围分支取它的**父节点**——所以顶层的第一个
  form 不会被自己再缩进一次。
- 包围分支是 `root` 时视为顶层，`open_column = None`。
- 列一律是**显示列**（tab 展开后），与渲染共用 `display_width_with_tabs`，不会出现
  缩进列和屏幕列差一个 tab 的问题。

`scm-mode` 的 `scm-indent-column` 用这个上下文 + `*scm-indent-specs*` 表算出列号；
表还是那一张，没搬到 Rust。`scm-align-first-arg` 和 `%parse-partial-sexp` 的缩进用法
已删除（`%parse-partial-sexp` 仍给 `match-paren` 用）。

### 7.2 结构导航

`zako-lang::nav` 全部只操作**具名节点**，不匹配 kind：

| 函数 | 语义 |
|---|---|
| `node_at(tree, text, pos)` | 包含该位置的最小具名节点 |
| `parent(...)` | 再上一层 |
| `kind_at(...)` | 只用于 `describe-node` 显示 |
| `forward(...)` | 在节点起点→跨过整个节点；在节点末尾→跳到下一个节点末尾 |
| `backward(...)` | 正好在节点末尾→回到该节点起点；否则跳到前一个节点的起点 |

natives：`%tree-indent-context`、`%tree-node-range`、`%tree-node-parent`、
`%tree-node-kind`、`%tree-forward-node`、`%tree-backward-node`。
每个 native 都会先让 `LangState` 把树同步到当前 buffer 版本——所以
`indent-region` 逐行编辑时不会读到过期的树。

命令定义在 `commands.scm`（**不是** scm-mode）：`forward-node`、`backward-node`、
`up-node`、`mark-node`、`describe-node`，任何 major mode 都能直接绑定。
`scm-mode-map` 里绑：

```
C-M-n  forward-node      C-M-p  backward-node      C-M-u  up-node
```

**偏离原计划**：原设计写的是把 `C-M-f/b` 改绑到节点导航。实现时发现
`forward-sexp`/`backward-sexp` 对 Scheme 更合适（一次跨一个完整 sexp），而节点导航
是更细粒度的补充，两者并存更好，所以保留原绑定，新命令用 `C-M-n/p/u`。

### 7.3 验收

- `zako-lang`：缩进的 6 条 golden（顶层、body、首参不同行、嵌套 head、多行字符串、
  tab 列）+ 导航的 7 条（最小节点、父节点、跨 form、末尾回跳、文档边界、kind、
  末尾继续下移）。
- `scm-test.scm` 原有 7 条缩进断言全部沿用未改，说明新实现与旧扫描器行为一致；
  新增 5 条：节点前进/后退、`up-node`、`mark-node`、跨行字符串行不动。
- 全量 `cargo xtask test` 与 collab 测试全绿。

### 7.4 已知限制

`indent-region` 每缩进一行都会触发一次重解析（版本变了），大区域是 O(n²)。目前只
用于小区域，交互上没问题；如果以后要批量格式化，应该一次性解析整棵树再逐行计算。

## 8. L3：LSP 客户端（已实现）

### 8.1 结构

```
crates/zako-lsp/
  src/jsonrpc.rs   Content-Length 帧；一行一个 header，允许附加 header
  src/client.rs    子进程 + stdio + 传输线程 + id 关联 + stderr 泵
crates/zako-lsp-host/src/
  session.rs        握手、文档同步、请求封装、URI/位置换算、诊断落到 buffer
  native.rs         %lsp-* 原语
  extension.rs      扩展注册、事件泵、状态
lisp/core/lsp.scm   命令（M-.、hover、状态、启停）；由扩展在 core 之后加载
```

`zako-lsp` 只认 JSON 和字节流，不认识 Scheme、也不认识 buffer；`zako-lisp` 做策略。

### 8.2 进程与传输

- `Client::spawn` 起子进程，stdout/stderr 各一个线程，stdin 加锁写入。
- **stderr 必须持续读**：steel-language-server 每处理一次变更就往 stderr 打一行
  计时（`on change time: ...`），不读会写满管道把 server 卡住。读到的行只保留在
  事件流里，不往 echo area 抛（否则每次按键都会刷屏）。
- 响应按数字 id 关联：传输线程把结果塞进 `HashMap<i64, Result<Value, Value>>` +
  condvar；`wait_response(id, timeout)` 只等这一条，通知仍留在事件通道里。
- server → client 的请求自动回：`workspace/configuration` 返回与 items 等长的 null
  数组，其余返回 null。不回的话不少 server 会卡在握手阶段。
- 退出/EOF 会标记 `exited` 并唤醒所有等待者，调用方不会永久阻塞。

### 8.3 启动与握手

- 工作目录 = 文件向上找到的第一个含 `.git` 的目录；没有就用文件所在目录。
  server 的 workspace root 取的是**进程 cwd**，所以这一步不能省。
- `initialize` 参数声明 `general.positionEncodings = ["utf-8"]`、
  `publishDiagnostics.versionSupport`、`hover.contentFormat = ["plaintext"]`。
  协商成 utf-8 后，LSP 的 `character` 就是**行内字节列**，和 rope 的 byte 直接换算，
  不需要 UTF-16 表。
- 启动超时 15 秒（server 会先索引整个工作区，再回 initialize）。
- `STEEL_LSP_HOME` 指向 `config_dir()/steel-lsp`，可用 `ZAKO_LSP_HOME` 覆盖
  （测试把生成文件留在 target 下）。

### 8.4 宿主全局（zako 特有）

server 逐文件分析，而 `%buffer-insert!` 这类 Rust native 不在任何 `.scm` 里，会被报成
free identifier。启动前生成 `globals.scm`：

```scheme
(#%register-global "%buffer-insert!")
...
(#%ignore-unused-identifier "_")
```

**只注册 `%` 开头的名字**。core 的 Scheme 现在就在磁盘上、且已经是 `require` 模块，
server 能自己解析；把所有全局都注册进去会把真正的拼写错误一起盖掉。

全局名从运行中的 `Engine::globals()` 取，`load_core` 之后由 owner 线程存进
`Runtime`，因此列表永远和当前二进制一致，不用手维护。

### 8.5 文档同步

server 只支持 `TextDocumentSyncKind::Full`，所以每次发全文：

- LSP 的 drain 与文档同步从 finalize 移到事件泵：`%next-event` 在 commit 前调用
  `poll_lsp`，`%redisplay` 也显式 poll；`view` / `commit` 不再有 I/O。
- `sync_lsp` 只看选中 frame 的可见 window 对应的 buffer；先比较 version，未变就
  不构造文本，变了才入队（同一版本只入队一次）。
- 同步线程**250 ms 内合并**，同一个 URI 只留最新一版，再发 `didChange`；
  第一次发 `didOpen`（带 languageId / version / 全文）。
- 语言回退到扩展名：`visit-file` 这类不跑 major mode 的入口也能同步。

### 8.6 诊断渲染

- `publishDiagnostics` 在 `Runtime::pump_lsp` 里按 URI 找到 file 匹配的 buffer，
  换算成 char 区间存进 `Buffer.diagnostics`；通知带 version 且旧于 buffer 版本时
  直接丢弃，避免晚到的旧结果覆盖新编辑。
- `render_line` 先铺语法 run、再铺诊断、最后铺 Scheme overlay；诊断是**下划线**
  （crossterm 没有波浪线）。
- severity → face 由 Scheme 填表：`lisp/core/faces.scm` 调
  `(%set-diagnostic-face! ...)`，Rust 只查 `DisplayOptions::diagnostic_faces`。
- `lsp-stop` 会清空所有 buffer 的诊断，避免残留下划线。

### 8.7 命令与键位

| 命令 | 键 | Emacs 依据 |
|---|---|---|
| `lsp-goto-definition` | `M-.` | `xref-find-definitions` |
| `lsp-hover` | `C-c C-h`（scm-mode） | Emacs 的 hover 是 eldoc 自动显示，没有手动键；这是偏离 |
| `lsp-show-diagnostics` | `C-c C-d`（scm-mode） | Emacs 用 flymake/flycheck 的后台显示，手动列表键不统一；偏离 |
| `lsp-start` / `lsp-stop` / `lsp-status` | `M-x` | 无对应（server 生命周期是 zako 自己的概念） |

默认不自动启动 server：`M-x lsp-start` 显式启动，避免在无关 buffer 里拉起进程。

### 8.8 请求等待的已知限制

`lsp-goto-definition` / `lsp-hover` 在 task 线程上执行，owner 用 `%task-await` 等待
（3 秒超时）。等待期间仍不处理键盘输入，但 C-g 会打断等待并把任务标记为 cancelled。
真正的非阻塞 UI 需要“spawn 后立即返回 + 完成事件更新界面”，留到需要时再做。

### 8.9 验证

- `zako-lsp`：framing 往返、多消息、缺 header、请求/响应关联、server→client 自动
  应答、超时、EOF。
- `zako-lisp`：URI 往返（Windows 盘符、空格）、字节列位置换算、诊断落到匹配 buffer。
- 端到端（手动）：用 `lisp/tests/fake-lsp.py` 验证 didOpen→诊断、定义、hover；
  用真实 `steel-language-server 0.8.3` 验证内置函数 hover 文档、跨行定义跳转、
  未定义标识符诊断。

```powershell
# 假 server（确定性；xtask 会自动探测 Python 并准备目录）
cargo xtask lsp-smoke --offline

# 真 server
$env:ZAKO_LSP_COMMAND="steel-language-server"
cargo xtask run -- path\to\file.scm   # 然后 M-x lsp-start
```

## 9. L4 / L5

- **L4**：已完成 `M-.`（definition）和 hover 进 echo area；待做 `M-,`（返回）、
  `imenu`（`documentSymbol`，比 tree-sitter 查询版更准，优先用它）。
- **L5**：补全走 minibuffer 列表，触发 `(` 或 `M-Tab`；补全项暂时只有 label，
  detail/kind 有就显示。浮层 popup 留到 renderer 支持浮层之后。

## 10. 跨模块契约

1. **位置**：core 一律 char index。边界两处：tree-sitter（byte ↔ char）、LSP（协商
   UTF-8 后同为 byte）。换算集中在 `zako-lang`（`highlight.rs` / `nav.rs`）和
   `zako-lsp-host/src/session.rs`（`position_of` / `char_at`），不散落到 renderer 或 TUI。
2. **face**：只有 `u16` id 跨线程；名字只在 owner 侧出现。
3. **数据**：所有 `Async` payload 是字符串（JSON 或简单值），Rust 不持有 Scheme 值。
4. **优先级**：overlay > diagnostic > syntax > default（见 5.2）。
5. **降级**：任何一项不可用时（grammar 缺失 / server 未安装 / 超时），功能单独关闭，
   其余照常，并通过 message 说明原因。

## 11. 测试策略

| 层 | 方式 |
|---|---|
| face / 合成 | `build_frame` 断言 `FaceRun` 的 (start, len, face) |
| 异步事件 | headless 注入 `Async`，断言 Scheme handler 收到 |
| 高亮 | golden span 单测 + 增量 vs 全量一致性 |
| 缩进 | 每类节点一张输入/输出表 |
| LSP | 假 server（测试用的小二进制，确定性时序）+ 真 server 的冒烟测试（env 门控） |
| 回归 | `cargo xtask ci --offline` 保持全绿 |

## 12. 里程碑

| 阶段 | 内容 | 依赖 |
|---|---|---|
| M6-0 | core 模块化 + spike | 无 |
| L0 | face 注册表 + 渲染接线 + 异步事件 | 无（可并行） |
| L1 | `zako-lang` + 高亮（含自写 `highlights.scm`） | L0、M6-0 |
| L2 | AST 缩进 + 结构导航 | L1 |
| L3 | `zako-lsp` + 诊断 + globals 生成 | L0、M6-0 |
| L4 | 跳转 / hover / imenu | L3 |
| L5 | minibuffer 补全 | L3 |

L1 与 L3 可并行；L0 是共同前置，M6-0 只挡 L1/L3 的**验收质量**（不挡代码）。

## 13. 未决问题

1. **热重载**：`require` 的模块缓存会让「重载 core 文件」失效。是接受「重启才生效」，
   还是给 `require` 加失效机制，需要单独设计。
2. **全量 globals 注册**会废掉 undefined 诊断；模块化完成后是否改为按模块精确提供。
3. **是否 bundle `steel-language-server` 二进制**：现在依赖用户自己装。
4. **折叠**：v1 的 `fold-toggle` 用 `Replace` span 隐藏行，只支持不重叠折叠；
   嵌套折叠、每窗口折叠状态与折叠结果的持久化尚未定义。
5. **tree-sitter 解析线程**：目前放 owner（只做 Scheme，预算 8ms 足够）；多语言后要重新评估。
