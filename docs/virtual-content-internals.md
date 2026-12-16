# 虚拟内容实现

这一章说明虚拟内容的存储、source 投影、undo、渲染、语言层、原语和错误模型。
用户可见的区域、移动、编辑和作者命令见[虚拟内容](virtual-content.md)。

核心选择是只存一份 display 文本，source 文本由 span 侧表投影得到。

## 1. 一览

| 项 | 决策 |
|---|---|
| 文本存储 | 只存一份 display 文本（`Rope`），source 文本是它的投影 |
| 标注方式 | 文本侧表 `VirtualSet`，span 区间随编辑像 marker 一样调整；不 fork ropey |
| 位置空间 | `CharPos` = display，`SourcePos` = source；source 坐标只在语言/持久化边界使用 |
| 插入形态 | `Insert`：文本在 display 中，但不进 source |
| 替换形态 | `Replace`：display 中放虚拟替身，被替换的 source 存在 span 的 `hidden` 里 |
| 可编辑 | 用户编辑进入正常 undo；`modified` 只在触及 source 时置位 |
| 光标模型 | `(point, region)` 显式状态机；plain 移动只在当前 region，`C-c v` + 移动跨 region |
| 区域 | `Real`（display 去掉所有 span）与 `Virtual(span)`；只有 enterable 的 span 是区域 |
| 边界切换 | `C-c v C-SPC` 在边界两侧的 region 之间切换；没有隐式插入重力规则 |
| 范围命令 | kill-line / kill-region / copy 等 region 局部；跨 region 选区报错 |
| 按键 | `C-c v` 前缀；`C-v` / `M-v` 仍是 scroll-up / scroll-down |
| provider 刷新 | 增删 span 不进 undo、不置 `modified`、不改变 source 文本 |
| 语言层 | LSP / tree-sitter 只看 `source_text()`；派生数据保持 source 坐标，view 时映射到 display |
| 渲染 | 直接画 display 文本；span 只额外贡献 face 和 region 语义，无 row plan |

## 2. 为什么是单文本 + 侧表

三个需求——光标进入、编辑段内、插入与替换——共同要求虚拟内容处在**可编辑的
文本坐标空间**里。否则 `(point)` 无法表示“第 3 个虚拟字符”，移动、选区、搜索、
undo 都要维护两套坐标。因此：

- `Buffer` 的活文本包含虚拟内容；保存/LSP/parse 看到的是 source 投影。
- “虚拟内容不实际修改 buffer”解释为**不进入 source**，而不是 `buffer-text` 不变。
  这与现有 EOL 归一化同向：buffer 文本本来就不等于文件字节。

不另存一份 source `Rope`。`hidden` 只保存被替换掉的片段，而该片段本来就不在
display 中，所以两份存储互补，不是全文复制。

不 fork ropey：ropey 的 chunk 是存储结构，把 tag 塞进去需要按区间切 chunk，
等于长期维护一个 fork；tag 只是本功能使用。标准做法是文本 + 侧表，和现有
`OverlaySet` / `MarkerSet` 同构。`VirtualSet` 用分块有序数组和惰性绝对坐标快照，
`OverlaySet` 用增量排序块和惰性 max-end 线段树；两者都把排序与索引重建移出常规
编辑路径，查询按区间二分/剪枝，接口保持稳定。

## 3. 数据结构

```rust
pub struct Buffer {
    // 唯一的文本存储：用户看到并编辑的文本
    text: Rope,

    // 文本上的标注；所有修改都经过 Buffer，标注不会漂移
    pub spans: VirtualSet,

    // 以下全部是 display 坐标
    point: CharPos,
    point_region: Region,
    pub markers: MarkerSet,
    pub overlays: OverlaySet,
    pub undo: UndoLog,

    pub version: u64,         // display 版本：渲染用
    pub source_version: u64,  // source 投影版本：LSP / tree-sitter 用
    pub modified: bool,
    // ... 其余字段不变
}
```

```rust
pub enum Region {
    Real,
    Virtual(u32), // span id；只有 enterable 的 span 才允许
}
```

光标不变式（所有修改后 normalize）：

- `Region::Real`：`point` 不严格落在任何 span 内；
- `Region::Virtual(s)`：`point ∈ [s.start, s.end]`，且 `s` 存在、`enterable`。

