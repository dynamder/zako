# kill ring 设计：共享剪切环与 yank-pop

状态：已实现（2026-12-10）。

本文覆盖共享 kill ring、连续 kill 合并、`C-y` / `M-y` 循环与 `M-d`。寄存器、矩形
操作、系统剪贴板不在本轮范围。行为以 Emacs 31 的 `simple.el` 为基准；本机可用
`emacs --batch` 探针复核。实现取舍见 [`impl.md`](impl.md) §6.9。

## 1. 目标与不变量

- ring 是**全局**的：所有 buffer 共用同一份，在一个 buffer kill、在另一个 buffer yank。
- ring 只存字符串。v1 没有 text properties，因此没有 `yank-handler`。
- 只有 kill 命令（以及 `M-w` 的保存）会写 ring；`yank` / `yank-pop` 只读 ring。
- 空 ring 上 `yank` 必须报错，不能静默插入空串。
- 空字符串 kill 不进入 ring（Emacs 在空 region / buffer 尾会留下空条目，这里有意
  跳过）。
- 全部逻辑在 Scheme；Rust 只提供 buffer、mark、substring、insert、delete 原语。

## 2. 数据模型

| 状态 | 形态 | 说明 |
|---|---|---|
| `kill-ring` | 字符串 list，队首最新 | `(kill-ring)` 只读访问 |
| `kill-ring-max` | box，默认 120 | `(set-kill-ring-max! n)` 最小 1；下次 `kill-new` 时截断 |
| `kill-do-not-save-duplicates` | box，默认 `#f` | 非 `#f` 时，与队首相同的 kill 不重复入 ring |
| `kill-ring-version` | box，整数 | 每次 ring 变更 +1，用来拒绝过期 yank 会话 |
| yank 会话 | `#(buffer start end index text version)` | 仅 `yank` / `yank-pop` 使用 |

`kill-ring-ref` 越界返回 `#f`。重复项默认**保留**（与 Emacs 的
`kill-do-not-save-duplicates` 默认值一致）；只有把该 option 打开时才跳过队首重复。

## 3. API

| 函数 | 行为 |
|---|---|
| `(kill-new text)` | 空串忽略；按 option 跳过队首重复；否则入队首并按上限截断 |
| `(kill-append text before?)` | 与队首拼接；`before?` 为真时前插，否则后接 |
| `(kill-ring)` | 当前 ring（最新在前） |
| `(kill-ring-ref index)` | 取第 index 项（0 = 最新） |
| `(kill-ring-max)` / `(set-kill-ring-max! n)` | 读/写上限 |
| `(kill-do-not-save-duplicates)` / `(set-kill-do-not-save-duplicates! v)` | 读/写去重 option |
| `(kill-ring-version)` | 版本号，供会话校验 |

## 4. 命令

| 键 | 命令 | 行为 |
|---|---|---|
| `C-w` | `kill-region` | 杀 mark 与 point 之间的文本；方向决定 append 的前插/后接；清 mark |
| `C-k` | `kill-line` | 杀到行尾；若其后只有空格/tab，则连换行一起杀；buffer 尾报 `End of buffer` |
| `M-d` | `kill-word` | 向前杀到下一个词尾；前导空白一并杀掉；buffer 尾报 `End of buffer` |
| `M-Backspace` | `backward-kill-word` | 向后杀到上一个词首；中间的空白一并杀掉；buffer 头报 `Beginning of buffer` |
| `M-w` | `copy-region` | 前一条命令是 kill 时接在环上，否则新起一条；自身不延续 kill 链 |
| `C-M-w` | `append-next-kill` | 让下一条命令（即使是 `M-w`）接在前一条 kill 上；下一条不是 kill 则无效果 |
| `C-y` | `yank` | 插入队首；mark 设在插入起点，point 在终点；空 ring 报 `Kill ring is empty` |
| `M-y` | `yank-pop` | 把上一次 yank 替换成更旧的一项，末尾回绕 |
| `C-M-k` | `kill-sexp` | scm-mode 下向前杀一个 sexp，走同一套 kill 链规则 |

### 4.1 连续 kill 合并（Emacs 语义）

采用 Emacs `kill-region` 的做法：任何 kill 命令成功删除文本后，把 `this-command`
归一为 `kill-region`；命令循环结束时它成为 `last-command`。下一条命令只检查
`last-command` 是否为 `kill-region`：

- **任意**两条相邻的 kill 命令都合并，不要求命令同名：`C-k` 后接 `M-d`、`M-d` 后接
  `C-M-k`、`M-d` 后接 `M-Backspace` 都接成一条；
- 方向决定位置：向后删（mark 在 point 后）**前插**，向前删**后接**；
- `M-w`（`kill-ring-save`）在前一条是 kill 时也会接上，但它**不**把
  `this-command` 改成 `kill-region`，所以它后面的命令会新起一条（Emacs 注释里明确
  这样设计，避免误按 M-w 后 C-w 产生两条副本）；
