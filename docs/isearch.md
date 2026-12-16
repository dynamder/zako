# 搜索：在当前 buffer 里增量查找

`C-s` / `C-r` 从 point 开始向前/向后增量搜索当前 buffer，`C-M-s` / `C-M-r`
使用正则表达式。搜索不会修改 buffer，也不会留下 undo 记录；退出时 point 停在
明确的匹配边界上。

这一章讲按键、提示、失败后的行为和匹配高亮。实现分层、Rust 原语和 Scheme
状态机见 Hacking 中的[搜索实现](isearch-internals.md)。替换见
[`query-replace.md`](query-replace.md)；项目级全局搜索、`occur` 和多 buffer
搜索暂不提供。

## 1. 行为约定

- 按键可取消、可接受；搜索本身**从不修改 buffer**，也不产生 undo 记录。
- 任何退出路径（Enter、C-g、Esc、异常）都清除高亮，并让 point 处于明确位置。
- 位置一律是字符索引，与 zako 的其他文本命令一致；CJK、emoji 不按字节切坏。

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
| `Esc` | 与 `C-g` 相同（zako 不把 Esc 当 meta 前缀） |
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
- 其他键（`C-f`、`M-x` 等）：zako **忽略并提示 “Key ignored”**，不退出搜索；避免
  误按一个键就丢掉当前查询。Emacs 会执行对应命令，这是有意的简化，记录在偏离表。

### 2.3 重复与方向

- 搜索中按 `C-s`：保持/切到向前，从当前匹配之后继续找下一个。
- 搜索中按 `C-r`：保持/切到向后，从当前匹配之前继续找上一个。
- 没有当前匹配（首次、失败、查询被删空）时，从 `origin` 开始。
- 匹配采用**非重叠**语义：重复 `C-s` 从当前匹配的 end 之后找，不会在同一段文本
  上反复命中同一个字符区间。Emacs 在部分重叠模式上会找到重叠匹配，这是记录在案
  的偏离。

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
- Unicode 大小写折叠按 Unicode 规则处理；不做 Turkish/ß 之类的特例。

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
  - 若回绕只会再次命中与上一次相同的零宽匹配（典型是 EOF 的 `$`），按无更多
    匹配处理并进入失败态，避免在同一位置反复回绕。
- 字面量与 regexp 各自保存上次接受的查询；`C-s` 和 `C-M-s` 不互相污染。

### 2.9 提示

- 提示格式：
  - `I-search: QUERY`
  - `I-search backward: QUERY`
  - `Failing I-search: QUERY`
  - `Failing I-search backward: QUERY`
  - 回绕时追加 ` [Wrapped]`
- 接受后清除 echo；取消后按 `Quit` 显示。

## 3. 高亮

当前匹配用 `isearch` face（亮黄底），可见范围内的其他匹配用 `isearch-lazy`
（灰底），失败时最后一次成功匹配改用 `isearch-fail`（红底）。搜索退出时这些
高亮会全部清除。

## 4. 边界与已知限制

- **regexp 语法**：使用 Rust `regex`，不支持反向引用和 lookaround；这是已记录的
  偏离，不承诺 Emacs regexp 兼容。
- **零宽匹配**：向前重复前进一个字符；向后忽略正好落在起点上的零宽匹配；零宽
  匹配不高亮。极端模式（如只在 buffer 末尾空的 `$`）在向后搜索时可能表现为
  “找不到”，属于可接受边界。
- **`C-M-s` 终端编码**：Windows PTY 已验证；少数终端可能不发送 Ctrl+Alt 组合，
  用 `M-x isearch-forward-regexp` 兜底。
- **高亮上限**：当前可见范围内超过 1000 个匹配时，剩余匹配不再高亮。
- **搜索期间 buffer 被改**：CLI eval 或 LSP 改动 buffer 后，下一次按键会重新
  搜索；buffer 被切走或杀掉时搜索结束，不继续操作旧 buffer。
- **终端流控**：Unix 上 `C-s` 可能被 IXON 吞掉；crossterm raw mode 预期已关闭
  流控，需要真终端验收时确认。
