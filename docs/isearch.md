# isearch 设计：buffer 内增量搜索

状态：已实现（字面量 2026-12-10；regexp 同日扩展；可见范围内全匹配高亮同日补上）。

本文覆盖 **当前 buffer 内的字面量与 regexp 增量搜索**（`C-s` / `C-r`、
`C-M-s` / `C-M-r`）。`query-replace` 见 [`query-replace.md`](query-replace.md)；
项目级全局搜索、`occur`、多 buffer 搜索不在本轮范围。行为规范以本文为准；
[`design.md`](design.md) 的 M4 与偏离表已同步，实现取舍见
[`impl.md`](impl.md) §6.7。

## 1. 目标与不变量

- 按键可取消、可接受；搜索本身**从不修改 buffer**，也不产生 undo 记录。
- 只在 Scheme 里决定策略（方向、回绕、提示、smart-case、失败后的行为、哪些匹配用
  什么 face）；Rust 只提供搜索纯函数、当前可见区间和 overlay 原语。
- 任何退出路径（Enter、C-g、Esc、异常）都必须移除搜索 overlay，并让 point 处于
  明确位置。
- 位置一律是 char index（`CharPos`），与现有 buffer API 一致；CJK、emoji 不按字节
  切坏。

## 2. 交互规范

### 2.1 进入与退出

| 键 | 行为 |
|---|---|
| `C-s` | `isearch-forward`：从 point 开始向前字面量搜索 |
| `C-r` | `isearch-backward`：从 point 开始向后字面量搜索 |
| `C-M-s` | `isearch-forward-regexp`：向前 regexp 搜索 |
| `C-M-r` | `isearch-backward-regexp`：向后 regexp 搜索 |
| `Enter` | 接受：保留当前匹配与 point，移除 overlay |
| `C-g` | 取消：point 回到进入时的位置，移除 overlay，按现有 `Quit` 路径显示 |
| `Esc` | 与 `C-g` 相同（v1 不把 Esc 当 meta 前缀） |
| `quit` / `interrupt` 事件 | 视为取消 |

- 进入时记录 `origin = (point)`；`C-g` 用 `goto-char origin` 恢复。
- 空查询时按 `C-s`/`C-r`：若 `*isearch-string*` 非空，立即用它搜一次（Emacs 的
  “重复上次搜索”行为）；否则只显示空提示。
- 接受时把查询写入 `*isearch-string*`；取消不覆盖。

### 2.2 编辑查询

| 键 | 行为 |
|---|---|
| 可打印字符 | 追加到查询，重新搜索 |
| `Backspace` | 按 grapheme 删除查询最后一个字符，重新搜索 |
| `paste` | 把粘贴文本整段追加到查询 |

- 查询被删空时：point 回到 `origin`，清除 overlay，显示空提示。
- 其他键（`C-f`、`M-x` 等）：v1 **忽略并提示 “Key ignored”**，不退出搜索；避免
  误按一个键就丢掉当前查询。Emacs 会执行对应命令，这是有意的简化，记录在偏离表。

### 2.3 重复与方向

- 搜索中按 `C-s`：保持/切到向前，从当前匹配之后继续找下一个。
- 搜索中按 `C-r`：保持/切到向后，从当前匹配之前继续找上一个。
- 没有当前匹配（首次、失败、查询被删空）时，从 `origin` 开始。
- 匹配采用**非重叠**语义：重复 `C-s` 从当前匹配的 end 之后找，不会在同一段文本
  上反复命中同一个字符区间。Emacs 在部分重叠模式上会找到重叠匹配，这是记录在案的
  偏离；若后续需要重叠，只改原语调用点，不改状态机。

### 2.4 回绕

- 向前找不到时，从 buffer 头再找一次；向后找不到时，从 buffer 尾再找一次。
- 回绕成功时在提示后加 ` [Wrapped]`；只在回绕时出现一次，下次按键清除。
- 回绕后仍找不到 → 进入失败态。

### 2.5 失败

- 失败时 point **停在最后一次成功的位置**（切换方向后失败也不移动；没有成功匹配则
  留在 `origin`）。
- 提示改为 `Failing I-search: QUERY`（向后为 `Failing I-search backward: QUERY`）。
- 失败态下继续输入字符：从 `origin` 重试，这样补全查询后能重新命中。
- 失败态下按 `C-s`/`C-r`：触发回绕重试。
- 最后一次成功的匹配保留高亮，但换成 `isearch-fail` face（红底）。

