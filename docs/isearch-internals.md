# 搜索实现

这一章说明 isearch 的分层、Rust 原语、Scheme 状态机和高亮实现。按键与
用户可见行为见[搜索](isearch.md)。

搜索的策略（方向、回绕、提示、smart-case、失败后的行为、face 选择）留在
Scheme；Rust 只提供搜索纯函数、当前可见区间和 overlay 原语。

## 1. 分层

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

## 2. Rust 原语

### 2.1 搜索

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

### 2.2 overlay

```scheme
(%overlay-add    BUFFER START END FACE)  ; => id
(%overlay-remove BUFFER ID)              ; => bool
```

- 只删除指定 id，不清空整个 overlay 集合；搜索退出时按 id 列表逐个精确清理。
- id 由 buffer 的 `OverlaySet` 分配；overlay 按插入顺序绘制，当前匹配最后添加。

### 2.3 可见范围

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

## 3. Scheme 状态机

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

提示写 `Chrome.echo`（`%set-echo!`），不写 `*messages*`，否则每敲一个字符都会往
日志里塞一条。`isearch-apply!` 同时调 `refresh-modelines`，搜索期间 mode-line 的
`Lx:y` 跟随 point；否则嵌套循环要等命令结束才刷新。

## 4. 高亮实现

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

## 5. 实现位置

| 文件 | 内容 |
|---|---|
| `crates/zako-lisp/src/search.rs` | 字面量/regexp 匹配、`find_all_in`、Rust 单测 |
| `crates/zako-lisp/src/native/search.rs` | 六个 `%buffer-search-*` 原语 |
| `crates/zako-lisp/src/native/buffer.rs` | `%overlay-add/-remove`、`%set-buffer-point!` 的窗口同步 |
| `crates/zako-lisp/src/native/window.rs` | `%window-visible-range` |
| `crates/zako-core/src/editor.rs` | `follow_point` / `visible_range` / `vertical_start` |
| `lisp/core/isearch.scm` | 状态机、交互循环、可见范围高亮、命令注册 |
| `lisp/core/faces.scm` / `init.scm` | 三个 face、四个搜索键位 |

## 6. 性能与可见范围

- regex 依赖已加入 workspace（`=1.13.2`），用于 Unicode 大小写折叠。
- 每次按键仍要为当前匹配扫一遍 buffer；可见范围只多扫 `text_rows` 行并加/删
  对应 overlay。可见匹配上限 1000，避免超长单行上的高密度命中拖慢输入；达到
  上限后剩余可见匹配不高亮。后续可按 buffer version 缓存或改成 rope 区间搜索。
- 可见范围按行计算，水平方向由 hscroll 裁剪；同一 buffer 在多个窗口显示时只按
  选中窗口的视口画 lazy，多窗口联合视口留作后续。
- `%set-buffer-point!` 会同步选中窗口的垂直起点，`relayout` 之后也一样；水平滚动
  仍在 `finalize`。这是 `%window-visible-range` 返回“当前值”的前提，不是可选优化。
- 非重叠语义由 `isearch-run-query` 的推进参数决定；需要 Emacs 式重叠匹配时只改
  这里。
