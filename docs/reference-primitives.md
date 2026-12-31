# 原生原语参考

本文件按域列出 zako 随核心发布的内置原生原语（`crates/zako-lisp/src/native/`）以及 `LspExtension` 注册的 LSP 扩展原语（`crates/zako-lsp-host/src/native.rs`），供查签名、返回值和边界行为。`%` 开头的是低层机制原语；用户可见命令和策略由 `lisp/core/*.scm` 包装（包括 `lisp/core/lsp.scm` 对 LSP 原语的包装），本文不重复 Scheme 层手册。

## 约定

- **ID 是整数**：buffer、window、overlay、marker、virtual span、face、task 的 ID 都是 Scheme 整数。buffer/window ID 来自内部槽表；`%buffer-find` 找不到共享 buffer 时返回 `0`（`0` 不是合法 buffer ID），`%split-window` 因窗口过小拒绝拆分时也返回 `0`。对不存在、不可见或类型不匹配的 ID，原语抛 Scheme 错误（消息如 `no such buffer: 7`），而不是返回 `#f`。
- **可见性**：凡以 buffer ID 为参数并调用 `visible_buffer_id` 的原语，都按当前 viewer（正在执行 client eval 的 client，否则为会话/无 viewer）校验可见性；不可见的私有 context buffer 与不存在的 buffer 一样按“没有这个 buffer”处理。LSP 扩展原语的 buffer 参数也按当前 viewer 校验，并额外要求该 buffer 是共享 buffer；私有 context 对它们同样报 `no such buffer`。`%buffer-list`、`%buffer-find` 和 `%find-file` 只操作共享命名空间；共享 window/frame 永不显示私有 context buffer；`%current-buffer` 在 client eval 中返回该 eval 的 context buffer，否则返回选中 window 的 buffer。任务同样按发起时的 viewer 过滤可见性。
- **坐标**：除非名称或说明明确写 `source` 或 `col`，位置都是 **display 空间的 char 索引**（display rope 的字符下标，包含虚拟文本）。`source` 位置是 source 投影（display 去掉 `Insert` span、把 `Replace` 替身换回隐藏原文）的 char 索引；`%buffer-display-col`、`%window-rect` 和 `#frame` 的 cell 坐标是显示格列，`%buffer-char-col` 是行内 grapheme 列。行号从 `0` 开始；`%frame-row`、`%frame-face` 的行列参数和 `%frame-cursor` 的返回值是 **1 起始**屏幕坐标（`%window-rect` 是 0 起始屏幕格）。区间向量通常为半开 `#(start end)`。
- **错误与返回值**：Rust 侧的 `CoreError` 和参数校验错误通过 `SteelErr` 抛出为 Scheme 错误；消息主要是英文。`void` 表示无意义的 `#<void>` 返回值。只读查询在“没有匹配/没有 profile/没找到”时按各条目说明返回 `#()`、`#f`、`-1` 或 `0`，不抛错。
- **机制原语**：内置原生原语只做数据和状态的单步变更，不自动运行 hook、不写 echo 区、不触发 redisplay，也不自动插入 undo 边界（undo 合并规则见下）。`%next-event` 和 `%redisplay` 是边界操作：前者是唯一阻塞等待输入事件的位置，并在阻塞前提交状态（含轮询扩展）；后者显式轮询扩展并发布当前帧。LSP 扩展中带查询的原语会向语言服务器发同步请求，可能阻塞到该会话的请求超时；`%lsp-request` 和 `%task-spawn-lsp` 则把请求放到后台任务。扩展的文档同步与诊断刷新发生在事件边界的 `poll` 中。
- **编辑模式、undo 与 modified**：`writable` 允许 source 和 virtual 编辑；`read-only` 拒绝 source 修改但允许 virtual 修改；`locked` 两者都拒绝。source 修改要求对应可写模式，会置 `modified`、递增 `version` 和 `source_version`、记录 undo（除非另有说明）；只改 virtual 区域的操作记录以 span 为目标的 undo、递增 `version`，但**不置 `modified`、不更改 `source_version`**。provider 增删 span 绕过 undo、`modified` 和 `source_version`。`%buffer-set-text!` 是整段重载：要求 source 可写，重置 point/mark/markers/overlays/spans/undo，保持 `modified` 为 `#f`。`%set-buffer-modified!` 直接改标志，不进 undo。
- **region**：region 表示为 `#f`（`Real`）或整数 virtual span ID。只有存在且 `enterable` 的 span 可作为 virtual region；`editable` 蕴含 `enterable`，`(editable #t, enterable #f)` 会报错。`%set-buffer-point!` 这类绝对跳转把 region 设为 `Real` 并把落在 span 内的点吸附到最近边界；需要显式选 region 时用 region 相关原语和显式 region 参数。

## Buffer 与标记/overlay

### 生命周期与元数据

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%current-buffer) => buffer-id` | 存在活动 client eval 上下文时返回其 context buffer；否则返回选中 window 的 buffer。 |
| `(%focus-buffer id) => void` | 可见性校验。有活动 client eval 时切换该 eval 的当前 buffer（可为该 client 的私有 buffer）；否则让选中 window 显示该 buffer 并重置视图。不触发 redisplay。 |
| `(%session-focus-buffer! id) => void` | 始终作用于会话选中 window：buffer 必须共享且对 viewer 可见；切换 buffer 并重置视图。不改变活动 eval 的 context buffer。私有 buffer 报 `a shared window can only show a shared buffer`。 |
| `(%buffer-list) => vector` | 共享 buffer ID 的向量（按内部顺序）；不包含任何 client 的私有 context buffer。 |
| `(%buffer-create name) => buffer-id` | 创建共享空 buffer；若名字与共享 buffer 冲突，自动改为 `name<2>`、`name<3>` 等；不自动聚焦。 |
| `(%buffer-find name) => buffer-id 或 0` | 按精确名字在共享命名空间查找；找不到返回 `0`。私有 context 不参与查找。 |
| `(%buffer-kill id) => void` | 可见性校验；拒绝杀死任何 client 的 eval context buffer。共享 buffer 被杀死后，显示它的 window 回退到其他共享 buffer 或新建 `*scratch*`。 |
| `(%buffer-name id) => string` | 当前 buffer 名。 |
| `(%set-buffer-name! id name) => void` | 重命名；与其他共享 buffer 重名时使用同样的 `<n>` 后缀规则；不改文件路径。 |
| `(%buffer-file-name id) => string` | 关联文件路径字符串；没有关联文件时返回 `""`。 |
| `(%set-buffer-file-name! id path) => void` | 设置关联文件；`path` 为 `""` 时清除。清空 `disk` 磁盘指纹（不检查磁盘、不修改名字或 `modified`）。 |
| `(%buffer-mode-name id) => string` | 返回 buffer 的 `mode_name` 字段（初始为 `"fundamental-mode"`）。 |
| `(%set-mode-name! id name) => void` | 直接设置 buffer 的 `mode_name` 字符串；不校验名字、不发 hook、不触发 redisplay。 |
| `(%set-buffer-language! id language) => void` | 设置 buffer 的 language profile ID；`""` 表示清除。同时清掉缓存的 `highlight` 与 `diagnostics`。不校验 profile 是否存在（解析时按显式 ID 或路径推断）。 |
| `(%buffer-modified? id) => bool` | 返回 `modified` 标志。 |
| `(%buffer-version id) => integer` | 返回 buffer 的 display 版本号；source 编辑、virtual 变更与保存都会递增。 |
| `(%set-buffer-modified! id flag) => void` | 直接设置 `modified`；不改 `version`、不记 undo。 |
| `(%buffer-read-only? id) => bool` | source 是否不可写；`read-only` 和 `locked` 模式都返回 `#t`。 |
| `(%buffer-edit-mode id) => string` | 返回 `"writable"`、`"read-only"` 或 `"locked"`。 |
| `(%set-buffer-edit-mode! id mode) => void` | 设置编辑模式；`mode` 必须是上述三个字符串之一，否则报错。不校验当前是否有编辑。 |
| `(%set-buffer-read-only! id flag) => void` | `#t` 等价于设为 `read-only`，`#f` 等价于设为 `writable`（也会解除 `locked`）。 |

### 文本、point、mark 与行/列

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%buffer-text id) => string` | 返回完整 display 文本（包含虚拟文本）。 |
| `(%buffer-length id) => integer` | display 文本的 char 数。 |
| `(%buffer-substring id start end) => string` | display 文本的 `[start, end)` 切片；`start > end` 或 `end > length` 报 `bad substring range`。 |
| `(%buffer-set-text! id text) => void` | 整段重载 display 文本：要求 source 可写；把 point 重置为 `(0, Real)`，清除 mark/markers/overlays/spans/undo，`modified` 置 `#f`，递增 `version` 与 `source_version`；保留 file/eol/encoding/mode 等元数据。 |
| `(%buffer-point id) => char-index` | 当前 point（display char 位置）。 |
| `(%set-buffer-point! id pos) => char-index` | 把 pos clamp 到 buffer 末尾，吸附到 span 外并设为 `Real` region；若选中 window 正显示该 buffer，同步垂直滚动使 point 可见。返回规范化后的 point。 |
| `(%buffer-mark id) => char-index 或 -1` | mark 的当前位置（随编辑移动）；没有 mark 返回 `-1`。 |
| `(%set-buffer-mark! id pos) => char-index` | 在最接近的合法位置设置 mark（必要时创建内部 marker，插入时保持在文本之前）；记录当前 point 的 region 为 mark region。返回 clamp 后的位置。 |
| `(%clear-buffer-mark! id) => void` | 移除 mark 并把 mark region 重置为 `Real`。 |
| `(%buffer-region id) => #(start end) 或 #()` | 有 mark 时返回 mark 与 point 之间的排序后范围；没有 mark 返回 `#()`。 |
| `(%buffer-line-count id) => integer` | display 文本的行数（按换行符切分，末尾换行会产生一个空行）。 |
| `(%buffer-line-text id line) => string` | 第 `line` 行文本（不含行尾换行）；`line` 超过最后一行时 clamp 到末行。 |
| `(%buffer-line-bounds id line) => #(start end)` | 第 `line` 行在 display 中的 char 范围（不含行尾换行）；`line` 同样 clamp 到末行。 |
| `(%buffer-char-line id pos) => integer` | pos 所在行号（0 起始，clamp 到 buffer 末尾；空 buffer 返回 0）。 |
| `(%buffer-char-col id pos) => integer` | pos 在当前行内的 grapheme 列（0 起始，clamp）。 |
| `(%buffer-display-col id pos) => integer` | pos 的显示格列（0 起始）；按当前 `tab-width` 展开 tab，宽字符占 2 格。 |
| `(%buffer-prev-boundary id pos) => char-index` | pos 之前最近的 grapheme cluster 边界（clamp）。 |
| `(%buffer-next-boundary id pos) => char-index` | pos 之后最近的 grapheme cluster 边界（clamp）。 |