### 2.6 point 落点

- 向前成功：point 在匹配 **start**（匹配在光标右侧）。
- 向后成功：point 在匹配 **end**（匹配在光标左侧）。
- 接受后保持该位置；这样下一次 `C-s` 从 point 继续即可前进。

### 2.7 大小写（smart-case）

- 查询含任意大写字符 → 精确匹配。
- 查询全小写、无大小写字符（CJK、数字、标点）→ 忽略大小写。
- 判定留在 Scheme：`(not (string=? query (string-downcase query)))`。
- Unicode 大小写折叠由 Rust 匹配原语负责；不做 Turkish/ß 之类的特例承诺。

### 2.8 Regexp 模式

- 入口：`C-M-s` / `C-M-r`，或 `M-x isearch-forward-regexp` /
  `M-x isearch-backward-regexp`（终端不能编码 Ctrl+Alt 组合时的兜底）。
- 匹配语法是 Rust `regex`：支持字符类、`\b`、`(?m)` 等；**不支持反向引用和
  lookaround**。这是明确的偏离，不冒充 Emacs regexp。
- smart-case 同样适用；查询含大写时精确匹配，否则忽略大小写。
- 非法正则（例如输入到一半的 `[`、`(`）不终止搜索：保留上一次成功匹配、显示
  `Invalid regexp: ...`，继续输入到合法模式后自动恢复。
- 零宽匹配（`^`、`$`、`\b`、`a*`）可以命中，但不高亮（没有可绘制的区间）。
  - 向前重复 `C-s` 时从匹配位置的下一个字符继续，避免原地打转。
  - 向后搜索忽略“正好落在搜索起点上”的零宽匹配，保证 `C-r` 能向前推进。
- 字面量与 regexp 各自保存上次接受的查询；`C-s` 和 `C-M-s` 不互相污染。

### 2.9 提示与日志

- 提示写 `Chrome.echo`（`%set-echo!`），不写 `*messages*`，否则每敲一个字符都会
  往日志里塞一条。
- `isearch-apply!` 同时调 `refresh-modelines`，搜索期间 mode-line 的 `Lx:y` 跟随
  point；否则嵌套循环要等命令结束才刷新。
- 提示格式：
  - `I-search: QUERY`
  - `I-search backward: QUERY`
  - `Failing I-search: QUERY`
  - `Failing I-search backward: QUERY`
  - 回绕时追加 ` [Wrapped]`
- 接受后清除 echo；取消走 `run-command` 现有的 `Quit` 显示。

## 3. 分层与落点

```
┌──────────────────────────────────────────────┐
│ Scheme: isearch.scm                          │
│  状态机 / 键处理 / 提示 / smart-case / 回绕   │
├──────────────────────────────────────────────┤
│ Rust 原语                                     │
│  %buffer-search-forward / -backward          │
│  %buffer-search-all / -regexp-all            │
│  %window-visible-range                       │
│  %overlay-add / -remove                      │
└──────────────────────────────────────────────┘
```

- **为什么需要嵌套循环**：isearch 要在一次命令调用里连续消费按键，属于
  [`architecture.md`](architecture.md) §2.2 允许的受控例外；和 `minibuffer-loop`
  一样调 `next-event`，不需要 VM 重入或 `unread-command-events`。
- **为什么匹配不放在 Scheme**：每次按键都要扫一遍 buffer，属于热路径；并且要处理
  UTF-8 byte offset 与 char index 的换算。纯函数原语符合 §1.2 的“纯函数”形态。
- **为什么回绕/提示不放在 Rust**：这些是策略，按主规则留在 Scheme；Rust 不持有
  isearch 状态，只提供搜索、可见范围和 overlay。
- **可见范围为什么是“当前值”**：`%set-buffer-point!` 在目标 buffer 是选中窗口的
  buffer 时同步窗口的垂直起点（`Editor::follow_point`），与 `finalize` 里的
  `ensure_point_visible` 共用同一条首行规则；水平滚动仍留给绘制。于是
  `goto-char` 之后 `%window-visible-range` 读到的就是这一帧的真实视口。

## 4. Rust 原语契约

### 4.1 搜索

