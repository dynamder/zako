# 扩展 zako：写自己的 Scheme 配置

zako 的命令、键位、模式、hook 和手册阅读器都是 Scheme 写的，所以扩展 zako 主要就是
写 Scheme。这一章从“文件放在哪、启动时怎么加载”讲起，然后依次介绍函数与命令、键位、
模式与 buffer-local、hook、face，最后给出一个可以直接粘贴运行的完整示例，以及不重启
就加载修改的方法。

## 1. core、用户配置与相关路径

zako 的 Scheme core 不在二进制里，它从磁盘上的 `lisp/core/` 加载，入口是
`lisp/core/init.scm`。启动时按下面的顺序寻找 core 目录：

1. 如果命令行给了 `--core 目录`，直接使用它。
2. 否则如果设置了环境变量 `ZAKO_CORE_DIR`，使用它指向的目录（目录里应有 `init.scm`）。
3. 否则检查当前工作目录下的 `lisp/core/`。
4. 否则从可执行文件所在目录开始向上查找 `lisp/core/`（最多 8 层），直到找到
   `init.scm` 为止。

发布包把可执行文件和 `lisp/` 放在一起，就是为了让第 4 步直接找到 core。如果找不到，
启动会报错并提示设置 `ZAKO_CORE_DIR`。

用户配置是一个可选的 `init.scm`：

- Windows：`%APPDATA%\zako\init.scm`
- 其他平台：`$XDG_CONFIG_HOME/zako/init.scm`；没有设置 `XDG_CONFIG_HOME` 时是
  `~/.config/zako/init.scm`

对于普通的 TUI、`--cli` 以及本地的一次性 `--eval`/`--load`/`--query` 会话，如果
用户 `init.scm` 存在，zako 会在 core 加载完之后、进入命令循环之前加载它；文件不存在
就跳过。`--batch` 只有在显式给出 `--init 文件` 时才加载指定的 init；`--connect`
不允许同时带 `--init`。加载失败时会把 `init error: ...` 显示在 echo area 并写到
标准错误，但不会阻止 zako 启动，所以配置写坏了也能进去修。

还有两个相关路径：

- `STEEL_HOME`（或 `ZAKO_STEEL_HOME`，前者优先）指定 Steel 运行时的可写数据目录；
  默认在 Windows 是 `%LOCALAPPDATA%\zako\steel`，其他平台是
  `$XDG_DATA_HOME/zako/steel` 或 `~/.local/share/zako/steel`。zako 启动时会选第一个
  可写目录并把 `STEEL_HOME` 设好。
- 内置手册的数据在 `lisp/doc/`，由 `docs/*.md` 生成；阅读手册用 `C-c h i`，不需要
  手动打开这些生成文件。

改 `lisp/core/*.scm` 需要重启 zako 才生效；个人配置放在用户 `init.scm` 更安全，也
不会在更新 zako 时被覆盖。

## 2. Scheme core 怎样加载

`lisp/core/init.scm` 是组合根，它本身不实现所有功能，而是用 `(require "模块.scm")`
引入同目录下的模块，例如 `keymap.scm`、`commands.scm`、`modes.scm`、`scm.scm`、
`isearch.scm`、`doc.scm`。每个模块末尾用 `(provide 名字 ...)` 声明自己对外提供的
函数、宏或变量；`require` 拿到的是这些被 `provide` 出来的名字，私有 helper 不会泄露
给别的模块。相对路径的 `require` 相对于当前文件所在目录解析。

启动加载顺序大致是：

1. Rust 侧先加载 `handler.scm`、`eval-raw.scm`、`eval.scm`，安装安全的错误处理、
   求值深度保护和 eval 包装。
2. 加载 `init.scm`，它用 `require` 按依赖顺序加载各个 core 模块，定义默认全局键位
   （`install-default-keymap`），并调用 `(zako-init)` 初始化当前 buffer、模式、
   mode line 和欢迎消息。
3. core 加载完后，扩展（例如 LSP）加载自己的 Scheme 层；然后加载用户 `init.scm`
   （如果存在）。