```rust
pub struct VirtualSpan {
    id: u32,
    kind: SpanKind,
    range: Range<CharPos>,   // 虚拟文本在 display 中的区间；允许为空
    face: Option<FaceId>,
    access: VirtualAccess,
}

pub enum SpanKind {
    Insert,
    Replace { hidden: String },
}

pub enum VirtualAccess {
    Editable,
    ReadOnly { enterable: bool },
}
```

- `VirtualAccess` 让 `editable && !enterable` 这种非法组合无法构造；primitive 收到
  该组合时在参数校验阶段报错。
- `Insert` 在构造时区间必须非空；编辑后允许变空（用户删光内容时保留空 span 供 undo）。
  空的 `Insert` 是 undo 墓碑：仍可按 id 查询/移除/undo，但不再出现在
  `VirtualSet::iter`、`len`、投影、导航或相邻校验里。
- `Replace` 的区间可以为空：表示只隐藏、不显示占位符（纯折叠）。空区间必须
  隐藏非空文本；零宽且 hidden 也是空的 `Replace` 既不改 display 也不改 source，
  构造时报 `EmptyReplace`。
- 非空 span 之间不重叠、不嵌套；边界相接允许，包括空 span 贴在相邻 span 的
  start 或 end。空 span 严格落在另一个非空 span 内部仍算重叠。多个零宽
  `Replace` 可以在同一 display gap 按 source 顺序共存（Real 删除夹在它们之间的
  文本时会合并到同一 gap）；同一 start 上，空 span 排在非空 span 之前。
- id 单调递增、不复用；删除后的 id 视为不存在。
- 空的 `Insert` 不放在可见有序表里，而是单独存在 `VirtualSet.tombstones`；它们不参与
  `iter`、`len`、source 投影、坐标映射和冲突校验，只在按 id 查询/删除/undo 恢复时
  出现。可见 span 的块内用相对坐标加 chunk shift，全部后缀平移只改全局
  `global_shift`（O(1)）；chunk 保存每个 span 的 display 长度减 source 长度的累计前缀
  `source_prefix`/prefix（span 插入删除只重算所在 chunk，免去全表后缀更新），快照里
  的 prefix 等价于每个 span 之前的累计 display-minus-source 长度，用于
  source_of_display 与 source 投影。
- `VirtualSet` 的可见有序表按 (start, 空 span 在前) 分成 256 项左右的块（超过 512
  拆分）；两端/固定 gap 插入只改动首尾块与区块偏移，逆序插入退化为每项 O(chunk +
  chunk 数)，整体近线性。通用删除/虚拟 span 扩张仍会重建有序块（O(n)）；按区间查询
  `span_at`/`strictly_containing`/`overlapping`/`boundary_spans` 在快照上有序二分
  （O(log n + k)），`iter`/`get`/`remove` 仍按顺序或 id 线性查找。绝对坐标快照
  `SpanSnapshot` 由 `OnceLock` 惰性构建，任何 span/坐标变更只失效快照，不在热查询
  路径复制全表；`iter`/`get` 返回快照里的引用。
- `OverlaySet` 的 `items` 保持插入（paint）顺序；另维护按 start 排序的 `SortedOrder`
  块索引：`add` 用块内二分插入 + 拆分（不再全量排序），`remove` 修正块内下标，
  `after_insert`/`after_delete` 的坐标变换单调，排序块保持不变。查询索引
  `OverlayIndex` 在第一次非稠密区间查询时构建静态 start 顺序并惰性建立 max-end
  线段树，任何增删/文本变更只 O(1) 失效该索引，下一次冷帧重建 O(n)（不再排序）并在
  需要时构建线段树；整段覆盖或稠密命中走 paint 顺序快路径，跳过排序与线段树遍历。
  单次区间查询 O(log n + k)，返回结果保持 paint/id 顺序；100k sparse 暖帧和首帧均在
  16ms 预算内。
- 渲染时 `build_lines` 按行计算横向 `hscroll..hscroll+width` 可见 cell 对应的
  buffer 字符区间，只在该区间查询 overlay，并用反向 paint 的并查集在可见字符网格
  上写入每个位置最顶层 overlay face，再交给 `render_line` 按 cell 合成 face；
  长行未显示部分不分配网格，也不逐条 overlay 重复覆盖同一 cell。