### 编辑、移动与 undo

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%buffer-insert! id pos text) => char-index` | 在 display 位置 pos 插入文本，返回插入后的位置（`pos + char 数`；空文本返回 pos 且无修改）。pos 严格落在 span 内时按该 span 的 region 处理：只读 span 报错，可编辑 span 写入 virtual；否则写入 source 并在 span 边界取 `Real`。point 在插入位置或其右侧时右移。记 undo；source 插入置 `modified`，virtual 插入不置。 |
| `(%buffer-delete! id start end) => string` | 按 display 区间删除并返回被删文本拼接。区间可跨真实文本与 virtual span：触及 source 的部分要求 source 可写，触及 virtual 的部分要求非 locked。`start > end` 或越界报 `BadRange`；空区间返回 `""`。记 undo，point/marker/overlay/span 随删除调整。 |
| `(%buffer-apply-edits! id edits) => #t` | 批量应用 display 坐标编辑。`edits` 是列表/向量，每项为 `#(start end replacement)`（半开区间，`replacement` 为字符串，start 不得大于 end）；所有编辑先整体校验（参数、越界、重叠、不得触碰/跨入/插入到 virtual span 内部），任一失败则不修改 buffer。要求 source 可写（read-only/locked 报错）；同位置插入保持原有顺序；整批作为一个 undo group 逆序应用，递增 version/source_version 并置 modified。 |
| `(%buffer-insert-file! id path) => char-index` | 要求 source 可写；读入 `path`（按编码层解码）并插入 point 处，返回插入后的 point。文件 IO/编码错误抛出；插入走普通编辑路径，记 undo 并置 `modified`。 |
| `(%buffer-delete-backward! id) => bool` | 删除当前 region 内 point 前的一个 grapheme cluster；成功返回 `#t`，在 region 边界无物可删返回 `#f`。只读/locked/只读 virtual 会报错。 |
| `(%buffer-delete-forward! id) => bool` | 删除当前 region 内 point 的一个 grapheme cluster；返回值与约束同上。 |
| `(%buffer-move-graphemes! id delta) => char-index` | 在当前 region 内按 grapheme 移动 point（Real 把虚拟内容当不存在并跳过，Virtual 不越出 span）；`delta` clamp 到 ±1,000,000；保留 region。返回新 point。 |
| `(%buffer-move-vertical! id delta) => char-index` | 在当前 region 内上下移动 `delta` 个视觉行，尽量保持显示列，使用当前 `tab-width`；保留 region。返回新 point。 |
| `(%buffer-move-word! id direction) => char-index` | 按符号方向（负数向后，其他向前）在当前 region 内移动一个词；词是字母数字/下划线连续段。保留 region，返回新 point。 |
| `(%buffer-move-graphemes-display! id delta) => char-index` | 在 display 文本上跨 region 移动 grapheme；目标在可进入 span 内则进入该 span，在不可进入 span 内则按方向跳出，边界按方向选择 region，否则 `Real`。返回新 point。 |
| `(%buffer-move-vertical-display! id delta) => char-index` | 在 display 文本上跨 region 做垂直移动（同 `tab-width` 规则），目标 region 选择规则同上。 |
| `(%buffer-move-word-display! id direction) => char-index` | 在 display 文本上跨 region 做词移动，目标 region 选择规则同上。 |
| `(%buffer-beginning-of-line! id) => char-index` | 在当前 region 的行首停下（region-local，保留 region）。返回新 point。 |
| `(%buffer-end-of-line! id) => char-index` | 在当前 region 的行尾停下（保留 region）。返回新 point。 |
| `(%buffer-undo! id) => bool` | 撤销最近一组编辑；返回是否有组被撤销。恢复该组的 point/region；触及 source 的组要求 source 可写并保持 `modified` 为真；仅 virtual 的组要求非 locked。 |
| `(%buffer-redo! id) => bool` | 重做最近撤销的组；返回值与可写性约束同上。 |
| `(%undo-boundary! id) => void` | 关闭当前 undo 组；之后的下一次编辑开启新组（同一组内连续同目标的插入会被合并）。 |

### 保存与磁盘状态

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%buffer-save! id) => integer` | 写回关联文件：没有关联文件报 IO 错误；磁盘指纹与记录不符报 `file changed on disk`；`modified` 为 `#f` 且已有磁盘指纹时返回 `0` 且不重写文件；否则把 `source_text()` 按当前 eol/encoding 写出，更新磁盘指纹、清除 `modified`、递增 `version`，返回写入字节数。不额外检查编辑模式。 |
| `(%buffer-save-force! id) => integer` | 与 `%buffer-save!` 相同，但忽略磁盘已变化的检查；仍要求有关联文件并且 span 不重叠。 |
| `(%buffer-save-as! id path) => integer` | 把 `source_text()` 写到 `path`（不要求文件已存在、不检查 stale），成功后把该路径设为 buffer 文件、名字设为 basename 并按共享命名空间去重、更新磁盘指纹、清除 `modified`、递增 `version`，返回写入字节数。 |
| `(%buffer-stale? id) => bool` | 检查磁盘文件与记录的 metadata/内容指纹是否不同。没有文件或没有磁盘指纹返回 `#f`；文件缺失或改变返回 `#t`；其他 IO 错误抛出。 |
| `(%buffer-eol id) => string` | 返回 `"lf"`、`"crlf"` 或 `"cr"`。 |
| `(%set-buffer-eol! id value) => void` | 设置保存时使用的换行风格；接受 `lf`/`unix`、`crlf`/`dos`、`cr`/`mac` 及其字面换行形式（大小写不敏感）；未知值报错。不改 buffer 文本。 |
| `(%buffer-encoding id) => string` | 返回当前编码标签（如 `"UTF-8"`、`"GBK"`、`"UTF-16LE"`）；BOM 状态不在此字符串中。 |

### overlay 与 marker

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%overlay-add buffer start end face) => overlay-id` | 在 display 半开区间 `[start, end)` 添加 range overlay（`end` 不含在内），face 必须已定义；`start > end` 或 `end > length` 报 `overlay range out of bounds`。返回 overlay ID；overlay 随编辑调整位置，随后续 overlay 按插入顺序叠放。 |
| `(%overlay-remove buffer id) => bool` | 移除指定 overlay；存在返回 `#t`，否则 `#f`；id 超出 `u32` 报错。 |
| `(%overlay-clear buffer) => void` | 清除该 buffer 的全部 overlay。 |
| `(%buffer-add-marker! id pos after) => marker-id` | 在 clamp 后的 pos 处添加独立 marker；`after` 为 `#t` 时在同位置插入后右移，`#f` 时保持在插入文本之前。marker 随编辑/删除调整；返回 marker ID。不改变 mark。 |

## 虚拟内容与 region

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%virtual-insert buffer at text face editable enterable) => span-id` | provider 操作：在 display 位置 `at` 插入 `Insert` span，文本只存在于 display，不计入 source/save。`face` 为空串表示无 face，否则必须存在；`editable #t` 要求 `enterable #t`。`at` 越界或严格落在已有 span 内报错，空文本报错。要求非 locked。绕过 undo、`modified` 和 `source_version`，递增 `version`；返回 span ID。 |
| `(%virtual-replace buffer source-start source-end text face editable enterable) => span-id` | provider 操作：用 `text` 作为 display 替身覆盖 source 区间 `[source-start, source-end)`（source 坐标），隐藏原文保存在 span 中。会吸收区间内完整的 `Insert` span；部分重叠或与已有 `Replace` 重叠报错。face/access 约束同上。绕过 undo、`modified`、`source_version`，递增 `version`；返回 span ID。 |
| `(%virtual-remove buffer span-id) => #t` | provider 操作：移除 span；`Insert` 的 display 文本消失，`Replace` 恢复隐藏的 source 文本。要求非 locked；未知 span 报错。绕过 undo、`modified`、`source_version`，递增 `version`；成功返回 `#t`。 |
| `(%virtual-policy! buffer span-id editable enterable) => void` | 修改 span 访问策略；`editable #t` 要求 `enterable #t`；未知 span 报错。规范化当前 point 的 region 并递增 `version`；不置 `modified`、不进 undo。 |
| `(%virtual-text buffer span-id) => string` | 返回 span 当前覆盖的 display 文本；未知 span 报错。 |
| `(%virtual-range buffer span-id) => #(start end) 或 #()` | 返回 span 的 display char 范围；span 不存在返回 `#()`。已清空的 `Insert` 墓碑仍可按 id 查到空区间。 |
| `(%virtual-source-range buffer span-id) => #(start end)` | 返回 span 对应的 source char 范围：`Replace` 为隐藏原文范围，`Insert` 为插入点的零宽 source 范围；无法映射或未知 span 报错。 |
| `(%virtual-span-at buffer pos) => span-id 或 #f` | 返回 display 位置 pos 所属的可见 span（半开区间，边界归起始于该点的 span）；没有则 `#f`。 |
| `(%virtual-spans buffer) => vector` | 返回所有可见 span，每项为 `#(id start end enterable)`（display 范围，第 4 项为可进入布尔值）。空 `Insert` 墓碑不在列表中。 |
| `(%virtual-count buffer) => integer` | 可见 span 数量（不含墓碑）。 |
| `(%source-text buffer) => string` | source 投影：去掉所有 `Insert` 文本，把 `Replace` 替身替换回隐藏原文；保存和语言工具使用的就是这份文本。 |
| `(%source-line-range buffer line) => #(start end) 或 #()` | source 文本中第 `line` 行的 char 范围（不含行尾换行，行号从 0 开始）；越界返回 `#()`。 |
| `(%source-pos buffer display-pos) => source-pos 或 #f` | display 位置到 source 位置的映射；位置越界或严格位于 span 内时返回 `#f`。 |
| `(%display-pos buffer source-pos) => display-pos 或 #f` | source 位置到 display gap 的映射（边界按 `Before` 约定）；落在 `Replace` 隐藏文本内或越界返回 `#f`。 |
| `(%buffer-mark-region buffer) => #f 或 span-id` | 返回 mark 记录的 region（若对应 span 仍存在且可进入，否则退回 `Real` 即 `#f`）。 |
| `(%selection-region buffer) => #f 或 span-id` | 没有 mark 返回 `#f`；有 mark 但 mark region 与 point region 不一致时报 region mismatch；一致时返回该 region。 |
| `(%point-region buffer) => #f 或 span-id` | 当前 point 所属 region；`#f` 表示 `Real`。 |
| `(%set-point-region! buffer pos region) => char-index` | 把 point 放到指定 region 的 pos：缺失或不可进入的 span 退回 `Real`；位置越出 span 时 clamp 到 span 边界；越出 buffer 也 clamp。返回规范化后的 point。不测滚动。 |
| `(%toggle-point-region! buffer) => bool` | 在当前 display gap 的候选 region 间循环（`Real` 加上起始/结束于该点的可进入 span）；只有一个候选时返回 `#f`，否则切换并返回 `#t`。point 不变。 |
| `(%region-substring buffer start end region) => string` | 在指定 region 取 `[start, end)`：`Real` 取 real 文本（跳过所有 span），端点不得严格落在 span 内；`Virtual` 只能取可进入 span 内且落在 span 范围内的文本。范围/region 不匹配报错。 |
| `(%region-line-bounds buffer pos region) => #(start end)` | 返回 pos 在当前 region 内所在行的 display 范围（不含行尾换行）；region 未知、不可进入或 pos 不在其中时按相应错误报错。 |
| `(%region-end buffer region) => char-index` | region 的结束 display 位置：`Real` 为 buffer 末尾，`Virtual` 为 span 结束位置；未知 span 报错。 |
| `(%insert-region! buffer pos text region) => char-index` | 在指定 region 插入文本，返回插入后的 display 位置（空文本原样返回）。`Real` 要求 pos 不严格落在 span 内且 source 可写；`Virtual` 要求 span 可进入、可编辑且非 locked。记 undo；source 插入置 `modified`/递增 `source_version`，virtual 插入不置。 |
| `(%delete-region! buffer start end region) => string` | 在指定 region 删除并返回被删文本。`Real` 只删真实文本、跳过 span；若区间覆盖纯 fold 的零宽 gap，会连同 fold 及其隐藏原文一起删除（起点算覆盖，终点仅在到 buffer 末尾时算覆盖），并随 undo 恢复/重做。`Virtual` 只能删 span 内可编辑文本。空区间返回 `""`。 |
| `(%delete-region-exact! buffer start end region) => string` | 同 `%delete-region!`，但 `Real` 删除不吸收边界上的纯 fold；供已经自行规划完整 span 的调用方使用。 |

