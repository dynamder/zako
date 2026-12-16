# 日常编辑：移动、修改、搜索与窗口

这一章按任务组织常用操作：怎么移动光标、插入删除、撤销、选择与复制粘贴、搜索替换、
管理 buffer 和窗口，以及用 `M-x` 和帮助命令查漏补缺。所有快捷键都是 `lisp/core/init.scm`
和各功能模块里真实注册的命令；记不住快捷键时，都可以用 `M-x 命令名` 执行，用
`C-c h k` 查某个键，用 `C-c h f` 查命令。

下面把光标所在位置叫作 **point**（有些地方也直接叫光标）。移动和删除以“字符簇”
（grapheme cluster）为单位：一个带组合音标的字母或一个 emoji 不会被从中间拆开。

## 1. 移动光标

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-f` / `Right` | `forward-char` | 向右移动一个字符 |
| `C-b` / `Left` | `backward-char` | 向左移动一个字符 |
| `C-n` / `Down` | `next-line` | 到下一行 |
| `C-p` / `Up` | `previous-line` | 到上一行 |
| `C-a` | `move-beginning-of-line` | 到行首 |
| `C-e` | `move-end-of-line` | 到行尾 |
| `M-f` | `forward-word` | 向前（向 buffer 末尾方向）移动一个词 |
| `M-b` | `backward-word` | 向后（向 buffer 开头方向）移动一个词 |
| `M-<` | `move-beginning-of-buffer` | 到 buffer 开头 |
| `M->` | `move-end-of-buffer` | 到 buffer 结尾 |
| `C-v` | `scroll-up` | 向下翻一屏 |
| `M-v` | `scroll-down` | 向上翻一屏 |
| `C-l` | `recenter` | 把当前行滚动到窗口中部 |

zako 目前没有 soft wrap（软换行）：长行不会在屏幕边缘折行，而是在窗口内水平截断并随
光标横向滚动。`C-v` 是一次翻一屏，不是滚动一行。

## 2. 插入、删除与换行

| 按键 | 命令 | 动作 |
|---|---|---|
| 普通字符 | `self-insert` | 在 point 处插入字符 |
| `C-d` | `delete-char` | 删除 point 处的一个字符 |
| `Backspace` / `C-h` | `delete-backward-char` | 删除 point 前的一个字符 |
| `Enter` | `newline` | 在 point 处换行；在 scm-mode 里代码上下文中自动缩进 |
| `C-j` | `newline-and-indent` | 换行并缩进；在 scm-mode 的代码上下文里总是缩进（不依赖 `electric-indent-mode`） |
| `Tab` | `indent-for-tab-command` | 有缩进函数时缩进当前行，否则插入制表符 |
| `C-k` | `kill-line` | 删除到行尾；若行尾只剩下空格/制表符，连换行一起删除 |
| `M-d` | `kill-word` | 删除到下一个词尾（包含中间的空白） |
| `M-Backspace` | `backward-kill-word` | 向前删除到上一个词首（包含中间的空白） |

`C-x i`（`insert-file`）可以把另一个文件的内容插入到 point 处。`C-k`、`M-d` 和
`M-Backspace` 不是普通删除，而是把删掉的文本放进**剪切环**（kill ring），之后可以用
`C-y` 取回来，见下一节。

在 scm-mode 里，`Enter`、`Tab` 和 `M-;` 有专门的缩进和注释行为，详见
[用 scm-mode 写 Scheme](tutorial-scheme.md)。

## 3. 撤销与重做

- 撤销：`C-x u`（`undo`）。连续按可以一步步回退。
- 重做：没有默认快捷键，用 `M-x redo`。

每次命令一般会开启一个新的撤销组；连续输入的一串普通字符会合并成一组，所以按一次
`C-x u` 通常会一次撤掉刚打的一整段文字。`C-y` 后紧跟的 `M-y` 也共享同一组撤销。
`query-replace` 里每次替换各自一组。

zako 只绑定了 `C-x u` 作为撤销键；`C-/`、`C-_` 在不少终端里会被改写成别的控制键，
因此没有默认绑定。

## 4. 选择区域、复制、剪切与粘贴

先设置 mark（标记），再移动 point，两者之间的文本就是活动的**选区**（region）。选区
会高亮显示，mode line 会显示 `R:字符数`。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-@`（通常 `Ctrl+Space`） | `set-mark-command` | 在当前 point 设置 mark，底部显示 `Mark set` |
| `C-w` | `kill-region` | 剪切 mark 到 point 之间的文本，并清掉 mark |
| `M-w` | `copy-region` | 复制 mark 到 point 之间的文本，不删除原文 |
| `C-y` | `yank` | 把最近一次 kill/保存的文本粘贴到 point 处 |
| `M-y` | `yank-pop` | 紧跟在 `C-y`/`M-y` 之后，把刚粘贴的文本换成更旧的一条 |
| `C-M-w` | `append-next-kill` | 让下一条 kill 命令接在上一条后面合并 |

