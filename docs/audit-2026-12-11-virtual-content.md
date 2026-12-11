# 虚拟内容专项对抗审计（2026-12-11）

> 范围：`docs/virtual-content.md` 描述的虚拟内容（`Insert` / `Replace` span、
> region 状态机、作者命令、折叠、source 投影与 LSP 接入）。
> 本轮只做对抗测试与报告，**不修代码**。每条可脚本化的问题都落成
> `lisp/tests/bugs/27-*.scm` 到 `lisp/tests/bugs/41-*.scm`，用
> `cargo test -p zako --test bugs` 复核（面板会按预期把它们报成“仍复现”）；
> 纯 Rust 侧的发现落成 `crates/zako-core/tests/virtual_content_bugs.rs` 和
> `session.rs` 里的普通失败用例，直接随 `cargo test` 运行并保持红灯。

## 修复状态（2026-12-11 本轮修复之后）

- 全部 P0、P1、P2 条目已修复：span 相邻校验、零宽空 `Replace` 拒绝、
  `add_replace_span` 原子性、纯折叠的 source 插入顺序、Real 行边界、
  `apply_edits` 覆盖的 `Insert` 变成不可见 undo 墓碑、相邻 span 的 real 映射、
  diagnostics 按 `source_version` 门控、folding 按 source 行数裁剪、
  tree/syntax 原语的 display↔source 换算，以及 Scheme 层的 region-aware
  insert / 缩进 / 作者命令。
- 27-41 号脚本已迁入 `lisp/tests/collab/` 并用 collab harness 跑；
  `cargo test -p zako --test bugs` 现在只剩 `06-define-with-handler.scm`
  （Steel 0.8.3 上游问题，带 `IGNORED`）。
- `crates/zako-core/tests/virtual_content_bugs.rs` 与
  `session.rs::diagnostics_survive_a_display_only_version_bump` 已转绿，保留为
  回归测试。语义以 `docs/virtual-content.md` 为准。

## 0. 方法与基线

- 现有基线：`cargo test -p zako-core --lib` 104 项通过；
  `lisp/tests/collab/virtual-content.scm`、`virtual-commands.scm` 通过。
- 攻击面：
  - Scheme 原语：`%virtual-insert` / `%virtual-replace` / `%virtual-remove` /
    `%virtual-policy!`、region 原语、`%buffer-insert!` / `%buffer-delete!`、
    移动原语、`%parse-partial-sexp` / `%tree-*`、search。
  - 命令层：`self-insert`、`newline`、yank/kill、作者命令、`fold-toggle`、
    `scm-indent-line`、结构导航/eval。
  - Rust 内部：`Buffer::insert` / `add_replace_span` / `apply_edits` /
    `display_range_of_source` / `source_of_display` / `region_line_bounds`；
    LSP diagnostics / folding 的坐标与版本门控。
- 自动/半自动验证：
  - 随机不变量 fuzz：40 个种子 × 250 步（约 1 万次原语操作）以及
    200 × 500 步（约 10 万次）检查 span 有序/不越界、span 文本等于 display
    切片、`Real` 点不严格落在 span 内、region 存在且可进入。全部通过。
  - “失败不得改状态”原子性 fuzz（40 × 120）没有命中，因为随机采样几乎不会
    正好落在空 span 的边界；边界用确定性用例枚举后立即复现（见 P0-2）。
  - 临时 Rust 集成探针先在 `target/` 外验证 `apply_edits`、空 `Replace`
    映射等行为；确认可复现后，正式化为
    `crates/zako-core/tests/virtual_content_bugs.rs` 和
    `session.rs` 的普通失败测试（没有 `#[ignore]`）。
- 临时资产：`target/tests/vprobe*.scm`、`vfuzz.scm`、`vatomic.scm`
  （已被 git 忽略）。

## 1. 结论

主干数据结构（`VirtualSet` 的区间调整、三投影、region normalize、路由 undo）
在随机操作下表现稳定；问题集中在**命令/原语边界**：

1. 键盘编辑虚拟内容时，第一个字符之后（或光标在 span 边界时，第一个字符）
   会写进真实 source；
