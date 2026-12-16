# Scheme 与扩展

zako 的解释器和用户态是 Steel Scheme：命令循环、keymap、模式、hook 和手册阅读器都
写在 `lisp/core/` 里，由 Rust 提供 buffer、window、渲染、IO 等原语。因此编辑 Scheme
和扩展 zako 是同一件事。这一章先讲 scm-mode 和求值，再补上读配置所需的最小语法，
最后用 Scheme 添加命令、键位、模式和 face。

## 1. 用 scm-mode 编辑 Scheme

用 `zako 文件名.scm` 启动，或用 `C-x C-f` 打开 `.scm` 文件，都会进入 `scm-mode`
（mode line 显示 `Scheme`）。`.ss`、`.sld`、`.sls` 后缀和启动时的 `*scratch*` 也
进入 scm-mode；`C-x b` 新建名为 `foo.scm` 的 buffer 会按名字自动推断模式。
`scheme-mode` 和裸 `scm` 是同一个模式的别名。scm-mode 使用 tree-sitter 做语法
高亮，并在局部键位里绑定缩进、结构导航、求值和加载命令。

| 按键 | 命令 | 动作 |
|---|---|---|
| `Enter` | `newline` | 换行；代码上下文里自动缩进 |
| `C-j` | `newline-and-indent` | 换行并显式缩进当前行 |
| `Tab` | `indent-for-tab-command` | 缩进当前行 |
| `C-c C-i` | `indent-region` | 缩进选区覆盖的每一行；无选区时提示 `No region` |
| `M-;` | `comment-dwim` | 给当前行或选区加注释；已注释则取消注释 |
| `C-c C-k` | `check-parens` | 检查圆/方括号是否配对，不平衡时跳到第一个问题位置 |
| `C-c C-p` | `match-paren` | 跳到匹配的括号 |

scm-mode 自动启用两个 buffer-local minor mode：`electric-pair-mode` 会在输入
`(`、`[`、`"` 时补上闭符号，在闭符号前自动跳过或成对删除；`electric-indent-mode`
会在代码上下文按 `Enter` 后自动缩进。可用 `M-x electric-pair-mode` /
`M-x electric-indent-mode` 开关。

按语法单位移动：

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-M-f` / `C-M-b` | `forward-sexp` / `backward-sexp` | 跳到下一个 / 上一个 sexp 边界 |
| `C-M-k` | `kill-sexp` | 删除下一个 sexp 并放入剪切环 |
| `C-M-SPC` | `mark-sexp` | 设置 mark 并选中下一个 sexp |
| `C-M-a` / `C-M-e` | `beginning-of-defun` / `end-of-defun` | 跳到当前或下一个顶层 form 的首 / 尾 |
| `C-M-h` | `mark-defun` | 选中当前或下一个顶层 form |
| `C-M-n` / `C-M-p` / `C-M-u` | `forward-node` / `backward-node` / `up-node` | 按语法树节点前进 / 后退 / 回到外层节点 |

## 2. 求值与加载

下面的命令把 Scheme 送进正在运行的 zako，结果显示在 echo area，不会修改 buffer。
求值按真实源码进行，折叠或虚拟显示不影响结果；选区端点落在虚拟文本内部时会报
`Cannot evaluate virtual text`。

| 按键 | 命令 | 动作 |
|---|---|---|
| `C-x C-e` | `eval-last-sexp` | 求值 point 前最近的 sexp |
| `C-M-x` / `C-c C-e` | `eval-defun` | 求值当前或下一个顶层 form |
| `C-c C-r` | `eval-region` | 按顺序求值选区里的所有 form |
| `C-c C-b` | `eval-buffer` | 按顺序求值整个 buffer |
| `C-c C-l` | `load-current-file` | 从磁盘加载当前 buffer 关联的文件 |
| `M-x load-file` | `load-file` | 提示输入路径并加载文件 |

在 `*scratch*` 里输入表达式、把 point 放在后面按 `C-x C-e`，成功会显示 `=> 值`，
出错显示 `Eval error at line N: ...`。未闭合 form 报 `Unexpected EOF`。求值后定义
的函数和变量留在当前会话中。

`eval-region` 需要先有选区，否则提示 `No region`；`eval-region` 和 `eval-buffer`
逐 form 求值，全部成功显示 `Evaluated N form(s)`，遇错停止。`C-c C-l` 和
`M-x load-file` 读的是**磁盘文件**：buffer 改完后要先 `C-x C-s` 再加载；当前
buffer 没有关联文件时 `C-c C-l` 提示 `Buffer is not visiting a file`，而
`M-x load-file` 默认填入当前路径也允许输入别的路径。成功加载显示 `Loaded 路径`。

## 3. 最小 Scheme 语法

读配置和写扩展只需要这些基本形式。代码是一层层括号列表，第一个元素是操作符或
函数，后面是参数；`;` 到行尾是注释，`#| ... |#` 是块注释，缩进只为可读。

