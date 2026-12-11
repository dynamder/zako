# 虚拟内容：可编辑的显示文本层

> 状态：设计稿（2026-12-11）。P1a–P1c 已落地：`VirtualSet`、三投影与映射、
> `Region` normalize；`Buffer` 接入 `spans` / `point_region` / `source_version`，
> 保存与 `source_text()` 走投影；region 局部 `insert_region` / `delete_region`，
> 以及 `Source{offset,bias}` / `Virtual{span,offset}` 的路由 undo。
> P2a/P2b 已落地：provider 增删/替换 span、`%virtual-*` / `%source-*` 原语、
> `C-c v` 跨区域移动与边界切换、region 局部的 grapheme/word/line 移动和
> Backspace/Delete、span face 渲染、mode-line region 标签、collab 脚本。
> P2c 已落地：mark 的 region、`%region-substring` / `%region-line-bounds` /
> `%delete-region!` / `%insert-region!`，以及 C-k/C-w/M-w/M-d/M-Backspace 的
> region 局部实现。
> P4a 已落地：LSP didOpen/didChange 使用 `source_version` + `source_text()`；
> diagnostics / highlight 改为 source 坐标，`build_frame` 映射到 display；
> workspace edit、symbol/definition 位置做 source↔display 换算。
> P4b 已落地：search / isearch / query-replace 全部 region 局部；Real 匹配不跨
> hint，Virtual 只在 span 内匹配，替换用 region 局部删除/插入。
> P5 已落地：`fold-toggle` / `fold-open-all` 用 `Replace` span 做 source-preserving
> 折叠，demo 见 `lisp/demo/fold.scm`。
> 作者命令已落地：`C-c v i/v/r/t/d/n/p` 提供插入、虚拟化、实体化、删除和跳转。
> 本文是 P1–P5 的单一事实来源；
> 实现完成后，`design.md` / `language.md` / `impl.md` 只保留结论与链接。
> 本文的“虚拟内容”对应 Emacs 的 overlay 显示串加 text properties 的组合，
> 但多出两条 Emacs 没有的能力：**光标可以进入**、**内容可以编辑**。

## 0. 决策摘要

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

## 1. 术语

- **display 文本**：用户看到并编辑的文本，也是 `Buffer` 唯一的 `Rope`。
  `point`、`markers`、`overlays`、搜索、剪贴板的坐标都在这个空间；undo 存路由后
  的操作（§7），不存 display 下标。
- **source 文本**：保存到文件、发给 LSP、交给 tree-sitter 的文本。它是
  display 文本减去所有 `Insert` 文本、并把每个 `Replace` 替身换成 `hidden` 得到的投影。
- **span**：贴在 display 文本上的区间标注，带 id、face 和访问策略。
  span 的文本就是它区间内的 display 文本，不另存一份。
- **region**：`Real` 或 `Virtual(span)`。只有 `enterable` 的 span 是虚拟 region。
  光标有一个显式的当前 region，边界处的编辑/移动由它决定，不靠隐式规则。
- **real 文本**：display 文本去掉所有 span 后的文本。`Replace` 的 `hidden` 也不在
  其中——它是“虚拟内容不存在”时用户能看见和编辑的文本。
- **provider**：创建/删除 span 的 Scheme 功能层，例如 inlay hint、折叠、诊断标注。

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
`OverlaySet` / `MarkerSet` 同构。真的需要成千上万个 span 时，把侧表换成
interval tree，`VirtualSet` 的接口不变。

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
- span 不重叠、不嵌套；边界相接允许，包括空 span 贴在相邻 span 的 start 或 end。
  空 span 严格落在另一个 span 内部仍算重叠；两个空 span 在同一 gap 也冲突。
  同一 start 上，空 span 排在非空 span 之前。
- id 单调递增、不复用；删除后的 id 视为不存在。

### 3.1 编辑与区间调整

编辑先由光标 region 决定写哪一层（见 §6），因此边界不需要隐式规则。span 区间
仍由 `raw_insert` / `raw_delete` 维护，规则只剩“随文本平移/扩展”：

- **Real 插入**：在 display gap `p` 插入 source 文本。`span.start >= p` 的 span
  右移 `n`；`span.end <= p` 的 span 不动。gap 同时是前一个 span 的 end 和后一个
  span 的 start 时，插入落在两者之间：前一个不动，后一个右移。空 span 同时是
  前一个的 end 和后一个的 start，由调用方的 bias 决定：用户 Real 编辑用
  `After`（文字落在 hidden 之后，span 不动），provider 插入用 `Before`（新
  display 文本在 hidden 之前，span 右移）。
