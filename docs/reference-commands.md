# zako 命令参考

本文列出 `lisp/core` 中注册的全部命令、默认键位、交互行为，以及命令、键位、小缓冲和回显相关的 Scheme API。底层 `%` 原语见[原语参考](reference-primitives.md)，Scheme 用户态模块 API 见 [Scheme API 参考](reference-scheme-api.md)。

## 命令模型

### 注册与命令表

命令是键位表中保存的 Scheme symbol，运行时由 `lisp/core/commands.scm` 中的 `handle-key` 解析（由 `command-loop.scm` 的事件循环驱动），再交给 `run-command` 执行。命令表 `*commands*` 位于 `lisp/core/vars.scm`，每项是 `(symbol doc function)` 列表：

- `(register-command! symbol doc [function])` 注册或覆盖命令，返回 `symbol`。提供 `function` 时直接保存函数值（模块内定义的绑定不会因名字改写而丢失）；省略时 `command-lookup` 会退回 `(eval symbol)` 解析顶层绑定。
- `(command-lookup symbol)` 返回命令函数或 `#f`；`(command-doc symbol)` 返回文档字符串或 `#f`。
- `(command-symbols)` 返回命令 symbol 列表；`(command-names)` 返回对应字符串列表。新注册的命令排在前面。
- `(define-command name doc body ...)` 宏：定义零参数函数 `(name)` 并调用 `register-command!` 注册同名命令。重新求值即可让 `M-x` 和已有键位调用到新函数。

```scheme
(define-command hello "Say hello."
  (message "hello"))

(define-key global-map (kbd "C-c h e") 'hello)
```

### 调度与生命周期

`run-command` 的执行顺序（`commands.scm`）：

1. 若命令不是 `yank-pop`，调用 `undo-boundary`，所以默认每条命令形成一个独立撤销边界；连续 `self-insert` 由 `self-insert-key` 特判合并。
2. 调用 `clear-echo`；把 `*this-command*` 设为当前命令 symbol。
3. 通过 `command-lookup` 取函数。找不到时 `message "Unknown command: ..."`。
4. 找到时在 `with-handler` 内无参调用。出错时先 `minibuffer-finish`，若错误文本为 `"Quit"` 则 `message "Quit"`，否则 `error-message "Error: ..."`。
5. 最后把 `(this-command)` 写入 `*last-command*`。`execute-extended-command` 内部再次调用 `run-command`，因此保留内层命令；kill 命令会把 `this-command` 归一化为 `kill-region`，于是下一次 `last-command` 为 `kill-region`。

相关变量与函数：

- `(this-command)` / `(last-command)` 读取当前/上一条命令 symbol。
- `(record-command! command)` 同时把 `*this-command*` 和 `*last-command*` 设为 `command`，返回 `command`；供程序化调用和测试模拟连续命令。
- `(run-command command)` 返回非固定值（最后写入 `*last-command*`），命令的返回值通常通过副作用和回显观察。
- `(running?)` / `(set-running! value)` 读取/设置命令循环运行标志；`zako-quit` 调用 `(%quit!)` 并设为 `#f`。
- `(handle-event event)` 处理一轮输入事件：`key`（仅当 `key-triggers-command?` 为真）、`resize`、`paste`（只读检查、撤销边界、插入、记录 `paste`）、`quit`、`interrupt`；`focus`/`mouse` 忽略。
- `(handle-key key)` 清除回显，拼接当前 `key-prefix` 与 `key`，用 `lookup-key-exact` 查完整序列；命中则清空前缀并 `run-command`；是某个更长绑定的前缀则更新前缀并回显 `"<prefix> -"`；否则清空前缀，若无待定前缀且 `self-insert-key` 成功插入则记录 `self-insert-command`，否则回显 `"<key> is undefined"`。
- `command-loop`（`command-loop.scm`）在启动时关闭残留 minibuffer、清空 key prefix，随后循环 `next-event` → `handle-event` → 运行 `post-command-hook` → `refresh-modelines`，直到 `running?` 为 `#f`。
- `self-insert-key` 对只读 buffer 只回显保护消息并返回 `#t`；普通可打印键经 `self-insert` 插入，并让连续 `self-insert-command` 共享撤销组。

### 交互命令与业务函数

带提示或读键的命令大多把界面部分放在 `*-interactive` 包装函数，注册命令时绑定包装函数，而业务函数保留显式参数，方便脚本和测试直接调用。主要拆分如下：

| 命令（注册函数） | 业务函数与精确契约 |
|---|---|
| `find-file` → `find-file-interactive` | `(find-file path)`：展开路径；目标是目录时交给 `dish-open` 打开 Dish 列表，否则访问文件、执行 `set-auto-mode` 并回显 `"Opened <buffer-name>"`。交互版用 `completing-read-provider` 与文件路径候选读 `"Find file: "`（目录候选带结尾 `/`），空串回显 `"Cancelled"`。打开失败的错误向调用方传播。 |
| `save-buffer` → `save-buffer-interactive` | 业务入口有 `(save-current-buffer . options)`（当前 buffer 有文件名时保存，可选第一个参数为 force，回显 `"Wrote <file>"`，返回写入字节数；无文件名返回 `#f`；错误传播）和 `(save-buffer-object buffer path . options)`（有文件名走 `%buffer-save!`/`%buffer-save-force!`；成功回显并返回 `#t`；磁盘文件已变化返回 `(stale buffer)`；无文件名且 `path` 为空返回 `#f`；否则另存为并回显 `"Wrote <path>"` 返回 `#t`）。交互版遇到 stale 会读 `"File changed on disk; save anyway? (y/n) "`，以 `y` 开头才强制保存；其他保存错误经 `error-message` 回显并返回 `#f`；无文件名时转去读 `"Write file: "`。 |
| `write-file` → `write-file-interactive` | `(write-file path)`：调用 `save-buffer-to-file` 写入并回显 `"Wrote <path>"`（`save-buffer-to-file` 返回写入字节数）；若当前是 `fundamental-mode` 则重新 `set-auto-mode`，`write-file` 自身返回该判断的结果。交互用文件路径补全提示 `"Write file: "`，空串取消。 |
| `insert-file` → `insert-file-interactive` | `(insert-file path)` → `insert-file-contents`：在 point 插入文件内容，回显 `"Inserted <path>"`，返回原生插入结果（插入文本末尾的字符位置）。交互用文件路径补全提示 `"Insert file: "`。 |
| `switch-to-buffer` → `switch-to-buffer-interactive` | `(switch-to-buffer name)`：查找已有 buffer，否则新建并猜测 auto-mode，切换后回显 `"Switched to <name>"`。交互用 `completing-read` 读 `"Switch to buffer: "`，补全表为 `(buffer-names)`。 |
| `kill-buffer` → `kill-buffer-interactive` | `(kill-buffer name)`：不存在回显并返回 `#f`；已修改时只回显 `"Buffer <name> modified; kill anyway?"` 并返回 `#f`；否则调用 `(kill-buffer-force name)`（清 buffer-local 后杀掉，回显 `"Killed <name>"`，返回 `#t`）。交互版对已修改 buffer 读 `"Buffer <name> modified; kill anyway? (y/n) "`，以 `y` 开头才强制杀，否则回显 `not killed`。 |
| `save-buffers-and-quit` → `save-buffers-and-quit-interactive` | `(save-buffers-and-quit answer paths)`：无修改 buffer 时立刻退出并返回 `'quit`；`answer` 以 `y`（不区分大小写）开头时保存所有已修改 buffer，成功退出返回 `'quit`，失败/取消返回 `'canceled`，需要补路径返回 `(needs-path BUFFER)`，磁盘变化返回 `(stale BUFFER)`（由调用方确认，绝不静默覆盖）；非肯定回答直接退出返回 `'quit`。交互版用 `quit-answer-action` 把回答归类为 `'save`/`'discard`/`'cancel`，负责询问 `"Save modified buffers? (y/n) "`、补路径 `"Save buffer <name> to file: "`、stale 确认和丢弃确认（`discard-buffers-prompt`），拒绝时回显 `"Quit canceled"`。 |
| `execute-extended-command` → `execute-extended-command-interactive` | `(execute-extended-command name)`：把字符串转 symbol，存在则 `run-command`，否则回显 `"No command: <name>"`。交互用 `completing-read-provider "M-x "` 构造命令候选 item：value/label 为命令名，kind 为 `global-map` 中首个键位（无绑定为空），detail 为 `command-doc` 首行；空输入回显 `"Quit"`。 |
| `load-file` → `load-file-interactive` | `(load-file path)` → `load-scheme-file`：展开路径并检查加载深度后执行 `(load full)`；成功回显 `"Loaded <path>"`，失败经 `with-handler` 用 `error-message` 回显 `"Load error: ..."`。交互用文件路径补全提示 `"Load file: "`，初值为当前 buffer 的文件名（若有）。 |
| `describe-command` → `describe-command-interactive` | `(describe-command symbol)`：查 `command-doc` 与当前 local/global 键位，写入只读 `*Help*` buffer；无文档时回显 `"No command: ..."`。交互用 `completing-read "Describe command: "`。 |
| `apropos` → `apropos-interactive` | `(apropos query)`：在命令名和文档中做子串查找，把结果写入 `*Help*`（标题 `Apropos: <query>`，无结果写 `No matches`）。交互提示 `"Apropos: "`。 |
| `self-insert`（直接注册函数） | `(self-insert character)` 接受一个字符参数；按 `electric-pair-mode` 自动配对或跳过闭合符，否则 `insert`。它没有默认键位，正常键入由 `handle-key` 经 `self-insert-key` 调用，不经过 `run-command`。 |
| `lsp-request`（直接注册函数） | `(lsp-request method params)` 接受方法名和 JSON 字符串两个参数，等待请求任务并回显结果/错误，返回任务结果向量。不是零参交互命令，应通过 `M-x` 之外的脚本/扩展调用。 |

