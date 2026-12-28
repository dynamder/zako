# kill ring：剪切、复制与 yank

kill ring 是所有 buffer 共用的一份剪切历史。`C-w`、`C-k`、`M-d` 等命令把文本
放进 ring，`C-y` 取回最近一项，`M-y` 继续向前翻。连续 kill 会自动合并成一条，
所以“杀一行再杀一个词”通常只占一个历史条目。

这一章说明 ring 的内容、常用命令、合并规则和 `yank-pop` 的使用条件。数据模型、
Scheme API 和文件依赖见 Hacking 中的 [kill ring 实现](kill-ring-internals.md)。
寄存器、矩形操作和系统剪贴板暂无内置支持。

## 1. 行为约定

- ring 是**全局**的：所有 buffer 共用同一份，在一个 buffer kill、在另一个 buffer yank。
- ring 只存字符串。zako 没有 text properties，因此没有 `yank-handler`。
- 只有 kill 命令（以及 `M-w` 的保存）会写 ring；`yank` / `yank-pop` 只读 ring。
- 任何失败的 kill 都不写 ring，失败的 yank / yank-pop 不移动 mark；只读/锁定 buffer
  上的编辑命令报错（`Buffer is read-only` / `Buffer is locked`）而不是报告成功；
  `kill-region` 的空 region 所在区域不可写时同样报错且不清 mark。
- 空 ring 上 `yank` 必须报错，不能静默插入空串。
- 空字符串 kill 不进入 ring（Emacs 在空 region / buffer 尾会留下空条目，这里有意
  跳过）。

## 2. 命令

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

### 2.1 连续 kill 合并（Emacs 语义）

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

### 2.2 yank-pop

- 只有紧跟在 `yank` / `yank-pop` 之后、且以下条件全部成立时才有效：同一 buffer、
  point 仍是上次插入的末尾、插入区间文本未变、ring 版本未变。否则报
  `Previous command was not a yank`（Emacs 会退化成交互式 `yank-from-kill-ring`，
  这里没有该命令）。
- 依次取更旧的一项（index + 1），到末尾回绕到 0；每次替换后更新会话。
- ring 只有一项时提示 `Kill ring has only one entry`，不改 buffer。
- 替换后 point 停在新文本末尾，mark 停在新文本起点。

### 2.3 undo

- 每条 kill 命令各自一个 undo 组（命令循环统一 boundary）。
- `yank` 与随后的 `yank-pop` 共享一个 undo 组：`run-command` 对 `yank-pop` 跳过
  `undo-boundary`，所以 `C-y M-y C-x u` 一次撤掉整段 yank。
- Emacs 的 `kill-append-merge-undo`（把 append 合并进上一条 kill 的 undo 组）没有
  实现；这里连续 kill 仍各自一组。
- 通过 `M-x yank-pop` 调用时，`execute-extended-command` 自己的 boundary 已经切开了
  上一组；这是已知边界，不影响按键路径。

## 3. 与 Emacs 的差异

- 没有 text properties / `yank-handler`，因此 yank 后不恢复字体、只恢复文本。
- `M-y` 的有效性检查比 Emacs 更严格：除了命令顺序，还要求 buffer 和插入区间
  未被改动；不满足时提示 `Previous command was not a yank`。
- 空字符串 kill 会被忽略；Emacs 31 在 buffer 尾按 `M-d` 会往 ring 里放一个空串。
- `kill-region` 杀完直接清掉 mark（用于模拟 Emacs 的 deactivate），而不是保留一个
  inactive mark。
- 没有 `kill-transform-function`、`save-interprogram-paste-before-kill`、
  `kill-append-merge-undo`、系统剪贴板集成。