2. `%virtual-replace` 在空 `Replace` 边界上会**先改 buffer 再报错**，
   连 `virtualize-region` 这种作者命令都能在不置 `modified` 的情况下
   静默改写 source；
3. `scm-indent-line`（TAB）在虚拟 `Replace` 里直接改 display 的替身，
   并把缩进空格写进 source；
4. 一批以 source 为输入的命令（tree-sitter/sexp/eval/indent）直接把 display
   位置当 source 位置，虚拟内容一出现就会读错节点、算错缩进，甚至 eval
   错误文本。

## 2. P0：会写坏真实文本或让功能不可用

### P0-1 光标在虚拟 region 边界时，输入写进 source

- 位置：`lisp/core/buffer.scm:41-45` 的 `insert` 调用 `%buffer-insert!` 后
  又用 `%set-buffer-point!` 重设光标；`crates/zako-core/src/buffer.rs:562-579`
  的 `Buffer::insert` 只按 `strictly_containing(pos)` 选 region。
- 行为：
  - `%insert-region!` 的 Virtual 分支本身正确；但交互命令走的是
    `insert` / `%buffer-insert!`。
  - `insert-virtual-text` 把 point 放在 span **end**（`virtual-commands.scm:49`）。
    在这个边界上 `strictly_containing` 为假，`Buffer::insert` 选 `Real`，
    文本写进 source，span 不动。
  - 即使从 span 内部开始输入，`insert` 末尾的 `%set-buffer-point!` 会把
    region 重置为 `Real`（并 clamp 到 span end）；第二个字符就落到 source。
- 证据（`27` / `28`）：
  - `C-c v i` 插入 `ZZ` 后输入 `Q`：
    display `aZZQbcd`，但 source 变成 `aQbcd`，`modified = #t`；
  - span `XY` 内输入 `Q` 再输入 `Z`：
    display 期望 `abXQZYcd`，实际 `abXQYZcd`，source `abZcd`。
  - 只读 span 的边界同样绕过策略：`ReadOnly { enterable: true }` 的起点上
    输入 `Q` 仍然写进 source（`41`）。
- 影响：虚拟内容的“可编辑”承诺通过键盘路径基本不可用；输入还会污染文件。
  每次输入后 region 回到 `Real`，随后的 Backspace/C-d 也会作用到真实文本；
  `ReadOnly` 的“编辑报错”在边界上失效。
- 覆盖：`lisp/tests/bugs/27-virtual-insert-boundary.scm`、
  `28-virtual-retype.scm`、`41-virtual-readonly-boundary.scm`。

### P0-2 `%virtual-replace` 失败路径非原子，静默改写 source

- 位置：`crates/zako-core/src/buffer.rs:840-888`（`add_replace_span`）。
  它在 `spans.add(spec, len)` 之前就执行了
  `provider_delete_display` / `provider_insert_display`，并移除了被吸收的
  `Insert` span；`spans.add` 失败时没有回滚。
- 触发条件：新 range 的 display 起点或终点正好落在**空 `Replace` span**
  （纯折叠）上。`VirtualSet::overlapping` 是半开区间，看不到边界上的空 span；
  随后 `provider_insert_display` 把它平移到新 span 的端点，
  `ranges_conflict`（`virtuals.rs:612-621`）把“空 span 贴在新 span 端点”
  判成重叠，`add` 失败，但 display 已经改了。
- 证据（`30`）：
  - `abc` 上把 `b` 折成空 span：display `ac`、source `abc`；
  - `%virtual-replace 0..1 "Q"` 返回 `overlap` 错误；
  - 失败后 display `Qc`、source **`Qbc`**，`modified = #f`。
- 作者命令也能触发（`31`）：
  - 同样先折叠 `b`，在 display gap 1 后选中 `c` 并执行 `virtualize-region`；
  - 命令报错，但 source 从 `abc` 变成 **`acb`**（hidden `b` 被排到 `c` 后面），
    display 仍是 `ac`，`modified = #f`。