```scheme
(%buffer-search-forward         BUFFER START QUERY   CASE-SENSITIVE?)  ; 字面量
(%buffer-search-backward        BUFFER START QUERY   CASE-SENSITIVE?)  ; 字面量
(%buffer-search-regexp-forward  BUFFER START PATTERN CASE-SENSITIVE?)  ; regexp
(%buffer-search-regexp-backward BUFFER START PATTERN CASE-SENSITIVE?)  ; regexp
```

- `BUFFER`：opaque buffer id。
- `START`：char index；forward 是包含的下界，backward 是排除的上界（只返回
  `end <= START` 的匹配）。
- `QUERY` / `PATTERN`：非空；空串直接返回 `#()`。字面量模式先 `regex::escape`，
  regexp 模式直接编译。
- `CASE-SENSITIVE?`：`#t` 精确匹配，`#f` 忽略大小写。
- 返回 `#(start end)`（char index，半开区间）或 `#()`。用 vector 长度区分“没找到”
  与“在 0 处找到”。
- 位置越界时 clamp 到 buffer 边界；buffer id 无效返回可读错误。
- regexp 模式遇到非法语法返回 Steel 错误（`Invalid regexp: ...`），由 Scheme 的
  `isearch-attempt` 捕获；字面量模式没有语法错误。
- backward 会忽略“正好落在 `START` 上”的零宽匹配，避免 `C-r` 在原位打转；
  非零宽匹配不受影响。
- 匹配实现用 `regex` crate；已提升为 workspace 直接依赖并 pin `=1.13.2`。

批量版本给可见范围内的高亮用：

```scheme
(%buffer-search-all         BUFFER START END QUERY   CASE-SENSITIVE? LIMIT)
(%buffer-search-regexp-all  BUFFER START END PATTERN CASE-SENSITIVE? LIMIT)
```

- 返回 `#(#(start end) ...)`，非重叠，按 buffer 顺序。
- 只返回 `START <= match.start < END` 的匹配；匹配可以越过 `END`，由渲染器裁剪。
- 零宽匹配不返回（没有可绘制的区间）。
- `LIMIT` 同时限制“检查过的匹配数”，避免 `a*` 之类的空匹配在超长单行上扫爆。
- 与单个搜索共用 `search.rs` 的编译/大小写/char offset 逻辑；非法 regexp 抛同样的
  `Invalid regexp: ...` 错误。

### 4.2 overlay

```scheme
(%overlay-add    BUFFER START END FACE)  ; => id
(%overlay-remove BUFFER ID)              ; => bool
```

- 只删除指定 id，不清空整个 overlay 集合；搜索退出时按 id 列表逐个精确清理。
- id 由 buffer 的 `OverlaySet` 分配；overlay 按插入顺序绘制，当前匹配最后添加。

### 4.3 可见范围

```scheme
(%window-visible-range WINDOW)  ; => #(start end)
```

- 返回窗口当前显示的行对齐 char 区间；末尾包含可见最后一行的换行符。
- `WINDOW` 不可见/`text_rows() == 0` 时返回空区间。
- 语义是**当前**值，不是“下一次绘制的预测”：`%set-buffer-point!` 会在目标 buffer
  属于选中窗口时同步窗口的垂直起点，`Editor::resize`/`relayout` 之后也做同样同步。
  水平滚动仍由 `finalize` 的 `ensure_point_visible` 负责，不影响按行计算的可见区间。
- isearch 先用 `(window-buffer window)` 确认窗口显示的就是当前 buffer；否则不画
  lazy 高亮。

## 5. Scheme 状态机

新文件 `lisp/core/isearch.scm`，由 `init.scm` 加载。

状态是 9 字段 vector
`#(mode direction query origin match failing wrapped error status)`：

| 字段 | 含义 |
|---|---|
| `mode` | `literal` / `regexp` |
| `direction` | `forward` / `backward` |
| `query` | 当前查询串 |
| `origin` | 进入 isearch 时的 point |
| `match` | `#f` 或 `#(start end)` |
| `failing` | 本次搜索是否失败 |
| `wrapped` | 上一次搜索是否回绕 |
| `error` | `#f` 或非法 regexp 的单行提示 |
| `status` | `active` / `accepted` / `cancelled` |

只读状态转移与副作用分开：

- `(isearch-transition state key)` → 新状态；只读 buffer 计算匹配，不改变 point /
  overlay / echo，供测试直接调用。