4. 进入 Scheme 写的命令循环 `command-loop`，不断等待事件、分派命令、运行
   `post-command-hook` 并刷新 mode line。

用户配置可以只写在一个 `init.scm` 里；想拆成多个文件时，可以像 core 一样写：

```scheme
;; ~/.config/zako/init.scm（Windows 为 %APPDATA%\zako\init.scm）
(require "my-todo.scm")
```

```scheme
;; 与 init.scm 放在同一目录的 my-todo.scm
(define (todo-line text)
  (string-append "TODO: " text))

(provide todo-line)
```

`provide` 里列出的名字才能被 `require` 方看到。也可以之后在运行时用
`M-x load-file` 加载单个文件，见第 8 节。

## 3. 写普通函数和命令

普通函数用 `define` 定义，和上一章一样：

```scheme
(define (insert-banner text)
  (insert (string-append "== " text " =="))
  (message (string-append "Inserted " text)))
```

要让一个函数能通过键位或 `M-x` 调用，需要用 `register-command!` 把它注册到命令表：

```scheme
(define (my-insert-banner)
  (let ((text (read-from-minibuffer "Banner: " "")))
    (if (string=? text "")
        (message "Cancelled")
        (insert-banner text))))

(register-command! 'my-insert-banner
                   "Insert a banner at point."
                   my-insert-banner)
```

`register-command!` 有三个参数：命令符号（带单引号）、给帮助系统看的说明字符串、
实际执行的函数。注册之后：

- `M-x my-insert-banner` 可以运行它；
- `C-c h f`（或 `M-x describe-command`）能查到说明和绑定；
- `C-c h a`（apropos）会按命令名和说明搜索到它。

有两个约定值得遵守：

- 通过键位或 `M-x` 调用的命令不接收参数，需要输入时在命令内部用
  `read-from-minibuffer` 或 `completing-read` 提示。`read-from-minibuffer` 返回用户
  输入的字符串，`completing-read` 额外接受候选列表并支持 `Tab` 前缀补全。输入为空
  通常调用 `(message "Cancelled")` 取消。
- 把“有参数的业务函数”和“负责提示的交互包装”分开写，例如上面的 `insert-banner`
  和 `my-insert-banner`。这样测试脚本可以直接调用业务函数，不必模拟按键。

`define-command` 是常用的语法糖：`(define-command 名字 "说明" body ...)` 等价于定义
一个无参数函数并调用 `register-command!` 注册。键位表里存的是命令符号，而
`register-command!` 存的是注册时传入的函数值；所以重新加载包含 `register-command!`
的整段配置（或重新求值整段 `define-command`）后，旧键位会自动调用新函数。如果只
重新求值 `(define (名字) ...)` 而没有重新执行对应的 `register-command!`，命令表里
仍然持有旧函数值，需要重新注册或重启才能让键位用上新定义。

常用的编辑接口：`(current-buffer)` 取当前 buffer，`(buffer-text b)` 取全文，
`(insert text)` 在 point 处插入，`(delete-region start end)` 删除区间，
`(goto-char pos)` 移动 point，`(point)`、`(point-max)` 取位置，
`(buffer-modified? b)`、`(save-current-buffer)`、`(find-buffer name)`、
`(get-buffer-create name)`、`(set-buffer b)`。位置是从 0 开始的字符下标。

## 4. 绑定键位与局部 map

全局键位用 `global-map` 和 `define-key` 修改：

```scheme
(define-key global-map (kbd "C-c b") 'my-insert-banner)
```

`kbd` 把按键写法的字符串解析成按键序列，`define-key` 接收 keymap、`(kbd "...")` 和
命令符号。`define-key` 不会自动注册命令，命令必须先通过 `register-command!` 或
`define-command` 注册，否则运行时会提示 `Unknown command`。个人绑定建议用 `C-c`
加一个字母或 `C-c C-x` 这种保留给用户的组合，避免覆盖默认键位。

每种主模式可以有自己的局部 keymap：