### 3.1 编辑与区间调整

编辑先由光标 region 决定写哪一层（见 [区域状态机](virtual-content.md)），因此边界不需要隐式规则。span 区间
仍由 `raw_insert` / `raw_delete` 维护，规则只剩“随文本平移/扩展”：

- **Real 插入**：在 display gap `p` 插入 source 文本。`span.start >= p` 的 span
  右移 `n`；`span.end <= p` 的 span 不动。gap 同时是前一个 span 的 end 和后一个
  span 的 start 时，插入落在两者之间：前一个不动，后一个右移。空 span 同时是
  前一个的 end 和后一个的 start，由调用方的 bias 决定：用户 Real 编辑用
  `After`（文字落在 hidden 之后，span 不动），provider 插入用 `Before`（新
  display 文本在 hidden 之前，span 右移）。同一 gap 的零宽 `Replace` 链按
  source 顺序排列；undo 从 source 偏移恢复被删文本时，链在 source offset 处
  拆开，前面的 hidden 留在原 gap，后面的右移，文字落回 hidden 之间。
- **Virtual(s) 插入**：在 span 内 offset 处插入，`span.end += n`；新字符属于该
  span。原 `span.end` 及之后的 span（包括空 `Insert` tombstone）整体右移 `n`，
  所以插入不会和后面的 span 重叠；整段删除 `Insert` 后 undo 复活 tombstone 也走
  这条规则。
- **Real 删除**：Real 文本不含任何 span 字符。删一个 grapheme 是单个 display
  区间；kill-word / kill-line / region 删除可能跨过 span，要拆成多段 display 删除
  分别执行。被删的是 source 文本，span 内容不变，后续 span 左移；例外是删除区间
  覆盖纯 fold 的 gap 时（起点算覆盖；终点仅在删除到 buffer 末尾时算覆盖），纯 fold
  的 span 和 hidden 原文会一起删除，避免留下零宽 hidden span；该次删除进 undo，
  undo 恢复 fold 及其 hidden，redo 再一并删除。`%delete-region-exact!` 是不吸收
  纯 fold 的显式删除变体，供已经自行规划完整 span 的命令（如 `kill-sexp`）使用。
- **Virtual(s) 删除**：只收缩 span 文本；Insert 变空后保留空壳供 undo，provider
  负责回收。
- **Replace**：Real 文本里没有替身字符，所以 Real 编辑不会删掉非空 Replace span；
  纯 fold 在 Real 删除跨过其 gap 时按上一条整体删除。Virtual 编辑只改替身。只有
  provider 的 `%virtual-remove` 能让 hidden 回到 display。

由此，用户编辑**不可能**触及另一个 region 的内容；只读检查只发生在 Virtual(s) 的
编辑上，Real 编辑不经过 span 文本。`apply_edits` 是唯一例外：LSP 的 source range
可能覆盖 Insert span，见 §8.1。

每次修改后执行一次 cursor normalize（见 [区域状态机](virtual-content.md)）：span 消失或变得不可进入时回到 Real
并 clamp；Real 点落入新 span 时 clamp 到边界。

## 4. 两个版本与 modified

- `version`：display 文本或 span 布局变化就自增。渲染、`FrameDisplay.version` 用它。
- `source_version`：只有 `source_text()` 内容变化才自增。LSP `didChange`、
  tree-sitter 缓存用它。
- `modified`：只有触及 source 的编辑才置位。

由此得到三个重要行为：

1. provider 增删 span（restore 语义）**不改变 source**，所以刷新 inlay hint /
   折叠不会触发 LSP 同步，也不会让语法树失效。
2. 用户编辑虚拟内容只改 display，不置 `modified`：关闭时不会因为一段
   ephemeral 的 hint 提示保存。
3. 保存只写 `source_text()`；保存后 `modified = false`，`source_version` 不变。

## 5. source 投影与坐标映射

### 5.1 投影

```text
source_text = 按 display 顺序拼接
              不属于任何 span 的文本
              Replace 的 hidden（Insert 跳过）
```

例：