## 窗口

`window` 参数必须是当前选中 frame 中的有效窗口 ID（多数操作也会接受同一 frame 的任意 leaf、floating 或 minibuffer window；不存在报 `no such window`）。帧内窗口分三类：参与二分树布局的 tiled leaf、独立的 floating 窗口，以及固定在 frame 底部的 minibuffer window。minibuffer window 是真正的 window，显示内部 `*minibuffer*` buffer，不进 split tree、不参与 `assign_rects`，不能选中、删除或更换 buffer，必须用 `%set-minibuffer-height!` 调整高度；它不出现在 `%window-list`，也不计入 `%delete-window` 的 last-window 判断。`%window-list` 只按从左到右/从上到下返回 tiled leaf；floating 窗口不在树中，不参与 `assign_rects`，不能被选中，也不计入 `%delete-window` 的 last-window 判断，必须用 `%float-window-close!` 关闭。floating 窗口没有 mode-line，矩形只能覆盖 frame 内容区（不含底部 minibuffer window 占用的行），显示在 tiled 窗口之上、minibuffer window 之下；`%window-rect`、`%window-buffer`、`%window-start`/`%set-window-start!`、`%window-body-height`、`%window-width` 同时适用于三类窗口；`%set-window-modeline!` 对 floating 与 minibuffer 窗口无效（二者固定无 mode-line）。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%selected-window) => window-id` | 当前选中窗口的 ID。 |
| `(%window-list) => vector` | 当前选中 frame 的所有 leaf 窗口 ID 向量。 |
| `(%window-buffer window) => buffer-id` | 窗口正在显示的 buffer ID。 |
| `(%set-window-buffer! window buffer) => void` | 让窗口显示 buffer；buffer 必须对当前 viewer 可见且为共享 buffer（私有 context 报错）；重置该窗口的 start/hscroll；minibuffer 窗口报 `the minibuffer window cannot change buffers`。 |
| `(%window-modeline window) => string` | 窗口 mode-line 文本。 |
| `(%set-window-modeline! window text) => void` | 直接设置窗口 mode-line 文本；不触发重绘或格式化。 |
| `(%window-start window) => char-index` | 把窗口起始 marker 物化到当前编辑位置并返回该 display char 位置。 |
| `(%set-window-start! window start) => void` | 设置窗口起始位置（clamp 到 buffer 末尾），用 marker 跟踪之后在该位置之前的编辑。 |
| `(%window-rect window) => #(x y w h)` | 窗口在 frame 中的 0 起始屏幕矩形（tiled 窗口包含 mode-line 行并占据减去 minibuffer 高度后的内容区；floating 窗口即显式矩形；minibuffer 窗口固定贴底、高度可配）。 |
| `(%window-body-height window) => integer` | 文本区行数（窗口高度减去启用的 mode-line 行）。 |
| `(%window-width window) => integer` | 窗口宽度（格列）。 |
| `(%window-visible-range window) => #(start end)` | 窗口当前可见的按行对齐 display 范围，包含最后一行末尾换行；高度为 0 时返回空的 `(start, start)`。 |
| `(%split-window window side-by-side) => window-id 或 0` | 拆分窗口并选中新窗口，新窗口继承 buffer、起始位置和 hscroll，布局按 50% 比例；`side-by-side` 为 `#t` 左右分，`#f` 上下分。窗口放不下两行文本时返回 `0` 而不抛错；源窗口不存在报错。 |
| `(%delete-window window) => void` | 删除 tiled 窗口并重排布局；最后一个 tiled 窗口报 `cannot delete the last window`（即使有 floating/minibuffer 窗口）。删掉选中窗口时改选剩余的第一个 leaf；floating 窗口用 `%float-window-close!`；minibuffer 窗口报 `the minibuffer window cannot be deleted`。 |
| `(%other-window) => window-id` | 循环选择下一个 leaf 窗口并返回其 ID。 |
| `(%select-window! window) => void` | 选中当前 frame 中的 tiled 窗口；floating 窗口报 `floating windows cannot be selected`，minibuffer 窗口报 `the minibuffer window cannot be selected`，焦点不会被抢占。 |
| `(%window-recenter! window) => void` | 把 buffer point 所在行放到窗口垂直中央（文本区 0 行时无操作）。 |
| `(%scroll-window! window direction) => bool` | 按 `direction` 符号滚动约一屏（保留 2 行重叠，最小 1 行）；返回是否真的滚动了（只有一行或没有文本行时返回 `#f`）。point 只在新视图不再包含它时移到新起始行，并保留原 grapheme 列（clamp 到行尾）。 |
| `(%float-window-open! buffer x y width height z) => window-id` | 新建 floating 窗口显示共享 buffer（私有 context 报错）；矩形为 0 起始屏幕格，必须非空且完全落在 frame 内容区，否则报 `floating window rectangle ...`；`z` 为 `u16`（大的层在上）。新窗口无 mode-line，不进入 split tree，不可被选中。 |
| `(%float-window-move! window x y width height) => void` | 移动/缩放 floating 窗口；目标必须是 floating 窗口（否则报 `window is not floating`），矩形约束同 open；z 不变。 |
| `(%float-window-close! window) => void` | 关闭 floating 窗口；目标必须是 floating 窗口。不重排 tiled 布局，不改变选中窗口。 |
| `(%float-window-z window) => integer 或 #f` | floating 窗口的 z 值；tiled 或 minibuffer 窗口返回 `#f`。 |
| `(%minibuffer-window) => window-id` | 当前 frame 底部 minibuffer window 的 ID。 |
| `(%minibuffer-buffer) => buffer-id` | minibuffer window 显示的内部 buffer ID（名字 `*minibuffer*`，不出现在 `buffer-list`/`find-buffer`，可用 `%overlay-add` 等按 ID 操作）。 |
| `(%minibuffer-height) => integer` | minibuffer window 当前占用的行数（默认 1，受 frame 高度限制；配置值在 frame 变高后恢复）。 |
| `(%set-minibuffer-height! height) => void` | 设置 minibuffer window 高度（整数，必须在 `1..=frame 高度`，否则报 `minibuffer height out of range`）；立即 relayout，使 tiled 区域收缩并把 floating 矩形 clamp 到新的内容区。不触发 redisplay。 |
| `(%minibuffer-content) => string` | 读取 minibuffer buffer 的全文。 |
| `(%set-minibuffer-content! text) => void` | 用 `text` 重写 minibuffer buffer，point 移到末尾并清空 overlay；非空时激活 minibuffer window，空串时清除激活状态。不触发 redisplay。 |
| `(%set-minibuffer-active! active) => void` | 显式设置 minibuffer window 的激活标志；用于空 prompt/空输入仍要保持激活的场景。不触发 redisplay。 |

## 显示、face 与 frame