- **Virtual(s) 插入**：在 span 内 offset 处插入，`span.end += n`；新字符属于该 span。
- **Real 删除**：Real 文本不含任何 span 字符。删一个 grapheme 是单个 display
  区间；kill-word / kill-line / region 删除可能跨过 span，要拆成多段 display 删除
  分别执行。被删的是 source 文本，span 内容不变，后续 span 左移。
- **Virtual(s) 删除**：只收缩 span 文本；Insert 变空后保留空壳供 undo，provider
  负责回收。
- **Replace**：Real 文本里没有替身字符，所以 Real 编辑永远不会删掉 Replace span；
  Virtual 编辑只改替身。只有 provider 的 `%virtual-remove` 能让 hidden 回到 display。

由此，用户编辑**不可能**触及另一个 region 的内容；只读检查只发生在 Virtual(s) 的
编辑上，Real 编辑不经过 span 文本。`apply_edits` 是唯一例外：LSP 的 source range
可能覆盖 Insert span，见 §9.1。

每次修改后执行一次 cursor normalize（§6.1）：span 消失或变得不可进入时回到 Real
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
  在 `Insert` span 起点选择 span 前/后。undo 的 source target 带 bias，因此
  provider 刷新后仍能把文本放回原来的一侧。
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

## 6. 区域状态机

### 6.1 区域与光标

- `Real` 文本 = display 去掉所有 span（见 §5.4）；`Virtual(s)` 文本 = span 内的
  display 文本。只有 `enterable` 的 span 是虚拟 region；不可进入的 span 只是
  显示上的原子块，不属于任何虚拟 region，光标永远不会停在它内部。
- 光标 = `(point, region)`；`point` 是 display gap：
  - `Real` 时 point 不严格落在任何 span 内；
  - `Virtual(s)` 时 point ∈ `[s.start, s.end]`。
- 同一个 display gap 在 span 边界上属于相邻多个 region；`region` 就是显式的
  “哪一侧”，不再需要额外的 side 标志。
- `%point-region` 返回 `#f` / span id；mode-line 应显示 `[R]` / `[V<id>]`，
  否则状态不可见。Rust 不决定这个文本，`window-modeline-text` 在 Scheme 里拼。
- `set_point(pos)` 是绝对跳转，默认落到 `Real`：pos 严格落在 span 内时 clamp 到
  最近的边界（距离相等取起点）并保持 `Real`。**不会**因为落在 span 内就隐式进入；
  需要进入时用 `set_point_region(pos, region)` 或 `C-c v` 命令。
- 内部编辑/移动对 point 的位移**保留**当前 region；只有显式的 `set_point` /
  `set_point_region` / region 命令会重选。否则在 span 内输入一个字符就会掉回 Real。
- 所有修改后 normalize（包括 `%virtual-policy!` 和 provider 增删）：span 消失或
  不可进入 → `Real` + clamp；`Virtual(s)` 的 point 越界 → clamp 到 span 内；
  `Real` 的 point 严格落在 span 内 → clamp 到最近边界。

### 6.2 plain 移动（region 局部）

`C-f` / `C-b` / `C-n` / `C-p` / `M-f` / `M-b` / `C-a` / `C-e` / `M-<` / `M->`
只在当前 region 的文本里移动：

- `Real`：在 real 文本上移动。虚拟内容当作不存在：hint 不占列、虚拟行不占行；
  到 region 边界 clamp，不跨层。
- `Virtual(s)`：在 span 文本内移动；单行 span 的 `C-n` / `C-p` 不动；到 span
  边界 clamp，不跨层。
- 没有 span 时与现有行为逐字一致。

### 6.3 跨区域移动（`C-c v` 前缀）

`C-c v C-f` / `C-b` / `C-n` / `C-p` / `M-f` / `M-b`：在 **display 文本**上计算
同样的移动，再把 region 设为目标所在区域：

- 目标严格在可进入 span 内 → `Virtual(span)`；
- 目标在不可进入 span 内 → 不可进入，按移动方向 snap 到 span 外，region `Real`；
- 目标在 real gap → `Real`；
- 目标正好在边界 → 自动切到边界另一侧的 region：
  - forward / down：取从该 gap 开始的可进入 span；没有则 `Real`；
  - backward / up：取在该 gap 结束的可进入 span；没有则 `Real`；