- 更糟的是“吸收”发生在校验之前（Rust `failed_replace_does_not_lose_an_absorbed_insert_span`）：
  一个 `Insert` hint 在失败的 replace 中被先移除、随后整个新 span 也没建起来，
  结果 display 从 `aHb` 变成 `Q`、source 从 `abc` 变成 `Qc`，hint 的 id 消失。
- 影响：provider/作者命令的失败路径会**静默损坏文件内容**；`source_version`
  也没有 bump，LSP/tree-sitter 仍拿旧 source；保存时写回坏文本。
- 覆盖：`30-virtual-replace-atomic.scm`、`31-virtual-author-atomic.scm`、
  `virtual_content_bugs.rs::failed_replace_between_empty_spans_is_atomic`、
  `virtual_content_bugs.rs::failed_replace_does_not_lose_an_absorbed_insert_span`。

### P0-3 TAB / `scm-indent-line` 在虚拟 `Replace` 中改替身并写 source

- 位置：`lisp/core/scm.scm:124-139`。`scm-indent-line` 用 display 的
  `line-bounds` / `line-leading-end`，然后直接 `delete-region`（raw
  `%buffer-delete!`）和 `insert`，完全不做 region 检查。
- 证据：
  - 把 `  (foo)\n` 整行 virtualize，point 在 span 内，执行
    `scm-indent-line`：display `  (foo)` → `(foo)`，span `[0,7)` → `[0,5)`，
    source 反而仍是 `  (foo)`（`29`）。
  - 两行 Scheme 中把缩进错误的续行 virtualize 后 TAB：
    display 从 ` (foo))` 变成 `  (foo))`，source 从 ` (foo))` 变成
    **`   (foo))`**（多写两个空格），`modified = #t`；随后 undo 报
    `undo target is no longer valid`。
- 影响：只读的折叠替身被编辑；source 被写入；undo 栈损坏。同一类问题还存在于
  `comment-line!` / `uncomment-line!`、`electric-pair-delete-backward`、
  `indent-region`、`kill-sexp` 等仍使用 raw `delete-region` / `insert` 的命令
  （同一根因，未逐条脚本化）。
- 覆盖：`29-virtual-indent.scm`。

## 3. P1：坐标、边界与版本门控

### P1-1 source 坐标命令收到 display 位置

- 位置：
  - `crates/zako-lisp/src/native/tree.rs:43-110`（`%tree-*`）；
  - `crates/zako-lisp/src/native/syntax.rs:19-70`（`%parse-partial-sexp`、
    `%scan-sexps`、`%matching-paren`、`%defun-bounds`）；
  - Scheme 侧 `scm-indent-column`、`forward/backward-sexp`、`eval-defun`、
    `eval-region`、`kill-sexp`、`check-parens` 直接把 `(point)` / line bounds
    传进去。
- 行为：这些原语拿到的是 display `CharPos`，内部却对 `source_text()` 解析；
  返回的又是 source 位置，Scheme 再当作 display 去 `goto-char` /
  `buffer-substring`。
- 证据（`36`）：source `(a) (b) (c)`，在开头插入 1 个 display-only hint：
  - `%tree-node-range` 在 display 1（source 0）返回 `#(1 2)`（source 的 `a`
    符号），正确应映射为 `#(1 4)`；
  - `forward-node` 从 display 1 走到 2（仍在第一个 form 内），
    正确应走到 4（跨过第一个 form）。
- 影响：inlay hint/折叠出现后，结构导航、缩进上下文、括号匹配、eval-defun /
  eval-region、kill-sexp 都可能读错 code；折叠的 hidden 使 source 比 display
  长时，`buffer-substring` 还会直接 BadRange。
- 文档依据：`docs/virtual-content.md` §6.7 要求这类命令在 Virtual region
  报错，并在命令边界做 source↔display 换算；当前两者都没有。
- 覆盖：`36-virtual-tree-coordinates.scm`。

### P1-2 整行都是虚拟内容时，Real 行边界反转

- 位置：`crates/zako-core/src/buffer.rs:441-476`（`region_line_bounds` Real）；
  `beginning_of_line` / `end_of_line` 在 `:1477-1531` 也有同类问题。