```text
source:   (foo bar)
display:  (foo〈arg〉 bar)        Insert "arg"
source:   (foo bar)              → 保存
display:  (foo〈arg〉 …)          Replace "bar" → "…"
source:   (foo bar)              → 保存；hidden = "bar"
```

`source_text()` 每次线性拼接。当前 LSP 同步和 tree-sitter 解析本来就发送全文，
所以这不是新增的热点；需要时可按 `source_version` 缓存。

### 5.2 映射

- `source_pos(display_pos) -> Option<CharPos>`：位置落在 `Insert` 内或 `Replace`
  替身内时没有对应 source 位置，返回 `None`；调用方按场景 clamp。
- `source_pos_clamped(display_pos)`：上述情况返回该 span 的 source 起点，
  用于诊断、高亮等“只能贴到附近”的场景。
- `display_pos(source_pos) -> Option<CharPos>`：位置落在 `Replace` 的 hidden 内时
  返回 `None`（该文本当前不可见），clamp 版本返回 span 起点。
- 纯折叠的 hidden 起点和终点共享同一个 display gap。`display_of_source` 默认
  `Before`；Real 插入用 `After`，因此“折叠末尾”的 source 插入落在 hidden 之后，
  不会插到 hidden 前面。
- `display_of_source(pos)` 默认用 `Before` 边界；`display_of_source_biased(pos, bias)`
  在 `Insert` span 起点选择 span 前/后。`Replace` hidden 末尾紧邻 `Insert` 时，
  `After` 会跳过这些 `Insert` span 到其后，`Before` 停在 `Insert` 前。内部
  undo/光标 target 用精确的 `SourceAnchor`（见 §6）而不是猜测 bias；公开的源坐标
  换算仍保留 `Before` / `After` 语义。
- 边界约定：span 起点的 source 映射在 span **之前**，span 终点的 source 映射在
  span **之后**；这样 `source_len` 与映射一致。具体规则和属性测试一起固化。

### 5.3 位置语义

- `Buffer::len()`、`char_line`、`line_bounds`、`display_col` 全部是 display 语义。
- `source_len`、`source_line`、`source_display_col` 不进入 `Buffer` 的通用 API；
  语言层需要时用 `source_text()` 自己在 source 文本上算。
- 类型上区分 `CharPos`（display）与 `SourcePos`（source）：`Diagnostic` /
  `HighlightRun` 用 `SourcePos`，`point` / `markers` / `overlays` 用 `CharPos`。
  两个空间只能经由 `source_pos` / `display_pos` 转换，避免把 display 下标误传给
  LSP 或 tree-sitter。
- `CharPos` 在 Scheme 原语里一律表示 display 位置；新增的
  `%source-pos` / `%display-pos` 是 source 换算入口。region 局部偏移只存在于
  Rust 内部，不暴露给 Scheme。
- `Buffer::rope()` 仍然返回 display 文本。现有把它当文件文本用的调用点
  （`save_buffer` / `save_as`、`zako-lsp-host::sync_buffers`、`zako-lang` 的
  `Document::reparse`、LSP apply edits）必须逐个改成 `source_text()`；这是一份
  明确的迁移清单，不能靠“看起来一样”漏掉。

### 5.4 real 文本

real 文本是“虚拟内容不存在”时用户能看见和编辑的文本：

```text
real_text = display 文本去掉所有 span（Insert 和 Replace 都去掉）
```

- `real_pos(display) -> Option<RealPos>` 与 `display_of_real(real, bias)` 只在非
  span 区间内定义；落在 span 内时返回 `None`。real 空间在 span 边界处会合并，所以
  `display_of_real` 需要 `Before` / `After` bias：移动按方向取，编辑直接用当前
  display point，不靠 real 反查。同一个 real gap 上可能有多个相邻 span，
  `After` 会跳过整段并返回最后一个 span 的 end，`Before` 返回第一个 span 的 start。
- real 的行/列、word、line 由 real 文本自己计算；plain 移动、region 局部搜索、
  region 局部复制都用它。没有 span 时 real == display == source。
- real 编辑最终落到 source；`Replace` 的 hidden 不在 real 文本里，因此 Real 编辑
  永远不会碰到 hidden 或替身。

## 6. undo

现有 `UndoLog` 存 display 下标，provider 刷新会让下标错位，所以改成**路由后的
操作**：