其余命令多为零参函数：直接调用即执行动作并返回各自结果（通常是 `message` 的字符串或 `#t`/`#f`），详见下文各表与业务 API。

### 错误与回显

- 命令执行中的 Scheme 错误由 `run-command` 的 `with-handler` 捕获并写入 error echo（`Error: ...`），不会终止命令循环；`"Quit"` 是特例，只显示 `Quit`。
- `(message text)` 追加到 `*messages*` 日志（保留最近 `*message-limit*` 条，默认 200），设置普通 echo，返回 `text`。
- `(error-message text)` 与 `message` 共用同一条日志路径（同样遵守 `*message-limit*`，保留最新 200 条、丢弃最旧），设置 error echo 标志（错误仍会 echo），返回 `text`。
- `(message* . parts)` 把各参数用 `value->string` 转字符串后直接拼接再调用 `message`。
- `(clear-echo)` 清空 echo；`(current-message)` 返回最近一条消息（无消息为空串）；`(messages-list)` 按最新在前的顺序返回日志列表。
- 交互提示循环被 `C-g` 或 `quit` 事件中止时抛出 `"Quit"`；命令级调用会把它显示为 `Quit`。

## 按键记法

- `kbd` 接受空白分隔的按键序列字符串，例如 `"C-x C-f"`、`"C-c v C-f"`、`"C-M-SPC"`、`"M-;"`，返回规范 chord 字符串的列表。
- 修饰键前缀大小写不敏感：`C-`/`Ctrl-`、`M-`/`Alt-`、`S-`/`Shift-`，可组合。带 `C-` 或 `M-` 的单个字母统一为小写。
- 命名键保持独立拼写：`Tab`、`Enter`（别名 `RET`/`Return`）、`Esc`（`Escape`）、`Backspace`（`BS`）、`Delete`（`DEL`）、`Insert`、`Home`、`End`、`PageUp`/`PgUp`、`PageDown`/`PgDn`、`Left`/`Right`/`Up`/`Down`、`F1` 等。`Enter` 不等于 `C-m`，`Tab` 不等于 `C-i`，`Esc` 不等于 `C-[`，因此这些 `C-` 组合可以单独绑定。
- 空格写作 `SPC` 或 `Space`；`C-SPC` 规范化为 `C-@`。解析失败的 token 会被跳过。
- 键位表的键是 `key-sequence-string` 生成的规范字符串（chord 之间单个空格），例如 `"C-x C-s"`；`lookup-key-exact` 按完整序列精确查找。

示例：

```scheme
(kbd "C-x C-f")              ; => ("C-x" "C-f")
(key-sequence-string (kbd "C-x C-f")) ; => "C-x C-f"
(lookup-key-exact "C-x C-s") ; => save-buffer
(lookup-key-exact "C-m")     ; => #f（默认未绑定）
```

## 键位表与相关 API

键位表是可变向量 `#(keymap ALIST)`，ALIST 的键是规范按键字符串、值是命令 symbol。`define-key` 原地修改向量，因此同一个 map 可按值传递而在各处共享修改；命令 symbol 在调用时由 `run-command` 解析，重新定义命令无需重绑键位。

- `(make-keymap)` 创建空键位表。
- `(keymap? map)`（顶层辅助）判断是否是键位表。
- `(keymap-entries map)` 返回 `(key . command)` 列表（最近定义的在前）。
- `(keymap-clear! map)` 清空条目。
- `(define-key map chords command)`：`chords` 是 `kbd` 返回的列表；map 不是键位表时抛 `"define-key expects a keymap"`；返回 `command`。
- `(lookup-key-exact key)`：`key` 是完整按键字符串；先查 buffer-local map，再查 `global-map`，返回命令 symbol 或 `#f`。
- `(key-prefix? key)`：判断 `key` 是否是当前 local 或 global 键位表中某条绑定的前缀（按 `"<key> "` 前缀匹配），返回布尔值。
- `global-map` 是全局键位表变量；`(local-keymap)`（顶层，未列入 provide）返回当前 buffer 的 local map 或 `#f`。
- `(use-local-map map)` 将 `map` 设为当前 buffer 的 `*local-keymap*` 并返回 `map`；`(clear-local-map)`（顶层，未列入 provide）恢复只用全局表（写回 `#f`）。
- `*local-keymap*` 是 buffer-local 变量，默认 `#f`。
- key prefix 状态：`(key-prefix)` 返回当前待定 chord 列表；`(set-key-prefix! value)` 设置它；`(current-key-prefix)`（顶层）是 `key-prefix` 的别名。`C-g`、`Esc` 或成功/失败匹配都会清空前缀。
- 顶层内部辅助（未列入 provide）：`keymap?`、`keymap-set!`、`keymap-lookup`、`keymap-prefix?` 分别检查 map、按字符串键写入、按字符串键查找、判断前缀。

```scheme
(define my-map (make-keymap))
(define-key my-map (kbd "C-c C-n") 'next-line)
(use-local-map my-map)
```

`scm-mode-setup` 在 `scm-mode-hook` 中安装 `scm-mode-map`；`doc-mode` / `help-mode` 分别安装自己的 local map。local map 只覆盖其中定义的键，其余按键回落到 `global-map`。

## 小缓冲与回显 API

