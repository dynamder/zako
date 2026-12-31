# zako 的设计

这一章是 zako 的行为规范。scm-mode 的编辑语义与实现约束见 [`scheme-mode.md`](scheme-mode.md)。
Rust/Scheme 的职责边界、Model/View 形状与客户端消息模型见
[`architecture.md`](architecture.md)；TUI/CLI 的协作模型、私有 context buffer 与
daemon 传输见 [`collaboration.md`](collaboration.md)。

## 0. 决策摘要

| 项 | 决策 |
|---|---|
| 定位 | Rust 内核 + Scheme 用户态，借 Emacs 的 buffer/window/frame 概念，不兼容 Elisp |
| 前端 | TUI 优先（ratatui 0.30 + crossterm 0.29），GUI 后补 |
| Scheme | Steel 0.8.3，pin 版本，薄 facade |
| 线程 | 主线程 UI；owner 线程跑 Steel + Editor |
| 状态共享 | `Arc<parking_lot::Mutex<Editor>>`，只被 owner 线程锁 |
| C-g | `ThreadStateController::interrupt()` + `resume()`；不用 `with_interrupted` |
| 文本 | ropey 1.6.1；char index + grapheme cluster 编辑 |
| Buffer-local | 显式访问器 + `with-buffer-locals`，不做透明 `setq-local` |
| 清理 | UI 线程持有 terminal；guard + panic hook；leave alt 优先 |
| 按键 | TUI 做 canonical alias；Windows 不依赖 kitty |
| IME | TUI 只收 commit，preedit 归终端；WT 为参考终端 |
| 宽度 | `unicode-width` 默认；ZWJ/ambiguous 后续加配置 |
| v1 不做 | GUI、soft wrap、variable-pitch、包管理器、多 frame、indirect buffer、text properties |

## 0.1 设计原则：借 Emacs 概念，不照搬行为

zako 使用 buffer / window / frame / mode / keymap 这些 Emacs 词汇，是为了让用户和
实现有共同语言；**不以兼容 Elisp 或逐条复刻 Emacs 行为为目标**。

- Emacs 是参考实现，不是规范。遇到“Emacs 这样做，但它对 zako 用户不直觉、或者
  妨碍 dogfooding”的情况，优先选择直觉、可解释、可测试的行为。
- 偏离要显式记录理由，不要留下“看起来像 bug 的兼容行为”。新增偏离时同时更新
  本文的偏离表和对应模式文档（例如 [`scheme-mode.md`](scheme-mode.md)）。
- 判断标准：对在 zako 内迭代 zako 更直接、少惊喜、能在 headless 测试里固定下来。
- 反过来，无理由的“为不同而不同”也不做；能直接借用的交互、词汇和默认值就借用。

当前已记录的偏离：

架构级偏离（嵌套输入循环、渲染时机、副作用模型、daemon 可选）单独记录在
[`architecture.md`](architecture.md) 第 8 节；本表只记用户可见的编辑行为。

| 行为 | Emacs | zako | 理由 |
|---|---|---|---|
| auto-mode | 只看 visited file；新建 buffer 默认 fundamental | 新建 buffer 时按名字推断；`write-file` 把 fundamental 存成 `.scm` 后补推断 | 新开 `foo.scm` 的目的通常就是写 Scheme，不应先手动 `M-x scm-mode` |
| 模式命名 | `scheme-mode` | `scm-mode`，保留 `scheme-mode` / `scm` 别名 | 与 `.scm` 后缀一致，少一层“scheme 还是 scm”的换算 |
| isearch 匹配推进 | 可命中重叠匹配 | 非重叠；重复 `C-s`/`C-r` 从上次匹配边界继续 | 状态机简单、可预测；需要重叠时只改 `isearch-run-query` 的推进参数 |
| isearch 其他键 | 执行对应命令 | 忽略并提示 `Key ignored` | v1 没有 `unread-command-events`，避免吞键或半执行 |
| isearch Esc | Meta 前缀 | 取消搜索 | 终端没有统一的 Meta 报键；Esc 作取消更直观 |
| isearch 高亮 | lazy highlight 所有可见匹配 | 可见行内全部匹配：active 亮黄、其余灰底 | 视口由 `%window-visible-range` 读取；Rust 不存搜索状态，颜色仍由 Scheme 决定 |
| regexp 语法 | Emacs regexp | Rust `regex`；不支持反向引用/lookaround | 复用已有 `regex` 依赖，行为可测试、错误可展示 |
| regexp 零宽匹配 | 可停在零宽位置 | 可命中但不绘制高亮；向前重复前进一个字符，向后忽略起点零宽 | 避免重复搜索原地打转，同时保留 `^`/`$`/`\b` 的可用性 |
| query-replace 范围 | region、反向、delimited | 只做 point 到 buffer 末尾的向前替换 | 先固定最小可用闭环 |
| query-replace 高级键 | `,` `^` `u` `U` `e` `E` `C-r` `C-w` `d` | 不支持，显示 `Key not supported` | 递归编辑/替换栈/编辑替换串留到后续 |
| query-replace 其他键 | 退出并把该键当普通命令重放 | 退出并丢弃该键 | 没有 `unread-command-events` |
| query-replace regexp 语法 | Emacs regexp + `\,` | Rust `regex`；`\&`/`\N`/`\\`/`\?`；`\,` 报错 | 与 regexp isearch 共用引擎 |