`FrameDisplay` 由 tiled 窗口、floating 层与 minibuffer window 组成：paint 与快照都先画 tiled 窗口，再按 z 升序画不透明的 floating 层（裁剪到 frame 内容区），然后画不透明的 minibuffer window（提示行在其最上一行，下方各行留给候选），最后把 echo/notice 画在 minibuffer window 最上一行；floating 矩形被 clamp 在 minibuffer window 之上，minibuffer 矩形与各层裁剪由渲染层保证。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%define-face name fg bg bold italic underline dim) => face-id` | 定义或重定义 face 并返回其 ID；同名重定义保持原 ID。颜色为 `#RRGGBB`、颜色名或空/`default`/`none`（表示不设置）；支持 black/red/green/yellow/blue/magenta/cyan/gray/dark-gray/light-*/white，非法颜色报错。内置 ID 0–7 依次为 default、mode-line、mode-line-inactive、minibuffer、minibuffer-prompt、echo、echo-error、region。 |
| `(%face-id name) => face-id` | 按名字查 face ID；未知 face 报错。 |
| `(%set-diagnostic-face! severity face-id) => void` | 设置 severity（只接受 1–3）到 face 的显示映射；face-id 必须能放进 `u16` 且已存在于 face 表，否则报错。 |
| `(%set-display-option! name value) => void` | 设置显示选项：`"tab-width"`（整数，非负，0 会被钳为 1）、`"truncate-lines"`（整数，非零为 #t，负值报错）、`"insert-spaces"`（整数，非零为 #t，负值报错，默认 #t，供 LSP formatting 的 `insertSpaces` 使用）；未知名字报错。 |
| `(%resize-frame! width height) => void` | 设置 canonical frame 尺寸（0–1024 的整数，否则报 `frame width/height out of range`），重排 tiled 窗口、同步选中窗口起始位置，并把 floating 矩形 clamp 进减去 minibuffer window 高度后的内容区（宽高先减到内容区内，再裁 x/y 使右/下边不越界；变大时保留已 clamp 的矩形）；minibuffer 高度按新 frame 高度 clamp。`assign_rects` 只写 tiled leaf，不会覆盖 floating 与 minibuffer 矩形。 |
| `(%frame-size) => #(width height)` | 当前 editor frame 尺寸。 |
| `(%frame-cursor) => #(col row) 或 #f` | 当前视图光标位置，1 起始 `(col, row)`；minibuffer 激活时跟随 point 所在提示行（支持换行后的多行提示）；不可见时返回 `#f`。 |
| `(%frame-text) => string` | 从当前模型构建视图并把所有屏幕行用 `\n` 连接成纯文本；不传播/提交版本。 |
| `(%frame-snapshot) => string` | 生成供测试/观测使用的稳定文本快照（`# zako frame snapshot v1` 格式，含尺寸、光标、window 行、每个 floating 层的 `float <n> x:y WxH z <z> "buffer"` 行、`minibuffer x:y WxH "buffer"` 行、合成后的行文本与 face run）；从当前模型构建，不提交版本。 |
| `(%frame-row row) => string` | 当前视图第 `row` 行的纯文本（1 起始，小于 1 按第 1 行处理）；按 tiled → floating（按 z 升序，不透明）→ minibuffer window → echo/notice 的顺序合成，不存在的行返回 `""`。 |
| `(%frame-face row col) => string` | 当前视图 1 起始屏幕格 `(row, col)` 的 face 名；按同一层序取最上层 face（minibuffer window 与其上的 echo 最后覆盖，minibuffer 内未铺 overlay 的格返回 `default`，不存在 Rust 侧 minibuffer face 回退）；没有则返回 `""`。 |
| `(%set-minibuffer! active prompt input) => void` | 兼容路径：`active` 为 `#t` 时把 `prompt + input` 写入 minibuffer buffer（`minibuffer` face 铺全文、`minibuffer-prompt` face 铺 prompt 前缀）并激活窗口；为 `#f` 时清空 buffer 并取消激活。不触发 redisplay。 |
| `(%minibuffer-state) => #(prompt input) 或 #f` | 读取当前 minibuffer 状态；未激活返回 `#f`。`prompt` 是 `minibuffer-prompt` overlay 覆盖的文本（可在提示行计数前缀之后，也可位于多行提示换行后的任意一行，不要求从 0 或首行开始）；`input` 是 prompt 之后到 `minibuffer` face overlay 末尾的文本（没有该 overlay 时到第一行行尾），后续候选行不计入。多行换行提示（Scheme 在提示行内插入的 `\n`）读取时去掉换行符，返回完整 prompt 与完整 input。 |
| `(%set-echo! message error) => void` | 设置 echo 区文本与错误标志；`message` 为空串时清除 echo。不触发 redisplay。 |
| `(%redisplay) => void` | 边界操作：轮询所有扩展的 `poll`，执行 finalize（保证 point 可见、刷新高亮），构建并发布当前帧，递增 `committed_version`。 |

## 事件、异步与 client eval

`%next-event` 是唯一阻塞点。它先轮询扩展并 `commit` 当前状态，再检查退出、已排队的异步事件和 client mailbox；阻塞等待时以 100ms 为周期检查退出。异步事件（包括任务完成和 client eval 请求）优先于下一次普通输入返回。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%next-event) => vector` | 阻塞边界操作。返回事件向量：`#("key" key-name "press"/"repeat"/"release")`、`#("resize" width height)`、`#("paste" text)`、`#("focus" "in"/"out")`、`#("mouse" x y kind)`（`kind` 为 down/up/drag/scroll-up/scroll-down/scroll-left/scroll-right/move，坐标是后端 0 起始终端格）、`#("quit")`、`#("async" topic payload)`。退出请求会把下一次返回归一成 `#("quit")`；任务完成与进程输出/退出事件返回时临时把任务可见 viewer 设为发起者，由随后的 `%end-async-event!` 清除。 |
| `(%post-async topic payload) => void` | 向事件流投递一个不带任务 owner 的异步事件；下次 `%next-event` 优先返回它。可从任意线程调用，返回 void。 |
| `(%end-async-event! ) => void` | 清除异步任务完成事件设置的临时 task viewer。加载后全局绑定被置为 `#<void>`，仅由 `lisp/core` 闭包使用。 |
| `(%async-scope-enter! ) => void` | 非 TUI 作用域计数加一（>0 时 TUI-only 模式下的 `%quit!` 会被拒绝，用于异步处理和加载期间）。加载后全局绑定被置为 `#<void>`。 |
| `(%async-scope-leave! ) => void` | 非 TUI 作用域计数减一（饱和到 0）。加载后全局绑定被置为 `#<void>`。 |
| `(%client-eval-begin! token) => string 或 #f` | client eval 生命周期原语（`token` 为十进制字符串）。清空 load path 栈；要求当前没有活动 eval 上下文（否则报 `eval context already active`）；按 token 取出待处理 eval（没有则报 `no such eval event`）；若请求没有 client 或 client 已 detach，回复错误并返回 `#f`；成功则压入 eval 上下文并返回待求值 source 字符串。加载后全局绑定被置为 `#<void>`。 |
| `(%client-eval-end! token) => void` | 结束当前活动 eval：token 必须与栈顶一致（否则报 mismatch）；弹出上下文、清空 load path，并把已通知但未开始的 pending eval 事件重新投递。加载后全局绑定被置为 `#<void>`。 |
| `(%client-eval-result! token text) => void` | 向 token 对应的 client eval 回复文本结果；没有活动上下文或 token 不匹配报错；已回复过则幂等返回。加载后全局绑定被置为 `#<void>`。 |
| `(%client-eval-failed! token text) => void` | 向 token 对应的 client eval 回复错误结果；错误/幂等规则同上。加载后全局绑定被置为 `#<void>`。 |

## 文件与路径

相对路径在这些原语中通常按 **会话 cwd**（`Runtime.cwd`）拼接，不读取进程 cwd，也不做 `~` 展开；`%find-file` 与 `%expand-file-name` 用简单的 cwd join，不做 `..` 规范化；`%normalize-path` 与 `%path-join` 在按会话 cwd 解析时做词法规范化（去掉 `.`/`..`，不解析符号链接），而 `%file-stat`、`%delete-path`、`%rename-path`、`%copy-path` 只把相对路径按会话 cwd 解析，保留 `.`/`..` 交给文件系统处理。`%workspace-root` 与 LSP 会话根共用 `zako_platform::workspace_root`，供项目工具和扩展查询。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%find-file path) => buffer-id` | 把相对路径按会话 cwd 拼接；复用正在访问同一路径的共享 buffer，否则打开已存在文件（编码/大小/IO 错误抛出）或创建新的空共享 buffer 指向该路径；在选中 window 中显示它并重置视图。不运行 mode hook，不自动重绘。 |
| `(%load-path-enter! path) => string` | 解析并压入 load path：绝对路径原样；相对路径相对当前 load path 栈顶的父目录，否则相对当前 eval client 的 cwd，再否则会话 cwd。返回解析后的完整路径字符串。加载后全局绑定被置为 `#<void>`，仅由 `load` 包装使用。 |
| `(%load-path-leave! ) => void` | 弹出 load path 栈顶（空栈无操作）。加载后全局绑定被置为 `#<void>`。 |
| `(%expand-file-name path) => string` | 绝对路径返回原字符串；相对路径拼接会话 cwd。不做规范化或 `~` 展开。 |
| `(%getcwd) => string` | 会话 cwd 字符串。 |
| `(%workspace-root) => string` | 工作区根：会话 cwd 或其最近的包含 `.git`（文件或目录均可）的祖先；没有这样的祖先时返回会话 cwd。与 LSP 的 workspace root 是同一实现。 |
| `(%file-exists? path) => bool` | 路径存在（跟随符号链接）返回 `#t`；不抛错。 |
| `(%read-file path) => string` | 以 UTF-8 读取整个文件为字符串；IO 或无效 UTF-8 报 `io: ...`。不进行编码探测，也不做路径展开。 |
| `(%file-directory? path) => bool` | 路径是目录返回 `#t`；不抛错。 |
| `(%ensure-file-depth path) => #t` | 检查文件可读且为普通文件，并递归检查其中 `require`/`load` 引用的文件，拒绝超过 1024 层的嵌套；失败时报带路径的错误；成功返回 `#t`。 |
| `(%read-port-datum port) => datum 或 eof` | 从 Steel 输入端口读取一个 Scheme datum（不求值，处理字符串/注释/前缀/块注释）；到 EOF 返回 eof 对象。端口类型错误、会阻塞、嵌套超过 1024 或语法错误报错。 |
| `(%read-port-syntax-object port) => syntax-object 或 eof` | 同 `%read-port-datum`，但返回保留语法信息的 syntax object。 |
| `(%make-directory path) => #t` | 递归创建目录（已存在也成功）；IO 错误抛出；返回 `#t`。 |
| `(%read-directory path) => vector` | 列出目录项名称并排序；目录名追加 `/`；`path` 为空或相对时按会话 cwd 解析。读目录错误抛出。 |
| `(%basename path) => string` | 路径最后一段（`file_name`）；没有则返回 `""`。不访问文件系统、不解析相对路径。 |
| `(%dirname path) => string` | 路径父目录（`parent`）；没有则返回 `""`。不访问文件系统。 |
| `(%normalize-path path) => string` | 把相对路径按会话 cwd 变为绝对路径，并词法移除 `.`/`..` 分量；不访问文件系统、不解析符号链接。 |
| `(%path-join base child) => string` | 把 `base` 按会话 cwd 解析后与 `child` 拼接（`child` 为绝对路径时替换 `base`），再按 `%normalize-path` 规范化并返回字符串。 |
| `(%file-stat path) => vector` | 按会话 cwd 解析路径；路径不存在返回 `#()`；否则返回 `#(is-directory is-symlink size mtime mode)`。`is-directory`/`size`/`mode` 跟随符号链接，断链时回退到链接自身元数据；`mtime` 是 UTC `"YYYY-MM-DD HH:MM"` 字符串；`mode` 是 10 字符权限串（Unix 取真实位，其他平台按只读/可写近似）。其他 IO 错误抛出。 |
| `(%delete-path path recursive) => void` | 按会话 cwd 解析路径并删除：符号链接只删除链接本身；目录在 `recursive` 为真时递归删除，否则只删除空目录；普通文件直接删除。路径不存在或 IO 错误抛出。 |
| `(%rename-path from to) => void` | 按会话 cwd 解析两个路径并调用文件系统重命名；目标存在时的覆盖行为取决于平台（Unix 可覆盖文件），需要防覆盖时由 Scheme 调用方预检。IO 错误抛出。 |
| `(%copy-path from to) => void` | 按会话 cwd 解析路径；复制普通文件或递归复制目录（跟随符号链接），不检测符号链接环，遇到环会递归到系统路径长度上限后报 IO 错误并在磁盘留下部分结果。拒绝把目录复制进它自身或子目录；目标父目录不存在时由文件系统报错。IO 错误抛出。 |