- `(isearch-apply! buffer overlays state note)` → 设置 point、overlay、echo，返回
  新的 overlay id 列表；`note` 用于 `Key ignored` 这类一次性提示。
- `(isearch-run-query mode direction query origin advance? previous-match failing?)`
  → `(ok MATCH WRAPPED)` 或 `(invalid MESSAGE)`；封装原语、非重叠推进、零宽推进和
  回绕。失败/非法时由调用方保留 `previous-match`，让红底留在最后一次成功匹配上。
- `(isearch-forward)` / `(isearch-backward)` / `(isearch-forward-regexp)` /
  `(isearch-backward-regexp)` → 交互命令，跑循环。
- `(search-forward query)` / `(search-backward query)` /
  `(search-forward-regexp pattern)` / `(search-backward-regexp pattern)` → 可直接
  调用的业务函数：从 point 找下一个/上一个匹配、移动 point、返回范围或 `#f`，不读
  键盘、不建 overlay、不回绕。向前停在匹配 end，向后停在匹配 start，便于连续调用；
  与 isearch 接受后的 point 落点（start/end）不同。业务函数遇到非法 regexp 直接
  抛错，由调用方处理。

实现是 `lisp/core/isearch.scm` 的 `isearch-loop`：进入时先 apply 初始状态，之后
每轮 `next-event`；Enter/C-g 先经 `isearch-apply!` 清理再以 status 退出。
overlay id 列表放在一个 box 里，供 `isearch-run` 的异常清理读取。

- `isearch-apply!` 先清旧 overlay，再按状态移动 point（`goto-char` 会同步窗口垂直
  起点），然后用 `%window-visible-range` + `%buffer-search-all` 重算可见匹配。
- 每次循环都经 `next-event`，`%next-event` 在阻塞前 commit，所以 point 移动、
  overlay 和 echo 会被自然发布；不额外调 `%redisplay`。
- 清理：接受/取消由 `isearch-apply!` 移除全部 overlay；`isearch-run` 的
  `with-handler` 调 `isearch-safe-cleanup!`，恢复 origin、清 echo 后重新抛出。
- `resize` 事件后重新 apply 一次，让可见区间按新的 `text_rows` 重算。

实现落点：

| 文件 | 内容 |
|---|---|
| `crates/zako-lisp/src/search.rs` | 字面量/regexp 匹配、`find_all_in`、Rust 单测 |
| `crates/zako-lisp/src/native/search.rs` | 六个 `%buffer-search-*` 原语 |
| `crates/zako-lisp/src/native/buffer.rs` | `%overlay-add/-remove`、`%set-buffer-point!` 的窗口同步 |
| `crates/zako-lisp/src/native/window.rs` | `%window-visible-range` |
| `crates/zako-core/src/editor.rs` | `follow_point` / `visible_range` / `vertical_start` |
| `lisp/core/isearch.scm` | 状态机、交互循环、可见范围高亮、命令注册 |
| `lisp/core/faces.scm` / `init.scm` | 三个 face、四个搜索键位 |

## 6. 高亮

- face：
  - `isearch`：当前匹配，`light-yellow` 背景 + 黑色前景。
  - `isearch-lazy`：可见范围内的其他匹配，`gray` 背景（灰与亮黄在常见终端主题下也能区分）。
  - `isearch-fail`：失败时保留的最后匹配，`light-red` 背景。
- 查询非空且合法时，每次按键：
  1. 取 `%window-visible-range`；
  2. `%buffer-search-all` / `%buffer-search-regexp-all` 扫该区间（上限 1000）；
  3. 先给每个非零宽匹配加 `isearch-lazy`；
  4. 最后给当前匹配加 `isearch`，靠 overlay 插入顺序压在最上层。
- 失败 / 非法 regexp：清掉 lazy，只保留 `isearch-fail` 的最后成功匹配。
- 空查询：清掉全部 highlight，point 回 origin。
- 接受 / 取消 / 异常：按 id 列表移除全部搜索 overlay。
- 零宽匹配不绘制；高亮只覆盖当前可见行（按行计算，水平方向由 hscroll 裁剪）。
- 上限 1000 是超长单行/高密度匹配的保护；达到上限后剩下的可见匹配不高亮。
- overlay 与语法高亮/诊断走不同通道（`layout.rs` 已按 overlay → face run 叠加），
  不互相清空。
