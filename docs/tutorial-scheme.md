# 用 scm-mode 写 Scheme

zako 的用户态和配置都是 Steel Scheme 写的。这一章先讲在 zako 里编辑和运行 `.scm`
文件的具体操作，再用尽量少的篇幅补上读懂、修改 zako 配置所需的 Scheme 语法。没有
Lisp 经验也可以从第一节顺序读下来。

## 1. 进入 scm-mode

用 `zako 文件名.scm` 启动，或者在 zako 里用 `C-x C-f` 打开 `.scm` 文件，都会自动进入
`scm-mode`（mode line 显示 `Scheme`）。`.ss`、`.sld`、`.sls` 后缀同样进入
`scm-mode`；启动时的 `*scratch*` 也默认是 `scm-mode`。用 `C-x b` 新建一个名为
`foo.scm` 的 buffer 时也会按名字自动进入 `scm-mode`。`scheme-mode` 和裸 `scm` 是
同一个模式函数的别名。

编辑模式自带 tree-sitter 语法高亮，关键字、字符串、注释、数字等会用不同颜色显示。
普通文本的移动、删除、撤销、搜索等命令在 scm-mode 里同样可用；scm-mode 另外在局部
键位映射里绑定了缩进、结构导航、求值和加载命令。

## 2. 缩进、括号与注释

scm-mode 启动时会自动启用两个 buffer-local 的 minor mode：

- `electric-pair-mode`：输入 `(`、`[` 或 `"` 时自动补上对应的闭符号，光标留在中间；
  再输入 `)` 或 `]` 时如果右边正好是同一个闭符号，就跳过它而不是插入第二个；在成对
  括号之间按 `Backspace` 会一次删掉这一对。字符串和注释里按字面输入，不会乱配对。
  不需要时可以用 `M-x electric-pair-mode` 关掉。
- `electric-indent-mode`：在代码上下文按 `Enter` 换行后自动缩进；在字符串或注释里
  不会改缩进。如果光标正好在一个闭括号前按 `Enter`，新行会缩进到主体位置，闭括号
  留在行尾。用 `M-x electric-indent-mode` 可以开关。

相关的编辑命令：

| 按键 | 命令 | 动作 |
|---|---|---|
| `Enter` | `newline` | 换行；代码上下文里按当前模式规则自动缩进 |
| `C-j` | `newline-and-indent` | 换行并显式缩进当前行（在字符串/注释里不动缩进） |
| `Tab` | `indent-for-tab-command` | 缩进当前行 |
| `C-c C-i` | `indent-region` | 缩进活动选区覆盖的每一行；没有选区时提示 `No region` |
| `M-;` | `comment-dwim` | 给当前行或选区加注释；如果非空行都已经注释则取消注释 |

缩进规则大致是：顶层从第 0 列开始；`define`、`lambda`、`let`、`begin` 等主体形式
的子行比开括号多缩进 2 列；`if`、`cond` 等有专门的对齐规则；以闭括号开头的行与
开括号对齐。完整的缩进表在 [`scm-mode` 文档](scheme-mode.md) 里。

`M-;` 加注释时会在行首缩进后插入 `; `，例如 `(foo)` 变成 `; (foo)`；再次按
`M-;` 会去掉 `; `。有选区时会批量处理选区里的非空行。

括号辅助：

- `C-c C-k`（`check-parens`）：检查整个 buffer 的圆括号和方括号是否配对。配对正确
  时底部显示 `Parens balance`；否则把 point 跳到第一个不平衡的位置，并在底部显示
  `Unbalanced paren at line N`。字符串和注释里的括号不会被误判。
- `C-c C-p`（`match-paren`）：跳到匹配的括号；光标不在括号上时会从 point 起找到
  下一个不在字符串/注释里的括号再配对，找不到则提示 `No matching paren`。

## 3. 按 sexp 和 defun 移动