选区的两个端点谁在前都可以：mark 在 point 前面是正向选区，point 在 mark 前面是反向
选区，`C-w` 和 `M-w` 都按两端的实际顺序处理。没有 mark 时按 `C-w` 或 `M-w` 会提示
`No mark set`；空选区剪贴会提示 `Nothing to kill` / `Nothing to copy`。在普通编辑
状态下按 `C-g`（`keyboard-quit`）会清空按键前缀并清除 mark；在提示行里按 `C-g` 只
取消当前输入。`C-w` 剪切成功后也会清除 mark。

**剪切环**（kill ring）是所有 buffer 共用的一份文本历史，默认最多保留 120 条。下面
这些动作都会往剪切环里放文本：

- `C-w`（剪切选区）；
- `C-k`、`M-d`、`M-Backspace`（kill 系列删除）；
- `M-w`（复制选区，也会保存进剪切环）。

连续执行多条 kill 命令时，文本会自动合并成同一条历史；方向决定拼接在开头还是结尾。
例如连续按 `C-k` 会把多行合成一条，连续按 `M-Backspace` 会把词按原顺序拼回去。如果
中间隔了非 kill 命令，可以先用 `C-M-w` 再执行下一条 kill，让它继续合并。

`C-y` 会把最近一条插到 point 处，并把 mark 设在插入起点；紧接着按 `M-y` 会循环换成
更旧的一条，到末尾后回绕。`M-y` 只在上一条命令是 `C-y`/`M-y` 且插入内容没有被改动时
有效，否则会提示 `Previous command was not a yank`。如果剪切环里只有一条，也会提示
`Kill ring has only one entry`。

剪切环是编辑器内部的历史，**不会写入系统剪贴板**；寄存器、矩形操作目前也没有实现。
完整的合并与边界规则见 [kill ring：剪切、复制与 yank](kill-ring.md)。

## 5. 搜索：增量查找

- `C-s`（`isearch-forward`）从 point 开始向前增量搜索。
- `C-r`（`isearch-backward`）从 point 开始向后增量搜索。
- `C-M-s` / `C-M-r` 是向前/向后的**正则表达式**增量搜索，对应的兜底命令是
  `M-x isearch-forward-regexp` 和 `M-x isearch-backward-regexp`。

搜索过程中：

- 直接输入字符会追加到搜索词，匹配立即更新并高亮；`Backspace` 删除搜索词的最后一个
  字符。如果上次搜索过，进入搜索时会带着上次的词并直接定位。
- `C-s` / `C-r` 重复搜索并切换方向；搜索不到时会自动从 buffer 开头或结尾回绕，底部
  提示里出现 `[Wrapped]`。
- 成功后，向前搜索把 point 放在匹配开头，向后搜索把 point 放在匹配结尾；`Enter` 接受
  当前匹配并保留 point。
- `C-g` 取消搜索，把 point 恢复到开始搜索时的位置；`Esc` 效果相同。
- 匹配高亮：当前匹配用亮色背景，当前可见范围内的其他匹配用灰色背景，失败时最后一次
  成功的匹配变红；退出搜索时全部清除。可见范围内超过 1000 个匹配时，其余不再高亮。