- 因此单字符 span 会被 `C-c v C-f` / `C-b` **一步跨过**（不进入）；要停在它里面
  用 `C-c v C-SPC`。正常 span 的进入/离开也都是一步完成。
- 未跨边界时结果与 plain 相同；跨越多个区域时停在最终目标区域。没有 span 时
  `C-c v` 变体与 plain 命令完全等价。

`C-c v C-SPC`：保持 display point，在当前 gap 相邻的 region 间切换。候选 =
`Real`（gap 不严格在 span 内时）+ 起始或结束于该 gap 的可进入 span；按
`Real`、span.start 排序循环。候选 ≤ 1 时 no-op + echo。相邻 span 的 gap 会
`Real → A → B → Real` 循环。

### 6.4 编辑与范围命令

- 插入 / `Backspace` / `C-d` 只写当前 region（§3.1）。边界由 region 决定，
  没有左侧优先或重力规则。
- `C-k` / `C-w` / `M-w` / `delete-region` 也 region 局部；mark 记录
  `(point, region)`，mark 与 point 不在同一 region 时报错，不做跨层选区。
- 跨层复制/删除在 v1 不支持：先 `C-c v` 切到另一层再操作。这是明确限制。
- Virtual 只读 → 编辑报错（echo），文本不变；不可进入 span 无法成为 region，
  所以 Real 编辑只会跳过它，不会误删。
- `modified` / undo 规则不变；区域状态变化本身不 bump version。

### 6.5 搜索与命令边界

- search / isearch / query-replace 在当前 region 的文本里搜索；跳到匹配时用
  匹配所在 region（Virtual 搜索用 `set_point_region` 保持 region）。Real 搜索
  不会命中虚拟内容。
- v1 的匹配不跨越 region 内的 span 边界：Real 按连续的 real 段搜索（跨 hint 的
  匹配找不到），Virtual 只在 span 内搜索。这样匹配、overlay 和替换都保持单段；
  是否允许跨 span 匹配留到后续。
- LSP hover/definition 跳转用 source→display 得到位置，按 `set_point` 的规则
  落到 `Real`；落在不可见 hidden 内时 clamp 到 span 起点。
- provider 在 point 处插入：`pos == point` 不移动 point，新 span 出现在 point
  之后（Real 仍合法）；`pos < point` 时 point 右移。Replace 覆盖 point 时，
  point clamp 到 span 起点；若 point 原本在某个被移除的 span 内，region 回到
  `Real` 并 clamp。

### 6.6 只读

- `ReadOnly { enterable: true }`：可以进入、可以停留、编辑报错。
- `ReadOnly { enterable: false }`：不是 region，光标不会停在内部；Real 的移动
  和编辑把它当作不存在的显示块，`C-c v` 也跳过。
- `Editable`：可进入、可编辑；编辑进 undo，不置 `modified`。

### 6.7 非文本命令

indent、tree-sitter 结构导航、LSP hover/definition、eval 等以 source 为输入的
命令，在 `Virtual` region 下默认报错（echo“not in real text”），要求先
`C-c v` 回到 `Real`。不允许把 display 位置静默当 source 位置使用。`newline` 在
Virtual 里只插入换行，不调用 source-based indent。

### 6.8 折叠（P5 首个功能）

- `fold-toggle`（`C-c C-f`）取包含 point 所在 source 行的最内层 `folds` 范围；
  把该 source 行内容替换为 `"…"` 的 `Replace` span，hidden 原文保留。
- 只替换行内容，不替换结尾换行：折叠后显示 `…\n`，后续行不会并到占位符上。
- span 为 `ReadOnly { enterable: true }`：光标可以进入，编辑报错；折叠时 point
  若在范围内会被 clamp 到占位符起点。
- `fold-toggle` 在占位符范围内再次执行会删除 span（展开）；`fold-open-all`
  清理当前 buffer 的全部折叠；折叠表是 buffer-local。
- 保存、LSP、tree-sitter、搜索始终看 source：hidden 内容不进 display，但完整
  写回文件；嵌套/重叠折叠由 `VirtualSet` 的 overlap 校验拒绝。
- v1 不支持嵌套折叠；`folds` 的 source 行号直接来自 LSP/tree-sitter。

