# 替换实现

这一章说明 `query-replace` 的分层、新增原语和 undo 边界。命令、按键和大小写
规则见[替换](query-replace.md)。

替换由 `delete-region` + `insert` 完成，不引入新的文本编辑原语；undo 复用现有
机制。

## 1. 分层与实现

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
| `lisp/tests/search/query-replace.scm` | 大小写/展开/全量替换断言 |
| `crates/zako/tests/tui/main.rs` | 真按键的 query-replace 用例 |

### 1.1 新增原语

```scheme
(%buffer-regexp-groups BUFFER START END PATTERN CASE-SENSITIVE?)
  ; => #(FULL GROUP1 ...) | #()
```

- 在完整当前区域文本上验证 `START`/`END` 正好匹配 `PATTERN`，保留 `^`、`$`、`\B`
  等上下文断言；不匹配返回空 vector。
- `BUFFER` 经可见性检查；真实文本用 real 坐标，`Virtual` span 内把 display
  坐标换算成 span offset，超出当前 span 或 span 不可进入时报 region 错误。
- 未参与匹配的组返回 `""`。
- 非法 regexp 返回 `Invalid regexp: ...` 错误。

### 1.2 undo

- 一次 `query-replace` 命令只由 `run-command` 在启动时建立一个 undo boundary；循环内不再逐个匹配插 boundary。
- `y`/`SPC`/`Y` 的全部替换与 `!` 的自动批量替换共享同一个 undo 组。
- `q`/`RET` 之前已完成的替换保留；退出后一次 `C-x u` 撤销整次会话的替换。

## 2. point 推进

- 找到匹配后先把 point 放到匹配 end，再高亮并提示。
- 替换：`goto-char start` → `delete-region` → `insert TO`，point 自然落在 TO 末尾。
- 跳过：`search-start = match end`；零宽匹配则 `match start + 1`。
- 替换空匹配且 TO 为空：`search-start = match start + 1`；否则用插入后的 point。
