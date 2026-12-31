# 虚拟内容：可编辑的显示文本层

虚拟内容是一层只出现在 display 里的文本：它能被光标进入、被编辑、被搜索，但只有
显式“接受”时才写回文件。它对应 Emacs 的 overlay 显示串加 text properties，但多出
两条 Emacs 没有的能力：**光标可以进入**、**内容可以编辑**。

这一章从用户可见的行为讲起：先看术语，再看区域、移动、编辑、搜索、折叠和作者
命令。存储、source 投影、undo、渲染、原语和错误模型见 Hacking 中的
[虚拟内容实现](virtual-content-internals.md)。

## 1. 术语

- **display 文本**：用户看到并编辑的文本，也是 `Buffer` 唯一的 `Rope`。
  `point`、`markers`、`overlays`、搜索、剪贴板的坐标都在这个空间；undo 存路由后
  的操作，不存 display 下标。
- **source 文本**：保存到文件、发给 LSP、交给 tree-sitter 的文本。它是
  display 文本减去所有 `Insert` 文本、并把每个 `Replace` 替身换成 `hidden` 得到的投影。
- **span**：贴在 display 文本上的区间标注，带 id、face 和访问策略。
  span 的文本就是它区间内的 display 文本，不另存一份。
- **region**：`Real` 或 `Virtual(span)`。只有 `enterable` 的 span 是虚拟 region。
  光标有一个显式的当前 region，边界处的编辑/移动由它决定，不靠隐式规则。
- **real 文本**：display 文本去掉所有 span 后的文本。`Replace` 的 `hidden` 也不在
  其中——它是“虚拟内容不存在”时用户能看见和编辑的文本。
- **provider**：创建/删除 span 的 Scheme 功能层，例如 inlay hint、折叠、诊断标注。

## 2. 区域状态机

### 2.1 区域与光标

- `Real` 文本 = display 去掉所有 span；`Virtual(s)` 文本 = span 内的
  display 文本。只有 `enterable` 的 span 是虚拟 region；不可进入的 span 只是
  显示上的原子块，不属于任何虚拟 region，光标永远不会停在它内部。
- 光标 = `(point, region)`；`point` 是 display gap：
  - `Real` 时 point 不严格落在任何 span 内；
  - `Virtual(s)` 时 point ∈ `[s.start, s.end]`。
- 同一个 display gap 在 span 边界上属于相邻多个 region；`region` 就是显式的
  “哪一侧”，不再需要额外的 side 标志。
- mode-line 显示 `[R]` / `[V<id>]`，让当前 region 可见；这段文本由 Scheme 拼。
  有 mark 时同一行还会追加选中字符数 `R:n`；跨 region 的 mark..point 不画高亮。
- 绝对跳转默认落到 `Real`：位置严格落在 span 内时 clamp 到最近的边界（距离相等
  取起点）并保持 `Real`。**不会**因为落在 span 内就隐式进入；需要进入时用
  `C-c v` 命令。
- 内部编辑/移动对 point 的位移**保留**当前 region；只有显式的跳转或 region 命令
  会重选。否则在 span 内输入一个字符就会掉回 Real。
- 所有修改后重新规范化光标（包括 provider 改变访问策略和增删 span）：span 消失或
  不可进入 → `Real` + clamp；`Virtual(s)` 的 point 越界 → clamp 到 span 内；
  `Real` 的 point 严格落在 span 内 → clamp 到最近边界。

### 2.2 plain 移动（region 局部）

`C-f` / `C-b` / `C-n` / `C-p` / `M-f` / `M-b` / `C-a` / `C-e` / `M-<` / `M->`
只在当前 region 的文本里移动：

- `Real`：在 real 文本上移动。虚拟内容当作不存在：hint 不占列、虚拟行不占行；
  到 region 边界 clamp，不跨层。
- `Virtual(s)`：在 span 文本内移动；单行 span 的 `C-n` / `C-p` 不动；到 span
  边界 clamp，不跨层。
- 没有 span 时与现有行为逐字一致。

### 2.3 跨区域移动（`C-c v` 前缀）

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

### 2.4 编辑与范围命令

- 插入 / `Backspace` / `C-d` 只写当前 region（见 Hacking 的“编辑与区间调整”）。边界由 region 决定，
  没有左侧优先或重力规则。
- `C-k` / `C-w` / `M-w` / `delete-region` 也 region 局部；mark 记录
  `(point, region)`，mark 与 point 不在同一 region 时报错，不做跨层选区。
  `delete-region` 按当前 region 走 `%delete-region!`，不再 raw 删除 display
  文本：Real 删除会跳过多字符 span，但删除区间覆盖纯 fold 的 gap 时（起点算覆盖；
  终点仅在删除到 buffer 末尾时算覆盖）会把该 span 及其 hidden 原文一起删除，因此
  不会留下零宽 hidden span；撤销这次删除会连同 fold 一起恢复，重做再一并删除。
  `kill-sexp` 在 source 坐标上扫描 sexp 并删除范围内完整的 span（含 `Replace` 的
  hidden 和纯 fold），只部分覆盖 span 时拒绝；它用不吸收边界 fold 的精确删除，
  所以 sexp 后面的独立 fold 会保留。