- Rust 不持有搜索状态；颜色和“哪些匹配用什么 face”仍由 Scheme 决定。

## 7. 测试计划

### 7.1 Rust 单测

放在搜索原语旁（`crates/zako-lisp/src/search.rs` 或 `native/search.rs` 的
`#[cfg(test)]`）：

搜索模块目前 21 个 Rust 单测（`crates/zako-lisp/src/search.rs`；其中 3 个是
query-replace 的捕获组测试）：

- 基本前后向、边界（0、末尾）。
- 大小写敏感/不敏感（含 `É`/`é`）；smart-case 由 Scheme 测。
- CJK、emoji：返回的 char index 不按字节切坏。
- 非重叠重复：`"aaa"` 里搜 `"aa"`，重复前进只命中一次。
- 空查询、越界 start 的行为。
- literal 不解释正则元字符；regexp 命中字符类/数字，非法语法返回错误。
- regexp 的 Unicode 大小写折叠、零宽前进、backward 跳过边界零宽匹配。
- `find_all_in`：非重叠、`START <= start < END` 裁剪、跨 `END` 匹配、CJK/emoji
  offset、limit、零宽跳过、非法 regexp。
- `editor.rs`：`follow_point` 只改垂直起点、`visible_range` 覆盖 `text_rows` 行。
- `%overlay-remove` 由 core-test 断言“删一次成功、再删返回 `#f`”。

### 7.2 `lisp/tests/core-test.scm`

- 原语级：CJK 前后向范围、空查询、`%overlay-remove` 的幂等性。
- `%window-visible-range`：两元素 vector、从首行开始、覆盖 buffer。
- `%buffer-search-all`：全量、区间裁剪、limit；regexp 版本的零宽跳过。
- 不依赖按键。

### 7.3 `lisp/tests/collab/isearch.scm`

- 直接调 `search-forward` / `search-backward` / `search-forward-regexp` /
  `search-backward-regexp`：point、返回值、smart-case、非法 regexp 抛错。
- 直接调 `isearch-transition`：追加/退格/C-s/C-r/Enter/C-g 的状态变化；回绕、失败、
  regexp 模式、非法 regexp 恢复、零宽匹配前进。
- 取消/接受的状态断言；交互层的 echo/overlay 由 TUI PTY 覆盖。
- `lookup-key-exact` 断言 `C-M-s` / `C-M-r` 绑定。

### 7.4 TUI PTY

`crates/zako/tests/tui/` 的 7 个用例：

- `tui_isearch_finds_and_accepts`：`C-s` + 输入 + Enter；光标落在匹配 start；
  重复 `C-s` 前进。
- `tui_isearch_highlights_visible_matches`：输入后 active 背景亮黄、其他可见匹配
  灰色；Enter 后都恢复默认；失败时 lazy 清除，最后成功匹配保留红底。
- `tui_isearch_lazy_highlights_follow_scrolling`：重复 `C-s` 滚到远处匹配后，
  新视口里的 active/lazy 底色正确，旧视口不残留。
- `tui_isearch_cancels_with_c_g`：搜索中光标跟随匹配，`C-g` 回到起点。
- `tui_isearch_reports_failure_and_wrap`：`[Wrapped]` 瞬时提示、失败提示与光标保持；
  失败后切方向不漂移。
- `tui_isearch_regexp_recovers_from_an_invalid_pattern`：`M-x` 进入 regexp 搜索、
  非法 `(` 提示、Backspace 恢复、重复命中第二个数字。
- `tui_isearch_regexp_binding_starts_regexp_mode`：PTY 直接发 `C-M-s`，确认终端解码
  和 keymap 生效。

`C-r` 的方向切换由 collab 状态机断言覆盖，未单独做 PTY 用例。

### 7.5 人工验收

```powershell
target\debug\zako.exe lisp\tests\fixtures\cjk.txt
# C-s 输入片段；C-s 重复；C-r 反向；Backspace；Enter；再 C-s 用上次查询；C-g
# C-M-s 输入 [0-9]+ 或 ( ，观察命中 / Invalid regexp 恢复

target\debug\zako.exe lisp\tests\fixtures\lines-100.txt
# C-s 输入 line：可见行全部高亮，当前项亮黄、其余灰；重复 C-s 滚动时高亮跟着视口换；
# Enter/C-g 清空；再输入失败查询，观察 lazy 清空、最后匹配保留红底
```

