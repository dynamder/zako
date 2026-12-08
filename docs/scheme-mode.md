# scm-mode 设计与实现（2026-12-08）

范围：只迭代 `lisp/` 下的 Scheme 用户态，本轮不包含语法高亮（高亮在 M6 由
`zako-lang` + `faces.scm` 提供，见 [`language.md`](language.md) 6）。Rust 侧只新增
通用语法原语，编辑策略、缩进规则和 keymap 全部在 Scheme。行为取舍遵循
[`design.md`](design.md) 0.1：借 Emacs 概念，不照搬其语义。

## 1. 关键约束：Steel 的编译单元

实测 Steel 0.8.3 的顶层引用在编译期解析。`load` 一个新单元会创建新的顶层
binding，**旧单元里已经编译好的调用点不会更新**：

```scheme
;; a.scm
(define (foo) 1)
(define (caller) (foo))
;; b.scm
(define (foo) 2)
;; load b 之后
(caller)        ; => 1（旧绑定）
((eval 'foo))   ; => 2（最新绑定）
```

因此设计分三层：

- **命令级**：keymap 存 symbol；命令表存 `(symbol doc function)`，优先调用闭包，
  缺函数时才回退到 `(eval symbol)`。`C-x C-e` / `load-file` 重定义命令后，M-x 和
  键位立即生效。
- **编辑模式级**：`scm.scm` 作为新文件加载时，内部函数互相引用的是同一代定义，
  所以新增/修改 mode 命令是自洽的。
- **核心 helper/macro 级**：已经在运行的旧代码不会更新，必须重启进程。真正的
  generation-swap 热重载留到以后，不在本轮伪装成可用。

## 2. 分层与文件

```
crates/zako-lang/src/sexp.rs            tree-sitter 之上的 sexp 原语：位置、配对、defun、check-parens
crates/zako-lang/src/tree.rs            共享的 byte/char 换算与节点查找
crates/zako-lisp/src/native/syntax.rs   %parse-partial-sexp / %scan-sexps / %matching-paren
                                        %defun-bounds / %check-parens
lisp/core/keymap.scm                    global + buffer-local keymap
lisp/core/modes.scm                     major/minor mode、electric-pair/indent
lisp/core/scm.scm                       缩进、sexp 导航、注释、求值命令、scm-mode-map
```

`scm-mode` 是模式函数名，文件是 `lisp/core/scm.scm`；`scheme-mode` 和裸 `scm`
保留为别名。`.scm`、`.ss`、`.sld`、`.sls` 自动进入 `scm-mode`。

`set-auto-mode` 优先看 visited file；没有文件时退回 buffer 名。新建 buffer 时
（`switch-to-buffer` / `C-x b`）会按名字推断一次，所以新建 `foo.scm` 直接是
`scm-mode`。`write-file` 把 fundamental buffer 存成 `.scm` 后也会补一次推断；
已经显式选过模式的 buffer 不会被覆盖。这与 Emacs“只看 visited file”略有不同，
是有意为 dogfooding 放宽的。

## 3. 通用原语

`%parse-partial-sexp` 返回一个向量：

```
[depth, innermost-open, in-string, in-comment,
 arg-index, first-arg, head, head-is-list]
```

- `arg-index`：innermost list 中 head 之后已经完成的 datum 数。
- `first-arg`：head 之后第一个参数的 char 位置，没有则为 -1。
- `head`：开括号后的 symbol；头部是列表/字符串时为空。
- 所有构造（`;`、嵌套 `#| |#`、`#;`、字符串转义、`#(...)`、`#u8(...)`、
  `'`/`` ` ``/`,`/`,@`、`[]`、`#\`、`|...|`）由 tree-sitter grammar 识别；
  native 只把树上的位置换算成 char index，不再维护第二套扫描器。

`%scan-sexps` 前后移动，`%matching-paren` 匹配括号，`%defun-bounds` 取 point 所在
顶层 form，`%check-parens` 返回第一个不平衡位置。所有位置都是 char index。

## 4. 编辑行为

### 4.1 local keymap

keymap 是可变 vector：`#(keymap ALIST)`。`use-local-map` 设置 buffer-local
`*local-keymap*`；查找顺序 local → global，prefix 判断取并集。`set-major-mode!`
会先清掉 local map，再由 mode body 安装。

### 4.2 缩进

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

### 4.3 RET / C-j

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

### 4.4 electric-pair-mode

`(`、`[`、`"` 配对；输入闭括号时若下一个字符相同则跳过；Backspace 在成对括号
之间删除一对；字符串和注释里不配对。配对判断使用 `%parse-partial-sexp`，不靠
行首猜测。

### 4.5 结构编辑与注释

- `C-M-f/b` forward/backward-sexp，`C-M-k` kill-sexp，`C-M-a/e` defun 首尾，
  `C-M-h` mark-defun，`C-M-SPC` mark-sexp。
- `M-;` comment-dwim：单行或 region，全部已注释则取消，否则加 `comment-start`。
- `C-c C-k` check-parens，报第一个不平衡位置并跳过去；`C-c C-p` 跳到匹配括号；
  `C-c C-i` 缩进 region。

## 5. 求值

| 键 | 命令 | 说明 |
|---|---|---|
| `C-x C-e` | `eval-last-sexp` | point 前一个 sexp；错误带行号 |
| `C-M-x` | `eval-defun` | 当前/下一个顶层 form |
| `C-c C-e` | `eval-defun` | scm-mode 别名 |
| `C-c C-r` | `eval-region` | 逐 form 求值 |
| `C-c C-b` | `eval-buffer` | 逐 form 求值 |
| `C-c C-l` | `load-current-file` | 直接加载当前 buffer 关联的文件；`M-x load-file` 才提示路径 |

命令表存 `(symbol doc function)`，`run-command` 通过 `command-lookup` 取函数，
闭包缺失时才 `(eval symbol)`。因此：

- `(define-command foo ...)` 重新求值后，M-x 和键位调用新函数；
- `load-file` 重新注册的命令也立即生效；
- **但**已被其他函数直接调用的 helper/macro 不会因为 `load` 而改变，见第 1 节。

`*scratch*` 启动即 `scm-mode`；`C-x C-e` / `C-M-x` 的结果进 echo area，错误
显示 `Eval error at line N: ...`。`load-file` 错误进 echo，完整 Steel span 仍由
Steel 自己给出。

## 6. 测试

```powershell
cargo xtask test --offline
cargo xtask run -- --batch lisp\tests\scm-test.scm
cargo xtask run -- --keys lisp\tests\keys\scm-indent.zkeys --dump-buffer lisp\tests\scm\indent-input.scm
```

`scm-test.scm` 覆盖：local keymap、缩进（define/let/if/cond/闭括号）、electric
pair、注释、sexp 导航、eval-defun、eval-last-sexp、check-parens、auto-mode。
`headless.rs` 把它们和现有 core/key 回放一起跑。

## 7. 未做 / 下一轮

- imenu、occur（`indent-region` 已做）。
- `restart-zako` / session 恢复；这是改核心 helper 后真正生效的推荐路径。
- 测试运行器（`*compilation*` + next-error）。
- 更完整的 electric-pair 规则（引号、注释、前缀参数）。