一个 **sexp** 就是 Scheme 的一个完整表达式（一个符号、字符串、数字或一对括号包起来
的列表）；**defun** 指一个顶层 form，通常就是一条 `(define ...)`。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-M-f` | `forward-sexp` | 跳到下一个 sexp 之后 |
| `C-M-b` | `backward-sexp` | 跳到上一个 sexp 之前 |
| `C-M-k` | `kill-sexp` | 删除下一个 sexp，并放入 kill ring |
| `C-M-SPC` | `mark-sexp` | 在 point 设 mark，并跳到下一个 sexp 末尾选中它 |
| `C-M-a` | `beginning-of-defun` | 跳到当前/下一个顶层 form 开头 |
| `C-M-e` | `end-of-defun` | 跳到当前/下一个顶层 form 结尾 |
| `C-M-h` | `mark-defun` | 选中当前/下一个顶层 form |
| `C-M-n` / `C-M-p` | `forward-node` / `backward-node` | 按语法树节点向前/向后移动 |
| `C-M-u` | `up-node` | 跳到外层语法节点的开头 |

defun 的判定规则是：光标在某个顶层 form 内时取这个 form；在 form 之间时取下一个；
在最后一个 form 之后时取最后一个。语法节点导航是通用的 tree-sitter 节点移动，
`M-x describe-node` 会在 echo area 显示 point 处节点的种类和字符范围。

## 4. 求值、加载与检查

下面的命令把 Scheme 直接送进正在运行的 zako，结果或错误显示在 echo area。求值时按
真实源码进行，折叠或虚拟显示不会影响结果；如果选区端点落在虚拟文本内部，会报
`Cannot evaluate virtual text`。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-x C-e` | `eval-last-sexp` | 求值 point 前的那个 sexp |
| `C-M-x` / `C-c C-e` | `eval-defun` | 求值 point 所在的顶层 form |
| `C-c C-r` | `eval-region` | 按顺序求值活动选区里的所有 form |
| `C-c C-b` | `eval-buffer` | 按顺序求值整个 buffer 里的所有 form |
| `C-c C-l` | `load-current-file` | 从磁盘加载当前 buffer 关联的文件 |
| `M-x load-file` | `load-file` | 提示输入路径并加载该文件 |

- `C-x C-e` 只求值 point 之前最近的一个 sexp，例如在 `(+ 1 2)` 后面按，会显示
  `=> 3`；错误显示为 `Eval error at line N: ...`。未闭合的 form/字符串会报
  `Unexpected EOF`，point 前没有完整 sexp 时提示 `No sexp before point`。
- `eval-defun` 求值当前或下一个顶层 form，同样用 `=> 值` 显示结果；没有 form 时
  提示 `No defun at point`。
- `eval-region` 需要先设置 mark 形成选区，否则提示 `No region`；`eval-region` 和
  `eval-buffer` 逐个 form 求值，全部成功后显示 `Evaluated N form(s)`。遇到错误会
  显示 `Eval error at line N: ...` 并停止。
- `C-c C-l` 读取的是**磁盘上的文件**，所以修改后要先 `C-x C-s` 保存再加载；当前
  buffer 没有关联文件时提示 `Buffer is not visiting a file`。`M-x load-file` 默认
  在提示行填入当前 buffer 的文件路径，也可以输入别的路径。
- 成功加载显示 `Loaded 路径`，加载出错显示 `Load error: ...`。`eval-buffer` 用的是
  内存里的文本，适合还没保存时快速试验；`load-current-file` 和 `load-file` 用
  磁盘文件，适合加载配置和工具函数。

在 `*scratch*` 里可以直接输入表达式、把 point 放在后面按 `C-x C-e` 观察结果；这
不会修改 buffer，只会把值或错误写到 echo area。求值后定义的函数和变量留在当前会话
里，可以继续使用。

## 5. 表达式、定义、函数与 let

Scheme 的代码就是一层层括号。每个括号列表的第一个元素是操作符或函数，后面是参数，
操作符和参数之间用空格分开，采用前缀写法：

```scheme
(+ 1 2)            ; 3
(+ 1 (* 2 3))      ; 7
(string-append "za" "ko")  ; "zako"
```

`;` 到行尾是注释；`#| ... |#` 是块注释。缩进是为了人读，不是语法要求，但 zako 的
scm-mode 会帮你自动缩进来保持可读。函数调用写成 `(函数 参数...)`，不会像数学那样
把 `+` 写在中间。

用 `define` 定义变量或函数：

```scheme
(define answer 42)

(define (square x)
  (* x x))

(square 5)         ; 25
```

`(define (square x) ...)` 是 `(define square (lambda (x) ...))` 的简写。
`lambda` 创建匿名函数，经常直接传给 `map` 或 `filter`：

```scheme
(map (lambda (x) (* x x)) '(1 2 3))   ; (1 4 9)
```