```rust
struct SourceAnchor {
    offset: usize,             // source 投影偏移
    zero_spans_before: usize,  // 同一 offset 上位于该 gap 之前的零源长 span 数
}

enum UndoTarget {
    Source(SourceAnchor),
    Virtual { span: u32, offset: usize }, // span 内偏移
}

struct RoutedEdit {
    target: UndoTarget,
    removed: String,
    inserted: String,
}
```

- source 偏移在 provider 增删 span 时不变（source 文本不变），所以 undo 不会错位。
- 一次 display 编辑跨多个 span/source 段时（Real 的 range 删除、LSP 批量），拆成
  多个 `RoutedEdit`，按顺序记在同一个 `UndoGroup`。
- undo/redo 先在 buffer 的分离副本上逐条应用整组目标，成功后才替换 buffer；任
  何映射失败（span 不存在、边界非法、source 目标落在 Replace 的 hidden 内）都
  整组不生效并报错，原 buffer 的文本、光标、markers、版本和两个栈保持不变。
  buffer 编辑模式按组检查：`read-only` 允许纯 virtual 组、拒绝触 source 的组，
  `locked` 拒绝所有组；provider 已移除的 span 不在“历史状态”里，因此按失败处
  理而不是重建。成功后从实际执行的编辑重建反向配方（包括零宽 Replace 与
  Insert 锚点）：`undo` 把重做配方放到 redo 栈，`redo` 保留原配方在 undo 栈供
  下一次 undo 反向执行。
- `UndoGroup` 的 `point_before` / `point_after` 也是路由 target（
  `Source(SourceAnchor)` 或 `Virtual{span, offset}`），undo 时重新映射到 display；
  region 一并恢复。相邻 `Insert` 等零源长 span 共享同一 source offset 时，display
  gap 用 `zero_spans_before` 唯一定位，因此夹在 span 之间的 Real gap 也是合法
  point/编辑目标；provider 增删 span 后该 gap 不再可用时映射失败，不猜测 `Before`。
  region 指向的 span 已不存在时退回 `Real` 并 clamp。
- `UndoGroup` 记 `source_touched: bool`；apply/undo/redo 只在 `true` 时置
  `modified`。`source_version` 按实际 source 变化维护。
- provider 操作（插入/替换/移除 span）不进 undo；buffer `read-only` 允许，`locked`
  拒绝。若 provider 移除了某个 span，引用它的 undo 组在应用阶段失败并报错，
  不允许静默跳过或半执行。
- 用户删除整个 `Insert` span 时，span 保留为空的标注以支持 undo；undo 恢复时
  按 Virtual(s) 插入规则右移同位置及之后的 span。provider 负责回收 tombstone。
  Real 删除覆盖纯 `Replace` fold 时，该组记录被删 fold 的 id、hidden、face、
  access 与 source 起点；undo 先按 `SourceAnchor` 把被删 source 文本插回（包括
  零宽 `Replace` 链之间），再按原 id 恢复 fold；redo 先移除 fold 再重放删除，
  不会把 hidden 留在普通文本里或丢失 fold。没有对应 fold 记录时，映射无法唯一
  定位（source 段长度与 display 不一致、端点落在 span 内或 anchor 越界）返回
  `RegionMismatch` / `StaleUndoTarget`，不猜 `Before`。

## 7. 渲染

- `build_lines` 继续从 `Buffer.rope()`（display）取行，不需要 hidden 行或 row plan。
- 语言派生数据（highlight / diagnostics）保持 source 坐标，由 `build_lines` 在可见
  行上映射到 display；span face 是 display 坐标。这样 provider 刷新 span 不需要
  重算语法高亮，也不需要重新请求 LSP。
- span 的 face 作为 `render_line` 的一个额外层。绘制顺序：
  base → span face → highlight → diagnostics → overlays（后画覆盖先画）。
  虚拟文本通常没有语法高亮，所以实际效果就是 span face；诊断和 isearch 仍能覆盖它。
- overlay 的可见区间查询与顶层 face 计算集中在 `build_lines`：每行先按
  `hscroll` / `width` 算出实际会渲染的 buffer 字符区间，只在该区间分配字符网格，
  记录每个字符被最后绘制的 overlay face（并查集跳过已赋值位置）；`render_line`
  只按 cell 取网格里的 face，同一 cell 多字符取 id 最大的 overlay 覆盖结果。长行
  未横向显示的部分和空行不分配网格。