- 跨层复制/删除当前不支持：先 `C-c v` 切到另一层再操作。这是明确限制。
- Virtual 只读 → 编辑报错（echo），文本不变；不可进入 span 无法成为 region，
  所以 Real 编辑只会跳过它，不会误删。
- `modified` / undo 规则不变；区域状态变化本身不 bump version。

### 2.5 搜索与命令边界

- search / isearch / query-replace 在当前 region 的文本里搜索；跳到匹配时保持
  匹配所在的 region。Real 搜索不会命中虚拟内容。
- 当前匹配不跨越 region 内的 span 边界：Real 按连续的 real 段搜索（跨 hint 的
  匹配找不到），Virtual 只在 span 内搜索。这样匹配、overlay 和替换都保持单段；
  是否允许跨 span 匹配留到后续。
- LSP hover/definition 跳转用 source→display 得到位置，按绝对跳转的规则落到
  `Real`；落在不可见 hidden 内时 clamp 到 span 起点。
- provider 在 point 处插入：插入位置等于 point 时不移动 point，新 span 出现在
  point 之后（Real 仍合法）；插入位置在 point 之前时 point 右移。Replace 覆盖
  point 时，point clamp 到 span 起点；若 point 原本在某个被移除的 span 内，
  region 回到 `Real` 并 clamp。

### 2.6 span 访问与 buffer 编辑模式

buffer 级编辑模式决定 source / virtual 两类修改是否允许：

| 模式 | source 编辑 | virtual 编辑 | 典型用途 |
|---|---|---|---|
| `writable` | 允许 | 允许 | 普通 buffer |
| `read-only` | 拒绝 | 允许 | 只读但可加注解/临时的虚拟显示；`realize` 被拒绝 |
| `locked` | 拒绝 | 拒绝 | 严格只读；手册、help 等生成 buffer |

`read-only` 只拦住会改变 source 的操作：`realize`、Real region 的 insert/delete、
LSP 批量编辑、`%buffer-apply-edits!`、insert-file，以及 undo/redo 中触及 source
的组。`%buffer-apply-edits!` 只接受 real 文本范围内的编辑，触碰 virtual span 的
编辑会整批拒绝。纯 virtual 的
insert/delete、span 的增删和 virtual-only undo 仍然允许。`locked` 在此之上再拒绝
所有 virtual 修改。

span 自身的访问策略仍然独立：

- `ReadOnly { enterable: true }`：可以进入、可以停留、编辑报错。
- `ReadOnly { enterable: false }`：不是 region，光标不会停在内部；Real 的移动
  和编辑把它当作不存在的显示块，`C-c v` 也跳过。
- `Editable`：可进入、可编辑；编辑进 undo，不置 `modified`。

### 2.7 非文本命令

indent、tree-sitter 结构导航、LSP hover/definition、eval 等以 source 为输入的
命令，在 `Virtual` region 下默认报错（echo“not in real text”），要求先
`C-c v` 回到 `Real`。不允许把 display 位置静默当 source 位置使用。`newline` 在
Virtual 里只插入换行，不调用 source-based indent。

### 2.8 折叠

- `fold-toggle`（`C-c C-f`）取包含 point 所在 source 行的最内层折叠范围；
  把该 source 行内容替换为 `"…"` 的 `Replace` span，hidden 原文保留。
- 只替换行内容，不替换结尾换行：折叠后显示 `…\n`，后续行不会并到占位符上。
- span 为 `ReadOnly { enterable: true }`：光标可以进入，编辑报错；折叠时 point
  若在范围内会被 clamp 到占位符起点。
- `fold-toggle` 在占位符范围内再次执行会删除 span（展开）；`fold-open-all`
  清理当前 buffer 的全部折叠；折叠表是 buffer-local。
- 保存、LSP、tree-sitter、搜索始终看 source：hidden 内容不进 display，但完整
  写回文件；嵌套或重叠的折叠会被拒绝。
- 当前不支持嵌套折叠；折叠范围来自 LSP/tree-sitter 的 source 行号。

### 2.9 作者命令与键位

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
- `realize` 写 source，因此在 `read-only` / `locked` buffer 里被拒绝；
  `insert` / `virtualize` / `delete-virtual-region` 只改 virtual，在 `read-only` 下
  仍然允许。`locked` 下这些命令在读取 minibuffer 或改动 span 之前就提示
  `Buffer is locked`，不会让用户输完文本才失败。
- `realize` 只有在 display 文本与 hidden 不同时才产生 source 编辑；相同则只是
  移除 span，不置 `modified`。`realize` 一个 `Insert` span 会把它的文本写成真实
  source，这是“接受虚拟内容”的显式操作。
- 这些命令只做视图/作者操作，不改变“provider 刷新不进 undo”的约定；`realize`
  产生的真实文本编辑正常进 undo。

作者命令创建的 span 用 `virtual` face 绘制，默认带背景色（前景 `light-cyan`、
斜体）；折叠占位符用 `fold` face，同样带背景色。因此虚拟内容和真实文本一眼
可分，不依赖终端是否支持斜体。face 由 `lisp/core/faces.scm` 定义，改主题时
只需改那里。