- `(read-from-minibuffer prompt initial)`：把 `prompt + input` 写入 minibuffer window 的 buffer 并激活 minibuffer（提示行按下方共享换行规则渲染），进入嵌入式事件循环读取一行，按 `Enter` 结束并返回文本；按 `C-g`、`Esc` 或收到 `quit` 事件会关闭 minibuffer 并抛出 `"Quit"`。无候选来源。
- `(completing-read prompt initial table)`：同样的循环，使用通用补全框架；`table` 是字符串列表，先做前缀匹配，无前缀匹配时回退到子串匹配。
- `(completing-read-provider prompt initial provider)`：同上，但候选来源是 `provider`：`(provider input)` 返回候选 item（或字符串）列表；可用于动态来源（如文件路径、LSP）。`completing-read` 等价于传入静态 provider。
- `(minibuffer-complete text table)`：过滤以 `text` 为前缀的候选；无候选回显 `"No match"` 并返回原文本；唯一候选返回该候选；多个候选取公共前缀，公共前缀等于 `text` 时回显 `"Incomplete"` 返回 `text`，否则返回公共前缀。`table` 为空时直接返回 `text`。
- `(minibuffer-finish)`：关闭 minibuffer（清空 minibuffer buffer、取消激活并把高度恢复 1）。
- 提示行换行与候选列表：默认位置 `below-prompt`，在 minibuffer window 内提示行下方每行一个候选；提示行在 prompt 前显示 `%-6s ` 的 `cur/total` 计数（选中 prompt 时为 `*/total`，不可补全为 `!/total`）。**所有交互路径**的 minibuffer 提示行（普通 `read-from-minibuffer`、候选列表打开前、`below-prompt` 候选列表、`above-minibuffer` / `at-point` 载体）共享同一条换行规则（`prompt-line-layout` / `prompt-line-draw!`）：point 按显示列宽 `1 + prompt 宽 + input 宽` 计（宽字符 2 列，计数前缀不计入 point），达到 minibuffer 窗宽 80% 且整行显示宽度超宽时按显示列宽在字符边界显式换行（不拆宽字符），minibuffer 高度增长到提示行数（受 frame 高度限制，显示最后几行）；否则单行截断。**有意偏离 Emacs**：Emacs vertico 的 `(point)` 是字符位置语义，CJK 长输入下两者不同（80 列帧、`Pick: ` 提示且无计数前缀时 zako 自 38 个中文字符起换行，Emacs 要到 57 个字符才达到阈值），以显示列宽为准是为了输入尾部始终可见；ASCII 输入下一致。左列为候选名 + ` (kind)`（命令为首个键位），右列为 detail/docstring 首行并截断到 `min(80, 窗宽/2, 窗宽 - 左列宽 - 2)`（保证 `…` 在屏内）；配置入口（通常在用户 init 中设置）：`*completion-candidate-limit*` 默认 17，用 `(set-completion-candidate-limit! n)` 设置（正整数，否则抛 `completion candidate limit must be a positive integer: ...`），高度为提示行数 + 候选上限（受 frame 高度限制、有候选时只增不减），退出补全恢复高度 1；`*completion-popup-position*` 默认 `'below-prompt`，用 `(set-completion-popup-position! position)` 设为 `below-prompt`、`above-minibuffer`、`at-point` 或返回 `(x y width height)` / `#f` 的函数（未知值抛 `unknown completion popup position: ...`，函数返回非 rect/#f 抛 `completion popup position function must return a rect or #f`）；`above-minibuffer` / `at-point` 复用 floating 窗口 `*Completions*`（候选单列最多 8 行，提示行同样按共享规则换行），空间不足或会与 minibuffer 重叠时不弹窗且不报错。`below-prompt` 下 0 候选只保留提示行（可能多行，计数 `*/0` 或 `!/0`）；`completion-popup-rect` 对 `below-prompt` 返回候选区当前真实几何（跟随 minibuffer window 当前高度与 frame 缩放，无候选行时返回 `#f`），0 候选返回 `#f`。
- 循环中的按键（minibuffer 循环绕过 keymap，全部在循环内处理）：`Enter` 接受当前选中项或输入文本；`C-g`/`Esc` 取消（关闭候选列表并按 `"Quit"` 处理）；`Up`/`Down`/`C-p`/`C-n` 在有候选时循环选择并预览，无候选时浏览历史；`M-p`/`M-n` 始终浏览历史；`Tab` 补全公共前缀或在多候选时循环选择，`S-Tab` 反向循环；`C-g` 与 `Esc` 不修改历史。`Backspace` 删除最后一个字素；其他有字符的键追加到输入并重新过滤（`%key-char` 为空的控制键忽略）；`paste` 事件追加文本；`resize` 事件转发给 `%resize-frame!` 并更新候选列表。历史按 prompt 记录非空接受文本，接受时去重相邻重复项。
- 示例：

```scheme
(read-from-minibuffer "Find file: " "")
(completing-read "M-x " "" (command-names))
(message "Wrote buffer")
(error-message "Cannot save")
```

- `with-handler` 定义在 `lisp/core/handler.scm`（在 core 之前加载）：

```scheme
(with-handler
  (lambda (error) (error-message (value->string error)) #f)
  (do-something))
```

  它与 Steel 内置 `with-handler` 不同：基于 `call-with-exception-handler` 实现，handler 自身抛出的错误由内层处理器吞掉，不会终止 owner 线程。handler 正常返回的值成为 `with-handler` 的返回值；若需要调用方处理失败，请在 handler 中返回约定标记（例如 `#f` 或 `(list 'stale buffer)`）。

## 默认键位

所有默认绑定由 `init.scm` 的 `install-default-keymap` 装入 `global-map`；core 加载末尾调用 `zako-init` 完成初始化。用户 init 加载后，无文件参数的交互启动默认打开欢迎页 `*Welcome*`；在 init 中设置 `(set-welcome-page-enabled! #f)` 后停在 `*scratch*`。welcome-mode、scm-mode、dish-mode 与手册/帮助 buffer 另有独立 local map。

### 全局键位（`global-map`，`init.scm`）

| 分类 | 键位 | 命令 |
|---|---|---|
| 移动 | `C-f`、`Right` | `forward-char` |
| 移动 | `C-b`、`Left` | `backward-char` |
| 移动 | `C-n`、`Down` | `next-line` |
| 移动 | `C-p`、`Up` | `previous-line` |
| 移动 | `C-a` | `move-beginning-of-line` |
| 移动 | `C-e` | `move-end-of-line` |
| 移动 | `M-f` / `M-b` | `forward-word` / `backward-word` |
| 移动 | `M-<` / `M->` | `move-beginning-of-buffer` / `move-end-of-buffer` |
| 移动 | `C-v` / `M-v` / `C-l` | `scroll-up` / `scroll-down` / `recenter` |
| 跨 region 移动 | `C-c v C-f` / `C-c v C-b` | `forward-char-cross-region` / `backward-char-cross-region` |
| 跨 region 移动 | `C-c v C-n` / `C-c v C-p` | `next-line-cross-region` / `previous-line-cross-region` |
| 跨 region 移动 | `C-c v M-f` / `C-c v M-b` | `forward-word-cross-region` / `backward-word-cross-region` |
| 跨 region 移动 | `C-c v C-SPC`（规范写法 `C-c v C-@`） | `toggle-point-region` |
| 虚拟内容 | `C-c v i` / `C-c v v` / `C-c v r` | `insert-virtual-content` / `virtualize-region` / `realize-virtual-region` |
| 虚拟内容 | `C-c v t` / `C-c v d` | `toggle-virtual-region` / `delete-virtual-region` |
| 虚拟内容 | `C-c v n` / `C-c v p` | `next-virtual-region` / `previous-virtual-region` |
| 编辑 | `C-d` / `Backspace`、`C-h` | `delete-char` / `delete-backward-char` |
| 编辑 | `M-Backspace` | `backward-kill-word` |
| 编辑 | `Enter` / `C-j` / `Tab` | `newline` / `newline-and-indent` / `indent-for-tab-command` |
| 编辑 | `C-k` / `M-d` | `kill-line` / `kill-word` |
| 编辑 | `C-@` | `set-mark-command` |
| 编辑 | `C-M-w` | `append-next-kill` |
| 编辑 | `C-w` / `M-w` | `kill-region` / `copy-region` |
| 编辑 | `C-y` / `M-y` | `yank` / `yank-pop` |
| 文件与 buffer | `C-x C-f` / `C-x C-s` / `C-x C-w` | `find-file` / `save-buffer` / `write-file` |
| 文件与 buffer | `C-x i` / `C-x C-c` | `insert-file` / `save-buffers-and-quit` |
| 文件与 buffer | `C-x b` / `C-x k` | `switch-to-buffer` / `kill-buffer` |
| 文件与 buffer | `C-x d` | `dish` |
| 文件与 buffer | `C-x C-e` / `C-x u` / `C-x U` | `eval-last-sexp` / `undo` / `redo` |
| 窗口 | `C-x 2` / `C-x 3` | `split-window-below` / `split-window-right` |
| 窗口 | `C-x o` / `C-x 0` / `C-x 1` | `other-window` / `delete-window` / `delete-other-windows` |
| 搜索 | `C-s` / `C-r` | `isearch-forward` / `isearch-backward` |
| 搜索 | `C-M-s` / `C-M-r` | `isearch-forward-regexp` / `isearch-backward-regexp` |
| 替换 | `M-%` / `C-M-%` | `query-replace` / `query-replace-regexp` |
| 诊断 | `M-g n` / `M-g p` | `next-error` / `previous-error` |
| 杂项 | `C-c C-f` | `fold-toggle` |
| 杂项 | `M-x` | `execute-extended-command` |
| 杂项 | `M-.` | `lsp-goto-definition` |
| 杂项 | `C-c C-j` | `lsp-completion` |
| 帮助 | `C-c h i` / `C-c h t` / `C-c h s` | `doc-open-manual` / `tutorial-open` / `scheme-tutorial-open` |
| 帮助 | `C-c h f` / `C-c h k` / `C-c h a` / `C-c h b` | `describe-command` / `describe-key` / `apropos` / `describe-bindings` |
| 帮助 | `C-c h h`、`F1` | `help-for-help` |
| 取消 | `C-g`、`Esc` | `keyboard-quit` |