`let` 创建局部变量，括号里每一项是 `(变量 初始值)`：

```scheme
(let ((a 1) (b 2))
  (+ a b))          ; 3

(let* ((a 1)
       (b (+ a 1))) ; let* 后面的绑定能看到前面的变量
  b)                ; 2
```

`let` 的绑定是并行的（`b` 看不到同一组里的 `a`），`let*` 是顺序的。带名字的 `let`
是常用的循环写法：

```scheme
(let loop ((i 0) (total 0))
  (if (= i 5)
      total
      (loop (+ i 1) (+ total i))))   ; 10
```

函数可以带可变数量的参数，也可以在参数列表里用点号接收剩余参数：

```scheme
(define (greet name)
  (string-append "hello, " name))

(define (sum . numbers)
  (apply + numbers))

(sum 1 2 3)        ; 6
```

`set!` 修改一个已经存在的变量；`(define ...)` 定义新名字。zako core 里常见
`(box 初始值)`、`(unbox b)`、`(set-box! b 新值)` 三件套，用来保存会变化的共享状态
（例如当前命令、kill ring 版本号），读 core 时看到它们不用惊讶。

## 6. 条件、真假与相等比较

布尔值写成 `#t`（真）和 `#f`（假）。Scheme 里**只有 `#f` 是假**，`0`、`""`、空表
`'()` 都算真。`if` 的形式是：

```scheme
(if (> x 0)
    "positive"
    "not positive")
```

没有 else 分支时可以只写 then。多个条件用 `cond`：

```scheme
(cond
  ((< x 0) "negative")
  ((= x 0) "zero")
  (else "positive"))
```

`cond` 按顺序检查每个子句，第一个为真的子句返回其中最后一个表达式的值；`else`
子句总是兜底。常用的还有 `when` 和 `unless`：

```scheme
(when (> x 0) (message "正数"))
(unless (> x 0) (message "不是正数"))
```

逻辑运算有 `not`、`and`、`or`，比较数字用 `=`、`<`、`>`、`<=`、`>=`。谓词函数
（返回真/假的函数）名字通常以 `?` 结尾，例如 `null?`、`string?`、`number?`、
`symbol?`、`vector?`、`procedure?`、`list?`、`pair?`。

相等比较主要用两个：

- `equal?`：比较两个值的内容是否相等，列表、字符串、向量逐项比较，日常首选。
- `eq?`：判断是否是同一个对象或同一个符号，常用来比较符号，例如
  `(eq? name 'save-buffer)`；不要拿它来比较两个分别构造的列表或字符串。

## 7. 列表、符号、字符串与向量

**列表**由一对对 `cons` 单元串起来，用单引号 `'` 阻止求值。`'(1 2 3)` 等价于
`(quote (1 2 3))`，`'foo` 是一个符号（symbol）而不是字符串：

```scheme
'(1 2 3)           ; 列表 (1 2 3)，不会被当成函数调用
(list 1 2 3)       ; 同样得到 (1 2 3)
(cons 0 '(1 2))    ; (0 1 2)
(car '(1 2 3))     ; 1
(cdr '(1 2 3))     ; (2 3)
(append '(1 2) '(3 4))  ; (1 2 3 4)
(length '(a b c))  ; 3
(null? '())        ; #t，空表
```

`(car '())` 这样的操作会报错，处理列表前常用 `null?` 或 `pair?` 检查。`map` 对每个
元素调用函数并返回新列表，`for-each` 只遍历不收集结果，`list-ref` 按下标取元素，
`assoc` 在 alist（形如 `((key . value) ...)` 的关联列表）里按键查找。zako core 还
提供了 `filter`、`any`、`find-first`、`alist-get`、`alist-set`、`alist-remove` 等
辅助函数，定义在 `lisp/core/util.scm`。

**字符串**用双引号，支持 `\"`、`\\`、`\n`、`\t` 等转义。常见操作：

```scheme
(string-append "hello" " " "zako")  ; "hello zako"
(string-length "zako")              ; 4
(substring "zako" 1 3)              ; "ak"（起点包含，终点不包含）
(string=? "a" "a")                  ; #t
(string-ref "zako" 0)               ; #\z（字符）
(string-upcase "zako")              ; "ZAKO"
(string->symbol "hello")            ; 符号 hello
(symbol->string 'hello)             ; "hello"
(number->string 42)                 ; "42"
(string->number "42")               ; 42
```