### 6.9 作者命令与键位

| 键 | 命令 | 行为 |
|---|---|---|
| `C-c v i` | `insert-virtual-content` | 在 point 插入可编辑/可进入的 `Insert` span，文本从 minibuffer 读取 |
| `C-c v v` | `virtualize-region` | 把选区（无选区时当前行）转成同文本的 `Replace` span；source 不变 |
| `C-c v r` | `realize-virtual-region` | 把 point 处 span 的当前 display 文本写入真实 source，再删除 span |
| `C-c v t` | `toggle-virtual-region` | point 在 span 上则 realize，否则 virtualize |
| `C-c v d` | `delete-virtual-region` | 删除 point 处 span；`Replace` 恢复 hidden，`Insert` 丢弃虚拟文本 |
| `C-c v n` / `p` | `next-/previous-virtual-region` | 按 display 起点跳到下/上一个 span，循环；可进入的 span 同时切到 Virtual |

- `virtualize-region` 只处理纯 Real 区域：区域内已有 span 时拒绝，避免把 hint/折叠
  吸收进新 `Replace`；空区域也拒绝。
- `realize` 与 `delete` 不同：`realize` 保留当前虚拟文本并把它变成 source；
  `delete` 对 `Replace` 是撤销（恢复 hidden），对 `Insert` 是丢弃文本。
- `realize` 只有在 display 文本与 hidden 不同时才产生 source 编辑；相同则只是
  移除 span，不置 `modified`。`realize` 一个 `Insert` span 会把它的文本写成真实
  source，这是“接受虚拟内容”的显式操作。
- 跳转需要枚举 span，因此新增 `%virtual-spans`；输出按 display 起点排序。
- 这些命令只做视图/作者操作，不改变“provider 刷新不进 undo”的约定；`realize`
  产生的真实文本编辑正常进 undo。

## 7. undo

现有 `UndoLog` 存 display 下标，provider 刷新会让下标错位，所以改成**路由后的
操作**：

```rust
enum UndoTarget {
    Source(usize),                    // source 投影偏移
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
- undo/redo 先把整组目标映射到当前 display 位置并预校验（span 是否存在、边界是否
  合法、source 目标是否落在 Replace 的 hidden 内）；全部通过后再执行，失败则整组
  不生效并报错。undo 不受只读限制——它恢复的是历史状态；provider 已移除的 span
  不在“历史状态”里，因此按失败处理而不是重建。
- `UndoGroup` 的 `point_before` / `point_after` 也是路由 target（`Source{offset,
  bias}` 或 `Virtual{span, offset}`），undo 时重新映射到 display；region 一并恢复。
  provider 的 span 位移不会让光标落到错误的位置。region 指向的 span 已不存在时
  退回 `Real` 并 clamp。
- `UndoGroup` 记 `source_touched: bool`；apply/undo/redo 只在 `true` 时置
  `modified`。`source_version` 按实际 source 变化维护。
- provider 操作（插入/替换/移除 span）不进 undo。若 provider 移除了某个 span，
  引用它的 undo 组在预校验阶段失败并报错，不允许静默跳过或半执行。
- 用户删除整个 `Insert` span 时，span 保留为空的标注以支持 undo；provider 负责
  回收。`Replace` 的 `hidden` 不参与 undo。

## 8. 渲染

- `build_lines` 继续从 `Buffer.rope()`（display）取行，不需要 hidden 行或 row plan。
- 语言派生数据（highlight / diagnostics）保持 source 坐标，由 `build_lines` 在可见
  行上映射到 display；span face 是 display 坐标。这样 provider 刷新 span 不需要
  重算语法高亮，也不需要重新请求 LSP。
- span 的 face 作为 `render_line` 的一个额外层。绘制顺序：
  base → span face → highlight → diagnostics → overlays（后画覆盖先画）。
  虚拟文本通常没有语法高亮，所以实际效果就是 span face；诊断和 isearch 仍能覆盖它。
- 不可进入 span 正常绘制，只是它不能成为 region。
- mode-line 的 `[R]` / `[V<id>]` 由 Scheme 拼；渲染器不感知 region。
- `FrameDisplay`、协议、TUI paint 都不改。

## 9. 语言层

### 9.1 LSP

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
- `workspace_edit`：source range → display range。v1 规则：
  - 完全落在可见 source：正常应用；
  - 覆盖 `Insert` span：连同 span 一起替换，provider 后续重建；
  - 边界穿过 `Replace` span：报错，不做部分修改；
  - 完全落在 `Replace` 的 hidden 内：报错（明确提示暂不支持编辑隐藏源文本）。
- `didSave` 不变；保存内容就是 source。

### 9.2 tree-sitter

- 解析 `source_text()`，缓存键用 `source_version`。`Document::reparse` 已经会
  对传入的全文自己算 prefix/suffix diff，所以这里不需要额外把 display 编辑折算
  成 source edit：只编辑虚拟内容时 `source_text` 不变，直接缓存命中；source 变化
  时才进入 tree-sitter 的增量编辑。
- highlight run 保持 source 坐标存进 `Buffer.highlight`；`build_frame` 在可见行上
  映射到 display：跨 `Insert` 的 run 拆段，落入 hidden 的部分丢弃，`Replace` 替身
  只保留 span face，不叠加隐藏文本的语法色。span 刷新不需要重新解析。
- indent / structural navigation 返回的 source 位置同样在命令边界换算。

## 10. 原语、命令与键位

### 10.1 文本 / span 原语

```scheme
(%virtual-insert  buffer at text face editable enterable) -> id
(%virtual-replace buffer source-start source-end text face editable enterable) -> id
(%virtual-remove  buffer id) -> bool          ; Replace 恢复 hidden，Insert 直接删除
(%virtual-policy! buffer id editable enterable)
(%virtual-text    buffer id) -> string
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
- `%virtual-span-at` 只回答“这个 display 位置在哪个 span 里”；region 状态由
  `%point-region` 单独回答。