## 语法与 sexp

这些原语通过 buffer 当前 language profile 的 tree-sitter 解析 source 投影得到语法树。输入位置为 display 坐标时会先映射到 source（落在虚拟文本内报 `position is not in real text`，越过 buffer 末尾报 `position is out of range`）。没有 profile 或没有可解析树时，按各条目的空值/默认值返回，不报错。`%source-*` 系原语直接使用 source 坐标。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%parse-partial-sexp buffer to) => vector` | 返回 `to` 处的语法状态向量：`#(depth open in-string in-comment arg-index first-arg head head-is-list unterminated-comment)`。`open`/`first-arg` 是 display 位置或 `-1`；`arg-index` 是最内层列表 head 之后已完成的 datum 数；`head` 是开括号后紧邻的符号（无则 `""`）；`head-is-list` 表示 head 是列表/向量/字符串；`unterminated-comment` 表示位于未闭合块注释内。无 profile 返回默认值（`0 -1 #f #f 0 -1 "" #f #f`）。 |
| `(%scan-sexps buffer from count) => char-index 或 -1` | 从 display 位置 `from` 移动 `count` 个 Scheme datum/form（负数向后）：向前返回最后一个 form 末尾的 display 位置，向后返回前一个 datum 起点的 display 位置；无法移动返回 `-1`。 |
| `(%source-scan-sexps buffer from count) => source-pos 或 -1` | 同 `%scan-sexps`，但 `from` 与返回值都是 source char 位置；`from` 超出 `source_len` 报 `position is out of range`。 |
| `(%source-form-start buffer from) => source-pos 或 -1` | 在 source 文本中返回 `from` 处或其后的下一个 form 起点（跳过空白和注释）；没有则 `-1`；`from` 越界报错。 |
| `(%source-incomplete buffer start end) => bool` | 检查 source 切片 `[start, end)` 是否以未完成的 form、字符串或块注释结尾（或解析报错）；范围非法报 `range is out of bounds`。无 profile 返回 `#f`。 |
| `(%matching-paren buffer position) => char-index 或 -1` | position 位于开分隔符 `(`、`[`、`#(` 时返回匹配闭分隔符的 display 位置；位于闭分隔符时返回开分隔符位置；在字符串/注释内或其他位置返回 `-1`。 |
| `(%defun-bounds buffer position) => #(start end) 或 #()` | 返回 display 位置 position 所在或之后的第一个顶层 form 的 display 范围；在最后一个 form 之后返回最后一个 form；没有 form/无 profile 返回 `#()`。 |
| `(%defun-source-bounds buffer position) => #(start end) 或 #()` | 选择哪个顶层 form 与 `%defun-bounds` 相同（输入仍是 display 位置），但返回 source char 范围；没有则 `#()`。 |
| `(%buffer-sexp-before buffer position) => vector` | 返回 position 之前（或所在 leaf 内）紧邻的 datum（忽略尾部空白和注释）；找到时为 `#(#t text start-display)`（`text` 为 source 切片，`start` 为 display 起点），否则 `#(#f)`。 |
| `(%check-parens buffer) => #(ok pos)` | 检查分隔符配对；平衡时返回 `#(#t -1)`，否则返回 `#(#f pos)`，`pos` 是第一个不平衡分隔符的 display 位置。字符串和注释内的分隔符不计入（末尾未闭合字符串/注释按平衡处理）。无 profile 返回 `#(#t -1)`。 |

## 搜索

搜索是 **region 局部**的：使用 buffer 当前 point 的 region。`Real` 搜索只在 real 文本中找（忽略虚拟文本），跳过跨越 span 的匹配并把结果映射回 display；`Virtual(id)` 只在可进入 span 的文本内找，返回的仍是 display 区间。`query` 为空时直接找不到；regexp 使用 Rust `regex` 语法（不支持反向引用/lookaround），非法正则报 `Invalid regexp: ...`。`case_sensitive` 为 `#f` 时忽略大小写。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%buffer-search-forward buffer start query case-sensitive) => vector` | 从 display 位置 `start` 起向前查找第一个字面量匹配，返回 `#(start end)` display 范围或 `#()`。起点在 span 内（Real）返回 `#()`；零宽匹配可命中。 |
| `(%buffer-search-backward buffer start query case-sensitive) => vector` | 在 display 位置 `start` 之前向后查找字面量匹配（非重叠匹配中取最后一个，跳过恰好落在起点的零宽匹配），返回 `#(start end)` 或 `#()`。 |
| `(%buffer-search-regexp-forward buffer start query case-sensitive) => vector` | 同 `%buffer-search-forward`，但 `query` 按正则解释。 |
| `(%buffer-search-regexp-backward buffer start query case-sensitive) => vector` | 同 `%buffer-search-backward`，但 `query` 按正则解释。 |
| `(%buffer-search-all buffer start end query case-sensitive limit) => vector` | 在 display 区间 `[start, end)` 内收集字面量匹配，最多 `limit` 个（负 limit 报错，0 返回空向量），返回 `#(start end)` 的向量。匹配不重叠，跳过零宽匹配但仍计入 `limit`；匹配可以跨越 `end`。Real 下端点落在 span 内时分别收拢到 span 后/前；Virtual 下偏移按 span 范围 clamp。 |
| `(%buffer-search-regexp-all buffer start end query case-sensitive limit) => vector` | 同 `%buffer-search-all`，但 `query` 按正则解释。 |
| `(%buffer-regexp-groups buffer start end query case-sensitive) => vector` | 要求当前 region 文本在 `[start, end)` 上恰好有一个正则匹配，返回捕获组字符串向量（第 0 项为整个匹配，未匹配的可选组为 `""`）；不匹配返回 `#()`。范围非法报 `BadRange`；Real 端点须映射到 real 文本且不得严格在 span 内，Virtual 要求 span 可进入且范围在 span 内，否则报 region mismatch/span 错误；非法正则报错。 |

## 语法树

语法树原语基于 buffer 当前 language profile 的 tree-sitter 树，只操作 named node，与具体语法无关。输入位置是 display 坐标（落在虚拟文本内报 `position is not in real text`，越界报 `position is out of range`）；没有 profile 时返回 `#()`、`""` 或原位置，不报错。返回范围都转换回 display 坐标。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%tree-indent-context buffer position) => vector` | 返回缩进上下文 `#(open-column first-arg-column head completed-after-head head-is-branch in-multiline-token)`；两列是 source 文本的显示列（无则为 `-1`），`head` 为首个子节点文本，`completed-after-head` 是已结束的 head 之后子节点数，`head-is-branch` 表示 head 自身有子节点，`in-multiline-token` 表示 point 位于跨行 token 内部。无 profile 返回 `#()`。 |
| `(%tree-node-range buffer position) => #(start end) 或 #()` | 返回包含 position 的最小 named node 的 display 范围；无节点/无 profile 返回 `#()`。 |
| `(%tree-node-parent buffer position) => #(start end) 或 #()` | 返回包含 position 的最小 named node 的父节点 display 范围；父节点是 root 时返回整个 buffer 的 display 范围；无父节点/无 profile 返回 `#()`。 |
| `(%tree-node-kind buffer position) => string` | 返回最小 named node 的 grammar 节点类型；没有则返回 `""`。 |
| `(%tree-forward-node buffer position) => char-index` | 向前越过下一个 named node：在节点起点时返回整个节点末尾，在节点内部时返回其后第一个 named 子节点末尾或节点末尾；到达文档末尾或无 profile 时返回原 position。 |
| `(%tree-backward-node buffer position) => char-index` | 向后移动到前一个 named node 的起点（恰好位于某节点末尾时优先取该节点起点）；到达文档开头或无 profile 时返回原 position。 |

## 语言、诊断与查询

