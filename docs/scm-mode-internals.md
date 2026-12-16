# scm-mode 实现

这一章说明 `scm-mode` 的编译单元约束、文件分层、通用语法原语和测试。编辑行为
与求值命令见 [scm-mode](scheme-mode.md)。

## 1. 编译单元约束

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
  generation-swap 热重载留到以后，当前不把它伪装成可用。

## 2. 分层与文件

```
crates/zako-lang/src/sexp.rs            tree-sitter 之上的 sexp 原语：位置、配对、defun、check-parens
crates/zako-lang/src/tree.rs            共享的 byte/char 换算与节点查找
crates/zako-lisp/src/native/syntax.rs   %parse-partial-sexp / %scan-sexps / %matching-paren
                                        %defun-bounds / %check-parens
                                        %source-scan-sexps / %defun-source-bounds
                                        %source-form-start / %source-incomplete
crates/zako-lisp/src/lang.rs            语言状态、大 buffer 窗口与视口裁剪
crates/zako-lisp/src/lang/window.rs     有界窗口锚点扫描与按版本缓存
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
 arg-index, first-arg, head, head-is-list, unterminated-comment]
```

- `arg-index`：innermost list 中 head 之后已经完成的 datum 数。
- `first-arg`：head 之后第一个参数的 display char 位置，没有则为 -1。
- `head`：开括号后的 symbol；头部是列表/字符串时为空。
- `unterminated-comment`：point 位于未闭合的块注释中；行注释不算。
- 所有构造（`;`、嵌套 `#| |#`、`#;`、字符串转义、`#(...)`、`#u8(...)`、
  `'`/`` ` ``/`,`/`,@`、`[]`、`#\`、`|...|`、`#:` keyword 含 `#:|...|`）由
  tree-sitter grammar 识别；native 只把树上的位置换算成 display char index。
  只有大 buffer 的窗口锚点用一段对齐 grammar 的扫描选择安全起点（行注释终止符含
  `\r`/U+0085/U+2028/U+2029、符号 `\x..;` 转义、`#vu8(`/`#u8(`/`#1=` 等
  dispatch 前缀、`#;` 跳过使用显式栈并限制深度、`#:` keyword dispatch），不参与
  sexp 语义。

`%scan-sexps` 前后移动，`%matching-paren` 匹配括号，`%defun-bounds` 取 point 所在
顶层 form，`%check-parens` 返回第一个不平衡位置。所有原语位置在 Scheme 侧都是
display char index；tree-sitter 在 source 投影上解析，换算集中在 native 边界。
`%source-scan-sexps` / `%defun-source-bounds` / `%source-form-start` 直接返回
source 空间位置，`%source-incomplete` 判断 source 片段是否以未闭合的
form/字符串/块注释结尾，供求值、行号和 kill-sexp 使用 source 投影。
`eval-last-sexp` 把 `%buffer-sexp-before` 返回的 display 起点经 `source-pos`
换算回 source 位置后再计算行号。
`%folds` 按 source 行号返回，由 `fold.scm` 映射。

大 buffer（超过 `FULL_TREE_CHARS`，256K chars）上的点查询与视口高亮只解析 focus
所在顶层 form 的有界窗口：普通窗口最多 16K chars；focus 在字面量内且需要覆盖其
起点时硬上限 32K chars；无法锚定的超大单个顶层 form/字面量降级为以 focus 为起点、
始终包含 focus 的约 1K chars 窗口，并覆盖 required range 的前段。窗口起点由对齐
grammar 的扫描选定，避开字符串、块/行/数据注释、`#\`、`|...|`、`#:` keyword
dispatch（含 `#:|...|`），并保留 opener 所在行前缀的列偏移供缩进；列偏移按实际
source 行内容和 grapheme/tab 显示宽度计算，缓存复用时随版本重算（含等长编辑）。
窗口模式下跳过注入高亮。不超过硬上限的顶层 form 会完整落入窗口；更大的单个 form
会在硬上限处截断（可能产生 ERROR 或深度失真），跨窗口字面量在降级窗口中不再保留
字面量上下文。窗口按 buffer version 缓存，编辑落在窗口内时复用并按编辑量校验/调整
起点（起点用完整前缀签名判断）；未命中时才扫描一次 source 前缀。单行或长字面量的
窗口同样受硬上限约束；视口高亮按每个窗口的可见行与显示列逐行裁剪（grapheme/tab
宽度与 renderer 一致），多个不相交视口分别缓存覆盖、不跨越 gap 合并，大 buffer
视口超出单个解析窗口时用连续有界窗口覆盖完整可见区段；已覆盖的视口不重复解析或
扫描前缀。`%tree-node-parent` 对窗口树的 `program` 根返回完整文档范围。整 buffer
原语（`%query-run`、`%check-parens`、`%syntax-errors`、`%injections`、
`%folds`/`%symbols`/`%textobjects`）解析临时的完整树，峰值内存随文件增长但不保留。

## 4. 测试

```powershell
cargo xtask test --offline
cargo xtask run -- --batch lisp\tests\scm-test.scm
cargo xtask run -- --load lisp\tests\harness.scm --load lisp\tests\scm-mode\newline-indent.scm
```

`scm-test.scm` 覆盖：local keymap、缩进（define/let/if/cond/闭括号）、electric
pair、注释、sexp 导航、eval-defun、eval-last-sexp、check-parens、auto-mode。
`crates/zako/tests/headless/scheme.rs` 把它们和现有 core/key 回放一起跑。