### `scm-mode-map`（`scm.scm`，仅在 scm-mode 生效）

| 键位 | 命令 |
|---|---|
| `C-j` | `newline-and-indent` |
| `M-;` | `comment-dwim` |
| `C-M-f` / `C-M-b` | `forward-sexp` / `backward-sexp` |
| `C-M-k` | `kill-sexp` |
| `C-M-a` / `C-M-e` / `C-M-h` | `beginning-of-defun` / `end-of-defun` / `mark-defun` |
| `C-M-SPC` | `mark-sexp` |
| `C-M-n` / `C-M-p` / `C-M-u` | `forward-node` / `backward-node` / `up-node` |
| `C-M-x`、`C-c C-e` | `eval-defun` |
| `C-c C-r` / `C-c C-b` | `eval-region` / `eval-buffer` |
| `C-c C-l` / `C-c C-k` / `C-c C-p` / `C-c C-i` | `load-current-file` / `check-parens` / `match-paren` / `indent-region` |
| `C-c C-t` / `C-c C-s` | `mark-textobject` / `mark-symbol` |
| `C-c C-f` | `fold-toggle` |
| `C-c C-h` / `C-c C-d` | `lsp-hover` / `diagnostics-list` |

### `dish-mode-map`（`dish.scm`，仅在 dish-mode 生效）

| 键位 | 命令 |
|---|---|
| `Enter` / `f` | `dish-open-entry` |
| `^` / `g` / `q` | `dish-up-directory` / `dish-refresh` / `dish-quit` |
| `m` / `u` / `d` | `dish-mark` / `dish-unmark` / `dish-flag-delete` |
| `Delete`、`Backspace` / `U` / `t` | `dish-unmark-backward` / `dish-unmark-all` / `dish-toggle-marks` |
| `x` / `D` | `dish-delete-flagged` / `dish-delete-current` |
| `C` / `R` / `+` | `dish-copy-current` / `dish-rename-current` / `dish-create-directory` |
| `s` / `w` | `dish-sort-cycle` / `dish-copy-filename-as-kill` |
| `SPC`、`n` / `p`、`S-SPC` | `next-line` / `previous-line` |
| `<` / `>` | `move-beginning-of-buffer` / `move-end-of-buffer` |

### `doc-mode-map`、`help-mode-map` 与 `tutorial-mode-map`（`doc.scm`）

- `doc-mode-map`：`n` `doc-next`、`p` `doc-prev`、`u` `doc-up`、`m` `doc-menu`、`g` `doc-goto-interactive`、`l` `doc-back`、`q` `doc-quit`、`s` `isearch-forward`、`e` `doc-edit-source`、`?` `doc-help`、`Enter` `doc-follow-link`、`Tab` `doc-next-link`、`S-Tab` `doc-prev-link`。
- `help-mode-map`：`q` `doc-quit`、`?` `help-for-help`。
- `tutorial-mode-map`：`PageDown`、`M-n` `tutorial-next`；`PageUp`、`M-p` `tutorial-prev`；`C-c q` `tutorial-quit`；其余键使用全局编辑 map。
- `welcome-mode-map`（`welcome.scm`）：`i` `doc-open-manual`、`t` `tutorial-open`、`s` `scheme-tutorial-open`、`?` `help-for-help`、`q` `welcome-quit`。
- `diagnostics-list-mode-map`（`diagnostics.scm`）：`Enter` `diagnostics-goto`、`n` `next-error`、`p` `previous-error`、`g` `diagnostics-list`、`q` `diagnostics-quit`。

## 命令列表

下表覆盖 `lisp/core/*.scm` 中通过 `register-command!` 注册的全部命令（含 `define-minor-mode` 生成的两个模式命令）。“未绑定”表示没有默认键位，只能通过 `M-x` 或程序化调用。