- `C-M-w`（`append-next-kill`）只把 `this-command` 设成 `kill-region`，因此下一条
  命令（包括 `M-w`）会接上；如果下一条不是 kill，它照常执行并打断链；
- `self-insert` / paste / 移动等命令都会刷新 `last-command`，自然打断合并；
- 空字符串 kill 忽略，不入 ring。

`kill-new` 默认保留重复项；把 `kill-do-not-save-duplicates` 设为真时，与队首相同的
文本会被跳过（Emacs 只比较队首）。

### 4.2 yank-pop

- 只有紧跟在 `yank` / `yank-pop` 之后、且以下条件全部成立时才有效：同一 buffer、
  point 仍是上次插入的末尾、插入区间文本未变、ring 版本未变。否则报
  `Previous command was not a yank`（Emacs 会退化成交互式 `yank-from-kill-ring`，
  这里没有该命令）。
- 依次取更旧的一项（index + 1），到末尾回绕到 0；每次替换后更新会话。
- ring 只有一项时提示 `Kill ring has only one entry`，不改 buffer。
- 替换后 point 停在新文本末尾，mark 停在新文本起点。

### 4.3 undo

- 每条 kill 命令各自一个 undo 组（命令循环统一 boundary）。
- `yank` 与随后的 `yank-pop` 共享一个 undo 组：`run-command` 对 `yank-pop` 跳过
  `undo-boundary`，所以 `C-y M-y C-/` 一次撤掉整段 yank。
- Emacs 的 `kill-append-merge-undo`（把 append 合并进上一条 kill 的 undo 组）没有
  实现；这里连续 kill 仍各自一组。
- 通过 `M-x yank-pop` 调用时，`execute-extended-command` 自己的 boundary 已经切开了
  上一组；这是已知边界，不影响按键路径。

## 5. 文件与依赖

- `lisp/core/kill-ring.scm`：ring 数据与 API，只依赖 `util.scm`。
- `commands.scm`：`last-command` / `this-command` 跟踪、yank 会话、所有 kill/yank 命令。
- `buffer.scm`：新增 `(mark)` 包装 `%buffer-mark`（无 mark 返回 `#f`），用于判断 kill 方向。
- `scm.scm`：`kill-sexp` 调用 `kill-text`，与其他 kill 命令共用合并规则。
- `init.scm`：`require "kill-ring.scm"` 并绑定 `M-y` / `M-d` / `M-Backspace` / `C-M-w`。

加载顺序：`minibuffer → kill-ring → commands → … → scm`。

## 6. 测试

`lisp/tests/collab/kill-ring.scm` 覆盖：空 ring、ring 顺序、连续 `C-k` 合并（含换行）、
`C-k` 接 `M-d` 的跨命令合并、连续 `M-d`、`M-Backspace` 前插与跨命令合并、前导空白、
反向 `C-w` 前插、`M-w` 接前一条 kill 但不延续链、`C-M-w` 强制合并与非 kill 后失效、
重复项与去重 option、上限截断、行尾只剩空白时的 `C-k`、`M-y` 替换与回绕、编辑后失效、
`yank + yank-pop` 单次 undo、跨 buffer 共享、`M-y` / `M-d` / `M-Backspace` / `C-M-w`
键位路径。`kill-line.scm` 额外验证行尾换行可 yank。

命令历史敏感的用例必须用 `(run-command 'kill-line)` / `(handle-key "M-d")` 驱动，
直接调用命令函数不会更新 `last-command`。测试里直接改 buffer 的 setup 也不会更新
它，所以独立用例开头用 `(record-command! 'test-setup)` 断开上一条 kill。

手动验证：`cargo xtask build` 后运行 `target/debug/zako.exe`：

1. 输入 `alpha` 换行 `beta`，point 回到开头后连按 3 次 `C-k`，`C-y` 应取回整段
   `alpha\nbeta`；
2. 输入 `one` 换行 `two`，开头 `C-k` 后再按 `M-d`，`C-y` 应一次取回 `one\ntwo`；
3. 输入 `alpha beta`，在末尾连按两次 `M-Backspace`，`C-y` 应取回 `alpha beta`；
4. 杀掉一段、随便移动后按 `C-M-w` 再杀一段，`C-y` 应一次取回两段拼接结果；
5. 按 `M-y` 循环到更旧的 kill，`C-/` 一次撤销整个 yank。

## 7. 与 Emacs 的差异

- 没有 text properties / `yank-handler`，因此 yank 后不恢复字体、只恢复文本。
- `yank-pop` 的有效性由 yank 会话（位置、文本、ring 版本）判断，而不是只比较
  `last-command = yank`；效果更严格，也便于直接调用命令函数的测试。
- 空字符串 kill 会被忽略；Emacs 31 在 buffer 尾按 `M-d` 会往 ring 里放一个空串。
- `kill-region` 杀完直接清掉 mark（用于模拟 Emacs 的 deactivate），而不是保留一个
  inactive mark。
- 没有 `kill-transform-function`、`save-interprogram-paste-before-kill`、
  `kill-append-merge-undo`、系统剪贴板集成。