语言 profile 是 Scheme 提供的策略数据：文件类型、grammar、命名 query、capture→face 映射和语言服务器描述。Rust 侧只校验、保存和执行通用查询；坐标在 source 与 display 之间转换。所有语言查询在 buffer 没有 profile 时返回空向量；查询/解析错误会记录到 `%language-health`（key 形如 `language:consumer`，如 `scheme:highlights`）并通常同时抛出。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%register-language id lsp-language-id grammar file-types queries capture-faces servers) => #t` | 注册或替换语言 profile。`grammar` 为 `"scheme"`（内置）或动态库路径（相对会话 cwd；可在路径后用竖线附加导出符号名）；`file-types` 为字符串列表/向量（带点扩展名或精确文件名/裸后缀）；`queries` 为 `(name . source)` 对列表/向量，`source` 以 `.scm` 结尾时按会话 cwd 读取文件，否则视为内联 query 文本（支持 `; inherits:`/`; extends` 指令，在注册时解析）；`capture-faces` 为 `(capture . face-name)` 对列表/向量；`servers` 为按位置排列的向量 `#(name command args language-id auto-start timeout-ms settings-json initialization-options-json)`（至少 name/command；超出部分可省略；JSON 字符串非法会报错；`auto-start` 非布尔值按 `#t`）。校验失败保留旧 profile；成功时清空所有 buffer 的 highlight 缓存与语言层解析缓存，返回 `#t`。 |
| `(%register-language-alias alias language) => #t` | 记录别名到语言名/ID 的映射，供按名字解析 profile 使用；目标语言可以稍后注册。总是返回 `#t`。 |
| `(%query-run buffer name source start end) => vector` | 运行 tree-sitter query。`source` 为空时使用 profile 的命名 query `name`，否则把 `source` 作为该 query 的临时覆盖文本；`start`/`end` 为 display 位置，仅当 `start >= 0` 且 `end > start` 时作为 source 范围限制（否则扫描全文），端点须落在 real 文本。返回匹配向量，每项 `#(pattern-index captures metadata)`；captures 每项 `#(capture-name kind start end)`（`start`/`end` 为 display 范围），metadata 每项 `#(key value)`（无值为 void）。命名 query 不存在、query 编译/执行错误、位置非法都会报错（执行错误也会记录到 health）。 |
| `(%injections buffer) => vector` | 运行 profile 的 `injections` query，返回 `#(language start end)` 的向量（display 范围）；没有该 query/profile 返回空。 |
| `(%folds buffer) => vector` | 运行 `folds` query，返回 `#(start-line end-line kind)` 的向量，行号为 source 文本的 0 起始行，单行范围被跳过，结果按起始行排序去重；`kind` 来自 capture 类型或 `fold.` 后缀。 |
| `(%textobjects buffer position) => vector` | 运行 `textobjects` query。`position` 为负值时返回全部对象，否则按 display 位置映射到 source（须在 real 文本）并只返回 source 范围包含该点的对象（两端包含）。每项为 `#(object inner start end kind)`，范围转回 display。 |
| `(%textobject-at buffer position object inner) => #(start end) 或 #()` | 在包含 display 位置 position 的对象中找指定 `object` 与 `inner` 标记的最小范围；`inner` 为 `#t` 却找不到 inner 时回退到 outer；找不返回 `#()`。position 必须位于 real 文本。 |
| `(%symbols buffer) => vector` | 运行 `symbols` query，返回 `#(name kind start end selection-start selection-end)` 的向量（display 范围；没有 name capture 时 selection 两项为 `-1`）。 |
| `(%symbol-at buffer position) => #(name kind start end) 或 #()` | 在包含 display 位置 position 的 symbol 中选 source 范围最小者，返回其 `#(name kind start end)`（display 范围）；没有返回 `#()`；position 必须位于 real 文本。 |
| `(%syntax-errors buffer) => vector` | 把 tree-sitter 的 ERROR/MISSING 节点转成 `#(start end severity message source)` 的向量；范围为 display 坐标，severity 为 `1`，source 为 `"tree-sitter"`。没有 profile 返回空。 |
| `(%buffer-diagnostics buffer) => vector` | 返回挂在 buffer 上的 diagnostics 行 `#(start end severity message source code)` 的向量；范围为 display 坐标，空 source/code 为 `""`；按 start、severity、source、message、end 排序。落在 Replace 隐藏文本内的位置按 `display_of_source_clamped` 映射到替身起点。要求共享可见 buffer。 |
| `(%buffer-diagnostics-count buffer) => integer` | 返回挂在 buffer 上的 diagnostics 数量（由 LSP 等写入；`%set-buffer-language!` 会清空；tree-sitter 语法错误不存入该列表）。 |
| `(%language-health) => vector` | 返回按 key 排序的 `#(key message)` 错误列表（language:consumer → message），包含解析、查询、注入和高亮 consumer 的错误。 |
| `(%language-profiles) => vector` | 返回所有已注册 profile 的 ID 字符串向量（含内置 `scheme`，同 ID 注册会替换原位）。 |
| `(%language-id buffer) => string 或 void` | 返回 buffer 的 profile ID：优先显式设置的 language（若存在），否则按关联文件路径推断；都没有时返回 void。 |
| `(%language-for-path path) => string 或 void` | 按已注册 profile 的文件类型匹配路径字符串，返回 profile ID 或 void；不访问文件系统。 |

## 任务

任务是后台线程的句柄，Scheme 只持有整数 ID。任务记录发起时的 viewer（当前 eval client，否则异步事件上下文）；不同 viewer 看不到彼此的任务，也不能 await/take-result/cancel。完成时（若未被取消）向事件流投递 `zako-task/done` 异步事件，payload 为任务 ID 字符串。任务表在长度达到 64 时会先清理已结束的任务。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%task-spawn-sleep ms) => task-id` | 启动后台线程睡眠 `ms` 毫秒（非负整数，否则报错），任务 kind 为 `"sleep"`，完成后结果为 Done；返回任务 ID。 |
| `(%task-await id) => vector` | 等待目标任务完成，不读取输入队列；用户中断（C-g）会取消任务并报 `Interrupted by user`。完成后移除任务并返回结果向量 `#(kind status ...)`：`Done` → `#(kind "ok")`；`Text` → `#(kind "ok" text)`；`Rows` → `#(kind "ok" rows)`（`rows` 是每行字符串/整数/布尔单元格组成的向量）；`Definition(None)` → `#(kind "none")`；`Definition(Some target)` 会打开/复用 `target.path` 的共享 buffer 并返回 `#(kind "ok" buffer-id start end)`；`Process` → `#(kind "ok" exit-code stdout stderr)`；`Error` → `#(kind "error" message)`；`Cancelled` → `#(kind "cancelled")`。不存在、非本 viewer 或已消费的任务报 `no such task`。 |
| `(%task-take-result id) => vector 或 #()` | 非阻塞取结果：任务已结束则取走并移除，返回与 `%task-await` 相同的结果向量；仍在运行返回 `#()`；不存在/非本 viewer/已被取走报 `no such task`。 |
| `(%task-cancel id) => void` | 取消任务：运行中则结果为 `cancelled`（不再投递完成事件）；对已结束或已取消任务再次取消是幂等的，保留已有结果。任务不存在/非本 viewer 报 `no such task`。 |
| `(%task-list) => vector` | 返回当前 viewer 的任务列表，按 ID 排序；每项 `#(id kind status)`，status 为 `"running"`、`"done"` 或 `"cancelled"`。 |

## 进程

进程句柄和任务一样是整数 ID，记录发起时的 viewer（当前 eval client，否则异步事件上下文）；不同 viewer 看不到、不能写入、终止或列出彼此的进程，未知/非本 viewer 的 ID 报 `no such process: <id>`。启动不经过 shell；`command` 不能为空，`args` 是字符串（或 symbol）列表/向量，`cwd` 为空时用会话 cwd、相对路径按会话 cwd 解析且必须是目录，`env` 是 `(name . value)` 对组成的列表/向量（空名字报错），在继承的进程环境上覆盖这些变量。启动失败报 `cannot start process <command>: ...`。

`%process-start` 的子进程带 piped stdin/stdout/stderr，stdout/stderr 以 UTF-8（非法字节替换为 U+FFFD）分块投递异步事件 `zako-process/stdout` 与 `zako-process/stderr`，payload 为 `"<id>\t<text>"`（只按第一个 tab 分隔）；读到 EOF 并回收子进程后投递 `zako-process/exit`，payload 为 `"<id>\t<exit-code>"`（没有数值退出码时为 `-1`）。这些事件带发起 viewer 的可见范围。每个流最多投递 1 MiB 输出（1,048,576 字节），超出部分继续读取排空但丢弃。子进程在 Unix 放在自己的进程组，在 Windows 用 `taskkill /T` 终止进程树；会话退出时所有仍存活的进程会被终止。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%process-start command args cwd env) => process-id` | 异步启动子进程并返回 process ID；stdin/stdout/stderr 均为管道。成功后输出与退出通过上面三个异步事件投递。 |
| `(%process-write id text) => void` | 把 `text` 写入进程 stdin 并 flush；进程已退出或 stdin 已关闭时报 `process stdin is closed`，写入失败报 `process write failed: ...`（并关闭 stdin）。 |
| `(%process-kill id) => void` | 终止进程树；对已退出的进程是幂等的空操作，对已存活的子进程调用进程树终止；失败报 `cannot kill process: ...`。等待线程稍后回收并投递 `zako-process/exit`。 |
| `(%process-list) => vector` | 返回当前 viewer 的进程列表，按 ID 排序；每项 `#(id command status exit-code)`，status 为 `"running"` 或 `"exited"`，exit-code 在运行中或没有数值退出码时为 `-1`。进程表在达到 64 项时会在启动新进程前清理最早的已退出项。 |
| `(%task-spawn-process command args cwd env) => task-id` | 以 stdin 为 null 异步启动有限输出命令，任务 kind 为 `"process"`；后台线程读取并保留 stdout/stderr 各最多 1 MiB（超出部分排空丢弃，非法 UTF-8 替换），进程结束后任务结果为 `#("process" "ok" exit-code stdout stderr)`。启动失败立即报错；取消任务（或 `%task-await` 被 C-g 中断）会终止进程树。 |

## 系统与工具

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%current-time-ms) => integer` | 当前 Unix epoch 毫秒数（系统时钟早于 epoch 时为 0）。 |
| `(%now-ms) => integer` | 自当前 runtime 启动以来经过的毫秒数（单调计时）。 |
| `(%version) => string` | zako 协议版本字符串。 |
| `(%getenv name) => string` | 读取环境变量；未设置或值不是 UTF-8 时返回 `""`。 |
| `(%doc-dir) => string` | 返回内置文档目录（路径分隔符统一为 `/`）；尚未设置 core/doc 目录时报 `documentation is not available`。 |
| `(%extension-status name) => string 或 #f` | 查找名为 `name` 的 `Extension`，返回其 `status()`（若有），找不到或没有状态返回 `#f`。 |
| `(%quit!) => void` | 请求退出会话。若启用了 TUI-only 限制且当前处于 CLI viewer 或非 TUI 作用域（`>0`），报 `quit is TUI-only`；否则设置退出标志并返回 void。 |
| `(%quit?) => bool` | 是否已请求退出。 |
| `(%ensure-eval-depth source) => #t` | 检查 Scheme 源码的分隔符嵌套不超过 1024，并检查其中可解析的 `require`/`load` 文件；失败抛带细节的错误，成功返回 `#t`。 |
| `(%ensure-value-depth value) => #t` | 检查 Scheme 值的嵌套深度不超过 1024 且节点数不超过 1,000,000；失败报错，成功返回 `#t`。 |
| `(%read-datum source) => datum` | 解析恰好一个 Scheme datum（不求值，返回数据值）；先做 eval/value 深度检查。语法错误报 `invalid datum: ...`；datum 数量不是 1 时报 `expected one datum, found ...`。 |
| `(%key-char key) => string` | 若 key 是单个字符，返回它；若是单个 grapheme cluster，返回其首个字符；否则返回 `""`。 |
| `(%kbd spec) => vector` | 解析空白分隔的 Emacs 风格按键描述（如 `C-x C-s`、`M-x`、`C-SPC`、`S-Left`）为规范键名向量；无效 token 被跳过。 |
| `(%value->string value) => string` | 把 Scheme 值格式化为字符串：字符串/符号返回原始文本，其他值做安全迭代格式化（支持 boxed/heap 值、map/set，检测 cycle/shared，深度超过 128 显示 `...`）；不会因循环引用或过深结构递归崩溃。 |
| `(%string-drop-last text) => string` | 删除字符串最后一个 grapheme cluster 后返回。 |
| `(%display-width text) => integer` | 返回文本的显示宽度（格列），tab 按 8 列展开，宽字符按终端宽度计算。 |
| `(%sleep-ms millis) => void` | 睡眠 `millis` 毫秒（非负整数，否则报错）；每 ≤10ms 检查退出/中断，收到退出请求或用户中断时报 `Interrupted by user`。睡眠期间不处理输入事件。 |