### 核心与全局命令（`commands.scm`，55 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `forward-char` | `C-f`、`Right` | 否 | 在当前 region 内前移一个字素。 |
| `backward-char` | `C-b`、`Left` | 否 | 在当前 region 内后移一个字素。 |
| `next-line` | `C-n`、`Down` | 否 | 下移一个可视行。 |
| `previous-line` | `C-p`、`Up` | 否 | 上移一个可视行。 |
| `move-beginning-of-line` | `C-a` | 否 | 移到行首（实现函数 `beginning-of-line`）。 |
| `move-end-of-line` | `C-e` | 否 | 移到行尾（实现函数 `end-of-line`）。 |
| `forward-word` | `M-f` | 否 | 前进一个词。 |
| `backward-word` | `M-b` | 否 | 后退一个词。 |
| `forward-char-cross-region` | `C-c v C-f` | 否 | 在显示空间前进一个字素，可进入/跨过相邻虚拟 region。 |
| `backward-char-cross-region` | `C-c v C-b` | 否 | 在显示空间后移一个字素，可跨过区域边界。 |
| `next-line-cross-region` | `C-c v C-n` | 否 | 向下一行并跨 region 移动。 |
| `previous-line-cross-region` | `C-c v C-p` | 否 | 向上一行并跨 region 移动。 |
| `forward-word-cross-region` | `C-c v M-f` | 否 | 在显示空间前进一个词并跨 region。 |
| `backward-word-cross-region` | `C-c v M-b` | 否 | 在显示空间后退一个词并跨 region。 |
| `toggle-point-region` | `C-c v C-SPC`（`C-c v C-@`） | 否 | 在虚拟内容边界两侧切换光标 region；无另一侧时回显 `No other region at point`。 |
| `move-beginning-of-buffer` | `M-<` | 否 | 跳到 buffer 开头（`beginning-of-buffer`）。 |
| `move-end-of-buffer` | `M->` | 否 | 跳到 buffer 末尾（`end-of-buffer`）。 |
| `scroll-up` | `C-v` | 否 | 当前窗口向前翻一屏（保留 2 行上下文）；point 滚出视区时移到新起始行并保留原 grapheme 列（clamp 到行尾）。 |
| `scroll-down` | `M-v` | 否 | 当前窗口向后翻一屏（保留 2 行上下文）；point 滚出视区时同样保留原 grapheme 列。 |
| `recenter` | `C-l` | 否 | 让 point 所在行居中；连续调用按中间/顶部/底部循环，其它命令会重置回中间（实现函数 `recenter-top-bottom`）。 |
| `self-insert` | 未绑定 | 否（函数带字符参数） | 插入一个字符并按 `electric-pair-mode` 处理配对；实际键盘输入由 `handle-key`/`self-insert-key` 调用。 |
| `delete-char` | `C-d` | 否 | 删除 point 处字符；到末尾回显 `End of buffer`。 |
| `delete-backward-char` | `Backspace`、`C-h` | 否 | 删除 point 前字符；`electric-pair-mode` 下可整对删除；到开头回显 `Beginning of buffer`。 |
| `newline` | `Enter` | 否 | 插入换行；在虚拟 region 中直接换行；否则按 `electric-indent-mode` 与缩进函数处理，遇到闭合分隔符时把闭合符留在新行并定位到 body 缩进列。 |
| `newline-and-indent` | `C-j`（全局及 scm-mode） | 否 | 插入换行并缩进；对闭合分隔符同样采用“闭合符留在行尾”的规则。 |
| `indent-for-tab-command` | `Tab` | 否 | 有 `indent-line-function` 时缩进当前行，否则插入制表符。 |
| `set-mark-command` | `C-@` | 否 | 在 point 设置 mark，回显 `Mark set`。 |
| `append-next-kill` | `C-M-w` | 否 | 把 `this-command` 设为 `kill-region`，使下一条 kill 追加到当前 kill ring 项；回显提示。 |
| `kill-region` | `C-w` | 否 | 剪切 mark 与 point 之间的 region；无 mark 回显 `No mark set`；跨虚拟内容报错；空 region 在可写检查后回显 `Nothing to kill` 并清 mark；只读/锁定报错。 |
| `copy-region` | `M-w` | 否 | 复制 region 到 kill ring（`last-command` 为 kill 时追加），回显 `Saved region`；无 mark/空 region/跨虚拟内容有对应消息或错误。 |
| `yank` | `C-y` | 否 | 在 point 插入 kill ring 最新项，设置 mark 为插入起点并记录 yank session；空 ring 报错 `Kill ring is empty`；只读/锁定报错。 |
| `yank-pop` | `M-y` | 否 | 在上一次 `yank`/`yank-pop` 后替换为更旧的 kill 项；前一条不是 yank、session 失效或 ring 只有一项时分别报错/提示。 |
| `kill-line` | `C-k` | 否 | 剪切到行尾；已在行尾时剪切换行符；空行/末尾有状态提示；连续 kill 追加；只读/锁定报错。 |
| `kill-word` | `M-d` | 否 | 向前剪切到下一个词尾；未移动时回显 `End of buffer`。 |
| `backward-kill-word` | `M-Backspace` | 否 | 向后剪切到上一个词首；未移动时回显 `Beginning of buffer`。 |
| `open-line` | 未绑定 | 否 | 在 point 插入单个换行（不自动缩进）。 |
| `undo` | `C-x u` | 否 | 撤销当前 buffer 上一步；回显 `Undo` 或 `No further undo`。 |
| `redo` | `C-x U` | 否 | 重做当前 buffer 上次撤销；回显 `Redo` 或 `No further redo`。 |
| `find-file` | `C-x C-f` | 是：minibuffer `"Find file: "` | 访问文件并切换 auto-mode，回显 `Opened <buffer>`；目标是目录时改由 Dish 打开目录列表；空输入取消。 |
| `save-buffer` | `C-x C-s` | 是：无文件名时 `"Write file: "`，stale 时 y/n 确认 | 保存当前 buffer；成功回显 `Wrote <file>`，stale 确认后强制保存，其他错误用 error-message 显示。 |
| `write-file` | `C-x C-w` | 是：minibuffer `"Write file: "` | 另存为指定路径并回显 `Wrote <path>`；若原为 fundamental-mode 则按新文件名设置 mode。 |
| `insert-file` | `C-x i` | 是：minibuffer `"Insert file: "` | 在 point 插入文件内容并回显 `Inserted <path>`。 |
| `switch-to-buffer` | `C-x b` | 是：completing-read `"Switch to buffer: "` | 切换到已有 buffer 或新建；空输入取消。 |
| `kill-buffer` | `C-x k` | 是：completing-read + 修改确认 | 杀掉未修改 buffer；已修改时读 `"Buffer <name> modified; kill anyway? (y/n) "`，确认后强制杀。 |
| `save-buffers-and-quit` | `C-x C-c` | 是：保存/丢弃/取消确认及补路径/ stale 确认 | 退出前处理所有已修改 buffer；拒绝丢弃或取消保存时取消退出。 |
| `split-window-below` | `C-x 2` | 否 | 上下拆分当前窗口；返回新窗口 id，空间不足时返回 0。 |
| `split-window-right` | `C-x 3` | 否 | 左右拆分当前窗口；返回新窗口 id，空间不足时返回 0。 |
| `other-window` | `C-x o` | 否 | 选择下一个窗口并返回其 id。 |
| `delete-window` | `C-x 0` | 否 | 删除当前窗口；只剩一个窗口时由原语报错。 |
| `delete-other-windows` | `C-x 1` | 否 | 删除除当前窗口外的全部窗口，返回 `#t`。 |
| `eval-last-sexp` | `C-x C-e` | 否 | 求值 point 前一个 sexp；成功回显 `=> <value>` 并返回 `(list value)`；无 sexp 或未闭合 form 有相应回显/错误。 |
| `execute-extended-command` | `M-x` | 是：command provider 补全 `"M-x "`（首键位 + doc 首行两列） | 读命令名补全并交给 `run-command`；空输入回显 `Quit`。 |
| `load-file` | 未绑定 | 是：minibuffer `"Load file: "`（初值当前文件名） | 加载 Scheme 文件并回显 `Loaded <path>` 或 `Load error: ...`。 |
| `keyboard-quit` | `C-g`、`Esc` | 否 | 清空 key prefix、清除 mark（若有）、回显 `Quit`。 |
| `view-messages` | 未绑定 | 否 | 打开/刷新只读的 `*messages*` buffer，写入日志并回显 `Viewing *messages*`。 |

### Scheme 模式与结构编辑（`scm.scm`，20 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `forward-sexp` | scm `C-M-f` | 否 | 前进一个 sexp；没有时回显 `No next sexp`。 |
| `backward-sexp` | scm `C-M-b` | 否 | 后退一个 sexp；没有时回显 `No previous sexp`。 |
| `mark-sexp` | scm `C-M-SPC` | 否 | 设 mark 为 point 并跳到下一个 sexp 末尾；回显 `Mark set`/`No sexp`。 |
| `forward-node` | scm `C-M-n` | 否 | 移到下一个语法节点之后；没有时回显 `No next node`。 |
| `backward-node` | scm `C-M-p` | 否 | 移到上一个语法节点之前；没有时回显 `No previous node`。 |
| `up-node` | scm `C-M-u` | 否 | 移到外层节点起点；没有时回显 `No enclosing node`。 |
| `mark-node` | 未绑定 | 否 | 标记 point 所在语法节点，回显 `Marked node`/`No node at point`。 |
| `describe-node` | 未绑定 | 否 | 回显当前节点的 kind 与 `start-end` 范围，或 `No node at point`。 |
| `kill-sexp` | scm `C-M-k` | 否 | 按 source 扫描并剪切下一个 sexp，处理虚拟 span（完全覆盖则移除，部分覆盖拒绝）；非 real 文本报错；只读锁定有保护消息。 |
| `beginning-of-defun` | scm `C-M-a` | 否 | 跳到当前 defun 起点；没有时回显 `No defun at point`。 |
| `end-of-defun` | scm `C-M-e` | 否 | 跳到当前 defun 终点；没有时回显 `No defun at point`。 |
| `mark-defun` | scm `C-M-h` | 否 | 标记当前 defun 并移到末尾，回显 `Mark set`/`No defun at point`。 |
| `comment-dwim` | scm `M-;` | 否 | 对 region 覆盖的行或当前行切换注释；全部已注释则取消注释，否则插入 `comment-start` 加空格；回显 `Commented`/`Uncommented`；只读报错。 |
| `eval-defun` | scm `C-M-x`、`C-c C-e` | 否 | 按 source 范围求值当前 defun；成功回显 `=> <value>` 并返回 `(list value)`；错误用 `Eval error at line N: ...`。 |
| `eval-region` | scm `C-c C-r` | 否 | 求值 region 内的 source form；无 region 回显 `No region`；虚拟文本无法映射时报错；结束回显 `Evaluated N form(s)`。 |
| `eval-buffer` | scm `C-c C-b` | 否 | 顺序求值整个 buffer 的 source form（含末尾未闭合 form 的报错处理），回显 `Evaluated N form(s)`。 |
| `load-current-file` | scm `C-c C-l` | 否 | 加载当前 buffer 访问的文件；无文件名时回显 `Buffer is not visiting a file`。 |
| `check-parens` | scm `C-c C-k` | 否 | 检查括号平衡；平衡回显 `Parens balance`，否则跳到位置并用 error-message 报 `Unbalanced paren at line N`。 |
| `match-paren` | scm `C-c C-p` | 否 | 从 point 开始跳过字符串/注释找括号并跳到匹配项；找不到回显 `No matching paren`。 |
| `indent-region` | scm `C-c C-i` | 否 | 对 region 每行调用 Scheme 缩进；无 region 回显 `No region`；只读报错；完成回显 `Indented region`。 |