- 搜索期间按其他命令键（如 `C-f`、`M-x`）会被忽略并显示 `Key ignored`，不会退出搜索。

搜索是 smart-case（智能大小写）：查询全是小写时忽略大小写，只要查询里出现大写字母
就精确匹配大小写。正则表达式使用 Rust 的 `regex` 语法，支持字符类、`\b`、`(?m)` 等，
但**不支持反向引用和 lookaround**；输入到一半的非法模式会提示错误，补全成合法模式后
自动恢复。搜索只作用于当前 buffer，不会修改 buffer，也不产生撤销记录。完整行为见
[搜索：在当前 buffer 里增量查找](isearch.md)。

## 6. 替换：query-replace

- `M-%`（`query-replace`）逐个替换普通字符串。
- `C-M-%`（`query-replace-regexp`）逐个替换正则表达式匹配。
- 终端发不出组合键时用 `M-x query-replace` / `M-x query-replace-regexp`。

替换从 point 开始向前进行，到 buffer 末尾结束，**不会自动回绕**。命令会依次在底部
询问要查找的文本（`Query replace: `）和替换成的文本（`Query replace FROM with: `）；
被查找的文本为空时取消，替换成的文本可以为空（相当于删除）。

每个匹配停下时，底部显示提示并高亮当前匹配，可以按：

| 按键 | 动作 |
|---|---|
| `y` / `Space` | 替换当前匹配，继续下一个 |
| `n` / `Backspace` | 跳过当前匹配，继续下一个 |
| `!` | 替换当前及之后所有匹配，不再逐个询问 |
| `.` | 替换当前匹配后退出 |
| `q` / `Enter` | 直接退出，point 停在当前匹配末尾 |
| `?` | 在底部显示一行按键帮助 |
| `C-l` | recenter，然后继续当前匹配 |
| `C-g` | 取消替换并移除高亮 |

已经完成的替换会保留在 buffer 里；按 `q`/`C-g` 只是停止后续替换，可以用 `C-x u`
逐步撤销（每次替换是独立的撤销组）。不支持的键（如 `,`、`^`、`u`、`e`、`d`）会提示
`Key not supported` 并继续当前匹配；其他未知键会退出替换。

**普通字符串替换会保持大小写**（仅当查找文本全小写时）：查找 `foo`、替换成 `bar`
时，`FOO` 变成 `BAR`，`Foo` 变成 `Bar`，混合大小写保持原样；查找文本里含大写则精确
匹配，不改写替换内容。**正则替换不做大小写保持**，替换串支持 `\&`（整个匹配）、
`\1` 到 `\9`（捕获组）、`\\`（反斜杠）和 `\?`（问号）；其他转义或越界组号会报错。
正则模式同样不支持反向引用和 lookaround。完整规则和与 Emacs 的差异见
[替换：query-replace 与 regexp](query-replace.md)。

## 7. 缓冲区（buffer）