## 1. 分层

```
┌─────────────────────────────────────────────┐
│ Scheme 用户态                                │
│ command-loop / minibuffer / modes / keymaps  │
│ modeline / completion / packages / advice    │
├─────────────────────────────────────────────┤
│ zako-lisp   Steel facade + native primitives │
├─────────────────────────────────────────────┤
│ zako-core   Editor / Buffer / Window / Frame │
│ ropey / markers / overlays / undo / layout   │
├─────────────────────────────────────────────┤
│ zako-platform  fs / process / paths          │
├─────────────────────────────────────────────┤
│ zako-render    FrameDisplay                  │
│ zako-tui       crossterm backend             │
└─────────────────────────────────────────────┘
```

重构目标：`Editor` 是唯一 Model，`build_frame` 是纯 View，TUI/CLI 只是消息源与
视图（见 [`architecture.md`](architecture.md)）。当前原型仍是 TUI 与 owner 同进程、
经 `RenderSlot` 通信的双线程结构；下面的分层描述现状。

两条硬边界：

1. **Rust 不持有 Scheme 值**。不存 closure、不存 `SteelVal`、不存 hook。命令表、
   keymap、hook、advice、buffer-local 变量、overlay 的语义属性全在 Scheme 侧。
   这样没有 GC rooting，也不需要把 Rust 对象注册进 Steel 的 GC。
2. **没有 Rust→Scheme 回调**。Rust 原生函数只做数据操作并返回；所有 Scheme 执行
   都发生在 owner 线程的命令循环里，由事件驱动。这样避免 VM 重入，`read-from-minibuffer`
   和 `recursive-edit` 就是普通 Scheme 循环，不需要 C 层递归编辑。

## 2. 线程与事件

TUI 与 CLI 都通过消息访问同一个会话，进程内消息与 daemon 消息同构。实现边界见
[`architecture.md`](architecture.md)。

```
UI thread (main)                       Owner thread
─────────────────                      ─────────────────────────
crossterm event loop                   Steel Engine + Editor
render FrameDisplay                    Scheme command-loop
terminal cleanup                       buffers / windows / frames
                                       keymaps / hooks / modes
input events ────────────────────────▶
FrameDisplay snapshot ◀───────────────
```

- 主线程是 UI。以后换 `winit` 时不改线程归属；winit 也要求主线程。
- `Editor` 只属于 owner 线程。原生函数为了满足 Steel 的
  `Send + Sync + 'static` 闭包约束，捕获 `Arc<parking_lot::Mutex<Editor>>`；
  只有 owner 线程会 lock，实际无竞争。
- `Editor` 必须是 `Send`。不能放 `SteelVal`、`Rc`、裸指针；文本、slotmap、`PathBuf`、
  `Arc<Rope>` 都没问题。
- `FrameDisplay` 用 `Arc<Rope>` + `Arc<FaceTable>` 快照。`Rope::clone` 是 O(1) COW，
  UI 渲染时不持锁、不碰 Editor。