- 行为：display `XY\n`，span `[0,2)`，point 2（span end，Real）。
  `%region-line-bounds` 返回 `#(2 0)`（start > end）；`C-a` 去 2，`C-e` 去 0
  （向后跳）；`kill-line` 直接 `invalid range 2..0`。
- 根因：Real 行首用 `display_of_real(0, After)` 取到 span.end，行尾用
  `display_of_real(0, Before)` 取到 span.start；当整行没有真实字符时二者
  指向同一个 real offset，却选择了 span 的两侧。
- 覆盖：`32-virtual-line-bounds.scm`。

### P1-3 LSP diagnostics 的过期判断用了 display `version`

- 位置：`crates/zako-lsp-host/src/session.rs:572-575`。
  这里用 `version < buffer.version` 丢弃过期 diagnostics。
- 行为：`didOpen` / `didChange` 发送的是 `source_version`
  （`extension.rs:345`），而 provider 增删 span 只 bump display `version`。
  只要刷新过一次 hint/折叠，`buffer.version > source_version`，服务器随后
  带正确 source 版本的 diagnostics 会被误判为过期并丢弃。
- 影响：虚拟内容一刷新，诊断可能整批消失；语言层看起来“时好时坏”。
- 建议方向（不在本轮修）：和 `workspace_edit` 一样比较 `source_version`。
- 覆盖：`session.rs::diagnostics_survive_a_display_only_version_bump`。

### P1-4 空 `Replace` 的 source 映射不可往返

- 位置：`crates/zako-core/src/virtuals.rs:459-555`
  （`source_of_display` / `display_of_source_biased`）。
- 行为：display `a`、source `abc`（空 `Replace` 在 display gap 1 隐藏 `bc`）：
  `display_of_source(3)` → display 1；`source_of_display(1)` → source 1
  （hidden 起点）。`display_of_source_biased` 对 `Replace` 根本不看 bias，
  空 span 的 start/end 又是同一个 display gap。
- 后果（`virtual_content_bugs.rs::source_insertion_after_a_pure_fold_stays_after_the_hidden_text`）：
  - LSP 在“纯折叠末尾”（source 3、插入 `X`）落点被映射到 display 1；
    `apply_edits` 把它当作 Real 插入，source 变成 **`aXbc`**，
    正确应是 `abcX`（插入到 hidden 之后）。
  - `virtualize-region` 从空折叠边界开始的 selection 会把 source start
    取到 hidden 之前，进一步放大 P0-2。
- 这不是单纯 clamp 误差：它改变 source 的插入顺序。
- 覆盖：`virtual_content_bugs.rs::source_insertion_after_a_pure_fold_stays_after_the_hidden_text`。

## 4. P2：命令语义与 LSP 接入

### P2-1 相邻 span 之后的 Real 搜索失效

- 位置：`crates/zako-lisp/src/native/search.rs:351-361`（`map_real_match`）。
- 行为：`ABCDab` 上把 `AB`、`CD` 做成两个相邻 `Replace`，real 文本是 `ab`。
  从 0 搜索 `ab` 返回 `#f`；`search-all` / query-replace 同样找不到。
- 根因：match 起点恰好是第一个 span 的 real gap，`display_of_real(..., After)`
  只跳到第一个 span 的 end（两个相邻 span 的中间），随后
  `spans.overlapping(start,end)` 把第二个 span 当成“跨过虚拟内容”而拒绝。
- 覆盖：`33-virtual-search-adjacent.scm`。

### P2-2 作者命令忽略当前 region

- 位置：`lisp/core/virtual-commands.scm:16-35`。所有作者命令用
  `%virtual-span-at (point)`（半开区间）加点前一位的 fallback 选 span，
  不读 `%point-region`。
- 后果：
  - 相邻 span A/B 的共享边界上，region 是 A 时执行 `delete-virtual-region`
    会删 B（`34`：display `abAY` 而不是 `abXB`）；
  - 空 `Replace`（纯折叠）永远不被 `%virtual-span-at` 命中，所以
    `delete` / `realize` / `toggle` 对当前 region 就是该 span 的情况也
    全部 no-op（`35`）；
  - `next-virtual-region` 在空折叠上也会反复停在原地（`current` 检测不到）。
