# kill ring 设计：共享剪切环与 yank-pop

状态：已实现（2026-12-10）。

本文覆盖共享 kill ring、连续 kill 合并、`C-y` / `M-y` 循环。寄存器、矩形操作、
系统剪贴板不在本轮范围。行为规范以本文为准；实现取舍见
[`impl.md`](impl.md) §6.9。

## 1. 目标与不变量

- ring 是**全局**的：所有 buffer 共用同一份，在一个 buffer kill、在另一个 buffer yank。
- ring 只存字符串。v1 没有 text properties，因此没有 `yank-handler`。
- 只有 kill 命令会写 ring；`yank` / `yank-pop` 只读 ring。
- 空 ring 上 `yank` 必须报错，不能静默插入空串。
- 全部逻辑在 Scheme；Rust 只提供 buffer、mark、substring、insert、delete 原语。

## 2. 数据模型

| 状态 | 形态 | 说明 |
|---|---|---|
| `kill-ring` | 字符串 list，队首最新 | `(kill-ring)` 只读访问 |
| `kill-ring-max` | box，默认 60 | `(set-kill-ring-max! n)` 最小 1；下次 `kill-new` 时截断 |
| `kill-ring-version` | box，整数 | 每次 ring 变更 +1，用来拒绝过期 yank 会话 |
| yank 会话 | `#(buffer start end index text version)` | 仅 `yank` / `yank-pop` 使用 |

`kill-ring-ref` 越界返回 `#f`。

## 3. API

| 函数 | 行为 |
|---|---|
| `(kill-new text)` | 空串忽略；与队首相同则忽略；否则入队首并按上限截断 |
| `(kill-append text before?)` | 与队首拼接；`before?` 为真时前插，否则后接 |
| `(kill-ring)` | 当前 ring（最新在前） |
| `(kill-ring-ref index)` | 取第 index 项（0 = 最新） |
| `(kill-ring-max)` / `(set-kill-ring-max! n)` | 读/写上限 |
| `(kill-ring-version)` | 版本号，供会话校验 |

## 4. 命令

| 键 | 命令 | 行为 |
|---|---|---|
| `C-w` | `kill-region` | 杀 mark 与 point 之间的文本；方向决定 append 的前插/后接；清 mark |
| `C-k` | `kill-line` | 行内杀到行尾；已在行尾时杀 1 个换行（同样入 ring）；buffer 尾报 `End of buffer` |
| `M-d` | `kill-word` | 向前杀到下一个词尾；前导空白一并杀掉；buffer 尾报 `End of buffer` |
| `M-w` | `copy-region` | 只 `kill-new`，不删除、不 append |
| `C-y` | `yank` | 插入队首；空 ring 报 `Kill ring is empty`；记录 yank 会话 |
| `M-y` | `yank-pop` | 把上一次 yank 替换成更旧的一项，末尾回绕 |
| `C-M-k` | `kill-sexp` | scm-mode 下向前杀一个 sexp，走同一套 append 规则 |

### 4.1 连续 kill 合并

`last-command` 与当前 kill 命令同名时走 `kill-append`，否则 `kill-new`：

- `C-k` 连续两次：第一次杀行尾文本，第二次杀换行并接在尾部；
- `M-d` 连续两次：每次都把「空白 + 下一个词」接在尾部；
- `C-w` 反向选择（mark 在 point 后）：新文本**前插**到队首；
- `M-w` 永远 `kill-new`，因此不会接在 `C-k` 后面；
- `self-insert` / paste / 其他命令都会刷新 `last-command`，自然打断合并。

`kill-new` 只在队首重复时去重，不做全 ring 去重（与 Emacs 一致）。

### 4.2 yank-pop

- 只有紧跟在 `yank` / `yank-pop` 之后、且以下条件全部成立时才有效：同一 buffer、
  point 仍是上次插入的末尾、插入区间文本未变、ring 版本未变。否则报
  `Previous command was not a yank`。
- 依次取更旧的一项（index + 1），到末尾回绕到 0；每次替换后更新会话。
- ring 只有一项时提示 `Kill ring has only one entry`，不改 buffer。
- 替换后 point 停在新文本末尾。

### 4.3 undo

- 每条 kill 命令各自一个 undo 组（命令循环统一 boundary）。
- `yank` 与随后的 `yank-pop` 共享一个 undo 组：`run-command` 对 `yank-pop` 跳过
  `undo-boundary`，所以 `C-y M-y C-/` 一次撤掉整段 yank。
- 通过 `M-x yank-pop` 调用时，`execute-extended-command` 自己的 boundary 已经切开了
  上一组；这是已知边界，不影响按键路径。

## 5. 文件与依赖

- `lisp/core/kill-ring.scm`：ring 数据与 API，只依赖 `util.scm`。
- `commands.scm`：`last-command` / `this-command` 跟踪、yank 会话、所有 kill/yank 命令。
- `buffer.scm`：新增 `(mark)` 包装 `%buffer-mark`（无 mark 返回 `#f`），用于判断 kill 方向。
- `scm.scm`：`kill-sexp` 调用 `kill-text`，与 `kill-region` / `kill-line` 共用合并规则。
- `init.scm`：`require "kill-ring.scm"` 并绑定 `M-y` / `M-d`。

加载顺序：`minibuffer → kill-ring → commands → … → scm`。

## 6. 测试

`lisp/tests/collab/kill-ring.scm` 覆盖：空 ring、ring 顺序、连续 `C-k` 合并（含换行）、
连续 `M-d` 杀词与前导空白、反向 `C-w` 前插、`M-w` 不合并与去重、上限截断、
`M-y` 替换与回绕、编辑后失效、`yank + yank-pop` 单次 undo、跨 buffer 共享。
`kill-line.scm` 额外验证行尾换行可 yank。

命令历史敏感的行为（append）必须用 `(run-command 'kill-line)` 驱动；直接调用命令函数
不会更新 `last-command`。测试里直接改 buffer 的 setup 也不会更新它，所以独立用例之间
可以用 `(record-command! 'test-setup)` 显式断开上一条 kill。

手动验证：`cargo xtask build` 后运行 `target/debug/zako.exe`，在 `*scratch*` 输入
`alpha` 换行 `beta`，point 回到开头后连按 3 次 `C-k`，`C-y` 应取回整段
`alpha\nbeta`；再按 `M-y` 循环到更旧的 kill（ring 只有这一条时会提示），`C-/`
一次撤销整个 yank。另可输入 `alpha beta` 后连按 `M-d`，`C-y` 应取回 `alpha beta`。

## 7. 与 Emacs 的差异

- 没有 text properties / `yank-handler`，因此 yank 后不恢复字体、只恢复文本。
- 没有 `C-M-w`（`append-next-kill`）。
- 没有 `M-Backspace`（`backward-kill-word`）；`M-d`（`kill-word`）已支持。
- 连续 append 只在**同一条** kill 命令重复时发生。Emacs 会把 `this-command` 归一成
  `kill-region`，因此任意连续 kill（包括 `M-w`）都会串成一条；这里选择同类合并，
  避免 `C-k` 后 `M-d` 把两类内容意外接在一起。要改成 Emacs 语义，只需把 `kill-text`
  的判断从「命令同名」换成「上一条是 kill 命令」。
- 没有系统剪贴板集成。
- `yank-pop` 的有效性由 yank 会话（位置与文本）判断，而不是只比较 `last-command`；
  效果更严格，也便于直接调用命令函数的测试。