- UI 侧的输入通道 unbounded；快照 latest-wins，不排队。长命令卡住 owner 时 UI 仍能
  重绘、缩放、关闭。
- 后台 IO/进程/timer 各自线程，往 owner 的输入通道发事件；不直接碰 Editor。
- 正常退出、IO 错误、panic 都由 UI 线程的 terminal guard 清理；owner 线程永远不碰
  terminal。

### C-g

Steel 0.8.3 的 `Engine::with_interrupted` 只写字段，VM 不读，**不要用**。实际机制：

```rust
let controller = engine.get_thread_state_controller(); // Send + Sync
controller.interrupt();  // 设置 per-thread Interrupted
controller.resume();     // 捕获后恢复
```

- UI 线程持有 `ThreadStateController` clone。
- C-g：`controller.interrupt()` + 往输入通道发 `Interrupt` 事件。
- owner 顶层捕获“Interrupted by user”，`controller.resume()`，清掉残留 `Interrupt`。
- VM 每条指令检查 safepoint；长原生函数（大文件搜索、正则、IO）必须自己检查一个
  `Arc<AtomicBool>`，controller 管不到原生函数内部。

## 3. Steel 集成

```rust
let editor = Arc::new(parking_lot::Mutex::new(Editor::new()));
let mut engine = Engine::new();
engine.register_fn("%buffer-insert!", {
    let editor = editor.clone();
    move |buf: u64, pos: usize, text: String| -> Result<usize, SteelErr> {
        let mut ed = editor.lock();
        ed.buffer_mut(buf)?.insert(pos, &text)
    }
});
engine.call_function_by_name_with_args("command-loop", vec![])?;
```

约束与实测结论：

- `Engine: !Send + !Sync`，在 owner 线程创建、使用、销毁。
- `register_fn` 闭包要求 `Send + Sync + 'static`，所以 Editor 状态用
  `Arc<Mutex<Editor>>`。
- native 注册统一走 `native::register::prim(engine, &runtime, "名字", |rt| move |..| ..)`：
  每个闭包拿到自己的 `Arc<Runtime>` clone，不再手写 `let rt = rt.clone()`。
- `eval` 可以定义全局变量/函数；`load` 会重新执行文件，热重载成立。
- 没有 `read-string`；`eval-last-sexp` 从语法树取 point 前一个 datum 的源码再
  用 `eval-string` 求值，不完整输入报 `Unexpected EOF` 且不污染 reader。
- `load` 错误有 file:line/列/代码片段；`eval` 错误没有 source span。scratch 报错
  显示 `at *scratch*` + error；文件/包走 `load`。
- 启动：release `Engine::new()` 约 122–130ms；debug 约 1.35s。v1 整体启动预算先按
  <250ms，后续用精简 prelude / 编译缓存优化；dogfood 用 release。
- 启动早期设置 `STEEL_HOME` 到可写目录（`%LOCALAPPDATA%\zako\steel`），否则
  `Engine::new()` 会尝试创建 `%USERPROFILE%\.steel`。
- `steel-core` pin `=0.8.3`，提交 `Cargo.lock`；API pre-1.0，升级要单独验证。
- `%value->string` 格式化值：含 box、环、共享引用或 HashMap/HashSet 的值由 Rust
  迭代渲染，回边写 `#<cycle>`、非循环复用写 `#<shared>`，深度上限 128；其余值沿用
  Steel `Display`。这避免 Steel 0.8.3 在重复 box 上 panic、深链栈溢出、HashMap/
  HashSet 走 `Debug` 绕过深度与环检测，以及把共享 DAG 展开成指数输出。

## 4. 对象模型

```rust
pub struct Editor {
    buffers: SlotMap<BufferId, Buffer>,
    windows: SlotMap<WindowId, Window>,
    frames: SlotMap<FrameId, Frame>,
    selected_frame: FrameId,
    // current buffer 由 selected window 派生，不单独存
}

pub struct Buffer {
    pub name: String,
    pub file: Option<PathBuf>,
    pub rope: Rope,
    pub point: usize,
    /// Marker id in `markers`; the mark moves with edits like Emacs.
    pub mark_id: Option<u32>,
    pub markers: MarkerSet,
    pub overlays: OverlaySet,
    pub undo: UndoLog,
    pub modified: bool,
    pub edit_mode: BufferEditMode,
    pub version: u64,
    pub eol: Eol,
    pub encoding: Encoding,
}
```