包在双引号里的是字符串 `"foo"`，裸写的 `foo` 是标识符或符号 `'foo`；两者不能混用，
需要用 `string->symbol` / `symbol->string` 转换。单引号开头的是符号值 `'foo`。

**向量**是固定长度、可按整数下标访问的序列，用 `#(...)` 字面量或 `(vector ...)`
构造。`#(...)` 字面量是不可变向量，不能传给 `vector-set!`；需要修改元素时用
`(vector ...)` 创建可变向量。zako core 里大多数只读的小结构体（例如求值状态、
窗口矩形）就是不可变向量：

```scheme
#(1 2 3)                  ; 不可变向量字面量
(define v (vector 1 2 3)) ; 可变向量
(vector-ref v 0)           ; 1
(vector-length v)          ; 3
(vector-set! v 1 9)        ; v 变成 #(1 9 3)
(vector->list v)           ; (1 9 3)
(list->vector '(4 5))      ; #(4 5)
```

读 core 代码时按 `vector-ref` 的下标理解这些“按位置取字段”的向量即可。

## 8. 常见内建函数与错误处理

最常用的数字和列表函数包括 `+`、`-`、`*`、`/`、`=`、`<`、`>`、`<=`、`>=`、`max`、
`min`、`abs`、`even?`、`odd?`；列表函数包括 `list`、`cons`、`car`、`cdr`、
`null?`、`pair?`、`length`、`append`、`reverse`、`list-ref`、`map`、`for-each`、
`apply`、`assoc`；字符串和字符函数包括 `string-append`、`string-length`、
`substring`、`string=?`、`string-ref`、`string->list`、`list->string`、`char=?`、
`string->symbol`、`symbol->string`、`number->string`、`string->number`。

在 zako 里给用户反馈、报错和格式化值，用 core 提供的这些函数：

```scheme
(message "hello")                  ; 在底部 echo area 显示消息，并记入 *messages*
(error "something went wrong")     ; 抛出错误；命令循环会显示 "Error: ..."
(value->string '(1 2 3))           ; "(1 2 3)"，把任意值转成可显示的字符串
(message (string-append "值：" (value->string 42)))
(current-message)                  ; 最近一条消息（字符串）
```

`with-handler` 用来捕获一段代码里的错误，第一个参数是接收错误对象的函数，后面是
要执行的表达式：

```scheme
(with-handler
  (lambda (err)
    (message (string-append "出错了：" (value->string err))))
  (error "boom"))
```

`eval-string` 可以把一段 Scheme 源码字符串作为表达式求值并返回结果，例如
`(eval-string "(+ 1 2)")` 返回 `3`；`C-x C-e` 内部也是把源码交给它求值。对普通
用户命令来说，直接写 `(error "原因")` 就够了，命令循环会自动捕获并显示；需要自己
补救失败、返回替代值时才用 `with-handler`。

写配置时会碰到 zako core 里的这些宏和函数（它们都在启动时加载好了）：

- `define-buffer-local`、`setq-local`、`with-buffer-locals`：buffer-local 变量；
- `define-command`：定义并注册命令的简写；
- `define-minor-mode`：定义可开关的 minor mode；
- `message`、`error`、`with-handler`：消息与错误处理；
- `filter`、`any`、`find-first`、`string-prefix?`、`string-suffix?`、`string-join`：
  常用辅助函数。

下一章 [扩展 zako](tutorial-extend.md) 会把这些积木组装起来：加载配置、注册命令、
绑定键位、写模式和 hook、定义 face，以及一个完整示例。

## 9. 继续深入

- 编辑细节和与 Emacs 的差异：阅读本手册的 [`scm-mode` 文档](scheme-mode.md)。
- 完整原语和 Scheme API：阅读 [原语参考](reference-primitives.md) 和
  [Scheme 用户态 API 参考](reference-scheme-api.md)；完整命令表见
  [命令参考](reference-commands.md)。也可以直接读 `lisp/core/*.scm`，每个文件末尾的
  `(provide ...)` 列出了它对外提供的名字。
- 动手查当前会话：`C-x C-e` 求值表达式；`C-c h f` 查看命令说明；`C-c h a` 搜索
  命令；`C-c h i` 打开内置手册。启动时的 core 就在 `lisp/core/`，改完后重启即可
  生效。