一个 buffer 就是内存里的一份文本。打开过的文件、`*scratch*`、`*Help*`、`*Manual*`
都是 buffer；切换 buffer 不会丢掉未保存的内容。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-x C-f` | `find-file` | 打开文件；不存在则新建空 buffer |
| `C-x b` | `switch-to-buffer` | 切换 buffer；输入不存在的名字会新建一个 buffer |
| `C-x k` | `kill-buffer` | 关掉 buffer |

- `C-x b` 的提示行是 `Switch to buffer: `，可以用 `Tab` 补全已有 buffer 名的前缀。
  直接用键盘输入一个不存在的名字并回车，会新建并切换过去；新 buffer 会按名字推断一次
  模式，例如 `foo.scm` 会进入 Scheme 模式。输入空行取消。
- `C-x k` 的提示行是 `Kill buffer: `，同样支持前缀补全。关掉一个修改过但没保存的
  buffer 时，会先问 `Buffer 名字 modified; kill anyway? (y/n) `，回答以小写 `y`
  开头才真正删掉，否则保留。关掉当前显示的 buffer 后，窗口会切换到另一个可用 buffer；
  如果没有其他 buffer，会新建一个 `*scratch*`。
- 新建一个不关联文件的临时 buffer 后编辑，不会写盘；用 `C-x C-w` 指定路径保存。

## 8. 窗口（window）

窗口是屏幕上一块显示某个 buffer 的区域。默认只有一个窗口；分屏后每个窗口都有自己的
文本区和 mode line。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-x 2` | `split-window-below` | 在当前窗口下方再分一个窗口，并选中新窗口 |
| `C-x 3` | `split-window-right` | 在当前窗口右侧再分一个窗口，并选中新窗口 |
| `C-x o` | `other-window` | 在窗口之间循环切换选中的窗口 |
| `C-x 0` | `delete-window` | 关闭当前选中的窗口 |
| `C-x 1` | `delete-other-windows` | 只保留当前窗口，关掉其他所有窗口 |

分屏后两个窗口一开始显示同一个 buffer，看的是同一份文本；在某个窗口里用 `C-x b`
切换 buffer，只会改变该窗口显示的 buffer，另一个窗口保持原来的。不能删掉最后一个
窗口，此时会报 `cannot delete the last window`；要回到单窗口用 `C-x 1` 或先切到要
保留的窗口。终端窗口太小放不下两个窗口时，分屏命令会直接不执行，窗口数量保持不变。

## 9. M-x 命令面板与前缀补全

`M-x`（`execute-extended-command`）用来按名字执行任何已注册命令，适合忘记快捷键的
时候：

1. 按 `M-x`，底部出现 `M-x `。
2. 输入命令名，例如 `redo`、`query-replace`、`view-messages`。
3. `Tab` 会做前缀补全：只有一个候选时补全全名，有多个候选时补全公共前缀，没有匹配
   显示 `No match`，公共前缀没有进展显示 `Incomplete`。这里**没有候选列表和循环
   选择**，也没有代码补全。
4. 按 `Enter` 执行；输入空行或按 `C-g` 取消；名字不存在时显示 `No command: 名字`。

同样的前缀补全也用于 `C-x b`、`C-x k`、`C-c h f` 等会列出候选的提示；文件路径、
搜索词和替换词输入框不做补全。注意命令名要输入对，例如是 `find-file` 而不是
`open-file`。

## 10. 帮助与查看消息

| 按键 | 命令 | 用途 |
|---|---|---|
| `F1` / `C-c h h` | `help-for-help` | 打开帮助入口 `*Help*` |
| `C-c h i` | `doc-open-manual` | 打开内置手册 `*Manual*` |
| `C-c h f` | `describe-command` | 输入命令名，查看说明和绑定 |
| `C-c h k` | `describe-key` | 输入按键写法（如 `C-x C-s`），查看对应命令 |
| `C-c h a` | `apropos` | 按名字或说明里的关键词搜索命令 |
| `C-c h b` | `describe-bindings` | 列出当前局部 map 和全局 map 的键位 |
| `M-x view-messages` | `view-messages` | 打开 `*messages*` 查看最近的消息 |

在 `*Help*` 或描述命令打开的帮助 buffer 里，按 `q` 返回原来的 buffer，按 `?` 再次
显示帮助入口。手册 `*Manual*` 的常用键是：`n`/`p` 下一节/上一节，`u` 上一层，`m`
回菜单，`g` 输入名字跳转，`Enter` 跟随光标处链接，`Tab`/`S-Tab` 跳下一个/上一个
链接，`l` 返回上一个查看的节点，`s` 在手册内搜索，`q` 退出并回到原来的 buffer。

出错时底部会以错误样式显示说明（命令抛出的错误会写成 `Error: ...`），按任意键继续
编辑即可；想回头再看可以用 `M-x view-messages`。按错前缀或遇到未绑定按键只会提示
`... is undefined`，不会破坏当前文本。