- ID 用 slotmap generational key，Scheme 拿到 `u64` handle；解码只接受 `key_to_u64`
  产出的规范编码，kill 后的旧 handle、伪造或负 id 都按缺失对象报 `no such <kind>: <id>`；
  区域操作引用缺失 span 同样报 `no such virtual span`。位置参数保持 core 的 clamp/范围语义。
- Buffer 名唯一：`create_buffer` 与 `rename_buffer` 遇到同名时追加 `<2>`、`<3>` 后缀；
  重命名自己的当前名字不加后缀，`find_buffer_by_name` 因此无歧义。
- buffer 编辑模式分三档：`writable` 全允许；`read-only` 拒绝 source 编辑、允许
  virtual 显示编辑（realize 因写 source 被拒）；`locked` 连 virtual 编辑也拒绝，
  用于手册/help 这类生成 buffer。`set-text` 是整体重载渲染/生成 buffer 的操作：
  先检查编辑模式（read-only/locked 报错），成功后清空 undo、`modified` 和 virtual span；
  它不更新访问文件 buffer 的 disk stamp/eol/encoding，文件重载走 `revert-buffer`。
- 内部统一 `\n`，CRLF 读入时归一；裸 CR（classic Mac）保留在文本里并用
  `Eol::Cr` 写回，编辑插入的 LF 保存时转成 CR。混合 EOL 取主导 EOL，v1 不逐行保留。
- 编码：内部 UTF-8；加载用 `encoding_rs` + `chardetng` 识别 UTF-8/UTF-16/GBK，
  GBK 无法重新编码的文本按 GB18030 保存；BOM 保留。
- 保存：无修改的 buffer 不写盘，字节保持原样；含 NUL 的文件以只读打开；普通文件
  通过同目录临时文件原子替换，多硬链接文件改为原地写以保持所有链接看到新内容。
- 位置统一 char index（Unicode scalar），不用 byte。`ropey` 的 char/byte 转换 O(log n)。
- **编辑单位是 grapheme cluster**：cursor 移动、delete-char、选区、双击/三击都按
  grapheme；不能让 cursor 停在 ZWJ/组合字符中间。`unicode-segmentation` 负责切分。
- Undo 用逆操作日志 + `undo-boundary`；命令循环插 boundary，连续 self-insert 合并。
  Rope 快照只用于 redisplay，不用于 undo。
- Marker 保留 insertion type；overlay 的几何/face id 在 Rust，`help-echo`/`keymap`
  等属性在 Scheme 表里按 overlay id 关联。
- 显示选项（tab-width、truncate-lines）由 Scheme 通过一个小的 Rust-side
  `DisplayOptions` 设置；Rust 不存 Scheme 值。负值或越界参数报错（frame 宽高上限 1024），
  diagnostic face id 必须对应已注册的 face。

## 5. TUI 前端

### 5.1 绘制

- `FrameDisplay` 是唯一跨线程渲染契约：

```rust
pub struct FrameDisplay {
    pub size: (u16, u16),
    pub windows: Vec<WindowDisplay>,
    pub floating: Vec<WindowDisplay>, // 按 z 升序（先画在下）
    pub minibuffer_window: Option<WindowDisplay>, // 贴底的 minibuffer window
    pub echo: Option<TextLine>, // 画在 minibuffer window 最上一行
    pub faces: Arc<FaceTable>,
    pub title: String,
}

pub struct WindowDisplay {
    pub rect: Rect,
    pub buffer: BufferId,
    pub text: Arc<Rope>,
    pub version: u64,
    pub lines: Vec<LineDisplay>,
    pub modeline: Option<TextLine>,
    pub selected: bool,
    pub z: Option<u16>, // Some 表示 floating 层
}

pub struct LineDisplay {
    pub row: u16,
    pub text: String,           // 已裁到可见范围
    pub faces: Vec<FaceRun>,    // 按 cells 排序、不重叠；bytes 用于切片
    pub region: Option<CellRange>, // 选中的单元格；背景先画，带背景的 face 后盖
}
```