### 搜索与替换（`isearch.scm`、`query-replace.scm`，6 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `isearch-forward` | `C-s`；doc-mode `s` | 是：内嵌读键循环 | 向前增量字面搜索；`Enter` 接受，`C-g`/`Esc` 取消并恢复 origin，`C-s`/`C-r` 重复/反向，`Backspace` 删查询字符，`paste` 追加；回车接受后记住搜索串；支持 smart-case、环绕、高亮可见匹配。 |
| `isearch-backward` | `C-r` | 是：内嵌读键循环 | 向后增量字面搜索，其余同上。 |
| `isearch-forward-regexp` | `C-M-s` | 是：内嵌读键循环 | 向前增量正则搜索；无效正则保留在状态中显示错误，不回退。 |
| `isearch-backward-regexp` | `C-M-r` | 是：内嵌读键循环 | 向后增量正则搜索；行为同上。 |
| `query-replace` | `M-%` | 是：两次 minibuffer 提示 + 逐匹配读键 | 字面替换。提示 `"Query replace: "` 与 `"Query replace <from> with: "`；逐匹配按键 `y`/`Y`/`SPC` 替换、`n`/`N`/`Backspace`/`DEL` 跳过、`!` 全部替换、`.` 替换后退出、`q`/`Enter` 退出、`C-g` 取消、`?` 帮助、`C-l` recenter；smart-case 且保留大写/首字母大写样式；一次替换会话共享一个撤销边界（一次 undo 撤销整次会话的替换）；完成后回显替换次数。 |
| `query-replace-regexp` | `C-M-%` | 是：两次 minibuffer 提示 + 逐匹配读键 | 正则替换；替换文本支持 `\&`、`\1`..`\9`、`\\`、`\?`，非法转义/越界分组报错；其余按键与字面版一致。 |

### 虚拟内容（`virtual-commands.scm`，7 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `insert-virtual-content` | `C-c v i` | 是：minibuffer `"Virtual text: "` | 在 point 插入可编辑、可进入、face 为 `virtual` 的 Insert span，并把光标放入其中；空输入取消；buffer 为 locked 时回显保护消息。 |
| `virtualize-region` | `C-c v v` | 否 | 把选区（无选区时为当前行）替换为同文本的 Replace span（face `virtual`，可编辑/可进入）；拒绝 already virtual、空区域、与现有虚拟内容重叠、非 real 文本；成功回显 `Virtualized`。 |
| `realize-virtual-region` | `C-c v r` | 否 | 把 point 处 span 的显示文本写回 source 并移除 span；要求 source 可写；成功后 point 位于文本末尾并回显 `Realized`；无 span/无法 realize 有提示。 |
| `delete-virtual-region` | `C-c v d` | 否 | 删除 point 处虚拟 span；Replace 恢复隐藏原文，Insert 丢弃虚拟文本；buffer 为 locked 时拒绝；成功回显 `Removed virtual content`。 |
| `toggle-virtual-region` | `C-c v t` | 否 | point 处有虚拟 span 时调用 `realize-virtual-region`，否则调用 `virtualize-region`。 |
| `next-virtual-region` | `C-c v n` | 否 | 跳到下一个虚拟 span（从 span 起点，若 enterable 则进入该 region）；到末尾环绕到第一个；无虚拟内容回显 `No virtual content`。 |
| `previous-virtual-region` | `C-c v p` | 否 | 跳到上一个虚拟 span；到开头环绕到最后一个；无虚拟内容回显 `No virtual content`。 |

### 折叠（`fold.scm`，2 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `fold-toggle` | 全局 `C-c C-f`、scm-mode `C-c C-f` | 否 | point 在 fold span 内则移除并回显 `Unfolded`；否则取包含当前 source 行的最内层可折叠范围，创建文本为 `"…"`、face 为 `fold`、不可编辑但可进入的 Replace span，回显 `Folded`；无候选回显 `No fold here`。 |
| `fold-open-all` | 未绑定 | 否 | 移除当前 buffer 中记录的折叠 span（忽略移除错误），清空记录并回显 `Unfolded all`。 |

### 语言与语法（`languages.scm`，7 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `language-health` | 未绑定 | 否 | 回显 `Language: OK`，或列出 `key: message` 形式的语言/query 错误。 |
| `check-syntax` | 未绑定 | 否 | 无 tree-sitter 语法错误回显 `Syntax: OK`；否则跳到第一个错误并回显 `Syntax: <message> at line N`。 |
| `mark-textobject` | scm `C-c C-t` | 是：completing-read `"Text object: "` | 选择文本对象并标记其 outer 范围，回显 `Marked <object>`；无对象或 point 不在对象内时有提示。 |
| `mark-textobject-inner` | 未绑定 | 是：completing-read `"Text object: "` | 标记 inner 范围；没有 inner 时回退到 outer；提示信息同上。 |
| `mark-symbol` | scm `C-c C-s` | 否 | 标记 point 处的符号范围并跳转；无符号回显 `No symbol at point`，成功回显 `Marked <name>`。 |
| `show-folds` | 未绑定 | 否 | 回显 `Folds: N`。 |
| `show-symbols` | 未绑定 | 否 | 回显 `Symbols: N`。 |

### 诊断（`diagnostics.scm`，5 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `diagnostics-list` | scm `C-c C-d`、diagnostics-list `g` | 否 | 合并当前 buffer 的 `Buffer.diagnostics` 与 tree-sitter 语法错误，显示在只读 `*Diagnostics*`（`diagnostics-list-mode`），回显 `Diagnostics: N`；已在列表时刷新原来源 buffer；`%syntax-errors` 失败时保留已有诊断并在回显中附带 `(syntax: ...)`；来源 buffer 消失回显 `Diagnostics source buffer is gone`。 |
| `next-error` | 全局 `M-g n`、diagnostics-list `n` | 否 | 源 buffer 中跳到 point 之后最近一条诊断（末尾环绕到首条）；列表中跳到当前行之后的下一条；回显 `Diagnostic: <severity>: <message>`；无诊断回显 `No diagnostics`；来源 buffer 已变化时回显 `Diagnostics are stale; run diagnostics-list again`。 |
| `previous-error` | 全局 `M-g p`、diagnostics-list `p` | 否 | 源 buffer 中跳到 point 之前最近一条诊断（开头环绕到末条）；列表中跳到当前行之前的上一行；其余提示同上。 |
| `diagnostics-goto` | diagnostics-list `Enter` | 否 | 跳到列表当前行对应的诊断；没有对应条目回显 `No diagnostic here`；非诊断列表 buffer 回显 `Not in diagnostics list`。 |
| `diagnostics-quit` | diagnostics-list `q` | 否 | 回到打开诊断列表前的 buffer 与 point（已消失则回退 `*scratch*`），回显 `Quit`。 |

### LSP（`lsp.scm`，13 个）