```scheme
(+ 1 2)                    ; 3
(+ 1 (* 2 3))              ; 7
(string-append "za" "ko")  ; "zako"

(define answer 42)

(define (square x)
  (* x x))

(square 5)                 ; 25

(map (lambda (x) (* x x)) '(1 2 3))   ; (1 4 9)

(let ((a 1) (b 2))
  (+ a b))                 ; 3

(let* ((a 1)
       (b (+ a 1)))        ; let* 的顺序绑定能看到前面的变量
  b)                       ; 2
```

`(define (square x) ...)` 是 `(define square (lambda (x) ...))` 的简写。
`set!` 修改已有变量；zako core 里常用 `(box 初值)`、`(unbox b)`、`(set-box! b 新值)`
保存会变化的共享状态。

布尔值写作 `#t` 和 `#f`，只有 `#f` 算假。条件和比较：

```scheme
(if (> x 0)
    "positive"
    "not positive")

(cond
  ((< x 0) "negative")
  ((= x 0) "zero")
  (else "positive"))

(when (> x 0) (message "正数"))
(unless (> x 0) (message "不是正数"))
```

常用比较有 `=`、`<`、`>`、`<=`、`>=`，逻辑运算有 `not`、`and`、`or`；返回真假的
谓词通常以 `?` 结尾（`null?`、`string?`、`pair?` 等）。`equal?` 按内容比较，
日常首选；`eq?` 判断是否同一对象或符号，常用来比较符号，如 `(eq? name 'save-buffer)`。

列表用 `cons` 串起来，`'` 阻止求值；`'(1 2 3)` 等价于 `(quote (1 2 3))`：

```scheme
'(1 2 3)                  ; 列表 (1 2 3)
(list 1 2 3)              ; 同样得到 (1 2 3)
(cons 0 '(1 2))           ; (0 1 2)
(car '(1 2 3))            ; 1
(cdr '(1 2 3))            ; (2 3)
(append '(1 2) '(3 4))    ; (1 2 3 4)
(null? '())               ; #t

(string-append "hello" " " "zako")  ; "hello zako"
(string-length "zako")              ; 4
(substring "zako" 1 3)              ; "ak"
(string->symbol "hello")            ; 符号 hello
(symbol->string 'hello)             ; "hello"

(define v (vector 1 2 3))           ; 可变向量
(vector-ref v 0)                    ; 1
(vector-set! v 1 9)                 ; v 变成 #(1 9 3)
```

`#(1 2 3)` 是不可变向量字面量，不能传给 `vector-set!`。字符串 `"foo"` 和符号
`'foo` 不能混用，用 `string->symbol` / `symbol->string` 转换。core 里很多小结构
用不可变向量按位置存字段，读代码时用 `vector-ref` 理解即可。

给用户反馈和报错用：