```scheme
(define my-mode-map (make-keymap))
(define-key my-mode-map (kbd "C-c C-b") 'my-insert-banner)
```

在模式函数里用 `(use-local-map my-mode-map)` 安装后，该 buffer 的按键查找先查局部
map，再查 `global-map`；同一个键在局部 map 里可以覆盖全局绑定。前缀键（例如 `C-c`）
的匹配是局部 map 和全局 map 的并集。切换主模式时 `set-major-mode!` 会先清掉局部
map，所以局部 map 要在模式函数里重新安装。`C-c h b`（`describe-bindings`）会同时
列出当前局部 map 和全局 map 的绑定；`C-c h k` 可以检查单个键最终解析到哪个命令。

## 5. 主模式、minor mode、hook 与 buffer-local

**主模式（major mode）**用函数建立。core 里的模式正文一般由核心内部宏
`define-derived-mode` 定义，但这个宏没有导出给用户配置；自己写模式时直接调用导出的
`set-major-mode!` 即可完成同样的事情：

```scheme
(define (my-mode)
  (set-major-mode! 'my-mode "My Mode")
  (use-local-map my-mode-map)
  (setq-local comment-start "#")
  (run-hooks 'my-mode-hook)
  (run-hooks 'after-change-major-mode-hook))
```

`set-major-mode!` 设置主模式符号和 mode line 上显示的名字，同时重置局部 map、缩进
函数、注释前缀和 minor mode 状态；它本身不运行 hook，随后的语句负责安装该模式自己的
设置并运行 `my-mode-hook` 和 `after-change-major-mode-hook`。和 `define-minor-mode`
不同，这样定义的模式函数不会自动注册为命令；如果希望用 `M-x my-mode` 切换，需要再
调用 `(register-command! 'my-mode "Switch to my-mode." my-mode)`。

**minor mode**用 `define-minor-mode` 定义：

```scheme
(define-minor-mode my-highlight-mode "My Highlight")

(my-highlight-mode)      ; 切换开关
(my-highlight-mode 1)    ; 显式打开
(my-highlight-mode 0)    ; 显式关闭
(minor-mode-enabled? 'my-highlight-mode)  ; 查询当前 buffer 是否开启
```

它自动做三件事：把开关状态保存在当前 buffer 的局部状态里，生成一个可直接调用的
函数（不传参数时切换，传一个参数时强制打开/关闭），并自动注册一个 `M-x` 可调用的
命令。开关时会打印 `My Highlight enabled/disabled` 并运行 `minor-mode-hook`。当前
实现里 minor mode **没有自动关联的专用 keymap**，需要键位时请用主模式的局部 map 或
全局绑定。`electric-pair-mode`、`electric-indent-mode` 就是这样定义的。

**hook** 是按键名保存的函数列表：

```scheme
(define (my-mode-setup)
  (message "my-mode ready"))

(add-hook 'my-mode-hook my-mode-setup)
(remove-hook 'my-mode-hook my-mode-setup)
```

core 实际会运行的 hook 有：`post-command-hook`（命令循环每处理完一个事件后运行）、
`after-change-major-mode-hook`（`define-derived-mode` 生成的模式和 `doc-mode`、
`help-mode` 结束时运行）、`scm-mode-hook`（进入 scm-mode 时）、`minor-mode-hook`（minor
mode 开关时）；我们自己写的模式函数里也照例显式调用后两个钩子。自定义 hook 只有在
自己调用 `(run-hooks 'my-hook)` 时才会执行。`add-hook` 会把函数加到列表前面；如果加
的是 lambda 且之后想用 `remove-hook` 删除，需要先把它保存到一个变量里再传入，因为
每次写新的 lambda 都是不同的函数对象，重复加载也会重复添加。

**buffer-local 变量**让每个 buffer 拥有独立的值。先用 `define-buffer-local` 声明
默认值，之后用 `(变量名)` 读取当前 buffer 的值，用 `setq-local` 写入：

```scheme
(define-buffer-local my-prefix ">> ")

(setq-local my-prefix "!! ")
(my-prefix)              ; "!! "（只在当前 buffer 生效）
(with-buffer-locals (my-prefix)
  (insert my-prefix))    ; 把局部值临时绑成词法变量使用
```

