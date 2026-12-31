# scm-mode：编辑 Scheme

`.scm`、`.ss`、`.sld`、`.sls` 文件自动进入 `scm-mode`。它提供缩进、括号配对、
sexp/defun 导航、注释切换和求值命令；语法高亮由 tree-sitter 提供。

这一章按日常编辑顺序讲缩进、括号、结构移动、注释与求值。Steel 编译单元约束、
文件分层、通用语法原语和测试见 Hacking 中的 [scm-mode 实现](scm-mode-internals.md)。

## 1. 编辑行为

### 1.1 local keymap

keymap 是可变 vector：`#(keymap ALIST)`。`use-local-map` 设置 buffer-local
`*local-keymap*`；查找顺序 local → global，prefix 判断取并集。`set-major-mode!`
会先清掉 local map，再由 mode body 安装。

### 1.2 缩进

TAB 调用 buffer-local `indent-line-function`。`scm-indent-line` 的规则：

| 位置/形式 | 缩进 |
|---|---|
| 顶层 / depth 0 | 0 |
| 字符串或注释内 | 不动 |
| 行首是 `)` / `]` | 与匹配开括号对齐 |
| `define`、`lambda`、`let`、`begin`、`when`、`unless`、`guard`、`parameterize`、`with-handler`、`syntax-rules` | 主体 open+2 |
| `if` | test/then 对齐，else open+2 |
| `case` | key 对齐，clauses open+2 |
| `cond` | clauses 与第一个 clause 对齐 |
| 普通调用 | 首行有第一个参数则对齐它，否则 open+2 |
| 头部是列表 | 对齐 open+1 或第一个元素 |

绑定列表、参数列表由内层括号递归处理，不需要为 `let` 单独写规则。
`indent-line` 会保留 point 相对代码的位置；行首闭括号行会自动对齐开括号。

### 1.3 RET / C-j

Enter 就是 `Enter`（终端发 CR），**不再**把它归一成 `C-m`：

- `Enter` 绑定 `newline`；`electric-indent-mode` 打开时，只在代码上下文自动缩进，
  字符串/注释里不缩进。
- `C-m` 只在终端真的报出 Ctrl-M（kitty keyboard protocol）时才到达；默认不绑，
  老终端上按 Ctrl-M 等价于按 Enter，这是终端限制，不是绑定层的别名。
- `C-j` 在 `scm-mode-map` 里绑 `newline-and-indent`，显式缩进。
- 如果 point 正好在闭括号前（electric-pair 留下的 `|)`），回车会先插入换行和
  主体缩进，闭括号留在行尾，避免出现“把闭括号当成当前行”的 0 缩进。
- 不希望 Enter 自动缩进时，`M-x electric-indent-mode` 关掉即可；`C-j` 仍然显式缩进。
  字符串/注释里 `scm-indent-column` 返回 `#f`，Enter 和 `C-j` 都不会动缩进。

### 1.4 electric-pair-mode

`(`、`[`、`"` 配对；输入闭括号或闭引号时若下一个字符相同则跳过；Backspace 在
成对括号之间删除一对；字符串和注释里不配对。配对判断基于语法状态，不靠行首猜测。

### 1.5 结构编辑与注释

- `C-M-f/b` forward/backward-sexp，`C-M-k` kill-sexp，`C-M-a/e` defun 首尾，
  `C-M-h` mark-defun，`C-M-SPC` mark-sexp。
- `kill-sexp` 在 source 坐标上扫描 sexp 和 span 区间，把 source 投影放进 kill
  ring，并连同范围内完整的 span 一起删除，折叠（包括纯 fold）的 hidden 原文不会
  残留；只部分覆盖 span 时拒绝。
- `M-;` comment-dwim：单行或 region，全部已注释则取消，否则加 `comment-start`。
- `C-c C-k` check-parens，报第一个不平衡位置并跳过去；`C-c C-p` 跳到匹配括号；
  `C-c C-i` 缩进 region。

## 2. 求值

| 键 | 命令 | 说明 |
|---|---|---|
| `C-x C-e` | `eval-last-sexp` | point 前一个 sexp；错误带行号 |
| `C-M-x` | `eval-defun` | 当前/下一个顶层 form |
| `C-c C-e` | `eval-defun` | scm-mode 别名 |
| `C-c C-r` | `eval-region` | 逐 form 求值 |
| `C-c C-b` | `eval-buffer` | 逐 form 求值 |
| `C-c C-l` | `load-current-file` | 直接加载当前 buffer 关联的文件；`M-x load-file` 才提示路径 |

`eval-defun` / `eval-region` / `eval-buffer` 按 source form 求值：折叠或
`Replace` span 的 hidden 原文完整参与求值，不会把 display 切片当源码。选区
端点落在虚拟文本内部时报 `Cannot evaluate virtual text`。未闭合的 form、字符串
或 `#|` 报 `Unexpected EOF`，且不会污染 Steel reader。错误行号取实际 form
的起始行，跳过空白和 `;` / `#|` / `#;` 注释。`eval-last-sexp` 的错误行号同样按
source 位置计算，前置 `Replace` / `Insert` 隐藏或增加换行不影响行号。