## LSP 扩展原语

LSP 原语由 `LspExtension::register`（`crates/zako-lsp-host/src/extension.rs`）调用 `crates/zako-lsp-host/src/native.rs`，在 core 加载前通过 `zako_lisp::native::prim` 注册；`LspExtension::load` 在 core 之后加载 `lisp/core/lsp.scm`，把这些原语包装成命令（`lsp-start`、`lsp-stop`、`lsp-status`、`lsp-capabilities`、`lsp-configuration`、`lsp-request`、`lsp-goto-definition`、`lsp-hover`、`lsp-completion`、`lsp-references`、`lsp-rename`、`lsp-format`、`lsp-format-range`、`lsp-show-diagnostics` 以及 LSP 优先的折叠/符号来源）。

- 带 `buffer` 参数的 `%lsp-*` 原语要求该 buffer 对当前 viewer 可见且是共享 buffer，否则报 `no such buffer`；私有 context buffer 对它们一律不可见。`%lsp-stop` 和 `%lsp-status` 不接受 buffer，作用于整个扩展状态。
- 除 `%lsp-start`、`%lsp-stop`、`%lsp-status` 外，每个 `%lsp-*` 原语都要求该 buffer 已绑定到活动的 LSP 会话，否则报 `no language server`。`%lsp-start` 建立绑定；`LspExtension::poll` 会在事件边界把同语言的其他共享 buffer 绑定到已有会话，并负责文档同步、写入诊断和处理 `workspace/applyEdit`。
- 自动启动：默认开启，顶层 Scheme box 变量 `*lsp-auto-start*` 控制总开关，`lsp.scm` 在 `after-init-hook`、`before-event-hook`、`after-change-major-mode-hook` 中把 `(unbox *lsp-auto-start*)` 同步给 `%lsp-set-auto-start!`。`LspExtension::poll` 会扫描共享、带文件且能解析出 profile 的 buffer，在后台线程为 `auto_start` 为真的 ServerSpec 启动会话；profile 的 `servers` 为空时使用兜底 `default` server。同一 `(server, root)` 只尝试一次，手动 `%lsp-start`/`%lsp-stop` 后不会自动重试或重启，失败在 echo 与 `%lsp-status` 中可见。
- 空转与诊断延迟：`%next-event` 每 100 ms 的空闲 tick 会轮询扩展，扩展报告可见模型变化时提交新帧，因此空闲时也能收到并显示 LSP 通知。`didOpen`/`didSave`/`didClose` 立即发送；`didChange` 在最后一次编辑后等待 250 ms 静默窗口再发送，并把同一 URI 的连续更新合并为最新版本。
- client capabilities：`initialize` 声明 hover/documentSymbol/references/foldingRange、declaration/definition/typeDefinition/implementation（`linkSupport`）、completion（不支持 snippet，documentation 为 plaintext/markdown）、signatureHelp、rename（`prepareSupport: true`）、documentFormatting/documentRangeFormatting、codeAction（literal quickfix/refactor/source 等 kind）、documentLink、semanticTokens（range/full，不含 delta）、inlayHint、workspace.workspaceEdit（`documentChanges: true`）、workspace.symbol、workspaceFolders 与 configuration；服务端返回的 capability 按 17 元能力向量缓存，并从 `renameProvider.prepareProvider` 单独记录 `prepareRename` 能力。
- 位置参数是 display char 索引，发请求前会按协商的 position encoding（`utf-8`、`utf-16` 或 `utf-32`，默认 `utf-16`）从 source 投影转换；带位置请求要求 buffer 有关联文件（否则 `buffer has no file`）且位置位于 real 文本（否则 `point is not in real text`）。返回的范围会通过 `display_of_source_clamped` 转回 display 坐标。同步请求可能阻塞到会话请求超时（`ServerSpec.timeout-ms`，默认 3000ms），请求错误和超时作为 Scheme 错误抛出。