```scheme
(message "hello")                  ; echo area 显示消息，并记入 *messages*
(error "something went wrong")     ; 抛出错误，命令循环显示 Error: ...
(value->string '(1 2 3))           ; "(1 2 3)"
(eval-string "(+ 1 2)")            ; 3
```

命令里直接 `(error "原因")` 即可，命令循环会捕获并显示。需要自己补救失败时才用
`with-handler`：

```scheme
(with-handler
  (lambda (err) (message (string-append "出错了：" (value->string err))))
  (error "boom"))
```

core 还提供 `filter`、`any`、`find-first`、`string-prefix?`、`string-suffix?`、
`string-join`、`alist-get`、`alist-set`、`alist-remove` 等辅助函数，定义在
`lisp/core/util.scm`。

## 4. 用户配置与模块

zako 的 core 从磁盘上的 `lisp/core/` 加载，入口是 `lisp/core/init.scm`，它用
`(require "模块.scm")` 加载同目录模块；每个模块末尾用 `(provide 名字 ...)` 公开
接口。查找顺序、启动流程等细节见 [Scheme 用户态 API 参考](reference-scheme-api.md)。

用户配置是平台配置目录下可选的 `init.scm`：

- Windows：`%APPDATA%\zako\init.scm`
- 其他平台：`$XDG_CONFIG_HOME/zako/init.scm` 或 `~/.config/zako/init.scm`

core 加载完后、进入命令循环前会加载它；文件不存在就跳过，加载失败只显示
`init error: ...`，不会阻止启动。个人配置建议放这里，避免更新 zako 时覆盖
`lisp/core`。需要拆分文件时用 `require` / `provide`：

```scheme
;; ~/.config/zako/init.scm
(require "my-todo.scm")
```

```scheme
;; 与 init.scm 同目录的 my-todo.scm
(define (todo-line text)
  (string-append "TODO: " text))

(provide todo-line)
```

## 5. 扩展点

### 命令与键位

普通函数用 `define` 定义；要让键位和 `M-x` 能调用，必须注册成命令：

```scheme
(define (insert-banner text)
  (insert (string-append "== " text " =="))
  (message (string-append "Inserted " text)))

(define (my-insert-banner)
  (let ((text (read-from-minibuffer "Banner: " "")))
    (if (string=? text "")
        (message "Cancelled")
        (insert-banner text))))

(register-command! 'my-insert-banner
                   "Insert a banner at point."
                   my-insert-banner)
```

`register-command!` 接收命令符号、说明字符串和函数。注册后 `M-x my-insert-banner`
可运行，`C-c h f` 可查看说明。约定：通过键位或 `M-x` 调用的命令不接收参数，交互
在命令内部用 `read-from-minibuffer` 或 `completing-read` 完成；把有参数的业务函数与
交互包装分开，测试脚本可直接调用业务函数。`define-command` 是

```scheme
(define-command 名字 "说明" body ...)
```

的快捷写法，等价于定义零参数函数并调用 `register-command!`。重新加载配置时，
重新执行 `register-command!` 或整段 `define-command` 会让旧键位用上新函数；只重新
求值普通 `define` 而没重新注册时，命令表里仍可能持有旧函数值。

常用编辑接口：`(current-buffer)`、`(buffer-text b)`、`(insert text)`、
`(delete-region start end)`、`(goto-char pos)`、`(point)`、`(point-max)`、
`(buffer-modified? b)`、`(save-current-buffer)`、`(find-buffer name)`、
`(get-buffer-create name)`、`(set-buffer b)`，位置是从 0 开始的字符下标。

全局键位用 `global-map`：

```scheme
(define-key global-map (kbd "C-c b") 'my-insert-banner)
```

`define-key` 不会自动注册命令；未注册的命令运行时会提示 `Unknown command`。个人
绑定建议使用 `C-c` 加字母或 `C-c C-x` 这类保留给用户的组合，避免覆盖默认键位。
主模式可以有自己的局部 map：