- region 由 `mark..point` 的 display 坐标生成；mark 和 point 不在同一 region
  （跨 Real/虚拟层）时不画。背景用 `region` face 先写，随后带背景的 face
  （搜索、诊断、overlay）覆盖它，前景和 bold 不受影响。

- 绘制层序：tiled windows → `floating` 层（按 z 升序，每层矩形先清空为不透明再画文本，裁剪到 frame 区域）→ minibuffer window（不透明，画自己的 buffer；提示行在其最上一行，下方各行留给候选）→ echo/notice（覆盖 minibuffer window 最上一行）。`FrameDisplay::row_text`/`face_at`、快照和 paint 共用同一层序；floating 与 minibuffer window 不参与 split tree 与 `assign_rects`，`%resize-frame!` 和高度变化都把 floating 矩形 clamp 进减去 minibuffer 行后的内容区，因此它们不会重叠。
- minibuffer window 高度默认 1，可由 Scheme 设成 N 行；它显示内部 `*minibuffer*` buffer（`BufferVisibility::Internal`，不出现在 `buffer-list`、`window-list`），不可选中/删除/换 buffer。prompt/input 由 Scheme 写入该 buffer：`minibuffer` face 铺全文、`minibuffer-prompt` face 铺 prompt 前缀；光标位置由 buffer point 派生。echo 只在 minibuffer 未激活时显示在其最上一行。
- `ratatui::Buffer::set_stringn` 会把宽字符放在第一列、重置后续列；`BufferDiff`
  按 cell width 跳过 trailing column。CJK 的 2 列布局已验证。
- v1 不做 soft wrap；长行 truncate + 横向滚动。owner 只给可见 char range，UI 从 x=0 画。
- Face 在 Rust 侧解析成 fg/bg/bold/italic/underline 等具体样式；overlay 只存 face id。
- cursor 逻辑位置由 owner 给（buffer/point），UI 映射到 cell；CJK/组合字符按 grapheme。
- 颜色：truecolor/256/16 环境启发式；后续加 `--color` 覆盖。TUI 不追求颜色能力查询。
- 虚拟内容（可编辑的插入/替换文本层、source 投影、光标进入）已实现，设计见
  [`virtual-content.md`](virtual-content.md)；`fold-toggle` 用它做 source-preserving
  折叠。

### 5.2 Terminal cleanup 契约

这是设计的一部分，不是 spike 细节。`zako-tui` 必须：

1. `disable_raw_mode()`，best-effort；
2. `LeaveAlternateScreen` **最先、单独执行**；
3. `Show` cursor；
4. 分别关闭 mouse capture / bracketed paste / focus change；
5. `PopKeyboardEnhancementFlags` 放在 leave 之后，best-effort；
6. 现代 ANSI 终端再补 raw `\x1b[0m\x1b[?1049l\x1b[?25h`，以及关闭
   mouse/paste/focus 的 raw 序列；
7. 仅 WT 使用 WinAPI cursor row 做 `MoveTo`；WezTerm/Alacritty 依赖 `?1049l`；
8. 正常退出、IO 错误、panic 都走同一个 cleanup（RAII guard + panic hook）。

不要把一个可能失败的 best-effort 命令和 `LeaveAlternateScreen` 放进同一个
`execute!` batch。Windows 上 `PopKeyboardEnhancementFlags` 返回 `Unsupported`；
放在前面会让 leave 永远不执行。旧 spike 就是这样，除 WT 的 ConPTY 自动兜底外都会残留。

### 5.3 键位

#### 总原则：默认键位照抄 Emacs

默认表以 Emacs 为基准。只有两类情况才偏离：

1. **Emacs 的键在终端上有歧义**（crossterm 会把控制字符改写成命名键，绑上去等于没绑）；
2. **功能在 Emacs 里不存在**，没有可抄的绑定。

偏离必须在下面两张表里登记理由；新增命令先查 Emacs，模式内命令走 `C-c` 前缀。

#### 终端歧义：哪些 chord 不能进默认表

crossterm 在 raw 模式下对字节的改写：