命令表存 `(symbol doc function)`，`run-command` 通过 `command-lookup` 取函数，
闭包缺失时才 `(eval symbol)`。因此：

- `(define-command foo ...)` 重新求值后，M-x 和键位调用新函数；
- `load-file` 重新注册的命令也立即生效；
- **但**已被其他函数直接调用的 helper/macro 不会因为 `load` 而改变，见 [scm-mode 实现](scm-mode-internals.md) 的编译单元约束。

`*scratch*` 启动即 `scm-mode`；`C-x C-e` / `C-M-x` 的结果进 echo area，错误
显示 `Eval error at line N: ...`。`load-file` 错误进 echo，完整 Steel span 仍由
Steel 自己给出。


## 3. LSP 命令与候选列表

`C-c C-j`（全局键位）调用 `lsp-completion`，在 point 处请求 LSP
补全。它需要两个前置条件：

1. 当前 buffer 关联了磁盘文件（例如用 `C-x C-f` 打开 `.scm` 文件）；
2. 该文件有活动的 LSP 会话。打开匹配文件后默认自动启动；也可以 `M-x lsp-start`
   手动启动（回显 `LSP: running`），用 `M-x lsp-status` 或 `(%lsp-status)`
   确认状态为 `running`，尚未启动时为 `off`。

`*scratch*` 没有关联文件，**目前不支持 LSP 补全**：`M-x lsp-start` 回显
`LSP: error: buffer has no file`，按 `C-c C-j` 回显 `LSP error: no language
server`。`steel-language-server` 目前只对当前文档里的定义与 stdlib 提供补全，
跨文档或只在工作区磁盘上的定义不会出现在候选里。

`C-c C-j`：无候选回显 `No completions`；按 label 去重后只有一个候选时直接插入
并回显 `Inserted <label>`；多个候选打开 minibuffer（prompt 为 `Completion: `），
每个候选显示 `(kind)` 与 detail，`Enter` 应用，`C-g` 取消。会话未启动时在
后台任务开始前就回显 `LSP error: no language server`；等待结果时 `C-g` 取消并回显
`Completion cancelled`。`M-.`（全局 `lsp-goto-definition`）与 `C-c C-h`
（scm-mode-map 里的 `lsp-hover`）依赖同样的前置条件。

### 3.1 候选列表的位置与上限

`C-c C-j`、`M-x`、切换 buffer 等所有补全共用同一套候选列表；完整说明见手册的
《补全与候选列表》。操作要点：

- 默认位置 `below-prompt`：候选在 minibuffer window 的提示行下方每行一个。提示行
  是「计数前缀 + prompt + 输入」，计数前缀是左对齐占 7 个显示列的 `cur/total`（`%-6s `）
  （例如 `1/6`；选中 prompt 时为 `*/6`，不可补全时为 `!/6`）。候选两列：左列
  为候选名 + ` (kind)`（命令候选放首个全局键位），右列为 detail/docstring 首行，
  超出显示 `…`。
- 默认 `below-prompt` 下，0 候选只保留提示行（`*/0` 或 `!/0`）。可见候选上限默认 17；minibuffer 高度
  为提示行数 + 候选上限，有候选时在会话内只增不减，受 frame 高度限制，退出补全
  恢复 1。
- 输入较长时，提示行在 point 达到 minibuffer 窗宽 80% 且整行超宽后按显示列宽换行
  （宽字符按 2 列，计数前缀不计入 point）。这是对 Emacs vertico 字符位置语义的
  有意偏离，不等价于 Emacs 的 `(point)`。
- 位置配置入口：`(set-completion-popup-position! position)`（可在用户 init 或
  `*scratch*` 求值），默认 `'below-prompt`，可设 `'below-prompt`、
  `'above-minibuffer`、`'at-point` 或 `(lambda (state) rect-or-#f)`，函数返回
  `(x y width height)` 或 `#f`。未知值报错
  `unknown completion popup position: ...`；函数返回非 rect/#f 报错
  `completion popup position function must return a rect or #f`。
- `above-minibuffer` / `at-point` 复用 floating 窗口 `*Completions*`（候选单列
  最多 8 行）；空间不足或会与 minibuffer 重叠时不弹窗且不报错。
- 上限配置入口：`(set-completion-candidate-limit! n)`，默认 17，`n` 必须为正整数，
  否则报错 `completion candidate limit must be a positive integer: ...`。
- `(completion-popup-rect state)` 返回候选区矩形：`below-prompt` 返回候选区当前
  真实几何（跟随 minibuffer window 当前高度与 frame 缩放），没有候选行或 0 候选时
  返回 `#f`；`above-minibuffer` / `at-point` / 自定义函数同样返回 rect 或 `#f`。

在 init.scm 里调整位置与上限的示例：

```scheme
(set-completion-popup-position! 'above-minibuffer)
(set-completion-candidate-limit! 10)
```