buffer 被 kill 时它的 buffer-local 表会被清掉。

## 6. 定义和使用 face

face 是一组显示样式。core 在 `lisp/core/faces.scm` 里定义语法高亮和手册使用的
face，例如 `keyword`、`string`、`comment`、`number`、`function`、`delimiter`、
`doc-link`、`isearch`、`error`、`warning` 等；此外还有内建的 `default`、`region`、
`mode-line` 等。face 可以通过底层原语 `%define-face` 重定义或新建：

```scheme
(%define-face "todo-marker" "black" "yellow" #t #f #f #f)
```

七个参数依次是：名字、前景色、背景色、是否粗体、是否斜体、是否下划线、是否变暗。
颜色可以写 `"red"`、`"light-cyan"`、`"dark-gray"` 这类名字，也可以写 `#RRGGBB`
（例如 `"#3b4252"`）；前景或背景写空串、`"default"` 或 `"none"` 表示不设置，非法
颜色会直接报错。对已有名字再次调用 `%define-face` 会保留原来的 face id 只更新样式，
所以已经画上去的高亮不会失效。

把 face 用到文本上可以用 overlay 原语：

```scheme
(define id (%overlay-add (current-buffer) start end "todo-marker"))
(%overlay-remove (current-buffer) id)
```

`%overlay-add` 的位置是当前 buffer 的字符下标（从 0 开始，区间终点不包含）；不存在的
face 名字会报错。`%overlay-clear` 清除整个 buffer 的 overlay。语法高亮的颜色映射则在
语言 profile 和 `lisp/core/faces.scm` 里配置，改完 core 需要重启。

## 7. 完整示例：todo-mode

下面的配置把本章的东西串起来：定义一个 buffer-local 前缀、一个 face、一个普通函数、
两个注册命令、局部 map 和全局键位、一个主模式和它的 hook。把代码保存到用户配置
`init.scm` 后重启会生效；也可以先保存成任意 `.scm` 文件，再用后面的方法加载。

```scheme
;; todo-mode：把一行文本标成待办事项的示例

(define-buffer-local todo-prefix "TODO: ")

(%define-face "todo-marker" "black" "yellow" #t #f #f #f)

(define (todo-line text)
  (string-append (todo-prefix) text))

(define (todo-insert-line)
  (let* ((buffer (current-buffer))
         (start (point))
         (text (todo-line "")))
    (insert text)
    (%overlay-add buffer
                  start
                  (+ start (string-length text))
                  "todo-marker")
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

(add-hook 'todo-mode-hook
          (lambda () (message "todo-mode ready")))

(define-key global-map (kbd "C-c t") 'todo-insert-line)
```

可以这样验证：

1. 用 `C-x b` 新建一个临时 buffer（或者打开一个 `.txt` 文件）。
2. 按 `M-x todo-mode` 回车，mode line 的模式变成 `Todo`，底部显示
   `todo-mode ready`。
3. 按 `C-c C-m`，当前 buffer 会插入 `# TODO: `，这段前缀被 `todo-marker` face
   高亮，point 停在前缀后面，可以继续输入任务内容。再按一次 `C-x u` 可以撤销插入。
4. 在任意 buffer 里按全局的 `C-c t`，会插入默认前缀 `TODO: `；说明全局绑定不依赖
   `todo-mode`。
5. 在 `todo-mode` 的 buffer 里用 `C-c h k` 输入 `C-c C-m`（或在任意 buffer 里输入
   全局键 `C-c t`），可以确认键位绑定到了 `todo-insert-line`；`C-c h f` 输入
   `todo-mode` 可以看到注册的说明。

`todo-prefix` 是 buffer-local 变量：在 `todo-mode` 里它的值是 `"# TODO: "`，在别的
buffer 里是默认的 `"TODO: "`；即使切回别的模式，当前 buffer 里已经设过的局部值也
会保留。可以把模式函数里的 `setq-local` 改成别的前缀后重新加载试验。`todo-mode-hook`
里的 lambda 每次进入 `todo-mode` 都会执行，这里只是发一条消息；真正的扩展可以在这里
设置更多 buffer-local 变量或启用某个 minor mode。