- 覆盖：`34-virtual-author-region.scm`、`35-virtual-empty-fold.scm`、
  `39-virtual-empty-fold-nav.scm`。

### P2-3 LSP foldingRange 用 display 行数裁剪 source 行号

- 位置：`crates/zako-lsp-host/src/native.rs:428-439`。
- 行为：`line_count` 取 `buffer.rope().len_lines()`（display），
  LSP 的 `startLine` / `endLine` 是 source 行号。折叠/隐藏行后 display 行数
  变少，合法 fold（尤其是折叠区域之后的行）会被 `start_line >= line_count`
  过滤掉，或 `endLine` 被错误 clamp。
- 影响：刷新 LSP foldingRange 时折叠列表可能收不到后面的行。
- 覆盖：`37-virtual-lsp-fold-lines.scm`（fake server 返回 source 第 5-6 行，
  折叠两行后 display 只有 5 行）。

### P2-4 `apply_edits` 覆盖 `Insert` span 后留下空壳 span

- 位置：`crates/zako-core/src/buffer.rs:1013-1027`；删除走
  `delete()` / `delete_segments`，只收缩 span，不删除标注。
- 行为（`virtual_content_bugs.rs::lsp_edit_covering_an_insert_span_removes_the_span`）：
  `abXYcd` 上有一个 `Insert` span `[2,4)`；
  LSP source range 覆盖它并写入 `Q`，期望 span 随文本一起消失，实际留下
  `Insert [1,1)` 空壳；`%virtual-count` 仍为 1，`source_text` 正确。
- 影响：空壳会挡住相邻的 provider span 插入（见 P2-5），并且必须等 provider
  自己按 id 回收；`next-virtual-region` 也会跳到不可见的它。
- undo 本身可以恢复（空壳在 undo 时会被重新填回文本），但 edit 后的中间态
  不一致。

### P2-5 空 span 的“相邻”校验与文档冲突

- 位置：`crates/zako-core/src/virtuals.rs:612-621`（`ranges_conflict`）。
  两个非空 span 相邻允许；只要有一侧为空，贴边就被判重叠。
- 后果：
  - `%virtual-insert` 在一个纯折叠的 display gap 上插入会报 Overlap；
  - 它同时是 P0-2 的触发器：`add_replace_span` 先平移空 span，再被这条规则
    拒绝，造成失败路径改状态。
- 文档 §3“span 不重叠、不嵌套；相邻允许”没有给空 span 例外。
- 覆盖：`40-virtual-provider-adjacent-empty.scm`、
  `virtual_content_bugs.rs::an_empty_span_allows_a_neighbour_starting_at_its_gap`。

### P2-6 空 source range + 空 text 的 `Replace`

- `%virtual-replace b p p ""` 会成功创建一个不可见、零宽、零 hidden 的
  `Replace` span。它不显示、不进 source，但会参与 overlap 检查，挡住相邻
  插入，并且让上面的空 span 问题更容易扩散。
- 文档只说明 `Replace` 可以“只隐藏、不显示占位符（纯折叠）”，没有定义这种
  “既没隐藏也没显示”的 span 是否合法。
- 覆盖：`virtual_content_bugs.rs::a_replace_that_hides_and_shows_nothing_is_rejected`。

## 5. 已确认守住的点

- 随机原语 fuzz（约 10 万次操作）没有破坏：span 有序不越界、span 文本等于
  display slice、`Real` 点不严格落入 span、Virtual region 存在且可进入。
- provider 移除 span 后，引用它的 undo 组会整组失败并回到 undo 栈，不会半执行。
- raw 删除跨 `Insert` span 时，只要 undo 边界正确，undo 能恢复 span 文本。
- 保存/折叠：`Replace` 保存写 hidden、`fold-toggle` 折叠/展开、read-only
  通过 `%insert-region!` 拒绝编辑都符合文档。