| 签名 | 语义、返回值与约束 |
|---|---|
| `(%lsp-start buffer) => string` | 为 buffer 启动或复用语言服务器并返回状态字符串。要求 buffer 有关联文件（否则 `buffer has no file`），且能解析出 language profile（否则 `no language profile for this buffer`）。使用 profile 的 `servers`；若为空则使用 `"default"` fallback server（命令取 `ZAKO_LSP_COMMAND`，默认 `steel-language-server`；参数取 `ZAKO_LSP_ARGS` 按空白切分；languageId 取 profile 的 `lsp_language_id`）。工作区根由共享的 `%workspace-root` 逻辑给出（会话 cwd 向上最近的含 `.git` 祖先，否则 cwd）。按 `(server-name, root)` 复用已有会话或启动新会话（需完成 initialize 握手）；若同一 key 的后台自动启动仍在进行会先等待其结束，并记录该 key 为已尝试（之后 `%lsp-stop` 不会触发自动重启）。每个 server 独立尝试并汇总状态：全部成功且仅一个为 `"running"`，多个成功为 `"running: a, b"`，全部失败为 `"error: ..."`，部分成功为 `"running: ...; failed: ..."`。`started` 为空时以该状态字符串报错，否则返回该字符串；同时更新扩展状态。 |
| `(%lsp-stop) => string` | 停止所有 LSP 会话：对每个会话发送已打开文档的 `didClose`，清空会话与 buffer 绑定、清除上次退出信息并把状态置为 `"off"`；同时清空所有共享 buffer 上的 diagnostics（私有 context 不动），并使进行中的后台自动启动在完成后丢弃。已尝试的自动启动 key 保持记录，不会在后续 poll 中自动重启。返回 `"off"`。 |
| `(%lsp-status) => string` | 返回扩展状态文本。没有活动会话时返回上次退出消息（若有）或当前状态（初始为 `"off"`）；有活动会话时返回状态字符串，并在末尾以 `\n  ` 前缀附加每个会话最近的 server stderr 日志。不需要 buffer 参数。 |
| `(%lsp-set-auto-start! flag) => bool` | 设置是否启用自动启动 LSP 会话并返回设置后的值；`#f` 只阻止后续 poll 自动启动，不停止已运行的会话。不需要 buffer 参数。通常由 `lsp.scm` 根据 `*lsp-auto-start*` 同步调用。 |
| `(%lsp-hover buffer position) => string` | 要求共享可见 buffer、活动会话、关联文件，且 display 位置 position 位于 real 文本。同步发送 `textDocument/hover` 请求；把结果 `contents` 解析为文本（字符串；或对象的 `value`；或数组各项递归拼接并用换行连接），无法解析或没有内容时返回 `""`。忽略本地 hover capability 检查，由服务器响应；请求失败或超时抛错。 |
| `(%lsp-definition buffer position) => #(buffer-id start end) 或 #()` | 要求共享可见 buffer、活动会话、关联文件，且 position 位于 real 文本。同步发送 `textDocument/definition`；从响应的第一个 Location、Location[] 或 LocationLink[] 取得目标。目标 URI 必须解析为工作区根内已存在的普通文件，否则返回 `#()`。找到目标时，优先复用正在访问该文件的共享 buffer（并切换选中 window 显示它），否则打开并聚焦该文件；把目标 source 位置按协商编码转回并 clamp 到 display，返回目标 buffer 的 `#(buffer-id start end)`（display char 范围）。请求或打开文件出错抛错；没有结果返回 `#()`。 |
| `(%lsp-completion buffer position) => vector` | 要求共享可见 buffer、活动会话、关联文件、completion 能力且 position 位于 real 文本。同步发送 `textDocument/completion`；响应支持 CompletionItem[] 与 CompletionList（读取 `items`，无缓存因此每次请求都重新查询，不依赖 `isIncomplete` 缓存决策），`null` 返回空向量，其他形状报错。每项返回 `#(label kind detail documentation insert-text replace-start replace-end)`：kind 按 LSP CompletionItemKind 1–25 映射为 `text`/`method`/`function`/.../`typeParameter`（未知为 `item`）；documentation 取字符串或 MarkupContent 的 `value`；`insert-text` 取 textEdit.newText，否则 insertText，否则 label；替换范围优先取 textEdit 的 `range`（InsertReplaceEdit 依次接受 `replace`/`insert`），否则把 point 前的 alphanumeric/underscore 词前缀作为替换范围；缺失 label 的条目跳过。范围均为 display 坐标。 |
| `(%lsp-references buffer position) => vector` | 要求共享可见 buffer、活动会话、关联文件、references 能力且 position 位于 real 文本。同步发送 `textDocument/references`（`context.includeDeclaration: true`）；`null` 返回空向量，非数组报错；跳过不在工作区根内/不存在的目标与畸形 Location。返回 `#(path start end)` 向量：`path` 为规范化绝对路径，range 按协商编码转换并 clamp 到 display；已打开的共享 buffer 优先用其当前文本，未打开的文件只按编码读取磁盘计算坐标，不创建/聚焦 buffer。 |
| `(%lsp-prepare-rename buffer position) => #(start end placeholder) 或 #()` | 要求共享可见 buffer、活动会话、关联文件且 position 位于 real 文本。同步发送 `textDocument/prepareRename`；请求失败（服务器不支持/transport 错误）或返回 null/无范围（如 `defaultBehavior`）时降级返回 `#()`，不抛错；支持直接 Range 或 `{range, placeholder}`，placeholder 缺失为 `""`，范围转为 display 坐标。 |
| `(%lsp-rename buffer position new-name) => #(files edits)` | 要求共享可见 buffer、活动会话、关联文件、rename 能力且 position 位于 real 文本。同步发送 `textDocument/rename`（附带 `newName`）；null 返回 `#(0 0)`，否则把返回的 WorkspaceEdit 交给 `workspace_edit::apply_edit` 统一做工作区/版本/重叠/只读校验并应用（跨文件先整体规划后提交，与 `workspace/applyEdit` 共用单一路径）；返回实际触及文件数与编辑数。失败抛错且不部分修改 buffer。 |
| `(%lsp-format buffer) => vector` | 要求共享可见 buffer、活动会话、关联文件与 formatting 能力。同步发送 `textDocument/formatting`，options 取编辑器显示选项 `tabSize = tab-width`、`insertSpaces = insert-spaces`；响应 `null` 返回空向量，非数组或无效编辑报错。返回 display 坐标的归一化编辑行 `#(start end replacement)`，由 Scheme 经 `%buffer-apply-edits!` 原子应用（不直接修改 buffer）。 |
| `(%lsp-format-range buffer start end) => vector` | 同 `%lsp-format`，但要求 rangeFormatting 能力并发送 `textDocument/rangeFormatting`。start/end 是 display 位置且须位于 real 文本、start ≤ end（否则报错）；转为 source/LSP range 放进参数，返回 display 编辑行 `#(start end replacement)`。 |
| `(%lsp-capabilities buffer) => vector` | 要求共享可见 buffer 与活动会话。返回初始化时协商并缓存的 17 元向量 `#(encoding save hover definition document-symbols references folding-ranges completion rename formatting range-formatting code-actions signature-help inlay-hints semantic-tokens workspace-symbols document-links)`：`encoding` 为 `"utf-8"`、`"utf-16"` 或 `"utf-32"`，其余为布尔能力；前 7 项顺序保持不变；不向服务器发请求。 |
| `(%lsp-configuration buffer section) => string` | 要求共享可见 buffer 与活动会话。从该会话保存的 server settings（`ServerSpec.settings`）按 section 取值并以 JSON 字符串返回：空 section 返回全部 settings；否则先找顶层同名 key，再按点分路径查找，缺失返回 `null`。不向服务器发请求。 |
| `(%lsp-supports? buffer method) => bool` | 要求共享可见 buffer 与活动会话。按缓存 capabilities 判断是否支持 method：`textDocument/hover` 对应 hover；`textDocument/definition`、`textDocument/declaration`、`textDocument/typeDefinition`、`textDocument/implementation` 对应 definition；`textDocument/documentSymbol` 对应 document symbols；`textDocument/references` 对应 references；`textDocument/foldingRange` 对应 folding ranges；`textDocument/completion` 对应 completion；`textDocument/rename` 对应 rename；`textDocument/prepareRename` 对应 renameProvider 的 `prepareProvider`；`textDocument/formatting` 对应 formatting；`textDocument/rangeFormatting` 对应 range-formatting；`textDocument/codeAction` 对应 code-actions；`textDocument/signatureHelp` 对应 signature-help；`textDocument/inlayHint` 对应 inlay-hints；`textDocument/semanticTokens/full` 与 `textDocument/semanticTokens/range` 对应 semantic-tokens；`workspace/symbol` 对应 workspace-symbols；`textDocument/documentLink` 对应 document-links。未列出的 method 返回 `#t`，保留 `%lsp-request` 作为任意扩展 method 的逃生口。不向服务器发请求。 |
| `(%lsp-folds buffer) => vector` | 要求共享可见 buffer、活动会话和关联文件；若服务器未声明 foldingRange 能力则报 `server does not support textDocument/foldingRange`。同步请求 `textDocument/foldingRange`：响应为 `null` 返回空向量，非数组报 `textDocument/foldingRange result is not an array`；只保留有数值 `startLine`/`endLine`、`startLine < 源码行数` 且 `endLine > startLine` 的条目（`endLine` clamp 到末行，源码行数为 `source_text()` 换行数加 1），`kind` 取字符串字段，缺失为 `"region"`。返回 `#(start-line end-line kind)` 向量（0 起始 source 行号）。 |
| `(%lsp-symbols buffer) => vector` | 要求共享可见 buffer、活动会话和关联文件；若服务器未声明 documentSymbol 能力则报 `server does not support textDocument/documentSymbol`。同步请求 `textDocument/documentSymbol`：响应为 `null` 返回空向量，非数组报 `textDocument/documentSymbol result is not an array`；递归展开 `children`，跳过缺少字符串 `name` 或有效 `range`（也接受扁平 `location.range`）的条目，`selectionRange` 可选；LSP 数字 SymbolKind 1–26 映射为 `file`、`module`、…、`typeParameter`，未知/缺失映射为 `symbol`。各 range 经协商编码转换为 source 并 clamp 到 display，返回 `#(name kind start end selection-start selection-end depth parent)` 向量：`depth` 顶层为 `0`，每层嵌套加 `1`；`parent` 为展平后父行的 0 起始下标，顶层为 `-1`；无 `selectionRange` 时 selection 两项为 `-1`。 |
| `(%lsp-symbol-at buffer position) => #(name kind start end) 或 #()` | 要求共享可见 buffer、活动会话、关联文件及 documentSymbol 能力。同步请求 `textDocument/documentSymbol` 并按 `%lsp-symbols` 的规则解析符号（忽略 depth/parent 列）；把 position 直接作为 display char 位置与符号的 display 范围比较（两端包含 `start <= position <= end`），选范围最小者返回 `#(name kind start end)`；没有返回 `#()`。不要求 position 位于 real 文本。 |
| `(%lsp-request buffer method params-json) => task-id` | 要求共享可见 buffer 与活动会话。`params-json` 必须是合法 JSON 字符串（否则报 `invalid params JSON: ...`）；按 `%lsp-supports?` 的规则检查 method，若缓存能力不支持则报 `server does not support <method>`。创建当前 viewer 拥有的后台任务（kind 为 `lsp:<method>`）并返回 task ID；线程中同步发送请求，成功结果为 `TaskResult::Text(响应 JSON 字符串)`，失败或超时为 `TaskResult::Error(message)`，完成后投递 `zako-task/done`。可用 `%task-await` 或 `%task-take-result` 取得结果向量 `#(kind "ok" json-text)` 或 `#(kind "error" message)`。创建线程失败时取消任务并报 `cannot spawn LSP request`。 |
| `(%task-spawn-lsp kind buffer position) => task-id` | 要求共享可见 buffer 与活动会话；`kind` 为 `"hover"`、`"definition"`、`"completion"`、`"references"` 或 `"symbols"`，否则报 `unknown LSP task: <kind>`；要求关联文件，位置类 kind 还要求 position 位于 real 文本（`"symbols"` 忽略 position 并只用 buffer URI，不要求 real 文本）。创建当前 viewer 拥有的后台任务并返回 task ID：`"hover"` 请求 `textDocument/hover`，结果为文本（无内容为 `""`，即 `#("hover" "ok" text)`）；`"definition"` 请求 `textDocument/definition`，把第一个目标解析为工作区根内存在的文件，得到 `Definition(Some target)`（取结果时会打开并聚焦该文件，结果为 `#("definition" "ok" buffer-id start end)`；目标已在 buffer 中时 start/end 为其 display 坐标，否则为解码文件文本中的坐标），无目标或工作区外为 `Definition(None)`（`#("definition" "none")`）；`"completion"`/`"references"` 分别请求对应方法并按 `%lsp-completion`/`%lsp-references` 的规则解析；`"symbols"` 要求 documentSymbol 能力（否则报 `server does not support textDocument/documentSymbol`），请求 `textDocument/documentSymbol` 并按 `%lsp-symbols` 规则解析为 8 列 `Rows`（含 depth/parent）；`"completion"`/`"references"`/`"symbols"` 的结果为 `Rows`（`#(kind "ok" rows)`）；请求失败为 `TaskResult::Error`（`#(kind "error" message)`）。完成后投递 `zako-task/done`；创建线程失败时取消任务并报 `cannot spawn LSP task`。 |

## 注册原生原语

原语在 `crates/zako-lisp/src/native/` 中按模块实现，每个模块暴露 `pub fn register(engine: &mut Engine, rt: Arc<Runtime>)`。`crates/zako-lisp/src/native.rs` 的 `native::register` 依次调用这些模块：`buffer`、`virtuals`、`syntax`、`window`、`display`、`events`、`files`、`tree`、`language`、`system`、`search`、`process`、`tasks`；`engine::create_engine` 先调用 `native::register`，再调用每个 `Extension` 的 `register`。

需要 `Runtime` 的原语用 `native::register::prim` 注册：

```rust
prim(engine, &rt, "%name", |rt| {
    move |id: i64, pos: usize| -> Result<usize, SteelErr> {
        let buffer = visible_buffer_id(&rt, id)?;
        // 读取/修改 rt.editor、rt.lang 等
        Ok(pos)
    }
});
```

`prim` 内部为闭包克隆一份自己的 `Arc<Runtime>`（满足 Steel 的 `'static` 要求）并转调 `engine.register_fn`。不依赖运行时状态的纯函数或工具函数可以直接用 `engine.register_fn("%name", |...| ... )` 注册（`files.rs`、`system.rs` 中有例子）。返回 Rust 错误时通过 `err`、`io_err`、`core_err`、`missing_id` 转成 `SteelErr`，数值/字符串/布尔/向量用 `n`、`i`、`s`、`b`、`vector` 构造；校验 buffer 可见性用 `visible_buffer_id`。新增原语时应：选好所属模块（新模块需在 `native.rs` 声明并加入 `register` 调用）、把 Rust 错误和边界条件转成 Scheme 错误、在边界处完成 display/source 坐标转换，并保持原语只做单步机制操作而不触发 hook、echo 或 redisplay。

`lisp/core` 加载时会在核心模块加载完成后把 9 个生命周期原语的全局绑定改写为 `#<void>`（client eval 四个、异步收尾与作用域三个、load path 两个）；`lisp/core` 的闭包在加载时已经捕获了这些原语，因此它们只供核心内部使用。若需要扩展能力，实现 `zako_lisp::Extension`：

```rust
pub trait Extension: Send + Sync {
    fn name(&self) -> &'static str;
    fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>);
    fn load(&self, engine: &mut Engine, core_dir: &Path) -> Result<(), String>;
    fn poll(&self, editor: &mut Editor) -> bool;
    fn status(&self) -> Option<String>;
}
```

`register` 在 core 之前注册扩展自己的 native；`load` 在 core 之后加载扩展的 Scheme 层，失败只写入 echo 区；`poll` 只在 `%next-event`、`%next-event` 空闲 tick 和 `%redisplay` 的事件边界调用，返回真表示可见模型变化（空闲 tick 会提交新帧），不应在视图构建中执行 I/O；`status` 供 `%extension-status` 查询。当前随核心发布的扩展是 `LspExtension`：它在 `register` 中注册上一节列出的 LSP 原语，并在 `load` 中加载 `lisp/core/lsp.scm`。