- 默认主题的 `virtual` / `fold` face 带背景色，用背景（而不只是前景或斜体）把
  虚拟内容和真实文本区分开；face 本身仍由 Scheme 在 `lisp/core/faces.scm` 定义，
  渲染器不特判 span。
- 不可进入 span 正常绘制，只是它不能成为 region。
- mode-line 的 `[R]` / `[V<id>]` 由 Scheme 拼；渲染器不感知 region。
- `FrameDisplay`、协议、TUI paint 都不改。

## 8. 语言层

### 8.1 LSP

- `didOpen` / `didChange` 发送 `source_text()`，版本号用 `source_version`；
  `sync_buffers` 里现在的 `buffer.version + buffer.rope()` 要换成这一对。
  hint 刷新不触发同步。
- `publishDiagnostics`：诊断保持 LSP 给的 source 坐标存入 `Buffer.diagnostics`；
  渲染时由 `build_frame` 映射到 display。落在 hidden 内的诊断映射到对应 `Replace`
  替身的 display 区间（折叠里的错误仍可见；纯折叠无替身时不显示）。过期判断比较
  通知里的 `version` 与 `buffer.source_version`，display-only 的 span 刷新不会让
  诊断过期。
- `foldingRange`：LSP 的行号是 source 行号，裁剪时用 `source_text()` 的行数，
  不能用 display rope 的行数（折叠会让 display 行数变少）。
- hover / definition / documentSymbol 等返回的 source 位置，在跳转前映射到 display。
- `workspace_edit`：source range → display range。规则：
  - 完全落在可见 source：正常应用；
  - 覆盖 `Insert` span：连同 span 一起替换，provider 后续重建；
  - 边界穿过 `Replace` span：报错，不做部分修改；
  - 完全落在 `Replace` 的 hidden 内：报错（明确提示暂不支持编辑隐藏源文本）。
- `didSave` 不变；保存内容就是 source。

### 8.2 tree-sitter

- 解析 `source_text()`，缓存键用 `source_version`。`Document::reparse` 已经会
  对传入的全文自己算 prefix/suffix diff，所以这里不需要额外把 display 编辑折算
  成 source edit：只编辑虚拟内容时 `source_text` 不变，直接缓存命中；source 变化
  时才进入 tree-sitter 的增量编辑。
- highlight run 保持 source 坐标存进 `Buffer.highlight`；`build_frame` 在可见行上
  映射到 display：跨 `Insert` 的 run 拆段，落入 hidden 的部分丢弃，`Replace` 替身
  只保留 span face，不叠加隐藏文本的语法色。span 刷新不需要重新解析。
- indent / structural navigation 返回的 source 位置同样在命令边界换算。

## 9. 原语、命令与键位

### 9.1 文本 / span 原语

```scheme
(%virtual-insert  buffer at text face editable enterable) -> id
(%virtual-replace buffer source-start source-end text face editable enterable) -> id
(%virtual-remove  buffer id) -> bool          ; Replace 恢复 hidden，Insert 直接删除
(%virtual-policy! buffer id editable enterable)
(%virtual-text    buffer id) -> string
(%virtual-source-range buffer id) -> #(source-start source-end)
(%virtual-span-at buffer pos) -> id | #f
(%source-text     buffer) -> string
(%source-pos      buffer display-pos) -> integer | #f
(%display-pos     buffer source-pos) -> integer | #f
```

- `at` / `pos` 是 display 位置；`source-start` / `source-end` 是 source 位置
  （tree-sitter 的 AST 位置天然在 source 空间）。
- `%buffer-text`、`%buffer-substring` 继续返回/接收 display 位置；`%source-text`
  只给语言层、保存和测试用。这样现有 Scheme 代码的 `(point)` 与文本 API 仍然自洽。
- `face` 是 face 名，空串表示不加 face；解析失败报错。
- `%virtual-replace` 的 source 区间内如果完整包含 `Insert` span，先移除这些 span
  （它们的文本会被 hidden 覆盖）；部分相交或与其它 `Replace` 相交则报错。