```scheme
(define my-mode-map (make-keymap))
(define-key my-mode-map (kbd "C-c C-b") 'my-insert-banner)
```

在模式函数里 `(use-local-map my-mode-map)` 安装；查找时先查局部 map 再查
`global-map`。切换主模式会清掉局部 map，所以要在模式函数里重新安装。
`C-c h b` 可列出当前绑定，`C-c h k` 可检查单个键最终解析到哪个命令。

### 模式、hook 与 buffer-local

主模式用函数建立，通常直接调用 `set-major-mode!`：

```scheme
(define (my-mode)
  (set-major-mode! 'my-mode "My Mode")
  (use-local-map my-mode-map)
  (setq-local comment-start "#")
  (run-hooks 'my-mode-hook)
  (run-hooks 'after-change-major-mode-hook))
```

`set-major-mode!` 设置模式符号和 mode line 名字，并重置局部 map、缩进函数、注释
前缀和 minor mode 状态；它不运行 hook，需要自己调用。这样定义的函数不会自动成为
命令，要 `M-x my-mode` 切换时再 `(register-command! 'my-mode "Switch to my-mode." my-mode)`。

minor mode 用 `define-minor-mode` 定义：

```scheme
(define-minor-mode my-highlight-mode "My Highlight")

(my-highlight-mode)      ; 切换
(my-highlight-mode 1)    ; 打开
(my-highlight-mode 0)    ; 关闭
(minor-mode-enabled? 'my-highlight-mode)
```

它把开关存入当前 buffer 的局部状态、生成可调用函数并自动注册为命令；开关时回显
`My Highlight enabled/disabled` 并运行 `minor-mode-hook`。当前 minor mode 没有
自动关联的专用 keymap，需要键位时使用主模式局部 map 或全局绑定。

hook 是按名字保存的函数列表：

```scheme
(define (my-mode-setup)
  (message "my-mode ready"))

(add-hook 'my-mode-hook my-mode-setup)
(remove-hook 'my-mode-hook my-mode-setup)
```

core 会运行 `post-command-hook`、`after-change-major-mode-hook`、`scm-mode-hook`、
`minor-mode-hook`；自定义 hook 需要自己调用 `(run-hooks 'my-hook)`。`add-hook`
把函数加到列表前面；用 lambda 时先保存到变量，之后才能用 `remove-hook` 删除。

buffer-local 变量让每个 buffer 有独立值：

```scheme
(define-buffer-local my-prefix ">> ")

(setq-local my-prefix "!! ")
(my-prefix)              ; "!! "（只在当前 buffer 生效）
(with-buffer-locals (my-prefix)
  (insert my-prefix))
```

### face 与 overlay

face 是一组显示样式。core 在 `lisp/core/faces.scm` 定义了 `keyword`、`string`、
`comment`、`number`、`function`、`delimiter`、`doc-link`、`isearch`、`error` 等
face，另有内建的 `default`、`region`、`mode-line`。用 `%define-face` 新建或重定义：

```scheme
(%define-face "todo-marker" "black" "yellow" #t #f #f #f)
```

七个参数依次是名字、前景色、背景色、是否粗体、是否斜体、是否下划线、是否变暗。
颜色可写 `"red"`、`"light-cyan"`、`"dark-gray"` 这类名字或 `"#RRGGBB"`；前景或
背景写空串、`"default"` 或 `"none"` 表示不设置，非法颜色会报错。对已有名字再次调用
会保留原 face id 只更新样式。把 face 用到文本上：

```scheme
(define id (%overlay-add (current-buffer) start end "todo-marker"))
(%overlay-remove (current-buffer) id)
```

位置是当前 buffer 的字符下标（从 0 开始，终点不包含）；不存在的 face 名字会报错。
`%overlay-clear` 清除整个 buffer 的 overlay。

### 完整示例：todo-mode

