# query-replace 设计：字面量与 regexp 替换

状态：已实现（2026-12-10）。

本文覆盖从 point 到 buffer 末尾的 `query-replace` / `query-replace-regexp`。语义以
Emacs 31 的行为为基准（用 batch 探针实测），不能复刻的项在 §7 显式记录。搜索本身
仍由 [`isearch.md`](isearch.md) 的匹配原语提供。

## 1. 目标与不变量

- 从 point 开始向前替换，不自动回绕；到 buffer 末尾停止。
- 每次替换、跳过都让 point 前进，零宽匹配也必须前进，不能原地打转。
- 替换是 `delete-region` + `insert`，不引入新的文本编辑原语；undo 仍走现有机制。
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

- 其他键：v1 退出并丢弃该键。Emacs 会退出后把该键当普通命令重放；zako 没有
  `unread-command-events`，这一点记录为偏离。
- `,`、`^`、`u`/`U`、`e`/`E`、`C-r`、`C-w`、`d` 暂不支持；遇到时提示
  `Key not supported` 并继续当前匹配（不吞掉整个命令）。

## 4. point 与搜索推进

Emacs 的实测结果：

- `y` 后 point 在替换文本末尾；`n` 后 point 在跳过匹配的末尾。
- `q` / `RET` 退出时 point 停在当前（未处理）匹配的末尾。
- `.` 后 point 在替换末尾；`!` 后 point 在最后一次替换末尾。
- 空匹配（零宽）必须显式前进一个字符，否则重复匹配同一位置。

实现约定：

- 找到匹配后先把 point 放到匹配 end，再高亮并提示。
- 替换：`goto-char start` → `delete-region` → `insert TO`，point 自然落在 TO 末尾。
- 跳过：`search-start = match end`；零宽匹配则 `match start + 1`。
- 替换空匹配且 TO 为空：`search-start = match start + 1`；否则用插入后的 point。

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
- 其他（全小写、大小写混合、无字母）→ TO 原样。
- 不做 downcase；Emacs 也不把 `foo` 的替换改成小写。
- `case-replace` v1 固定为 `#t`，不提供配置。

**regexp 替换不做大小写保持**（Emacs 31 的 `replace-regexp` /
`query-replace-regexp` 实测如此）；`\N` 带入的分组文本保留原大小写。

## 6. regexp 替换串

- `\&`：整个匹配。
- `\1`..`\9`：第 N 个捕获组；组不存在或未参与匹配时替换为空。
- `\\`：一个字面反斜杠。
- `\?`：字面 `?`。
- 其他 `\x`、结尾单个 `\`、`\0`、`\,`：报错
  `Invalid use of \ in replacement text`（与 Emacs 的报错语义一致；`\,` 的 Lisp
  求值我们不支持）。
- 模式语法仍是 Rust `regex`（不支持反向引用/lookaround），与 regexp isearch 一致。
- 非法模式在首次搜索时报错；非法替换串在首次替换时报错，命令退出。
- 空模式（FROM 为空）取消。

## 7. 偏离与未做项

| 项 | Emacs | zako v1 | 理由 |
|---|---|---|---|
| 其他键 | 退出并重放 | 退出并丢弃 | 没有 `unread-command-events` |
| `,` act-and-show | 替换后停在原地再读键 | 不支持 | 与主循环状态耦合，收益低 |
| `^` / `u` / `U` | 回退/撤销替换 | 不支持 | 退出后可用全局 undo；组内回退另设计 |
| `e` / `E` | 编辑替换串 | 不支持 | 需要嵌套编辑状态 |
| `C-r` / `C-w` | 递归编辑 | 不支持 | `recursive-edit` 尚未设计 |
| `d` diff | 显示 diff buffer | 不支持 | 需要新 buffer/UI |
| `Y` / `N` 多 buffer | 多 buffer 替换 | 只支持 `y`/`n` 行为 | 单 buffer 语义 |
| regexp 语法 | Emacs regexp | Rust `regex` | 复用已有依赖与错误提示 |
| `\,` | Lisp 求值 | 报错 | 不在 v1 安全模型内 |
| region / 反向 / delimited | 支持 | 只做 point 到末尾的向前替换 | 先固定最小可用闭环 |
| lazy highlight | 高亮其他匹配 | 只高亮当前匹配 | query-replace 未做；isearch 已做可见范围 lazy highlight |

## 8. 分层与实现落点

```
┌──────────────────────────────────────────────┐
│ Scheme: query-replace.scm                    │
│  提示 / 键循环 / 大小写 / 展开 / undo boundary │
├──────────────────────────────────────────────┤
│ Rust 原语                                     │
│  %buffer-search-*（复用）                     │
│  %buffer-regexp-groups（新增）                │
└──────────────────────────────────────────────┘
```

| 文件 | 内容 |
|---|---|
| `lisp/core/query-replace.scm` | 命令、循环、大小写、展开、业务函数 |
| `lisp/core/init.scm` | `M-%` / `C-M-%` 绑定、加载模块 |
| `crates/zako-lisp/src/search.rs` | `groups_at` 与单测 |
| `crates/zako-lisp/src/native/search.rs` | `%buffer-regexp-groups` |
| `lisp/tests/collab/query-replace.scm` | 大小写/展开/全量替换断言 |
| `crates/zako/tests/tui/main.rs` | 真按键的 query-replace 用例 |

### 8.1 新增原语

```scheme
(%buffer-regexp-groups BUFFER START END PATTERN CASE-SENSITIVE?)
  ; => #(FULL GROUP1 ...) | #()
