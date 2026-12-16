# 核心编辑

这一章覆盖日常编辑最常用的键位：移动、修改、撤销、选区与剪切环、搜索替换，以及
buffer 和 window 操作。完整规则和边界情况在各功能文档和手册里；记不住快捷键时，
可以随时用 `M-x 命令名` 执行，或用 `C-c h k` / `C-c h f` 查键和命令。

移动和删除以字符簇（grapheme cluster）为单位，一个带组合音标的字母或一个 emoji
不会被从中间拆开。

## 1. 移动光标

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-f` / `Right` | `forward-char` | 向右一个字符 |
| `C-b` / `Left` | `backward-char` | 向左一个字符 |
| `C-n` / `Down` | `next-line` | 下一行 |
| `C-p` / `Up` | `previous-line` | 上一行 |
| `C-a` | `move-beginning-of-line` | 到行首 |
| `C-e` | `move-end-of-line` | 到行尾 |
| `M-f` / `M-b` | `forward-word` / `backward-word` | 前移 / 后移一个词 |
| `M-<` / `M->` | `move-beginning-of-buffer` / `move-end-of-buffer` | 到 buffer 开头 / 结尾 |
| `C-v` / `M-v` | `scroll-up` / `scroll-down` | 向下 / 向上翻一屏 |
| `C-l` | `recenter` | 把当前行滚动到窗口中部 |

zako 目前没有 soft wrap：长行在窗口边缘截断，并随光标横向滚动。

## 2. 插入、删除与换行

| 按键 | 命令 | 动作 |
|---|---|---|
| 普通字符 | `self-insert` | 在 point 处插入 |
| `C-d` | `delete-char` | 删除 point 处的一个字符 |
| `Backspace` / `C-h` | `delete-backward-char` | 删除 point 前的一个字符 |
| `Enter` | `newline` | 换行；scm-mode 在代码上下文中自动缩进 |
| `C-j` | `newline-and-indent` | 换行并缩进 |
| `Tab` | `indent-for-tab-command` | 缩进当前行，没有缩进函数时插入制表符 |
| `C-k` | `kill-line` | 删除到行尾；行尾只剩空白时连同换行一起删除 |
| `M-d` | `kill-word` | 删除到下一个词尾 |
| `M-Backspace` | `backward-kill-word` | 向前删除到上一个词首 |
| `C-x i` | `insert-file` | 把另一个文件的内容插入 point 处 |

`C-k`、`M-d` 和 `M-Backspace` 会把删掉的文本放进**剪切环**（kill ring），之后
可以用 `C-y` 取回来。scm-mode 的缩进和注释键见 [Scheme 与扩展](tutorial-extend.md)。

## 3. 撤销与重做

- 撤销：`C-x u`（`undo`），连续按可以一步步回退。
- 重做：`M-x redo`。

每条命令通常形成一个撤销组；连续输入的一串普通字符会合并成一组，所以一次
`C-x u` 通常撤掉刚打的一整段文字。

## 4. 选区、复制、剪切与粘贴

先按 `C-@`（通常 `Ctrl+Space`）设置 mark，再移动 point，两者之间的文本就是活动
选区（region）。选区会高亮，mode line 会显示 `R:字符数`。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-@` | `set-mark-command` | 在 point 设置 mark，底部显示 `Mark set` |
| `C-w` | `kill-region` | 剪切选区，并清除 mark |
| `M-w` | `copy-region` | 复制选区，不删除原文 |
| `C-y` | `yank` | 把最近一条剪切/复制的内容粘贴到 point 处 |
| `M-y` | `yank-pop` | 紧跟 `C-y`/`M-y` 后，换成更旧的一条历史 |
| `C-M-w` | `append-next-kill` | 让下一条 kill 命令接在上一条后面合并 |
| `C-k` / `M-d` / `M-Backspace` | kill 系列 | 删除并放入剪切环 |

剪切环是所有 buffer 共用的一份文本历史，默认最多 120 条；它不是系统剪贴板。连续
执行 kill 命令会把文本自动合并成一条历史。在普通编辑状态下按 `C-g` 会清空按键
前缀并清除 mark；`C-w` 成功后也会清除 mark。没有 mark 时按 `C-w`/`M-w` 会提示
`No mark set`。完整的合并规则见 [kill ring](kill-ring.md)。

## 5. 搜索与替换

### 增量搜索