- `0x09` → `Tab`，所以 `C-i` 永远收不到；
- `0x0D` → `Enter`，所以 `C-m` 永远收不到（Unix pty）；
- `0x1B` → `Esc`，所以 `C-[` 永远收不到；
- `0x7F` → `Backspace`，所以 `C-?` 永远收不到；
- `0x1C..0x1F` → `C-4`..`C-7`，所以 `C-\`、`C-]`、`C-^`、`C-_`、`C-/` 都不可靠。

可用的控制键是 `0x01..0x1A` 里没被命名键占用的 `C-a`..`C-z`。`C-j` 属于这一档，
但只在 raw 模式下成立——TUI 始终开 raw 模式，所以它算可靠，这个前提写在实现里。

`C-@`（`0x00`）保留：`Ctrl-Space` / `Ctrl-@` / `Ctrl-2` 发出的是同一个事件，属于
"一个事件的多个物理键"，不是"按 A 触发 B"的冲突，Emacs 也是这么处理的。

#### 与 Emacs 一致的默认绑定

| 键 | 命令 | Emacs 对应 |
|---|---|---|
| `C-f/b` `C-n/p` `C-a/e` | 字符 / 行移动 | 同 |
| `M-f/b` | 词移动 | 同 |
| `C-v` / `M-v` | 翻页 / 反向翻页 | 同 |
| `M-<` / `M->` | buffer 首尾 | 同 |
| `C-l` | recenter | 同 |
| `C-d` / `Backspace` / `C-k` | 删字符 / 退格 / kill 行 | 同 |
| `M-d` / `M-Backspace` | kill 到词尾 / 词首 | 同 |
| `C-@` `C-w` `M-w` `C-M-w` `C-y` `M-y` | mark / kill / copy / append-next-kill / yank / yank-pop | 同 |
| `C-x u` | undo | 同 |
| `C-s` / `C-r` | isearch-forward / isearch-backward | 同 |
| `C-M-s` / `C-M-r` | isearch-forward-regexp / isearch-backward-regexp | 同 |
| `M-%` / `C-M-%` | query-replace / query-replace-regexp | 同 |
| `C-x C-f/s/w` `C-x i` `C-x C-c` | 文件 | 同 |
| `C-x b/k` | buffer | 同 |
| `C-x 2/3/o/0/1` | window | 同 |
| `C-x C-e` | eval-last-sexp | 同 |
| `M-x` `M-;` | 命令 / 注释 | 同 |
| `C-g` | keyboard-quit | 同 |
| `Enter` / `Tab` / `C-j` | newline / indent / newline-and-indent | `RET` / `TAB` / `C-j` |

#### 已登记的偏离

| 命令 | Emacs | zako | 理由 |
|---|---|---|---|
| undo | `C-/`（另 `C-_`、`C-x u`） | 只留 `C-x u` | 前两个会被终端改写成 `C-7`；`C-x u` 是 Emacs 原有绑定 |
| redo | 无默认键 | `C-x U` | 与 `C-x u` 镜像；`C-x U` 空闲且不会被终端改写 |
| 退格 | `DEL` / `C-h`（终端擦除字符为 `^H` 时） | `Backspace` 与 `C-h` 都绑 `delete-backward-char` | 复刻 Emacs `normal-erase-is-backspace` 对 `erase=^H` 终端的处理 |
| help / Info | `C-h` 前缀（`C-h f/k/a/b/i`） | `C-c h` 前缀；`F1` 是 `help-for-help` | `C-h` 被终端退格占用，不能同时做帮助前缀 |
| 取消 | `ESC ESC ESC` | `Esc`、`C-g` | 终端里 Esc 是独立命名键；Emacs 的三连 Esc 在终端上同样受 ESC 前缀影响 |
| 强制退出 | 无（`C-g` 只取消当前命令） | `F10` / `C-q` 连按两次 | owner 卡死时 UI 必须能拆终端；`C-x C-c` 走保存流程，双击避免误触丢改动 |
| 结构节点移动 | `C-M-n/p/u` = 前进列表 / 后退列表 / 上一层列表 | `C-M-n/p/u` = forward-node / backward-node / up-node | Emacs 没有通用语法节点导航；`C-M-u` 语义与上一层一致 |
| 虚拟内容 | Emacs 无对应功能 | `C-c v` 前缀：跨区移动、作者命令；`C-c C-f` 折叠 | `C-c v` 是新增 global prefix，避开 `C-v` / `M-v` 的翻页 |
| scm-mode 的 `C-c` 命令组 | scheme-mode 的 binding 更杂 | `C-c C-e/r/b/l/k/p/i` | 这些是 zako 特有的求值/加载命令 |

#### 层级沿用 Emacs

同一条命令的三种粒度用同一个字母区分，这一点与 Emacs 相同：

| 修饰 | 粒度 | 例子 |
|---|---|---|
| `C-` | 字符 / 行 | `C-f`、`C-d` |
| `M-` | 词 / 句子 | `M-f`、`M-d` |
| `C-M-` | 结构（sexp / form） | `C-M-f`、`C-M-k` |

同时存在 `C-x` 与 `M-x` 时，`M-x` 必须是同一动作的更粗粒度版本，不能是无关命令。
新增命令先确定它属于哪一层。

#### 其他

- Windows 上 crossterm 的 kitty keyboard enhancement 为 false，Alacritty 默认也不支持；
  TUI 不依赖 kitty。
- 命名键保留自己的拼写，不折叠成控制字符。
- `kbd` 解析和 TUI 的规范拼写是同一套：`zako_core::key`。
- GUI 后端以后提供真键盘事件，这套规则只约束默认表。

### 5.4 IME

- TUI 只接收 commit，preedit 由终端/IME 渲染；zako 看不到 preedit。
- WT 是 TUI 的参考终端。
- WezTerm commit 可用（实测 `Char('我') Press`），但 preedit 由 WezTerm 自己渲染，
  不内联；这是终端设计，不是 zako 能修的。
- Alacritty 的 IME 能力以该终端为准。
- GUI 才能完全控制 preedit/candidate 位置；TUI v1 不以“完美 IME”为阻塞项。

### 5.5 宽度策略

- 默认 `unicode-width` 0.2.3：CJK 2 列、combining 0、fullwidth 2、ZWJ 整段 2。
- WezTerm 实测 ZWJ family 渲染成四个独立 emoji（约 8 列），与 unicode-width 的 2 列
  不一致；marker/cursor 会偏。这是终端/字体差异。
- v1 接受 emoji sequence 的视觉偏差；后续加 `emoji-width` / `ambiguous-width` 配置，
  按终端/字体选择 `unicode` 或 `components` 策略。
- 代码编辑（CJK/ASCII）的列布局不受影响；受影响的只是 emoji ZWJ 等序列。

## 6. Scheme 用户态

### 6.1 命令循环

```scheme
(define (command-loop)
  (let loop ()
    (let ((event (next-event)))       ; Rust: 阻塞、收事件
      (dispatch-event event)
      (run-hooks 'post-command-hook)
      (redisplay)                     ; Rust: 建快照，发给 UI
      (loop))))
```

`next-event` 是唯一阻塞点；键盘、鼠标、resize、IME commit、进程输出、timer、idle
都变成事件。命令循环本身是 Scheme，可以替换。

`read-from-minibuffer` / `recursive-edit` 都是普通 Scheme 循环，内部调
`next-event` / `redisplay`；不需要 VM 重入。

### 6.2 API 风格

```scheme
(define-command save-buffer "Save current buffer."
  (let ((buf (current-buffer))
        (file (buffer-file-name (current-buffer))))
    (unless file (error "Buffer is not visiting a file"))
    (write-file buf file)
    (set-buffer-modified! buf #f)
    (message "Wrote ~a" file)))

(define-key global-map (kbd "C-x C-s") 'save-buffer)
```

- 命名借 Emacs 词汇，但用 Scheme 的 `!`/`?` 约定；不做 Elisp 兼容。
- keymap 存命令 symbol；命令表存 `(symbol doc function)`，优先调用闭包，缺函数时才
  回退到 `(eval symbol)`。
- 命令 symbol 间接让重定义立即生效，无需重绑 keymap。
- 现有 Scheme 实现包含 `define-command`、`define-derived-mode`、`define-minor-mode`、
  `add-hook`；`advice-add`、`define-package`、`unload-feature` 尚未实现。

### 6.3 Buffer-local

```scheme
(define-buffer-local comment-start ";")

(comment-start)                   ; 读当前 buffer 的值
(setq-local comment-start ";;")   ; 写
(with-buffer-locals (comment-start comment-end)
  ...)                            ; 读的时候绑成词法变量
```

- 显式 API，不做符号间接；Steel 词法作用域下这是最稳的。
- `setq-local` 展开成 `(set-buffer-local! 'name value)`，在 `with-buffer-locals`
  阴影里也能写回。
- buffer-local 表是 Scheme alist，key 是 buffer handle；kill buffer 时清掉。
- command loop 在 dispatch 前设置 `current-buffer`；切换 buffer 用显式的
  `set-buffer`，没有 `with-current-buffer`。

### 6.4 热重载

- keymap 存 symbol；`define-command` 重定义后 M-x/键位即时生效。
- hook 建议存 symbol；lambda 需要手动 remove/add。
- `load-file` 用 Steel `load`，重新执行；实测同一文件改完再 load，定义会更新。
- `define-package` / `unload-feature` 尚未实现，热重载目前只覆盖命令和 keymap。
- `eval-last-sexp` 用 `eval-string`；错误显示 `Eval error at line N: ...`。

## 7. Crate 布局

```
crates/
  zako-core/     buffer.rs editor.rs edit.rs window.rs frame.rs chrome.rs undo.rs marker.rs
                 overlay.rs rect.rs pos.rs ids.rs options.rs grapheme.rs encoding.rs face.rs
                 highlight.rs diagnostics.rs event.rs key.rs error.rs virtuals.rs
                 test_support.rs lib.rs
  zako-lang/     scheme.rs parse.rs highlight.rs indent.rs nav.rs sexp.rs symbol.rs
                 textobject.rs tree.rs query.rs profile.rs injection.rs grammar.rs fold.rs lib.rs
  zako-lisp/     runtime.rs engine.rs owner.rs extension.rs lang.rs lang/window.rs task.rs
                 process.rs search.rs frame_text.rs native.rs native/buffer.rs native/display.rs
                 native/events.rs native/files.rs native/language.rs native/process.rs
                 native/register.rs native/search.rs native/syntax.rs native/system.rs
                 native/tasks.rs native/tree.rs native/virtuals.rs native/window.rs lib.rs
  zako-lsp/      client.rs jsonrpc.rs id.rs lib.rs
  zako-lsp-host/ facts.rs extension.rs native.rs session.rs workspace_edit.rs lib.rs
  zako-render/   display.rs layout.rs lib.rs
  zako-protocol/ lib.rs local.rs remote.rs transport.rs
  zako-tui/      lib.rs terminal.rs input.rs paint.rs
  zako-platform/ paths.rs process.rs lib.rs
  zako/          main.rs cli.rs daemon.rs
  zako-spike/    src/bin/steel_spike.rs src/bin/tui_spike.rs
xtask/           main.rs cli.rs workspace.rs tasks.rs lsp_smoke.rs docs.rs process.rs doctor.rs
                 dist.rs install.rs
lisp/
  core/          init.scm command-loop.scm keymap.scm commands.scm kill-ring.scm
                 buffer.scm window.scm float.scm minibuffer.scm modes.scm hooks.scm faces.scm
                 messages.scm files.scm undo.scm lsp.scm tasks.scm state.scm
                 scm.scm events.scm util.scm vars.scm isearch.scm query-replace.scm
                 doc.scm welcome.scm virtuals.scm virtual-commands.scm fold.scm
                 languages.scm diagnostics.scm eval.scm eval-raw.scm handler.scm
```

库和二进制代码不用 `mod.rs`，用 `xxx.rs` + `xxx/`；`crates/zako/tests/` 下的共享测试支持目录（`issues_support/mod.rs`、`issues_daemon_support/mod.rs`）是例外。

## 8. 非目标（v1）

GUI、soft wrap、variable-pitch、包管理器、多 frame、indirect buffer、
text properties、Elisp 兼容层、Windows 以外的深度终端矩阵。

tree-sitter 与 LSP 的目标架构见 [`language-architecture.md`](language-architecture.md)。