### 10.2 region / 光标原语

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
```

- `start` / `end` 是 display 位置；`%region-substring` / `%delete-region!` 只取
  这两个位置之间属于该 region 的文本：Real 跳过其他 span，Virtual 限定在 span 内。
  两端必须同属该 region，否则报 `RegionMismatch`。
- `%buffer-insert!` / `%buffer-delete!` 保留为 display 空间的 raw 操作，供 LSP、
  provider 和 undo 使用；交互命令（self-insert、Backspace、C-d、C-k、C-w、
  delete-region、yank）改用 `%insert-region!` / `%delete-region!`，从原语层面
  保证“用户编辑不跨 region”。
- `%set-buffer-point!` 保持 display 语义，默认落到 `Real` 并 clamp；显式进入
  某个 span 用 `%set-point-region!`。
- mark 记录 `(point, region)`：`%set-buffer-mark!` 记录当前 region，新增
  `%buffer-mark-region` 查询；`%buffer-region` 返回的两端不在同一 region 时，
  region 命令报错。

### 10.3 移动原语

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

### 10.4 Scheme 层与键位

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

## 11. 非法状态与错误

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
`VirtualReadOnly`、`RegionMismatch`、`StaleUndoTarget`；undo 预校验失败时整组回到
undo 栈并报错，不做半执行。

其他约束：

- span 不参与 `buffer-exists?` 之外的生命周期：buffer 被 kill 时自然消失。
- `set_text`、重载文件、`revert-buffer` 清空全部 span，光标 region 回 `Real`
  并 clamp。
- 私有 buffer 的可见性规则不变；span 随 buffer 共享给可见的 client。
- 虚拟文本没有长度上限，但 provider 应保持小规模；不引入新的内存配额。

## 12. 测试矩阵

### Rust 单元 / 属性测试

- span 区间调整：Real/Virtual 插入、Real 跨 span 的范围删除、空 span、相邻 span；
  不依赖边界重力规则。
- 投影：display / source / real 三者对照独立参考实现（随机文本 + span + 编辑序列）；
  无 span 时三者逐字相等。
- 映射：`display ↔ source`、`display ↔ real` 在可逆区间恒等；hidden/替身内按
  clamp 规则返回；边界约定固定。
- 光标 region：normalize 不变式；`set_point` 默认 Real 并 clamp；显式
  `set_point_region`；toggle 候选排序与循环；span 被 provider 移除后回 Real。
- plain 移动：Real 的列/行/word 不受 span 影响；Virtual 停在 span 边界；
  无 span 时与现有测试逐字一致。
- C-c v 移动：进入/离开/跨多个 region；边界自动切到另一侧；单字符 span 一步
  跨过（C-c v C-SPC 才能停进去）；不可进入 span 被跳过。
- 编辑隔离：Real 插入/删除从不改 span 文本；Virtual 编辑从不改 source；只读报错；
  Real range 删除跨 span 时拆段执行；undo 恢复 `(point, region)`。
- 范围命令：mark/point 不同 region 报错；`region-substring` 在 Real 上跳过 span
  拼出正确文本。
- 搜索：region 局部，Real 不命中虚拟内容。
- 派生数据：span 刷新后 highlight / diagnostics 的 display 映射仍正确（数据本身
  保持 source 坐标，不随 display 位移）。
- `modified` / `version` / `source_version`：provider 刷新不置 modified、不 bump
  source_version；虚拟编辑只 bump version；source 编辑三者符合预期。
- 保存：insert 不入文件，replace 写回 hidden；`save_as` 同理。
- `set_text` / 文件重载清空 span。

### 命令级（`lisp/tests/collab/`）

- `%virtual-insert` 后 `%frame-row` 显示、`%buffer-text` 包含、`%source-text` 不包含；
- `C-c v C-f/C-b` 进出 span、`C-c v C-SPC` 在边界切换，mode-line 出现 `[R]`/`[V<id>]`；
- Real 里编辑 hint 旁边的文本不删 hint；Virtual 里输入只改 span、`%buffer-modified?` 为 `#f`；
- 只读 span 编辑报错且文本不变；不可进入 span 无法进入；
- Virtual region 下 indent / LSP / eval 类命令报错，不静默读 source；
- `C-k` 在 Real 里不删 hint，在 Virtual 里只删 span 文本；跨 region `C-w` 报错；
- `C-c C-f` 折叠后 display 是 `…\n`、source 完整；再按一次展开恢复；折叠不置
  modified，保存写回 hidden，Real 搜索看不到 hidden；`fold-open-all` 清理多个折叠；