`lsp.scm` 由 LSP host 扩展在 core 之后加载（`Extension::load` 读取 `lisp/core/lsp.scm`），不在 `init.scm` 的 require 列表中。默认行为是打开匹配文件后后台自动启动 `auto_start` 的 server（可在用户 init 中写 `(set-box! *lsp-auto-start* #f)` 关闭）；编辑停止 250 ms 后才发送 `didChange`，空闲事件循环也会轮询并提交新诊断。

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `lsp-start` | 未绑定 | 否 | 为当前 buffer 启动/复用对应语言 server；回显 `LSP: <status>`（常见 `running`），失败回显 `LSP: error: ...`；当前 buffer 未关联文件时回显 `LSP: error: buffer has no file`（如 `*scratch*`）。默认情况下匹配文件会自动启动，此命令用于手动启动、等待进行中的自动启动或重试失败项。 |
| `lsp-stop` | 未绑定 | 否 | 停止全部语言服务并回显 `LSP: <status>`；已尝试的自动启动 key 会被记录，后续不会自动重启。 |
| `lsp-status` | 未绑定 | 否 | 回显 `LSP: <status>`，常见值 `off`、`running`、`error: ...`。 |
| `lsp-capabilities` | 未绑定 | 否 | 回显协商能力：`encoding=... save=... hover=... definition=... symbols=... references=... folding=... completion=... rename=... formatting=... range-formatting=... code-actions=... signature-help=... inlay-hints=... semantic-tokens=... workspace-symbols=... document-links=...`；出错时回显错误。 |
| `lsp-request` | 未绑定 | 否（函数带两个参数） | `(lsp-request method params)` 发送通用请求并等待任务结果，回显结果或错误，返回结果向量。 |
| `lsp-goto-definition` | 全局 `M-.` | 否 | 在后台任务中请求定义并等待；成功切换 buffer、设置 auto-mode、跳到位置并回显 `Definition`；`No definition`、`Definition cancelled` 或 `LSP error: ...`。 |
| `lsp-hover` | scm `C-c C-h` | 否 | 等待 hover 结果并回显文本；空文本回显 `No hover information`，取消/错误有对应消息。 |
| `lsp-completion` | 全局 `C-c C-j` | 多个去重候选时用 `completing-read-provider` 读 `"Completion: "` | 前置条件：当前 buffer 关联磁盘文件且存在活动 LSP 会话（打开匹配文件后自动启动，或 `lsp-start` 后 `lsp-status` / `(%lsp-status)` 为 `running`）；否则回显 `LSP error: no language server`（`*scratch*` 无关联文件，`lsp-start` 回显 `LSP: error: buffer has no file`，当前不支持 LSP 补全）。满足后在后台任务中请求 point 处的 completion（C-g 可取消并回显 `Completion cancelled`）；无候选项回显 `No completions` 并返回 `#f`；按 label 去重后单个候选直接应用，多个候选显示 kind 与 detail 并循环选择，按候选保存的原始行索引应用（重复 label 不会塌缩到第一行）；通过 `%buffer-apply-edits!` 替换服务端给出的范围（或缓存回退的词前缀）并回显 `Inserted <label>`，返回是否插入。辅助入口 `lsp-completion-candidates` 返回候选行列表，`lsp-completion-items` 构造去重候选，`lsp-completion-select` 按行索引或 label 选择，`lsp-completion-apply` 直接应用一行。 |
| `lsp-references` | 未绑定 | 否 | 在后台任务中请求 point 处的 references（C-g 取消）；无结果回显 `No references`；否则把 `#(path start end)` 行写入只读 `*References*`（`lsp-references-mode`），每行显示 `<path>:<start>-<end>`，记录返回 buffer/point，回显 `References: N` 并返回行列表；不会自动打开所有目标文件。`*References*` 键位：`Enter` `lsp-references-goto`、`n` `lsp-references-next`、`p` `lsp-references-previous`、`g` `lsp-references`、`q` `lsp-references-quit`。 |
| `lsp-rename` | 未绑定 | 是：先调用 `%lsp-prepare-rename` 取 placeholder 作为初始值，再 minibuffer 读 `"Rename to: "` | 直接调用 `(lsp-rename new-name)` 时同步请求 `textDocument/rename` 并通过 workspace edit 事务应用，回显 `Renamed: <edits> edit(s) in <files> file(s)` 并返回 `#(files edits)`；出错回显 `LSP error: ...` 并返回 `#f`。交互包装 `lsp-rename-interactive` 空输入回显 `Rename cancelled`。准备原语封装 `(lsp-prepare-rename)` 返回 `#(start end placeholder)` 或 `#()`。 |
| `lsp-format` | 未绑定 | 否 | 同步请求 `textDocument/formatting` 并把返回的 display 编辑行经 `%buffer-apply-edits!` 原子应用（单 undo group）；无编辑回显 `Already formatted`，否则回显 `Formatted: N edit(s)` 并返回 `#t`；错误回显 `LSP error: ...` 并返回 `#f`。 |
| `lsp-format-range` | 未绑定 | 是：当前 region（mark 与 point） | 交互包装读取 `region`（无选区回显 `No region`）并调用业务函数 `(lsp-format-range start end)`；同步请求 `textDocument/rangeFormatting` 并按 `lsp-format` 相同方式应用编辑与回显。 |
| `lsp-show-diagnostics` | 未绑定 | 否 | 兼容入口：调用 `diagnostics-list` 列出当前 buffer 诊断并回显 `Diagnostics: N`。 |

### 手册与帮助（`doc.scm`，23 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `tutorial-open` | `C-c h t` | 否 | 打开分页的新手教程 `*Tutorial*`；已有 `*Tutorial*` 显示同一章时切回并保留当前页，否则从第一页开始；记录返回 buffer 与 point。`doc-next` / `doc-follow-link` 定位到教程章节的任意节点时也进入教程 buffer。 |
| `scheme-tutorial-open` | `C-c h s` | 否 | 打开分页的 Steel Scheme 入门教程 `*Tutorial*`；已有 `*Tutorial*` 显示该章时保留当前页，否则从第一页开始；记录返回 buffer 与 point。 |
| `tutorial-next` | tutorial `PageDown`、`M-n` | 否 | 切到当前教程章的下一页；已在末页回显 `Already at the last page`。 |
| `tutorial-prev` | tutorial `PageUp`、`M-p` | 否 | 切到当前教程章的上一页；已在首页回显 `Already at the first page`。 |
| `tutorial-quit` | tutorial `C-c q` | 否 | 回到打开教程前的 buffer 与 point（已消失则回退 `*scratch*`），丢弃并杀掉 `*Tutorial*` buffer，回显 `Quit`。 |
| `doc-open-manual` | `C-c h i` | 否 | 打开/切到 `*Manual*` 的 `manual` 节点，记录返回 buffer 与 point。 |
| `doc-next` | doc `n` | 否 | 沿 next 指针进入下一节点；没有时回显 `No next node`。 |
| `doc-prev` | doc `p` | 否 | 进入上一节点；没有时回显 `No previous node`。 |
| `doc-up` | doc `u` | 否 | 进入上一层节点；没有时回显 `Already at the top`。 |
| `doc-menu` | doc `m` | 否 | 返回 `manual` 根节点。 |
| `doc-goto-interactive` | doc `g` | 是：completing-read `"Go to node: "` | 候选为 `"id — title"`；空输入回显 `Quit`；否则进入选中节点。 |
| `doc-back` | doc `l` | 否 | 弹出节点历史并返回上一访问节点；空历史回显 `No previous node`。 |
| `doc-quit` | doc `q`、help `q` | 否 | 回到打开手册/帮助前的 buffer 与 point（buffer 已消失则回退 `*scratch*`），清空手册历史并回显 `Quit`。 |
| `doc-follow-link` | doc `Enter` | 否 | 跟随 point 处链接：内部链接跳转；`url:`/`file:` 只回显提示；无链接回显 `No link here`。 |
| `doc-next-link` | doc `Tab` | 否 | 跳到下一个链接起点；没有时回显 `No next link`。 |
| `doc-prev-link` | doc `S-Tab` | 否 | 跳到上一个链接起点；没有时回显 `No previous link`。 |
| `doc-edit-source` | doc `e` | 否 | 打开当前节点对应的 Markdown 源文件（`docs/<source>`）并定位到源行；无源文件或文件不存在时提示。 |
| `doc-help` | doc `?` | 否 | 回显手册按键帮助行。 |
| `describe-command` | `C-c h f` | 是：completing-read `"Describe command: "` | 在只读 `*Help*` buffer 显示命令文档与绑定键；空输入回显 `Quit`。 |
| `describe-key` | `C-c h k` | 是：minibuffer `"Describe key: "` | 读取按键记法（经 `kbd` 规范化），显示其绑定命令的帮助；未绑定时写入 `<key> is undefined`；空输入 Quit。 |
| `describe-bindings` | `C-c h b` | 否 | 在 `*Help*` 列出当前 local 与 global 键位及文档。 |
| `apropos` | `C-c h a` | 是：minibuffer `"Apropos: "` | 在命令名与文档中查找子串，在 `*Help*` 列出匹配命令名；空输入 Quit。 |
| `help-for-help` | `C-c h h`、`F1`；help `?` | 否 | 在 `*Help*` 显示常用帮助键说明（含手册、两种教程入口与教程翻页键）。 |

