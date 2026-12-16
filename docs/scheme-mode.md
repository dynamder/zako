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