- `C-c v i` 插入的文本只出现在 display；`C-c v v` 行虚拟化后 display/source 相同；
  `C-c v r` 把虚拟编辑写入 source，`C-c v d` 恢复 hidden；`C-c v n/p` 循环跳转；
- replace + remove 后 display/source/real 都恢复；
- 保存到 `target/` 后读文件断言虚拟内容不在、hidden 在；
- 两个 provider 的 span 互不清理（`virtual-refresh!` 按 key）。

### 集成（`crates/zako/tests/`）

- LSP fake server：hint 刷新不产生 `didChange`；诊断保持 source 坐标、render 时
  映射到 display；workspace edit 跨 replace 时报错且 buffer 不变；hover/definition
  跳到 Real。
- tree-sitter：hint 穿插在代码中间时，高亮 run 在 view 里正确拆段；虚拟编辑不触发
  重解析。
- TUI PTY：`C-c v C-f` 进入 hint、输入、`C-c v C-b` 退出、undo、保存后文件内容正确。

### 人工可跑

- `target\debug\zako.exe --batch lisp/demo/fold.scm --dump-frame=text`：显示折叠后的
  `…` 和保留的后续 form；
- `target\debug\zako.exe --load lisp/tests/collab/harness.scm --load lisp/tests/collab/virtual-content.scm`：
  跑虚拟内容的 collab 断言；
- 在 TUI 打开一个 `.scm` 文件，把 point 放到某个 form 内按 `C-c C-f`，再按一次展开。

## 13. 实施阶段

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| P1 | `VirtualSet` + 区间调整 + display/source/real 投影 + region 状态与 normalize + 路由 undo + 版本拆分 | 已完成；无 span 时现有测试全绿，投影/映射属性测试通过 |
| P2 | `Insert` 原语、`C-c v` 移动与边界切换、region 局部编辑/范围命令、face 渲染、mode-line、Scheme 封装 | 已完成：移动/键位/face/mode-line/编辑/range 命令 |
| P3 | `Replace` + hidden + 折叠/占位 + 恢复 | 保存写回 hidden；remove 恢复；region 状态正确 |
| P4 | LSP / tree-sitter source 映射与版本门控、region 局部搜索 | 已完成：source 映射/版本门控、search/isearch/query-replace region 局部 |
| P5 | 首个真实功能（inlay hint 或 scm 折叠）+ demo + 文档收口 | 已完成：source-preserving 折叠、`lisp/demo/fold.scm`、文档更新 |