- LSP hover/definition 的 display→source 换算在 `native.rs:41-43` 是正确的
  （point 在虚拟文本内时报 “point is not in real text”）。
- `display_range_of_source` 对完全落在 `Replace` hidden 内/跨越 hidden 的
  source 编辑会拒绝，未发现半改。

## 6. 复现清单

```powershell
# 27-41 已迁入 collab，随 collab 套件跑
cargo test -p zako --test headless collab_scheme_tests_pass -- --nocapture

# 单条
target\debug\zako.exe --load lisp/tests/collab/harness.scm `
  --load lisp/tests/collab/30-virtual-replace-atomic.scm

# Rust 回归用例
cargo test -p zako-core --test virtual_content_bugs
cargo test -p zako-lsp-host --lib diagnostics_survive
```

| 用例 | 断言 |
|---|---|
| `27-virtual-insert-boundary.scm` | `C-c v i` 后输入必须只改 display |
| `28-virtual-retype.scm` | span 内连续输入必须留在 span |
| `29-virtual-indent.scm` | TAB 在虚拟 `Replace` 内不得改 display/source |
| `30-virtual-replace-atomic.scm` | `%virtual-replace` 失败不得改状态 |
| `31-virtual-author-atomic.scm` | `virtualize-region` 失败不得改 source |
| `32-virtual-line-bounds.scm` | 整行虚拟时 Real 行边界不得反转 |
| `33-virtual-search-adjacent.scm` | 相邻 span 后的 Real 文本可搜索 |
| `34-virtual-author-region.scm` | 共享边界时作者命令作用于当前 region |
| `35-virtual-empty-fold.scm` | 空折叠可被作者命令删除 |
| `36-virtual-tree-coordinates.scm` | tree 导航按 display 位置换算 |
| `37-virtual-lsp-fold-lines.scm` | LSP folding 用 source 行数裁剪 |
| `38-virtual-indent-source.scm` | 缩进虚拟 `Replace` 不写 source |
| `39-virtual-empty-fold-nav.scm` | `next-virtual-region` 越过空折叠 |
| `40-virtual-provider-adjacent-empty.scm` | provider 可在空折叠 gap 插入相邻 span |
| `41-virtual-readonly-boundary.scm` | 只读 span 边界不得写 source |
| `failed_replace_between_empty_spans_is_atomic` | `add_replace_span` 失败原子性 |
| `failed_replace_does_not_lose_an_absorbed_insert_span` | 失败时被吸收的 hint 必须恢复 |
| `real_line_bounds_stay_ordered_when_the_line_is_all_virtual` | Real 行边界有序 |
| `source_insertion_after_a_pure_fold_stays_after_the_hidden_text` | 空折叠末尾 source 插入顺序 |
| `lsp_edit_covering_an_insert_span_removes_the_span` | `apply_edits` 清理被覆盖 span |
| `an_empty_span_allows_a_neighbour_starting_at_its_gap` | 空 span 与相邻 span |
| `a_replace_that_hides_and_shows_nothing_is_rejected` | 空-空 `Replace` 应拒绝 |
| `diagnostics_survive_a_display_only_version_bump` | diagnostics 按 `source_version` 判新旧 |

## 7. 文档/实现差异

- `docs/virtual-content.md` §10.2 说交互命令应改用
  `%insert-region!` / `%delete-region!`，但 `buffer.scm` 的 `insert` 和
  `scm.scm` 的缩进/注释仍走 raw 原语，这是 P0-1/P0-3 的直接原因。
- §10.4 提到 `virtuals.scm` 应提供 `virtual-refresh!` 一类辅助；当前没有该
  函数，provider 需要自己保存 id 列表。
- §12 的测试矩阵里“LSP hint 刷新不产生 didChange / 诊断映射 / workspace edit
  跨 replace / tree-sitter 高亮拆段 / TUI PTY 进入 hint”仍没有对应用例。
  本轮补的是失败路径的命令级用例、`virtual_content_bugs.rs` 和
  folding/diagnostics 的已知故障测试；上述通过路径仍需后续补测。