### Dish 目录编辑器（`dish.scm`，18 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `dish` | 全局 `C-x d` | 是：completing-read-provider `"Dish directory: "` + 文件路径候选 | 规范化目录路径并打开/复用 Dish buffer，刷新列表、切到该 buffer 并回显 `Dish: <dir>`；空输入取消。`find-file` 遇到目录也转到这里。 |
| `dish-open-entry` | dish `Enter`、`f` | 否 | 打开当前行文件（`visit-file` + `set-auto-mode`，回显 `Opened <buffer>`）或进入目录（`dish-open`）；头部行回显 `No file on this line`。 |
| `dish-up-directory` | dish `^` | 否 | 打开父目录；到根目录回显 `At root directory`。 |
| `dish-refresh` | dish `g` | 否 | 重新读取当前目录并刷新列表，保留当前条目，回显 `Refreshed <dir>`。 |
| `dish-quit` | dish `q` | 否 | 回到打开该 Dish buffer 时的 buffer/point（已消失则回退 `*scratch*`），杀掉当前 Dish buffer，回显 `Quit`。 |
| `dish-mark` | dish `m` | 否 | 用 `*` 标记当前条目并下移一行。 |
| `dish-unmark` | dish `u` | 否 | 清除当前条目标记并下移一行。 |
| `dish-flag-delete` | dish `d` | 否 | 用 `D` 标记当前条目并下移一行。 |
| `dish-unmark-backward` | dish `Delete`、`Backspace` | 否 | 上移一行并清除该行条目的标记；没有上一条目回显 `No previous file`。 |
| `dish-unmark-all` | dish `U` | 否 | 清除全部标记与删除旗标，回显 `Unmarked all`。 |
| `dish-toggle-marks` | dish `t` | 否 | 对所有条目反转标记（未标记的标 `*`，已标记的清空）。 |
| `dish-delete-flagged` | dish `x` | 是：`(y or n)` 确认 | 删除所有 `D` 标记条目；提示带数量及目录递归说明，以 `y` 开头才执行；无标记回显 `No files flagged for deletion`。 |
| `dish-delete-current` | dish `D` | 是：`(y or n)` 确认 | 有标记时删除全部已标记条目，否则删除当前条目（目录递归）；取消回显 `Delete cancelled`。 |
| `dish-copy-current` | dish `C` | 是：目标名或目标目录提示 | 有标记时提示把标记条目复制到目标目录；否则提示当前条目的新目标名。目标已存在或源/目标相同时报错。 |
| `dish-rename-current` | dish `R` | 是：新名字或目标目录提示 | 有标记时提示把标记条目移入目标目录；否则提示当前条目的新名字。目标已存在报错。 |
| `dish-create-directory` | dish `+` | 是：minibuffer `"Create directory: "` | 在当前目录（或绝对路径）创建目录，成功回显 `Created directory <path>`；已存在报错；空输入取消。 |
| `dish-sort-cycle` | dish `s` | 否 | 在按 `name`、`time`、`size` 排序之间循环，重排列表并回显 `Sort: <key>`。 |
| `dish-copy-filename-as-kill` | dish `w` | 否 | 把当前条目名加入 kill ring，回显 `Killed <name>`。 |

### 欢迎页（`welcome.scm`，2 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `welcome-open` | 未绑定 | 否 | 打开或刷新只读 `*Welcome*`（`welcome-mode`），记录返回 buffer 与 point，回显 `Welcome to zako`。 |
| `welcome-quit` | welcome `q` | 否 | 回到打开欢迎页前的 buffer 与 point（已消失则回退 `*scratch*`），杀掉 `*Welcome*`，回显 `Quit`。 |

### 模式命令（`modes.scm` 的 `define-minor-mode` 生成，2 个）

| 命令 | 默认键位 | 交互/提示 | 行为 |
|---|---|---|---|
| `electric-pair-mode` | 未绑定 | 否（可选参数控制开关） | 切换 `Electric pairs` 次模式；提供参数时按参数真假显式启用/禁用；回显 `<label> enabled`/`disabled`，运行 `minor-mode-hook`，返回真假值。 |
| `electric-indent-mode` | 未绑定 | 否（可选参数控制开关） | 切换 `Electric indent` 次模式；行为同上。 |

## 程序化 API 摘要

以下函数供测试、init 脚本和扩展直接调用；命令表中出现的零参命令函数同样可直接调用。

### 文件、缓冲与保存

```scheme
(find-file path)                 ; 打开并切换；回显 "Opened ..."
(visit-file path)                ; 打开并聚焦；返回 buffer id
(write-file path)                ; 另存为；回显 "Wrote ..."
(insert-file path)               ; 在 point 插入文件内容
(insert-file-contents path)      ; 同上，返回原生结果
(save-current-buffer)            ; 保存当前 buffer；无文件名返回 #f；字节数或错误
(save-current-buffer #t)         ; 强制覆盖
(save-buffer-to-file path)       ; 另存为；返回写入字节数
(save-buffer-object buffer path [force]) ; 见“交互命令与业务函数”
(save-modified-buffers paths)    ; 顶层辅助（未列入 provide）：按 paths 补全无文件名 buffer 的保存，供退出流程使用
(save-buffers-and-quit answer paths) ; 'quit / 'canceled / (needs-path BUFFER) / (stale BUFFER)
(switch-to-buffer name)
(kill-buffer name)               ; #f（不存在或已修改）或 #t（已杀）
(kill-buffer-force name)         ; 强制杀；返回 #t/#f
(kill-buffer-object buffer)      ; 清 buffer-local 后杀原生 buffer
(stale-file-error? error)        ; 错误消息是否以 "file changed on disk" 开头
```

保存失败会以错误抛出或返回约定标记，见 `save-file-buffer` 与 `save-buffer-object` 的实现。

### 搜索、替换与模式辅助

```scheme
(search-forward query)           ; 返回匹配向量 #(start end) 或 #f；point 移到匹配之后
(search-backward query)          ; point 移到匹配之前
(search-forward-regexp query)
(search-backward-regexp query)
(query-replace-all mode from to) ; mode 为 'literal 或 'regexp；返回替换次数
(load-file path)                 ; 加载 Scheme 文件
(load-scheme-file path)          ; 同上，失败经 error-message 报告
(describe-command symbol)
(apropos query)
(doc-open id)                    ; 打开指定手册节点（不压历史）
(doc-show id push)               ; push 为真时压入返回历史
(doc-node-text id)               ; 节点正文或 #f
(welcome-open)                   ; 打开/刷新 *Welcome*；回显 "Welcome to zako"
(welcome-page-enabled?)          ; 启动时是否打开欢迎页
(set-welcome-page-enabled! value) ; 设置开关；返回规范化后的布尔值
(dish-open path)                 ; 打开/复用目录 Dish buffer；回显 "Dish: <dir>"
(dish-refresh)                   ; 重新读取当前 Dish 列表
(dish-delete-flagged recursive)  ; 删除 D 旗标条目，返回数量
(dish-copy-entry name target)    ; 复制单个条目
(dish-rename-entry old new)      ; 重命名单个条目
(dish-create-directory name)     ; 在当前目录创建子目录
```

`query-replace-all`、`search-*` 都在当前 buffer 的 point 与 `point-region` 内工作；搜索不会跨出当前 region，正则语法错误会抛错。

### 命令循环与状态

```scheme
(run-command 'forward-char)
(this-command)
(last-command)
(record-command! 'kill-region)
(running?)
(set-running! #f)
(handle-key "C-x")
(handle-event event)
```