用 `--dump-frame=ansi` 可复核颜色。

## 8. 文档更新

已同步：

- [`design.md`](design.md)：M4 状态；“偏离”表 isearch 高亮条目改为可见范围
  active/lazy 高亮（非重叠匹配、忽略其他键、Esc 取消、Rust regexp 语法与零宽规则
  不变）。
- [`impl.md`](impl.md)：M4 状态与 §6.7 实现取舍（批量搜索、可见范围、point 跟随）。
- [`architecture.md`](architecture.md) §9：标注 isearch 已用嵌套循环落地。
- [`testing.md`](testing.md)：新脚本、TUI 用例与实现位置；TUI harness 会移除
  `NO_COLOR` 以便断言 cell 颜色。
- `README.md` / `README.zh-CN.md`：快捷键与功能列表。

## 9. 实施顺序（已完成）

1. **原语**：`regex` 依赖、搜索纯函数、`%buffer-search-*`、`%overlay-remove`，
   带 Rust 单测。
2. **face 与状态机**：`faces.scm` 的 `isearch` / `isearch-fail`（后续补
   `isearch-lazy`）；`isearch.scm` 的 transition/run-query/apply；collab 脚本测纯函数。
3. **交互循环**：`C-s`/`C-r` 绑定、Enter/C-g/Backspace/paste/忽略键、回绕与失败、
   清理路径；TUI PTY 用例。
4. **文档与验证**：同步上述文档，`cargo xtask check --offline` 与
   `cargo xtask test --offline` 通过。
5. **regexp 扩展**：`SearchMode::Regexp`、四个原语、状态机 `mode`/`error`、
   `C-M-s`/`C-M-r`；非法正则与零宽匹配单独测试。
6. **可见范围高亮**：`find_all_in` / `%buffer-search-all`、`%window-visible-range`、
   `follow_point`/`visible_range`、`isearch-lazy` face；每键按可见区间重建 lazy +
   active overlay，失败/退出清空。测试补 Rust、core-test 与 TUI 配色。

## 10. 风险与开放问题

- **regex 依赖**：已确认并加入 workspace（`=1.13.2`），用于 Unicode 大小写折叠。
- **regexp 语法**：使用 Rust `regex`，不支持反向引用和 lookaround；这是已记录的
  偏离，不承诺 Emacs regexp 兼容。
- **零宽匹配**：向前重复前进一个字符；向后忽略正好落在起点上的零宽匹配；零宽
  匹配不高亮。极端模式（如只在 buffer 末尾空的 `$`）在向后搜索时可能表现为
  “找不到”，属于可接受边界。
- **`C-M-s` 终端编码**：Windows PTY 已验证；少数终端可能不发送 Ctrl+Alt 组合，
  用 `M-x isearch-forward-regexp` 兜底。
- **性能**：每次按键仍要为当前匹配扫一遍 buffer；可见范围只多扫 `text_rows` 行并
  加/删对应 overlay。可见匹配上限 1000，避免超长单行上的高密度命中拖慢输入；达到
  上限后剩余可见匹配不高亮。后续可按 buffer version 缓存或改成 rope 区间搜索。
- **可见范围**：按行计算，水平方向由 hscroll 裁剪；同一 buffer 在多个窗口显示时
  只按选中窗口的视口画 lazy，多窗口联合视口留作后续。
- **point 跟随**：`%set-buffer-point!` 会同步选中窗口的垂直起点，`relayout` 之后
  也一样；水平滚动仍在 `finalize`。这是 `%window-visible-range` 返回“当前值”的
  前提，不是可选优化。
- **重复/重叠语义**：本轮明确非重叠；如果用户需要 Emacs 式重叠匹配，只改
  `isearch-run-query` 的推进参数。
- **异步改动**：搜索期间 CLI eval / LSP 事件可能改 buffer；下一个按键会重新搜索，
  但当前 overlay 可能短暂指向旧范围。buffer 被切走或杀掉时，下一轮检测到
  `current-buffer` 变化就中止搜索，不继续操作旧 buffer。
- **终端流控**：Unix 上 `C-s` 可能被 IXON 吞掉；crossterm raw mode 预期已关闭
  流控，需要真终端验收时确认。