## 8. 不重启就加载和求值

开发配置时不必每次都重启 zako：

- 在任意 `.scm` buffer 里把 point 放在一个表达式后面，按 `C-x C-e` 只求值这一条；
  放在函数定义里按 `C-M-x`（或 `C-c C-e`）求值整个顶层 form；`C-c C-b` 求值整个
  buffer。它们都在内存文本上工作，改完马上可以看到结果。
- 想把文件作为文件加载，先用 `C-x C-s` 保存，再按 `C-c C-l`（已有文件路径时）或
  `M-x load-file`（提示输入路径，默认填当前 buffer 的文件名）从磁盘重新加载。加载
  成功会在 echo area 显示 `Loaded 路径`；出错显示 `Load error: ...`。
- 重新加载 `init.scm` 后，里面用 `register-command!` 定义的命令会重新写入函数值，
  用 `define-key` 写的绑定会更新 keymap，新的调用会立刻用到新定义。
- 有一个 Steel 的编译单元限制：已经加载的旧函数如果直接调用了另一个 helper，之后
  单独重新定义那个 helper，旧函数里的调用点可能仍然指向旧定义。遇到“改了 helper
  但旧命令行为没变”的情况，重启 zako 最稳妥；重新注册命令本身通常无需重启。

想脱离 TUI 快速检查配置，可以用无终端模式，例如 `--init 文件` 加载指定 init 后配合
`--eval` 执行表达式。`--init` 只适用于 `--eval`、`--load`、`--query`、`--batch`
这类无终端模式，TUI 不会接受它；对于本地一次性会话，`--init` 会替代默认的用户
init 文件，而 `--batch` 不传 `--init` 时不加载用户 init。日常交互还是直接用
`C-x C-e` 和 `C-c C-l`。

## 9. Rust/Scheme 边界、源码与测试

zako 的职责划分是：Rust 提供机制原语（buffer、窗口、渲染、IO、任务等），Scheme
负责策略和大部分编辑器功能。命令循环、keymap、minibuffer、模式、hook、scm-mode、
isearch、query-replace、kill ring 和手册阅读器都在 `lisp/core/*.scm` 里实现；Rust
侧的原语在 `crates/zako-lisp/src/native/` 下，按功能分成 `buffer.rs`、`window.rs`、
`files.rs`、`display.rs` 等模块，名字带 `%` 前缀。因此**大多数功能适合写在 Scheme
里**：用已有的 `%` 原语和 core 包装函数就能完成，不需要改 Rust。只有需要新的原子
操作、无法用已有原语表达的机制，或者每帧/每键的热路径才值得下沉到 Rust；完整的
边界约定见 [`zako 架构`](architecture.md)。

想了解更多 API 和源码：

- 原语与底层机制：读 [原生原语参考](reference-primitives.md) 和
  `crates/zako-lisp/src/native/`、`lisp/core/*.scm`；
- Scheme 用户态接口：[Scheme 用户态 API 参考](reference-scheme-api.md)，每个 core
  文件末尾的 `provide` 是它公开的接口；
- 命令清单与说明：[命令参考](reference-commands.md)，或在 zako 里用
  `C-c h b`、`C-c h a`、`C-c h f`；
- 架构与实现约定：[`zako 架构`](architecture.md)；
- 测试怎么写：[`测试策略`](testing.md)，测试脚本在 `lisp/tests/` 下。

如果你修改的是 zako 本身而不只是用户配置，记得运行 `cargo xtask test`：它会跑 Rust
单元测试和 Scheme 行为脚本。完整检查和构建可分别用 `cargo xtask check`、
`cargo xtask build --release`。修改 `lisp/core` 后重启 zako；修改 `docs/*.md` 后需要
运行 `cargo xtask docs` 重新生成 `lisp/doc` 里的手册数据。