```

- 在 `START`/`END` 处必须正好匹配 `PATTERN`；不匹配返回空 vector。
- 未参与匹配的组返回 `""`。
- 非法 regexp 返回 `Invalid regexp: ...` 错误。

### 8.2 undo

- 每个交互匹配提示前调用 `undo-boundary`；一次 `y`/`.` 的替换自成一个 undo 组。
- `!` 的自动批量替换不再插 boundary，整批作为一组。
- `q`/`RET` 之前已完成的替换保留；退出后 `C-x u` 逐组撤销。

## 9. 测试计划

### 9.1 Rust

- `groups_at`：整段匹配、多个组、可选组未匹配、start/end 不匹配、非法 regexp。
- 搜索模块目前 15 个 Rust 单测；现有匹配测试不变。

### 9.2 collab

- 大小写：`query-replace-case-action` 的 upcase/capitalize/#f。
- `upcase-initials`：`bar`→`Bar`、`bar baz`→`Bar Baz`、`bAr`→`BAr`、`123`→`123`。
- `query-replace-expand-regexp`：`\&`、`\1`、`\9` 缺失、`\\`、`\?`、非法 `\q`、
  结尾 `\`。
- `query-replace-all`：literal 大小写保持、FROM 含大写不调整、regexp 不调整、
  regexp 分组、计数与 point。
- 非法 regexp 的 `query-replace-all` 抛错。
- `lookup-key-exact` 断言 `M-%` / `C-M-%` 绑定。

### 9.3 TUI PTY

- literal：`foo FOO Foo`，y/y/q；检查替换结果、point、消息；`C-x u` 检查 undo
  只回退最后一个替换。
- regexp：`a1 b2`，FROM `([a-z])([0-9])`，TO `\2\1`，`!`，检查 `1a 2b`。
- skip + act-and-exit：`foo foo`，`n` 后 `.`，检查 `foo bar` 与计数。
- `M-%` 的终端解码已由 literal 用例覆盖；`C-M-%` 未单独做 PTY（用 `M-x` 兜底）。

### 9.4 人工

```powershell
target\debug\zako.exe lisp\tests\fixtures\cjk.txt
# M-% foo -> bar，输入 y/n/!/./q/?，观察 echo、point、undo
# M-x query-replace-regexp，([a-z])([0-9]) -> \2\1
```

## 10. 实施顺序（已完成）

1. `search::groups_at` + `%buffer-regexp-groups` + Rust 单测。
2. `query-replace.scm` 的大小写/展开/替换辅助函数 + collab 测试。
3. 交互循环、命令注册、`M-%`/`C-M-%` 绑定；TUI 用例。
4. 文档同步（design/impl/testing/README）与全量验证。

实现落点：

| 文件 | 内容 |
|---|---|
| `crates/zako-lisp/src/search.rs` | `groups_at` 与单测 |
| `crates/zako-lisp/src/native/search.rs` | `%buffer-regexp-groups` |
| `lisp/core/query-replace.scm` | 命令、循环、大小写、展开、业务函数 |
| `lisp/core/init.scm` | 加载模块、`M-%` / `C-M-%` 绑定 |
| `lisp/tests/collab/query-replace.scm` | 辅助函数与替换断言 |
| `crates/zako/tests/tui/main.rs` | 3 个真按键用例 |
