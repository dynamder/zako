# kill ring 实现

这一章说明 kill ring 的数据模型、Scheme API 和文件依赖。命令与合并规则见
[kill ring](kill-ring.md)。

全部逻辑在 Scheme；Rust 只提供 buffer、mark、substring、insert、delete 原语。

## 1. 数据模型

| 状态 | 形态 | 说明 |
|---|---|---|
| `kill-ring` | 字符串 list，队首最新 | `(kill-ring)` 只读访问 |
| `kill-ring-max` | box，默认 120 | `(set-kill-ring-max! n)` 最小 1；下次 `kill-new` 时截断 |
| `kill-do-not-save-duplicates` | box，默认 `#f` | 非 `#f` 时，与队首相同的 kill 不重复入 ring |
| `kill-ring-version` | box，整数 | 每次 ring 变更 +1，用来拒绝过期 yank 会话 |
| yank 会话 | `#(buffer start end index text version)` | 仅 `yank` / `yank-pop` 使用 |

`kill-ring-ref` 越界返回 `#f`。重复项默认**保留**（与 Emacs 的
`kill-do-not-save-duplicates` 默认值一致）；只有把该 option 打开时才跳过队首重复。

## 2. API

| 函数 | 行为 |
|---|---|
| `(kill-new text)` | 空串忽略；按 option 跳过队首重复；否则入队首并按上限截断 |
| `(kill-append text before?)` | 与队首拼接；`before?` 为真时前插，否则后接 |
| `(kill-ring)` | 当前 ring（最新在前） |
| `(kill-ring-ref index)` | 取第 index 项（0 = 最新） |
| `(kill-ring-max)` / `(set-kill-ring-max! n)` | 读/写上限 |
| `(kill-do-not-save-duplicates)` / `(set-kill-do-not-save-duplicates! v)` | 读/写去重 option |
| `(kill-ring-version)` | 版本号，供会话校验 |

## 3. 文件与依赖

- `lisp/core/kill-ring.scm`：ring 数据与 API，只依赖 `util.scm`。
- `commands.scm`：`last-command` / `this-command` 跟踪、yank 会话、所有 kill/yank 命令；
  `kill-delete` 先删除成功再用返回的文本写 ring，与其他 kill 命令共用合并规则。
  `kill-region` 先检查 region 一致性与可写性，再清 mark；空 region 所在区域不可写
  时同样报错且保留 mark。
- `buffer.scm`：新增 `(mark)` 包装 `%buffer-mark`（无 mark 返回 `#f`），用于判断 kill 方向。
- `scm.scm`：`kill-sexp` 在 source 坐标上取 sexp 的 source 投影与 span 的 source
  区间，调用 `kill-text` 前先移除范围内完整的 span，使折叠（含纯 fold）的 hidden
  和 display 一起删除；部分覆盖 span 时拒绝。与其他 kill 命令共用合并规则。
- `init.scm`：`require "kill-ring.scm"` 并绑定 `M-y` / `M-d` / `M-Backspace` / `C-M-w`。

加载顺序：`minibuffer → kill-ring → commands → … → scm`。