- `C-s`（`isearch-forward`）/ `C-r`（`isearch-backward`）：向前 / 向后增量搜索。
- `C-M-s` / `C-M-r`：向前 / 向后的正则表达式搜索；终端发不出组合键时用
  `M-x isearch-forward-regexp` / `M-x isearch-backward-regexp`。

输入字符会立即更新匹配并高亮；`Backspace` 删除搜索词的最后一个字符；`C-s`/`C-r`
重复搜索并切换方向，找不到时自动回绕并提示 `[Wrapped]`；`Enter` 接受当前匹配；
`C-g` 或 `Esc` 取消并把 point 恢复到搜索开始处。搜索是 smart-case：查询全小写时
忽略大小写，含大写时精确匹配。搜索只作用于当前 buffer，不修改文本。完整行为见
[增量搜索](isearch.md)。

### 逐个替换

- `M-%`（`query-replace`）：逐个替换普通字符串。
- `C-M-%`（`query-replace-regexp`）：逐个替换正则表达式；也可用
  `M-x query-replace` / `M-x query-replace-regexp`。

命令依次询问查找文本和替换文本，从 point 向前进行到 buffer 末尾，不自动回绕。
每个匹配处按：

| 按键 | 动作 |
|---|---|
| `y` / `Space` | 替换当前匹配并继续 |
| `n` / `Backspace` | 跳过当前匹配 |
| `!` | 替换当前及之后所有匹配 |
| `.` | 替换当前匹配后退出 |
| `q` / `Enter` | 退出，point 停在当前匹配末尾 |
| `C-g` | 取消后续替换 |

每次替换是独立的撤销组，可以用 `C-x u` 逐步撤销。普通字符串替换在查找文本全小写
时会保持大小写（`foo` → `bar` 会把 `FOO` 变成 `BAR`）。正则语法与完整规则见
[替换](query-replace.md)。

## 6. buffer 与 window

**buffer** 是内存里的文本；**window** 是显示某个 buffer 的视口；整个终端界面是
**frame**（当前只有一个）。概念关系见 [开始使用](tutorial-start.md)。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-x C-f` | `find-file` | 打开文件；不存在则新建关联该路径的空 buffer |
| `C-x b` | `switch-to-buffer` | 切换 buffer；输入不存在的名字会新建一个 buffer |
| `C-x k` | `kill-buffer` | 关掉 buffer；未保存时会先确认 |
| `C-x 2` | `split-window-below` | 在下方分出一个新 window，并选中它 |
| `C-x 3` | `split-window-right` | 在右侧分出一个新 window，并选中它 |
| `C-x o` | `other-window` | 在 window 之间循环切换 |
| `C-x 0` | `delete-window` | 关闭当前 window（不能关掉最后一个） |
| `C-x 1` | `delete-other-windows` | 只保留当前 window |

`C-x b` 和 `C-x k` 的提示行支持 `Tab` 前缀补全；`C-x b` 输入新名字并回车会新建
buffer，并按名字推断模式（如 `foo.scm` 进入 Scheme 模式），输入空行取消。分屏后
两个 window 最初显示同一个 buffer；在某个 window 里切换 buffer 只影响它自己。
终端太小放不下两个 window 时，分屏命令不会执行。`C-x o` 切换选中的 window，
也就决定了当前的 buffer 和 mode line。

## 7. M-x 与迷路时

`M-x`（`execute-extended-command`）按名字执行任何已注册命令：输入命令名后按
`Tab` 做前缀补全，`Enter` 执行，空行或 `C-g` 取消。命令名不存在时显示
`No command: 名字`；路径、搜索词和替换词输入框不做补全。

| 按键 | 命令 | 用途 |
|---|---|---|
| `F1` / `C-c h h` | `help-for-help` | 打开帮助入口 `*Help*` |
| `C-c h i` | `doc-open-manual` | 打开内置手册 `*Manual*` |
| `C-c h k` | `describe-key` | 输入按键写法，查看对应命令和说明 |
| `C-c h f` | `describe-command` | 输入命令名，查看说明和绑定 |
| `C-c h a` | `apropos` | 按名称或说明里的关键词搜索命令 |
| `C-c h b` | `describe-bindings` | 列出当前局部和全局键位绑定 |
| `M-x view-messages` | `view-messages` | 打开 `*messages*` 查看最近的消息和报错 |

迷路时先按 `C-g` 取消当前操作；按了未绑定的键只会提示 `... is undefined`，不会
插入奇怪字符；出错信息显示在最底部，也可以用 `M-x view-messages` 回看。下一步读
[Scheme 与扩展](tutorial-extend.md)，在 scm-mode 里编辑和运行 Scheme。