P1 是核心重写，先在 `zako-core` 内用参考模型做属性测试，再改 `Buffer`；
每一步保持“无 span 时行为等于现状”。P1c 的 region 编辑与路由 undo 已落地；P2b 的跨区域移动、边界切换、
region 局部 grapheme/word/line 与 Backspace、span face、mode-line 标签已落地。
新增测试覆盖 Real delete 跳过 span、virtual edit 不改 source、只读拒绝、
provider 位移后的光标恢复和 span 消失后的 undo 预校验失败。

### 13.1 实现位置（计划）

- `crates/zako-core/src/virtuals.rs`：`VirtualSpan` / `VirtualSet` / 区间调整 /
  display/source/real 投影与映射、`SourcePos`；
- `crates/zako-core/src/buffer.rs`：编辑漏斗、region 状态、只读校验、版本拆分、
  save/save_as；
- `crates/zako-core/src/undo.rs`：`RoutedEdit` / 预校验 / `source_touched` /
  point+region 恢复；
- `crates/zako-core/src/editor.rs`：移动 region 局部/display 变体、normalize、
  `apply_edits` 预校验；
- `crates/zako-core/src/error.rs`：`VirtualError`；
- `crates/zako-lisp/src/native/buffer.rs`（或新 `native/virtuals.rs`）：`%virtual-*`、
  `%source-*`、`%point-region` / `%set-point-region!` / `%toggle-point-region!`；
- `crates/zako-lisp/src/search.rs`：纯 matcher；`crates/zako-lisp/src/native/search.rs`
  负责 region 文本选择、display 坐标映射与跨 span 过滤；
- `lisp/core/isearch.scm` / `lisp/core/query-replace.scm`：搜索循环保持 region，
  替换走 `delete-region-in` / `insert-region`；
- `crates/zako-render/src/layout.rs`：span face 层；highlight / diagnostics 的
  source→display 映射；
- `lisp/core/commands.scm`、`lisp/core/init.scm`：`*-cross-region` 命令与 `C-c v` 键位；
- `lisp/core/virtuals.scm`：薄封装与 `virtual-refresh!`；
- `lisp/core/fold.scm`：`fold-toggle` / `fold-open-all`、buffer-local 折叠表；
- `lisp/core/virtual-commands.scm`：插入、虚拟化、实体化、删除与 span 跳转；
- `lisp/demo/fold.scm`：可 dump-frame 的折叠 demo；
- `lisp/core/window.scm`：mode-line 的 `[R]` / `[V<id>]`；
- `crates/zako-lang/src/*`、`crates/zako-lsp-host/src/*`：source 投影接入；
- `lisp/tests/collab/virtual-content.scm`、`crates/zako/tests/*`：测试与 demo。

## 14. 未决问题

1. **discard 语义**：v1 的 `%virtual-remove` 只 restore；真正丢弃 hidden 会改变
   source，需要定义它是否可 undo、是否置 modified、LSP 如何同步。
2. **LSP 编辑 hidden 源文本**：v1 报错；后续是否允许直接改 hidden，以及诊断
   在折叠区域内的显示策略。
3. **hover / definition 落在源文本不可见区间**：clamp 到替身起点是否足够。
4. **span 数量很大时的侧表**：interval tree 的切换阈值。
5. **per-window region**：`point` 和 region 现在是 per-buffer；如果将来要
   “同一 buffer 不同窗口各自的光标/region”，需要把 cursor 提升到 window。
6. **跨 region 复制/选区**：v1 明确拒绝；后续如果要“一次复制整行含 hint”，
   需要给范围命令定义跨层语义（见 §6.4）。
7. **鼠标点击**：当前 `set_point` 落到 `Real`；点击可进入 span 内部时，是否
   直接把 region 设为该 span（更直接）还是 clamp 到边界（更符合显式切换），
   需要手感验证。
8. **Real 搜索跨 span**：v1 不允许匹配跨过 hint；是否要支持（以及替换/overlay
   怎么拆段）留到后续。
9. **mode-line 的 L/C**：当前按 display 行/列；Real 移动按 real 文本行/列。
   是显示 display 坐标 + region 标签，还是显示当前 region 的坐标，需要定。
10. **mark 的 region 失效**：mark 所在 span 被 provider 移除后，mark 回落到
    `Real` 还是让范围命令报错。
11. **保存时 modified 与虚拟编辑的关系**：当前不提示保存；如果用户把虚拟内容当
    草稿，需要显式的 persist/write 原语。