下面把前面的扩展点串起来。保存到用户 `init.scm` 后重启生效，或保存成 `.scm` 文件后
用下一节的方法加载：

```scheme
(define-buffer-local todo-prefix "TODO: ")

(%define-face "todo-marker" "black" "yellow" #t #f #f #f)

(define (todo-insert-line)
  (let* ((buffer (current-buffer))
         (start (point))
         (text (todo-prefix)))
    (insert text)
    (%overlay-add buffer start (+ start (string-length text)) "todo-marker")
    (message "Inserted todo marker")))

(register-command! 'todo-insert-line
                   "Insert a todo marker at point."
                   todo-insert-line)

(define todo-mode-map (make-keymap))
(define-key todo-mode-map (kbd "C-c C-m") 'todo-insert-line)

(define (todo-mode)
  (set-major-mode! 'todo-mode "Todo")
  (use-local-map todo-mode-map)
  (setq-local comment-start "#")
  (setq-local todo-prefix "# TODO: ")
  (run-hooks 'todo-mode-hook)
  (run-hooks 'after-change-major-mode-hook))

(register-command! 'todo-mode "Switch to todo-mode." todo-mode)

(add-hook 'todo-mode-hook (lambda () (message "todo-mode ready")))

(define-key global-map (kbd "C-c t") 'todo-insert-line)
```

验证：按 `M-x todo-mode` 后 mode line 显示 `Todo` 并回显 `todo-mode ready`；按
`C-c C-m` 插入带 `todo-marker` 高亮的 `# TODO: `，`C-x u` 可撤销；在任意 buffer
按全局的 `C-c t` 插入默认的 `TODO: `。`todo-prefix` 是 buffer-local，在 `todo-mode`
里是 `"# TODO: "`，别的 buffer 里是默认值。

## 6. 不重启就加载

- `C-x C-e` 求值 point 前一条表达式；`C-M-x` 求值整个顶层 form；`C-c C-b` 求值整个
  buffer。这些都在内存文本上工作，改完立刻生效。
- `C-c C-l` 加载当前 buffer 关联的磁盘文件，`M-x load-file` 提示路径；加载前先
  `C-x C-s` 保存。
- 重新加载 `init.scm` 会重新执行 `register-command!` 和 `define-key`，之后调用
  即使用新定义。注意 Steel 的编译单元限制：已加载的旧函数若直接调用另一个 helper，
  之后单独重定义该 helper，旧调用点可能仍指向旧定义；遇到行为没变时重启最稳妥。
- 无终端快速检查可用 `zako --init 文件 --eval 表达式`；详细 CLI 选项见手册。

## 7. 边界与继续阅读

Rust 提供 buffer、window、渲染、IO、任务等机制原语（名字带 `%` 前缀，位于
`crates/zako-lisp/src/native/`），Scheme 负责策略和大部分编辑器功能。大多数新功能
直接用现有原语和 core 接口在 Scheme 里实现即可；只有需要新的原子操作、无法表达的
机制或每帧/每键的热路径才下沉到 Rust，完整约定见 [zako 架构](architecture.md)。

- 编辑细节与和 Emacs 的差异： [`scm-mode` 文档](scheme-mode.md)
- 所有原语和 Scheme 接口：[原语参考](reference-primitives.md)、
  [Scheme 用户态 API 参考](reference-scheme-api.md)、
  [命令参考](reference-commands.md)
- 架构与实现：[zako 架构](architecture.md)、[测试策略](testing.md)
- 在 zako 里随时用 `C-x C-e` 求值，`C-c h f` 查命令，`C-c h a` 搜索命令，
  `C-c h i` 打开手册。

修改 `lisp/core` 后重启 zako；修改 zako 本身时运行 `cargo xtask test`，检查与构建
用 `cargo xtask check`、`cargo xtask build --release`。修改 `docs/*.md` 后运行
`cargo xtask docs` 重新生成 `lisp/doc` 里的手册数据。