- `%virtual-remove` 对 `Replace` 只提供 restore 语义，source 文本保持不变；
  替身上被用户编辑过的文本会随 restore 丢弃，provider 需要保留的话应在移除前
  用 `%virtual-text` 读回。discard 作为独立的后续原语，需要单独设计
  undo/持久化语义。
- `%virtual-source-range` 返回 span 在 source 投影里的区间：`Replace` 是 hidden
  的起点和终点，`Insert` 是零宽插入点；按 span 在有序表中的 source 偏移计算，
  不受同一 display gap 上更早的纯 fold 影响。
- `%virtual-span-at` 只回答“这个 display 位置在哪个 span 里”；region 状态由
  `%point-region` 单独回答。

### 9.2 region / 光标原语

```scheme
(%point-region       buffer) -> #f | span-id
(%set-point-region!  buffer pos region) -> pos   ; region = #f 或 span-id
(%toggle-point-region! buffer) -> bool
(%buffer-mark-region buffer) -> #f | span-id
(%selection-region   buffer) -> #f | span-id     ; mark/point 不同 region 时报错
(%region-substring   buffer start end region) -> string
(%region-line-bounds buffer pos region) -> (start end)
(%region-end         buffer region) -> pos
(%insert-region!     buffer pos text region) -> pos
(%delete-region!     buffer start end region) -> string
(%delete-region-exact! buffer start end region) -> string
```

- `start` / `end` 是 display 位置；`%region-substring` / `%delete-region!` 只取
  这两个位置之间属于该 region 的文本：Real 跳过其他 span，Virtual 限定在 span 内。
  Real 删除覆盖纯 fold 的 gap 时（起点算覆盖；终点仅在删除到 buffer 末尾时算覆盖）
  会连同该 fold 及 hidden 原文一起删除（undo 恢复 fold，见 §6）。
  `%delete-region-exact!` 使用相同的 region 规则但不吸收边界纯 fold，供
  `kill-sexp` 这类先按 source 规划 span 的调用方精确删除真实文本。两端必须同属
  该 region，且 source 位置能唯一定位，否则报 `RegionMismatch`。
- `%buffer-insert!` / `%buffer-delete!` 保留为 display 空间的 raw 操作，供 LSP、
  provider 和 undo 使用；交互命令（self-insert、Backspace、C-d、C-k、C-w、
  delete-region、yank）改用 `%insert-region!` / `%delete-region!`，从原语层面
  保证“用户编辑不跨 region”。
- `%set-buffer-point!` 保持 display 语义，默认落到 `Real` 并 clamp；显式进入
  某个 span 用 `%set-point-region!`。
- mark 记录 `(point, region)`：`%set-buffer-mark!` 记录当前 region，新增
  `%buffer-mark-region` 查询；`%buffer-region` 返回的两端不在同一 region 时，
  region 命令报错。

### 9.3 移动原语

- 现有 `%buffer-move-graphemes!`、`%buffer-move-vertical!`、`%buffer-move-word!`、
  `%buffer-beginning-of-line!`、`%buffer-end-of-line!` 改为 **region 局部**：
  Real 在 real 文本上移动，Virtual 在 span 文本上移动，不跨 region。
  没有 span 时行为不变。
- 新增 region 局部边界查询，供 Backspace / C-d / kill-word 使用：
  ```scheme
  (%region-prev-boundary buffer pos region) -> pos
  (%region-next-boundary buffer pos region) -> pos
  (%virtual-count      buffer) -> integer
  (%virtual-range      buffer id) -> #(start end) | #()
  (%virtual-spans      buffer) -> #(#(id start end enterable) ...)
  (%source-line-range  buffer line) -> #(start end) | #()  ; 不含行尾换行
  ```
- 新增 display 空间变体，供 `C-c v` 命令使用；它们同时更新 point 和 region：
  ```scheme
  (%buffer-move-graphemes-display! buffer delta)
  (%buffer-move-vertical-display!  buffer delta)
  (%buffer-move-word-display!      buffer direction)
  ```
- `C-c v C-SPC` 直接调用 `%toggle-point-region!`，不改 point。

### 9.4 Scheme 层与键位

`lisp/core/commands.scm` 新增命令（名字可微调）：

