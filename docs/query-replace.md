# 替换：query-replace 与 regexp

`M-%` 从 point 开始逐个替换到 buffer 末尾，`C-M-%` 使用正则表达式。每个匹配都会
停下来询问；你可以替换、跳过、全部替换或随时退出。搜索和大小写规则与 isearch
共用。

这一章按“启动命令、逐匹配按键、point 落点、大小写、regexp 替换串”的顺序说明。
与 Emacs 的差异集中列在最后。实现分层、新增原语和 undo 细节见 Hacking 中的
[替换实现](query-replace-internals.md)。

## 1. 行为约定

- 从 point 开始向前替换，不自动回绕；到 buffer 末尾停止。
- 每次替换、跳过都让 point 前进，零宽匹配也必须前进，不能原地打转。
- 当前匹配用 `isearch` face 高亮；退出时移除。
- 所有退出路径（完成、q、C-g、异常）都清理 overlay 和 echo。

## 2. 命令与提示

| 命令 | 键 | 提示 |
|---|---|---|
| `query-replace` | `M-%` | `Query replace: ` / `Query replace FROM with: ` |
| `query-replace-regexp` | `C-M-%` | `Query replace regexp: ` / `Query replace regexp FROM with: ` |

- FROM 为空时取消，避免空模式匹配所有位置。
- TO 可以为空（删除匹配）。
- 逐匹配提示在 echo area：
  `Query replacing [regexp ]FROM with TO: (y/n/!/. /q/?)`。
- 终端不能编码 `M-%` / `C-M-%` 时，用 `M-x query-replace` /
  `M-x query-replace-regexp` 兜底。

## 3. 逐匹配键位

| 键 | 行为 | Emacs 对应 |
|---|---|---|
| `y` / `SPC` | 替换当前匹配，找下一个 | `act` |
| `n` / `DEL` / `Backspace` | 跳过当前匹配，找下一个 | `skip` |
| `!` | 替换当前及之后全部匹配，不再询问 | `automatic` |
| `.` | 替换当前匹配并退出 | `act-and-exit` |
| `q` / `RET` | 退出，point 留在当前匹配末尾 | `exit` |
| `?` | 显示一行帮助，读完下一键后继续当前匹配 | `help` |
| `C-l` | recenter，继续当前匹配 | `recenter` |
| `Y` / `N` | 等同 `y` / `n` | `act` / `skip` |
| `C-g` / `quit` 事件 | 取消，移除高亮，走 `Quit` | `quit` |

- 其他键：zako 退出并丢弃该键。Emacs 会退出后把该键当普通命令重放；zako 没有
  `unread-command-events`，这一点记录为偏离。
- `,`、`^`、`u`/`U`、`e`/`E`、`C-r`、`C-w`、`d` 暂不支持；遇到时提示
  `Key not supported` 并继续当前匹配（不吞掉整个命令）。

## 4. point 与搜索推进

Emacs 的实测结果：

- `y` 后 point 在替换文本末尾；`n` 后 point 在跳过匹配的末尾。
- `q` / `RET` 退出时 point 停在当前（未处理）匹配的末尾。
- `.` 后 point 在替换末尾；`!` 后 point 在最后一次替换末尾。
- 空匹配（零宽）也会前进一个字符，不会在同一位置反复停下。

## 5. 大小写保持（literal only）

Emacs 实测（`case-replace` 与 `case-fold-search` 默认非 nil）：

| FROM | 匹配文本 | TO | 结果 |
|---|---|---|---|
| 全小写 `foo` | `foo` | `bar` | `bar` |
| 全小写 `foo` | `FOO` | `bar` | `BAR` |
| 全小写 `foo` | `Foo` | `bar` | `Bar` |
| 全小写 `foo` | `fOo` | `bar` | `bar` |
| 全小写 `foo` | `Foo` | `bAr` | `BAr` |
| 全小写 `foo` | `Foo` | `bar baz` | `Bar Baz` |
| 含大写 `Foo` | `Foo` | `bar` | `bar` |

结论：

- 只有 FROM 全小写（搜索 case-insensitive）时才做大小写保持；FROM 含大写时精确
  匹配且不调整 TO。
- 匹配全大写 → `string-upcase TO`。
- 匹配每个词首大写 → `upcase-initials TO`（只把词首变大写，其余字符不动）。
- 多字符大小写映射（如 `ß` 的大写是 `SS`）不参与首字母大写，避免把 `ß` 误判为
  已大写。
- 其他（全小写、大小写混合、无字母）→ TO 原样。
- 不做 downcase；Emacs 也不把 `foo` 的替换改成小写。
- `case-replace` 固定为 `#t`，不提供配置。

**regexp 替换不做大小写保持**（Emacs 31 的 `replace-regexp` /
`query-replace-regexp` 实测如此）；`\N` 带入的分组文本保留原大小写。

## 6. regexp 替换串

- `\&`：整个匹配。
- `\1`..`\9`：第 N 个捕获组；组号超过模式的捕获组数量时报错
  `Invalid replacement: no capture group N`，组存在但未参与匹配时替换为空。
- `\\`：一个字面反斜杠。
- `\?`：字面 `?`。
- 其他 `\x`、结尾单个 `\`、`\0`、`\,`：报错
  `Invalid use of \ in replacement text`（与 Emacs 的报错语义一致；`\,` 的 Lisp
  求值我们不支持）。
- 模式语法仍是 Rust `regex`（不支持反向引用/lookaround），与 regexp isearch 一致。
- 非法模式在首次搜索时报错；非法替换串在首次替换时报错，命令退出。
- 空模式（FROM 为空）取消。

## 7. 与 Emacs 的差异

| 项 | Emacs | zako | 理由 |
|---|---|---|---|
| 其他键 | 退出并重放 | 退出并丢弃 | 没有 `unread-command-events` |
| `,` act-and-show | 替换后停在原地再读键 | 不支持 | 与主循环状态耦合，收益低 |
| `^` / `u` / `U` | 回退/撤销替换 | 不支持 | 退出后可用全局 undo；组内回退另设计 |
| `e` / `E` | 编辑替换串 | 不支持 | 需要嵌套编辑状态 |
| `C-r` / `C-w` | 递归编辑 | 不支持 | `recursive-edit` 尚未设计 |
| `d` diff | 显示 diff buffer | 不支持 | 需要新 buffer/UI |
| `Y` / `N` 多 buffer | 多 buffer 替换 | 只支持 `y`/`n` 行为 | 单 buffer 语义 |
| regexp 语法 | Emacs regexp | Rust `regex` | 复用已有依赖与错误提示 |
| `\,` | Lisp 求值 | 报错 | 不在当前安全模型内 |
| region / 反向 / delimited | 支持 | 只做 point 到末尾的向前替换 | 先固定最小可用闭环 |
| lazy highlight | 高亮其他匹配 | 只高亮当前匹配 | query-replace 未做；isearch 已做可见范围 lazy highlight |