```scheme
forward-char-cross-region  backward-char-cross-region
next-line-cross-region     previous-line-cross-region
forward-word-cross-region  backward-word-cross-region
toggle-point-region
fold-toggle                fold-open-all
insert-virtual-content     virtualize-region
realize-virtual-region     toggle-virtual-region
delete-virtual-region      next-virtual-region
previous-virtual-region
```

`lisp/core/init.scm`：

```scheme
(define-key global-map (kbd "C-c v C-f") 'forward-char-cross-region)
(define-key global-map (kbd "C-c v C-b") 'backward-char-cross-region)
(define-key global-map (kbd "C-c v C-n") 'next-line-cross-region)
(define-key global-map (kbd "C-c v C-p") 'previous-line-cross-region)
(define-key global-map (kbd "C-c v M-f") 'forward-word-cross-region)
(define-key global-map (kbd "C-c v M-b") 'backward-word-cross-region)
(define-key global-map (kbd "C-c v C-SPC") 'toggle-point-region)
(define-key global-map (kbd "C-c v i") 'insert-virtual-content)
(define-key global-map (kbd "C-c v v") 'virtualize-region)
(define-key global-map (kbd "C-c v r") 'realize-virtual-region)
(define-key global-map (kbd "C-c v t") 'toggle-virtual-region)
(define-key global-map (kbd "C-c v d") 'delete-virtual-region)
(define-key global-map (kbd "C-c v n") 'next-virtual-region)
(define-key global-map (kbd "C-c v p") 'previous-virtual-region)
(define-key global-map (kbd "C-c C-f") 'fold-toggle)
```

- `C-v` / `M-v` 保持 `scroll-up` / `scroll-down`，不占用。
- `C-c v` 目前没有全局绑定（`C-c C-*` 是 scm-mode 的），作为 global prefix 可用；
  这是新增偏离，实现时登记到 `design.md` 的键位偏离表。
- `window-modeline-text` 在 Scheme 里追加 `[R]` / `[V<id>]`，让 region 状态可见。

`lisp/core/virtuals.scm`：

- 面向上层的薄封装：face 名解析、access 策略切换、按 feature key 批量替换；
- 不把“什么时候显示 hint / 折叠”写进 Rust；
- 提供 `virtual-refresh!` 一类的辅助：把某个 key 下的旧 span 全部移除，再一次性
  创建新 span，避免每帧先 `%virtual-clear` 误删别的 provider 的内容。

## 10. 非法状态与错误

新增 `CoreError::Virtual`（或 `VirtualError`），所有错误走现有错误路径进 echo：

| 错误 | 触发 |
|---|---|
| `UnknownSpan` | 删除/查询不存在的 id |
| `Overlap` | 新 span 与已有 span 相交 |
| `EmptyInsert` | `Insert` 文本为空 |
| `EmptyReplace` | 零宽 `Replace` 且 hidden 也为空（既不隐藏也不显示） |
| `InvalidPolicy` | `editable = #t` 且 `enterable = #f` |
| `ReadOnly` | 编辑 Virtual(只读 span)；Real 编辑不会触发 |
| `InvalidRegion` | region 指向不存在/不可进入的 span，或与 point 不一致 |
| `RegionMismatch` | mark 与 point 不在同一 region，仍调用了 region 范围命令 |
| `Nested` | 在同一 span 上再创建 span |
| `BadSourceRange` | source 区间越界或映射不连续 |

`Buffer` 层在 `CoreError` 里补了 `Virtual(#[from] VirtualError)`、
`VirtualReadOnly`、`RegionMismatch`、`StaleUndoTarget`；undo/redo 在分离副本上
应用，失败时原 buffer 和两个栈保持不变并报错，不做半执行。

其他约束：

- span 不参与 `buffer-exists?` 之外的生命周期：buffer 被 kill 时自然消失。
- `set_text`、重载文件、`revert-buffer` 清空全部 span，光标 region 回 `Real`
  并 clamp。`set_text` 仍受编辑模式约束（read-only/locked 报错），成功后清空
  undo 和 `modified`；它面向渲染/生成 buffer，不更新访问文件 buffer 的 disk
  stamp、eol 或 encoding。
- 私有 buffer 的可见性规则不变；span 随 buffer 共享给可见的 client。
- 虚拟文本没有长度上限，但 provider 应保持小规模；不引入新的内存配额。
