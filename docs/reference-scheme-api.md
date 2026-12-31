# zako Scheme 用户态 API 参考

本文按领域整理 `lisp/core` 暴露给扩展作者和 init 脚本的 Scheme API。位置默认是显示文本的字符下标（display char index）；凡是名字带 `source-` 的参数/返回值使用原始 source 坐标。Buffer、窗口、overlay、虚拟 span、任务等的句柄都是整数；对不存在或当前客户端不可见的句柄，原生层会抛出错误而不是返回哨兵值。

约定：尾缀 `!` 表示会修改状态，`?` 表示谓词。各模块文件用 `(require "...")` 引入依赖，用 `(provide ...)` 声明导出；`init.scm` 由 Rust 以 `load` 装入全局环境，因此顶层定义也可被用户脚本和 `--eval` 直接调用。下文以模块 `provide` 列表为主；少数有用但未列入 `provide` 的顶层辅助会注明“顶层”。

底层 `%` 原语（`%buffer-*`、`%lsp-*`、`%task-*` 等）见[原语参考](reference-primitives.md)；命令表、键位表、小缓冲循环和默认键位的完整说明见[命令参考](reference-commands.md)。

## 加载、模块与启动

### 核心发现与启动顺序

核心不从二进制内嵌，启动时按以下顺序查找 `lisp/core`（目录内必须有 `init.scm`）：

1. 命令行 `--core DIR`；
2. 环境变量 `ZAKO_CORE_DIR`；
3. 当前工作目录下的 `lisp/core`；
4. 可执行文件所在目录及其祖先目录下的 `lisp/core`（最多向上 8 层，覆盖 `target/debug` 与发行包布局）。

Rust 启动流程（`crates/zako-lisp/src/engine.rs`）：

1. `create_engine` 创建 Steel `Engine`，先调用 `native::register` 注册编辑器原语，再按顺序调用每个 host `Extension::register`；
2. `load_core_from` 捕获原始 eval 原语，依次加载 `handler.scm`、`eval-raw.scm`、`eval.scm`，然后 `(load ".../init.scm")`，再重新加载 `eval.scm`、安装 eval 深度守卫并清除客户端 eval 生命周期私名；
3. 调用每个扩展的 `Extension::load(engine, core_dir)`（失败只在 echo/stderr 报错，不阻止会话）；
4. 发布引擎全局变量给扩展。

`init.scm` 的 `require` 顺序是：`util`、`faces`、`vars`、`messages`、`events`、`hooks`、`keymap`、`buffer`、`window`、`float`、`virtuals`、`undo`、`files`、`modes`、`languages`、`fold`、`minibuffer`、`kill-ring`、`dish`、`commands`、`virtual-commands`、`isearch`、`query-replace`、`doc`、`welcome`、`tasks`、`state`、`scm`、`command-loop`、`completion`；`files.scm` 与 `minibuffer.scm` 也会 require `completion.scm`，而 `completion.scm` 会 require `float.scm`。`init.scm` 在 require 之后调用 `(set-completion-carrier! completion-popup-carrier)`；该载体按 `*completion-popup-position*`（默认 `below-prompt`）在 minibuffer window 的提示行下方渲染候选，`above-minibuffer` / `at-point` 时复用 floating 弹窗。`lsp.scm` 不在这里 require，而由 LSP host 扩展在 core 加载后通过 `Extension::load` 加载。

`init.scm` 末尾定义 `zako-init` 并立即调用：`(set-running! #t)`、安装默认键位（清空并重填 `global-map`、清空 key prefix）、当前 buffer 有文件则 `set-auto-mode` 否则 `(scm-mode)`、`refresh-modelines`、回显 banner。Rust 在用户 init 加载完成后对 TUI、`--cli` 与 daemon 调用顶层 `(zako-startup)`：当前 buffer 没有访问文件且 `(welcome-page-enabled?)` 为真时打开 `*Welcome*` 并重新回显 banner，否则保持当前 buffer（无文件时即 `*scratch*`）；`--eval`、`--load`、`--query` 与 `--batch` 不调用它。

### 用户 init 与 headless 入口

- 平台配置目录：Windows 为 `%APPDATA%\zako\init.scm`，其他平台为 `$XDG_CONFIG_HOME/zako/init.scm` 或 `~/.config/zako/init.scm`。
- TUI、`--cli` 以及一次性 `--eval`/`--load`/`--query` 的本地会话若该文件存在会自动加载；`--connect` 不允许 `--init`。
- `--batch` 只有在显式给出 `--init FILE` 时才加载用户 init，之后加载 batch 脚本。
- 用户 init 加载失败时回显 `init error: ...` 并写 stderr，会话继续。
- 无参数启动默认打开只读欢迎页 `*Welcome*`，里面列出内置文档入口；带文件参数启动不会打开。要恢复启动即停在 `*scratch*`，在用户 init 中写 `(set-welcome-page-enabled! #f)`。LSP 自动启动默认开启；在用户 init 中写 `(set-box! *lsp-auto-start* #f)` 可关闭。
- 常见 CLI：`--eval SRC`（求值一个表达式并打印结果）、`--load FILE`（可重复，作为一个 `(begin ...)` 求值）、`--cli`（REPL：`:frame`、`:version`、`:eval`、`:quit`，裸行求值）、`--batch FILE`、`--query PATH`（`version`、`snapshot-version`、`frame`、`frame/...`、`buffer/ID/text`）、`--size WxH`、`--json`、`--dump-frame[=text|ansi]`、`--dump-buffer`、`--core DIR`、`--daemon`、`--connect`、`--panic`。`--init FILE` 只适用于 headless 模式（batch 与一次性 eval/load/query）。

### 求值、加载与通用工具

- `(eval-string source)`：求值一个源字符串并返回结果；受 eval 深度守卫保护。
- `(eval form)`：字符串、字符、数字、布尔值原样返回；其他值先经过值深度检查，再以 `(value->string form)` 编译求值（这样带点对等 reader 表达式也能正确求值）。
- `(load path)`：包装过的加载函数；展开/解析路径后压入加载路径栈，在 `dynamic-wind` 中调用受守卫的 raw load，退出时弹栈。
- `(load-file path)` 是命令入口，内部调用 `(load-scheme-file path)`（见文件 API）。
- `(zako-version)` 返回版本字符串；`(zako-banner)` 返回启动 banner 字符串（顶层，未列入 provide）。
- `(with-handler (lambda (error) ...) body ...)` 宏来自 `handler.scm`：捕获 `body` 抛出的错误并把 error 值传给 handler；handler 的返回值成为整个表达式的结果。handler 内部再次抛出的错误会被内层处理器吞掉，不会杀死 owner 线程；需要向调用方传播失败时，请返回明确的失败值或标记。
- `util.scm` 通用列表/字符串辅助（Steel 0.8.3 缺少的部分 SRFI-1 功能）：

| 函数 | 行为 |
|---|---|
| `(string-prefix? prefix text)` / `(string-suffix? suffix text)` | 前后缀判断，返回布尔值。 |
| `(string-join parts sep)` | 用 `sep` 连接字符串列表；空列表返回 `""`。 |
| `(string-whitespace? text)` | 是否是单个空格、制表符、换行或回车。 |
| `(value->string value)` | 用安全格式化器把任意 Scheme 值转为字符串；字符串原样返回。 |
| `(replicate text count)` | 重复拼接 `count` 次（`<= 0` 返回 `""`）。 |
| `(alist-remove key alist)` / `(alist-set key value alist)` / `(alist-get key alist default)` | alist 删除、前置覆盖写入、按 `assoc` 查找；`alist-set` 会移除旧键并 cons 新条目。 |
| `(filter pred items)` / `(any pred items)` / `(find-first pred items)` | 过滤、存在性判断、返回首个满足项或 `#f`。 |
| `(vector->list v)` / `(list-take items count)` | 向量转列表、取前 `count` 项。 |
| `(common-prefix-2 a b)` / `(common-prefix strings)` | 两串/字符串列表的公共前缀。 |

### 命令表接口

`vars.scm` 提供命令与 buffer-local 基础设施；命令语义详见[命令参考](reference-commands.md)。

- `(register-command! symbol doc [function])` 写入 `(symbol doc function)`；返回 `symbol`。
- `(command-lookup symbol)` → 函数或 `#f`；`(command-doc symbol)` → 文档或 `#f`。
- `(command-symbols)` / `(command-names)` → symbol 列表 / 字符串列表（新注册在前）。
- `(define-command name doc body ...)` 宏：定义零参函数 `(name)` 并注册。
- `(run-command command)`、`(handle-key key)`、`(handle-event event)`、`(running?)`、`(set-running! value)`、`(this-command)`、`(last-command)`、`(record-command! command)` 定义在 `commands.scm`，见命令参考。

## 缓冲与 buffer-local 变量

### Buffer 查询与状态

Buffer 包装主要集中在 `buffer.scm`，返回值与错误契约如下：

| 函数 | 返回/行为 |
|---|---|
| `(current-buffer)` | 当前 buffer 的整数 id：在客户端 eval 上下文内是本次 eval 当前上下文 buffer，否则是选中窗口的 buffer（`Runtime::current_buffer_id`）。 |
| `(set-buffer buffer)` | 切换当前上下文的 buffer（`%focus-buffer`），成功返回 `buffer`。在客户端 eval 上下文内：把本次 eval 的当前 buffer 设为 `buffer`，不改变共享窗口，可切到对该 eval 客户端可见的共享 buffer 或该客户端自己的私有 context buffer；其他 buffer 抛错。在 eval 之外：让选中的共享窗口显示该 buffer，只接受共享 buffer，私有 context buffer 会抛错。 |
| `(buffer-name buffer)` | buffer 名。 |
| `(buffer-file-name buffer)` | 访问文件的路径字符串；没有文件时为 `#f`。 |
| `(set-buffer-file-name! buffer path)` | 把路径设为 `path`（`""` 清除）；会清除磁盘指纹；顶层写入不做展开。 |
| `(buffer-list)` | 共享 buffer 的 id 列表；任何客户端的私有 eval context buffer 都不出现在列表中（不按 viewer 过滤）。 |
| `(buffer-names)` | 与 `buffer-list` 同序的名字列表。 |
| `(find-buffer name)` | 按精确名字查找共享 buffer，返回 id 或 `#f`；私有 context buffer 不参与匹配。 |
| `(get-buffer-create name)` | 总是创建新的共享 buffer；重名时由原生层生成 `name<2>`、`name<3>` 等唯一名；返回 id。 |
| `(kill-buffer-object buffer)` | 先清该 buffer 的 buffer-local 表，再杀掉原生 buffer；窗口会回退到其他共享 buffer 或新建 `*scratch*`；不能杀客户端 eval context buffer。 |
| `(buffer-text buffer)` | 当前显示文本（含虚拟内容）；不是 source 投影。 |
| `(buffer-size buffer)` | 显示文本的字符数（`%buffer-length`）。 |
| `(point)` / `(goto-char position)` | 当前 buffer 的 point / 设置 point 并返回归一化后的位置；若选中窗口显示该 buffer 会同步滚动视图。 |
| `(point-min)` / `(point-max)` | `0` / 当前 buffer 的字符数。 |
| `(buffer-point buffer)` | 指定 buffer 的 point。 |
| `(buffer-substring start end)` | 当前 buffer 的显示字符切片；越界抛 `"bad substring range"`。 |
| `(buffer-char-at position)` | 位置处的单个字符，越界返回 `""`。 |
| `(buffer-line line)` | 0-based 行的文本（不含行尾换行）；行号越界由原生层截到有效行。 |
| `(line-bounds line)` | 0-based 行的 `(start end)`（去掉行尾换行）。 |
| `(char-line position)` / `(line-number-at-pos position)` | 0-based 行号 / 1-based 行号。 |
| `(current-line-index)` / `(current-line-number)` | point 的 0-based / 1-based 行号。 |
| `(beginning-of-line-position)` / `(end-of-line-position)` | point 所在行的起止位置。 |
| `(buffer-modified? buffer)` / `(set-buffer-modified! buffer value)` | 读取/设置 modified 标志；后者返回原生 void。 |
| `(buffer-read-only? buffer)` | source 不可写时为真（`read-only` 或 `locked`）。 |
| `(buffer-edit-mode buffer)` | 返回符号 `'writable`、`'read-only` 或 `'locked`。 |
| `(buffer-source-writable? buffer)` | 仅 `'writable` 为 `#t`。 |
| `(buffer-virtual-writable? buffer)` | 不是 `'locked` 即为 `#t`（`read-only` 仍允许虚拟内容操作）。 |
| `(buffer-protection-message buffer)` | `'locked` 返回 `"Buffer is locked"`，否则 `"Buffer is read-only"`。 |
| `(set-buffer-edit-mode! buffer mode)` | 接受符号 `'writable`/`'read-only`/`'locked`，未知值抛 `"unknown buffer edit mode: ..."`；返回 `mode`。 |
| `(set-buffer-read-only! buffer value)` | `value` 为真设为 `read-only`，否则 `writable`（会清掉 `locked`）。 |
| `(set-buffer-text! buffer text)` | 整段替换文本；要求 source 可写；重置 point、mark、markers、overlays、spans、undo 并把 modified 置 `#f`；不可写时抛错。 |
| `(mark)` | 当前 buffer 的 mark 位置或 `#f`。 |
| `(region)` | 有 mark 时返回排序后的 `(start end)` 列表（仅显示坐标范围，不检查 mark 与 point 是否同 region）。 |

### Buffer-local 变量

Buffer-local 表按键为 buffer id、变量名为 symbol 存储；读取和写入都作用于调用时的当前 buffer：

- `(define-buffer-local name default)` 宏：登记默认值并定义零参读取器 `(name)`；读取器在当前 buffer 未设置时返回 `default`。
- `(setq-local name value)` 宏：展开为 `(set-buffer-local! 'name value)`，即使 `name` 在 `with-buffer-locals` 中被词法遮蔽也会写回 buffer-local 表。
- `(with-buffer-locals (name ...) body ...)` 宏：在进入 `body` 时把各读取器的当前值绑定为词法变量。
- `(set-buffer-local! name value)` 写入当前 buffer 并返回 `value`。
- `(buffer-local-value name default)` 读取当前 buffer 的绑定，缺省返回 `default`。
- `(buffer-local-bound? name)` 当前 buffer 是否有该名字的显式绑定（显式存 `#f` 也算已绑定）。
- `(buffer-local-table buffer)` 返回该 buffer 的 `(name . value)` alist，没有则 `'()`。
- `(register-buffer-local-default! name value)` 登记默认值到默认表；`(clear-buffer-locals! buffer)` 清空指定 buffer 的全部绑定（`kill-buffer-object` 会调用它）。
- 内置 buffer-local 变量：`major-mode`（默认 `'fundamental-mode`）、`mode-name`（默认 `"Fundamental"`）、`comment-start`（默认 `"#"`）、`indent-line-function`（默认 `#f`）、`*minor-modes*`（默认 `'()`）、`*local-keymap*`（默认 `#f`）、`*doc-node*`、`*doc-links*`。fold 使用 `(buffer-local-value '*fold-spans* '())` / `(set-buffer-local! '*fold-spans* spans)`，不生成读取器。

```scheme
(define-buffer-local my-flag #f)
(setq-local my-flag #t)
(my-flag)                        ; => #t
(with-buffer-locals (comment-start)
  comment-start)                 ; 读入词法变量
```

## 模式与钩子

### 主模式

- `(set-major-mode! symbol name)`：设置 `major-mode` 与 `mode-name`，并把 `*local-keymap*` 重置为 `#f`、`indent-line-function` 为 `#f`、`comment-start` 为 `"#"`、`*minor-modes*` 为 `'()`；同时调用原生 `%set-mode-name!`。它不运行任何 hook。
- `(define-derived-mode name label body ...)` 宏：定义 `(name)` 函数，依次调用 `(set-major-mode! 'name label)`、执行 `body ...`、运行 `after-change-major-mode-hook`。
- 内置模式：`fundamental-mode`（`Fundamental`）、`text-mode`（`Text`）、`prog-mode`（`Prog`）、`scm-mode`（`Scheme`）；`scheme-mode` 和 `scm` 是 `scm-mode` 的顶层别名（未列入 provide）。`scm-mode` 设置 `comment-start` 为 `";"`、把 buffer language 设为 `"scheme"`、运行 `scm-mode-hook`。加载 `scm.scm` 时通过 `add-hook` 把 `scm-mode-setup` 加入 `scm-mode-hook`，它安装 `scm-mode-map`、设置 `indent-line-function` 为 `scm-indent-line`，并启用 `electric-pair-mode` 与 `electric-indent-mode`。
- `(scm-indent-line)`：scm-mode 的缩进函数；在虚拟 region 或无法确定缩进列时不动，否则重写当前行前导空白并保持 point 相对位置；返回移动后的 point 或 `#f`。缩进规则表是顶层的 `*scm-indent-specs*`（`define`/`lambda`/`let`/`begin` 等 `body` 规则、`if 2`、`when 1` 等）。

自动模式：

- `auto-mode-alist`：目前是 `(("scheme" . scm-mode))`。
- `(auto-mode-for path)`：先查 `%language-for-path`；有 profile 时若其 id 在 `auto-mode-alist` 则用对应 mode，否则用 `prog-mode`；无 profile 时 `.md`/`.txt` 用 `text-mode`，其余 `fundamental-mode`。
- `(set-auto-mode)`：按当前 buffer 文件名（无文件名用 buffer 名）调用对应模式函数。`(maybe-set-auto-mode-for-name)`：仅在当前 `major-mode` 为 `fundamental-mode` 时调用 `set-auto-mode`（新建 buffer 的初始猜测用）。顶层还有 `auto-mode-path` 与 `font-lock-mode`（v1 兼容桩，恒返回 `#t`）。

### 次模式与 electric 编辑

- `(define-minor-mode name label)` 宏：定义函数 `(name . args)`，无参时切换、带参时按第一个参数的真假启用/禁用；把结果规范化为 `#t`/`#f` 存入 buffer-local 的 `*minor-modes*` alist；回显 `"<label> enabled"` 或 `"<label> disabled"`；运行 `minor-mode-hook`；返回最终布尔值。同时注册同名命令，文档为 `"Toggle <label>."`（两参数注册，`command-lookup` 会回退到 eval 函数）。
- `(minor-mode-enabled? symbol)` 查询当前 buffer 是否启用某次模式。
- 顶层辅助 `set-minor-mode!`、`toggle-minor-mode!` 也可直接调用（未列入 provide）。
- 内置次模式：`electric-pair-mode`（`"Electric pairs"`）、`electric-indent-mode`（`"Electric indent"`）。
- electric 辅助（供命令/扩展复用）：`(electric-pair-insert-char character)` 按括号/引号配对规则插入并返回 `#t`；`(electric-pair-close-skip? character)` 判断是否应跳过已存在的闭合符；`(electric-pair-delete-backward)` 成对删除并返回布尔值。

### 钩子

- `(add-hook name function)`：把 `function` 前插到 `name` 的钩子列表（最新添加的最先运行），返回 `name`；函数值会被直接保存，建议传函数/lambda（闭包需自行保存引用以移除）。
- `(remove-hook name function)`：移除所有 `equal?` 的该函数，返回 `name`。
- `(run-hooks name)`：按当前列表顺序逐个调用；每个调用的错误被 `with-handler` 捕获并 `error-message "Hook error: ..."`，不会中断后续钩子。返回未指定（`for-each` 结果）。
- `(hook-functions name)`：返回该钩子的函数列表（无则为 `'()`）。
- 核心已使用的钩子名：`after-init-hook`（用户 init 加载后、交互启动或 headless 脚本之前）、`before-event-hook`（`next-event` 每次阻塞前）、`post-command-hook`（命令循环每轮事件后运行）、`after-change-major-mode-hook`（`define-derived-mode` 末尾与 `doc-mode`/`help-mode` 末尾）、`scm-mode-hook`、`minor-mode-hook`。

## 窗口、frame 与 mode line

- `(selected-window)`：当前选中窗口 id。
- `(window-list)`：当前 frame 的叶窗口 id 列表。
- `(window-buffer window)`：窗口显示的 buffer id。
- `(window-width window)`：窗口矩形宽度（列）。
- `(window-body-height window)`：不含 mode line 的文本行数。
- `(window-rect window)`（顶层，未列入 provide）：返回 `(x y width height)`，单位是字符单元，0-based。
- `(split-window-below)`：上下拆分当前窗口，返回新窗口 id；空间不足时原生层返回 0（不抛错）。
- `(split-window-right)`：左右拆分当前窗口，返回新窗口 id；空间不足返回 0。
- `(delete-window)`：删除当前窗口；只剩一个窗口时抛错（`LastWindow`）。
- `(other-window)`：选择下一个窗口并返回窗口 id。
- `(recenter)`：把当前窗口的 point 行滚动到中间（`%window-recenter!`）；不循环，query-replace 的 `C-l` 使用它。
- `(recenter-top-bottom)`（`commands.scm`）：`recenter` 命令的实现；首次把 point 行放到中间，连续调用按 middle → top → bottom 循环；状态基于 `last-command` 是否为 `recenter`，任何其它经 `run-command` 的命令都会把下一次调用重置为中间。
- `(refresh-modelines)`：为 `window-list` 中每个窗口重新计算并设置 mode line 文本。
- 浮动窗口（`float.scm`）：`(float-window-open! buffer x y width height z)` 打开并返回 window id；`(float-window-move! window x y width height)` 移动/缩放（z 不变）；`(float-window-close! window)` 关闭；`(float-window-rect window)` 返回 `(x y width height)`；`(float-window-z window)` 返回 z 或 `#f`；`(float-window? window)` 判断是否 floating。floating 窗口不出现在 `window-list`，不能被选中/删除，关闭不影响 tiled 布局；矩形必须落在 frame 内容区内，`%resize-frame!` 会将其 clamp 到新内容区。位置与锚定策略由 Scheme 决定。

Mode line 文本由 `window.scm` 生成（以下辅助是顶层，未列入 provide）：`(window-modeline-text window)` 拼接 `" <buffer-name>  <mode-name>  L<line>:<col>  <*|->"`，其中行列为 1-based；有选区时追加 `"  R:<字符数>"`；若 buffer 有虚拟 span，当前 point 在虚拟 region 时追加 `"  [V<span-id>]"`，否则追加 `"  [R]"`。`window-modeline-selection` 与 `window-modeline-region` 分别构造这两段。目前只有一个 frame，没有多 frame API。

## 文件、编码与路径

### 路径与文件系统

- `(expand-file-name path)`：相对路径按会话 cwd（`%getcwd`）展开为绝对路径；注意不是按 buffer 所在目录展开，不做 `.`/`..` 规范化。
- `(normalize-path path)`：按会话 cwd 转为绝对路径并词法去掉 `.`/`..`（不解析符号链接），返回规范化字符串。
- `(path-join base child)`：解析 `base` 后拼接 `child`（绝对 `child` 替换 `base`）并返回规范化路径。
- `(default-directory)`：会话 cwd 字符串。
- 低层原语 `%workspace-root` 返回与 LSP 共用的工作区根（会话 cwd 或最近的含 `.git` 祖先）；详见[原语参考](reference-primitives.md)。
- `(file-exists? path)` / `(file-directory? path)`：路径是否存在/是否为目录。
- `(file-stat path)`：返回 `#(is-directory is-symlink size mtime mode)` 或路径不存在时的 `#()`；`mtime` 为 UTC `"YYYY-MM-DD HH:MM"`，`mode` 为 10 字符权限串；其他 IO 错误抛出。
- `(directory-files path)`：列出目录项并排序；目录名带尾部 `/`；空 `path` 表示会话 cwd；IO 错误抛出。
- `(make-directory path)`：递归创建目录（`create_dir_all`），返回 `#t`；失败抛 IO 错误。
- `(delete-path path recursive)`：删除文件/符号链接（只删链接本身）或目录；目录在 `recursive` 为假时只能删空目录；IO/不存在错误抛出。
- `(rename-path source target)`：文件系统重命名；覆盖行为取决于平台，调用方通常先检查目标。
- `(copy-path source target)`：复制文件或递归复制目录（跟随符号链接）；拒绝把目录复制进自身。
- `(basename path)` / `(dirname path)`：返回文件名/父目录字符串；无法取得时返回 `""`。
- `(file-path-completion-provider)` / `(file-path-candidates input)`：文件路径补全 provider；拆分输入的目录与基名后用 `expand-file-name`/`directory-files` 列出目录项，返回 item 列表，目录候选带尾部 `/`，目录不存在时返回空列表。
- `(path-completion-separator directory)`：`directory` 含 `\` 时返回 `\`，否则返回 `/`；路径补全与 Dish 提示用它构造与候选标签一致的结尾分隔符。

### 访问、保存与插入

- `(visit-file path)`：展开路径后用 `%find-file` 打开或复用共享 buffer 并聚焦，返回 buffer id；IO/编码/大小限制错误抛出。
- `(save-current-buffer . options)`：当前 buffer 有文件名时保存；第一个 option 为真表示强制覆盖；成功后回显 `"Wrote <file>"` 并返回写入字节数（未修改且磁盘指纹有效时为 0，不重写文件）；无文件名返回 `#f`；stale 错误（消息以 `"file changed on disk"` 开头）和 IO 错误直接抛出。保存会拒绝重叠虚拟 span 的投影。
- `(save-buffer-to-file path)`：把当前 buffer 另存为展开后的 `path`（更新 buffer 文件名与名字），使 buffer 变为未修改，回显 `"Wrote <path>"`，返回写入字节数；错误抛出。
- `(insert-file-contents path)`：展开路径并把文件内容插入当前 point，回显 `"Inserted <path>"`，返回插入文本末尾的字符位置（原生 `%buffer-insert-file!` 的结果）；只读/IO 错误抛出。
- `(load-scheme-file path)`：展开路径并检查加载深度后调用 `(load full)`；成功回显 `"Loaded <path>"`；错误被 `with-handler` 捕获并用 `error-message` 回显 `"Load error: ..."`。
- `(stale-file-error? error)`：判断错误消息是否以 `"file changed on disk"` 开头，用于把 stale 与其他保存错误区分开。
- `save-modified-buffers`、`save-buffer-object`、`save-buffers-and-quit`、`discard-buffers-prompt`、`quit-answer-action`、`ensure-writable` 等退出/保存辅助定义在 `commands.scm`，契约见[命令参考](reference-commands.md)。

编码（UTF-8、UTF-16、GBK、BOM、CRLF/CR 等）由 Rust 在读取文件、检测编码和保存时自动处理并保留；Scheme 用户态没有编码切换包装函数。需要低级查询/设置时使用原语 `%buffer-encoding`、`%buffer-eol`、`%set-buffer-eol!`（详见[原语参考](reference-primitives.md)）。

## 编辑、区域与撤销

### 文本修改与区域

- `(insert text)`：在当前 point-region 的 point 处插入文本；成功时把 point-region 移到插入文本末尾并返回新 point 位置；失败（只读、锁定、region 不合法等）时捕获错误、调用 `error-message` 并返回原 point 位置（不向外抛）。这是命令和扩展的安全插入入口；`insert` 不自动添加撤销边界。
- `(insert-char character)`：把字符转字符串后调用 `insert`。
- `(delete-region start end)`：在当前 point-region（Real 或 span）中删除 `[start, end)`，返回被删除的字符串；只读/锁定/越界/region 不匹配错误抛出。
- `(insert-region buffer pos text region)`：显式 buffer + region（`#f` 表示 Real，整数表示虚拟 span id）的插入，返回新末尾位置；`region` 非法抛 `"region must be #f or a virtual span id"`。
- `(delete-region-in buffer start end region)`：显式 region 删除，返回删除文本；`(delete-region-exact-in buffer start end region)` 同样删除但不吸收边界处的纯 fold span（`kill-sexp` 这类已经自行规划 span 的调用方使用）。
- `(point-region buffer)`：point 所在 region，返回 `#f`（Real）或 span id。
- `(set-point-region! buffer pos region)`：把 point 放到指定 region，返回归一化后的位置；不存在、不可进入或位置在 span 外时原生 `normalize_region` 会回退/夹到边界。
- `(toggle-point-region! buffer)`：在虚拟边界切换 region，返回是否切换成功。
- `(region-substring buffer start end region)`：读取 region 内切片；错误抛出。
- `(region-line-bounds buffer pos region)`：返回该 region 中 `pos` 所在行的 `(start end)` 列表。
- `(region-end buffer region)`：返回该 region 的末尾位置。
- `(buffer-mark-region buffer)`：mark 所在 region（`#f` 或 span id）。
- `(selection-region buffer)`：mark 与 point 所在共享 region；无 mark 或为 Real 时返回 `#f`，mark 与 point 在不同 region 时抛 `RegionMismatch`。
- `(ensure-writable buffer)`：buffer 可写返回 `#t`，否则抛出 `(buffer-protection-message buffer)`。`ensure-region-writable`（顶层，未列入 provide）对虚拟 region 检查 `buffer-virtual-writable?`，对 Real region 检查 `ensure-writable`。

### 撤销

- `(undo-boundary)`：为当前 buffer 插入撤销组边界。
- `(undo)` / `(redo)`：调用 `%buffer-undo!` / `%buffer-redo!`，成功回显 `Undo`/`Redo`，否则 `No further undo`/`No further redo`，返回回显字符串。
- 撤销日志由原生 buffer 按 buffer 保存；`set-buffer-text!` 清空 undo。`run-command` 会在每条命令前插入边界（`yank-pop` 除外）；`self-insert` 连续输入共享一组；`query-replace` 一次替换会话只由 `run-command` 在启动时建立一个边界（循环内不插边界），因此一次 `undo` 回退整次会话。

### Scheme 模式编辑辅助

`scm-mode` 除命令外还导出 `scm-indent-line`，并在顶层提供 `*scm-indent-specs*`。`forward-sexp`、`backward-sexp`、`mark-sexp`、`kill-sexp`、`beginning-of-defun`、`end-of-defun`、`mark-defun`、`comment-dwim`、`eval-defun`、`eval-region`、`eval-buffer`、`load-current-file`、`check-parens`、`match-paren`、`indent-region` 等命令也可直接作为函数调用，行为见[命令参考](reference-commands.md)。

## Kill ring

Kill ring 是所有 buffer 共享的字符串列表，最新项在前；默认最多 120 项，版本号在每次变化时递增，用于拒绝过期的 yank session。

| 函数 | 契约 |
|---|---|
| `(kill-ring)` | 返回当前 ring 列表（最新在前）。 |
| `(kill-ring-ref index)` | 返回第 `index` 项；空 ring 或越界返回 `#f`。 |
| `(kill-ring-max)` / `(set-kill-ring-max! count)` | 读取/设置上限；设置时 `count < 1` 会被夹到 1，返回新上限。 |
| `(kill-do-not-save-duplicates)` / `(set-kill-do-not-save-duplicates! value)` | 读取/设置跳过与最新项相同文本的开关；setter 规范化布尔值并返回结果。 |
| `(kill-ring-version)` | 返回当前版本号。 |
| `(kill-new text)` | 空串返回 `#f`；开启去重且等于当前首项时返回 `#f`；否则把 `text` 放到最前并按 max 截断，递增版本，返回 `text`。 |
| `(kill-append text before?)` | 空串返回 `#f`；空 ring 时等同 `kill-new`；否则把 `text` 拼到当前首项前（`before?` 为真）或后，更新首项并递增版本，返回合并后的字符串。 |
| `(yank-pop-command? command)` | 判断命令是否为 `'yank-pop`（用于让 `run-command` 跳过新撤销边界）。 |
| `(kill-store text direction)` | 顶层/导出辅助：`last-command` 为 `kill-region` 时 `kill-append`（`direction` 为 `'backward` 时前拼），否则 `kill-new`。 |
| `(kill-text text direction)` | 先 `ensure-writable` 再 `record-kill`。 |
| `(kill-delete buffer start end region direction)` | 检查 region 可写后 `delete-region-in`，再 `record-kill`。 |

`commands.scm` 中的 kill 命令用 `record-kill` 在写入 ring 后把 `this-command` 设为 `kill-region`，这样下一次 kill 会追加。`copy-region` 使用 `kill-store` 但不改写 `this-command`，因此只合并、不延续 kill 链。`yank` 空 ring 报错，成功时把 mark 设在插入起点并记录 session；`yank-pop` 只能在 `last-command` 为 `yank`/`yank-pop` 且 session 仍匹配时运行。

## Minibuffer 与 echo

- `(read-from-minibuffer prompt initial)`：把小缓冲的 `prompt + input` 经共享提示行绘制路径写入 minibuffer window 显示的 buffer（`minibuffer-prompt` face 标 prompt 前缀，提示行按下方共享换行规则处理）并循环 `next-event` 读取；`Enter` 返回文本，`C-g`/`Esc`/`quit` 关闭小缓冲并抛 `"Quit"`；`Backspace` 按字素删除末尾，`Tab` 在无候选来源时保持输入不变，`Up`/`Down`/`C-p`/`C-n`/`M-p`/`M-n` 浏览 prompt 历史，`paste` 追加文本，`resize` 调整 frame 并重新布局提示行。按键必须通过 `key-triggers-command?`（释放事件忽略）。
- `(completing-read prompt initial table)`：同上，但使用通用补全框架；`table` 是字符串列表。不会限制用户最终提交不在表中的文本；`Up`/`Down`/`C-p`/`C-n` 在有候选时循环选择并预览，`Tab`/`S-Tab` 补全公共前缀或循环选择，`M-p`/`M-n` 浏览历史。
- `(completing-read-provider prompt initial provider)`：同上，但候选来源是 provider 函数 `(lambda (input) candidates)`；适合动态候选（文件路径、LSP）。
- `(minibuffer-complete text table)`：见上节命令参考的前缀补全规则；返回补全后的文本，不直接写回小缓冲。
- `(minibuffer-finish)`：清空 minibuffer buffer、取消激活并把 minibuffer 高度恢复 1；兼容原语 `(%set-minibuffer! #f "" "")` 只清空 buffer 并取消激活，**不**恢复高度（高度恢复由 Scheme 侧的 `minibuffer-finish` / `set-minibuffer!` 负责）。
- 提示行换行（参照 Emacs vertico 规则 6，单一实现 `prompt-line-layout` / `prompt-line-draw!`）：所有交互路径的 minibuffer 提示行——普通 `read-from-minibuffer` / `completing-read`（候选列表打开前）、`below-prompt` 候选列表的提示行，以及 `above-minibuffer` / `at-point` 载体的提示行——都走同一条规则：point 按**显示列宽**计（`1 + prompt 显示宽 + input 显示宽`，宽字符按 2 列，候选计数前缀不计入 point）；当 `point >= 0.8 * minibuffer 窗宽` 且整行显示宽度超过窗宽时，Scheme 在 `*minibuffer*` buffer 中按显示列宽在字符边界显式插入 `\n` 模拟换行（不拆宽字符，point 位于最后换行片段末尾），minibuffer 高度增长到提示行数（受 frame 高度限制；提示行数超过高度时窗口显示最后几行，保证输入尾部可见）；低于阈值时保持单行截断。切换/输入时高度随提示行数增减，关闭（`minibuffer-finish` / 取消）恢复 1。`%minibuffer-state` 去掉插入的 `\n` 返回完整 prompt 与 input，光标跟随 point 所在行。**这是对 Emacs 的有意偏离**：Emacs vertico 的 `(point)` 是字符位置（每个字符计 1），zako 按显示列宽计算 0.8 阈值，因此 CJK 等宽字符长输入下两者不同——80 列帧、`Pick: ` 提示且无计数前缀时，zako 自 38 个中文字符起换行，而 Emacs 的 `(point)` 按字符计，要到 57 个字符才达到阈值（39 个字符时 Emacs 仍截断）；zako 选择显示列宽语义是为了让输入尾部始终可见。ASCII 输入下字符位置与显示列宽一致。
- minibuffer window 包装：`(minibuffer-window)`、`(minibuffer-buffer)`、`(minibuffer-height)`、`(set-minibuffer-height! height)`、`(minibuffer-content)`、`(set-minibuffer-content! text)`、`(set-minibuffer-active! active)`，分别转发同名 `%` 原语；高度默认 1，设成 N 后 prompt 在最上一行、下方 N-1 行留给候选，tiled 区域相应收缩，floating 矩形被 clamp 在它上方。空 prompt/空输入需要保持激活时用 `set-minibuffer-active!`，不依赖 buffer 非空。
- `(message text)`：把 `text` 前插到 `*messages*`，超过 `*message-limit*`（默认 200）时截断，设置普通 echo，返回 `text`。
- `(error-message text)`：与 `message` 共用同一条日志路径，把 `text` 前插到 `*messages*` 并遵循 `*message-limit*`（保留最新 200 条、丢弃最旧），设置 error echo 标志（错误仍会 echo），返回 `text`。
- `(message* . parts)`：用 `value->string` 转换每个参数后直接 `string-append` 再 `message`。
- `(clear-echo)`：清空 echo 区域（`%set-echo! "" #f`）。
- `(current-message)`：返回 `*messages*` 最新一条，日志为空返回 `""`。
- `(messages-list)`：返回最新在前的消息日志列表（`*messages*` 是顶层变量）。

## 补全框架（`completion.scm`）

补全框架把候选来源、过滤、公共前缀、交互状态与候选列表载体分开；`completing-read` / `completing-read-provider`、M-x、buffer、文本对象、手册节点、文件路径与 LSP 共用同一套逻辑。

- 候选 item 是向量 `#(value label kind detail)`：`(completion-item value label kind detail)` 构造，`completion-item-value`/`-label`/`-kind`/`-detail` 读取，`completion-item-display` 拼接 label、kind、detail；`completion-items-from-strings` 把字符串表转为 item。两列渲染把 `kind` 作为左列括号注解（命令候选放首个全局键位，LSP 候选放 kind），把 `detail` 首行作为右列（命令候选放 docstring 首行）。`completion-first-line` 取首行。
- provider 是 `(lambda (input) candidates)`，返回 item 或字符串列表；`completion-static-provider` 包装固定列表，`completion-provider-items` 归一化调用。
- 过滤与合并：`completion-prefix-filter`、`completion-substring-filter`、`completion-filter`（空输入返回全部；有前缀匹配时返回前缀匹配，否则回退子串匹配）；`completion-common-prefix` 返回 item label 的公共前缀；`completion-dedupe-by-label` 按 label 保留首个 item。
- 交互状态：`make-completion-state prompt provider input completing?` 创建；`completion-state-input`/`-items`/`-selected`/`-provider`/`-prompt`/`-history-index`/`-draft`/`-completing?` 读取；`completion-state-replace-input`、`completion-state-select`、`completion-state-cycle` 更新；`completion-accept-value`/`completion-accept-text` 返回接受结果，`completion-state-selected-item` 返回选中 item。`completion-handle-key state key` 返回 `#(status state message)`，status 为 `'continue`、`'show`、`'accept`、`'cancel` 或 `'message`，处理 Up/Down、C-n/C-p、Tab/S-Tab、Enter、C-g/Esc、M-p/M-n、Backspace 与可打印字符。
- 历史：`minibuffer-history prompt` 返回该 prompt 的接受历史（最新在前）；`minibuffer-record-history! prompt text` 记录非空文本并去重相邻重复；`minibuffer-clear-history! prompt` 清空。`completion-state-history-older`/`newer` 导航并保留草稿。
- 位置与上限配置：`*completion-popup-position*`（box，默认 `'below-prompt`）与 `(completion-popup-position)` / `(set-completion-popup-position! value)` 读取/设置候选位置；值可为 `below-prompt`、`above-minibuffer`、`at-point`，或 `(lambda (state) rect-or-#f)` 返回 0 起始 `(x y w h)`；未知值报错。`*completion-candidate-limit*`（box，默认 17）与 `(completion-candidate-limit)` / `(set-completion-candidate-limit! limit)` 读取/设置候选行上限（正整数，否则报错）。
- 载体接口：`(make-completion-carrier open render update close)` 构造四元向量，`completion-carrier`/`set-completion-carrier!` 读取/替换当前载体；交互层只调用 `completion-carrier-open state`（返回 session）、`completion-carrier-render state session`、`completion-carrier-update state session`、`completion-carrier-close session`，不感知载体实现。默认载体 `completion-popup-carrier`（`init.scm` 用 `set-completion-carrier!` 选中）按位置分发：
  - `below-prompt`（默认）：在 minibuffer window 的 `*minibuffer*` buffer 里渲染提示行与候选行；提示行 = 计数前缀 + prompt + input（计数为 `%-6s ` 的 1-based `cur/total`，prompt 选中时显示 `*/total` 或 `!/total`），候选紧贴其下每行一个。提示行布局与换行复用上节共享规则（`prompt-line-layout` / `prompt-line-draw!`，按显示列宽 0.8 阈值，有意偏离 Emacs `(point)` 字符位置语义），此时整行包含计数前缀 + prompt + input（计数前缀不计入 point）。行高 = 提示行数（换行后的行数）+ 候选上限（有候选时），clamp 到 frame 高度，会话内有候选时只增不减；0 候选时只保留提示行（收起到提示行数，可以多行），关闭恢复 1。候选可用行为 `height - 提示行数`，候选溢出时用 `completion-margin-scroll offset selected total visible`（margin=2，`scroll∈[0,total-visible]`）保证有可用行时选中项始终可见；可用行为 0 时不写候选行但保留选择状态，空间恢复后选中项回到视野。选中行整行高亮到窗口右边缘（`completion-selection` + padding）；左列宽取 ≥20 的 10 倍数且不少于可见候选最宽左列，会话只增不减，必要时限制到 `frame 宽 - 3`；分隔两空格；右列宽取 `min(80, 窗宽/2, 窗宽 - 左列宽 - 2)` 并截断加 `…`，保证省略号在屏内。overlay 由 Scheme 维护：`completion-count`、`minibuffer-prompt`（不含计数，可跨换行）、`minibuffer`（覆盖换行后的整段提示行）与 `completion-selection`（候选实际行 `提示行数 + 相对行`）。`completion-popup-rect` 对 `below-prompt` 返回候选区**当前真实几何**：会话渲染后以当前 minibuffer window 矩形推导 `(x 顶 + 提示行数 宽 高 - 提示行数)`，因此外部 `%set-minibuffer-height!` 或 frame 缩放后立即反映实际候选区（无候选行时返回 `#f`）；尚未渲染时按预测高度 `min(提示行数 + 候选上限, frame 高度)` 返回。0 候选始终返回 `#f`。
  - `above-minibuffer` / `at-point` / 自定义函数：复用 `float.scm` 的 floating 窗口（z 为 100，共享 buffer `*Completions*`，宽 40 或 frame 宽，高最多 8 行），候选为单列每行一个；minibuffer 提示行同样按共享换行规则渲染（高度随提示行数增长，候选可用内容区相应收缩）；矩形由 `completion-popup-rect` 计算并保证完全落在 minibuffer window 之上；`above-minibuffer` 占满 frame 宽并贴 minibuffer 上方，`at-point` 锚定 point 附近。可用行 <1、clamp 越界或 `completion-popup-clamp` 区间为空（返回 `#f`）时 `completion-popup-rect` 返回 `#f`，载体不弹窗且不报错；update/render 重新计算并移动窗口。关闭时关闭 floating 窗口、恢复 buffer/point 并删除列表 buffer。minibuffer 处于激活状态时，这些位置也会把计数写到提示行。
  - `completion-list-carrier` 仍可用 `(set-completion-carrier! completion-list-carrier)` 切回：它在选中窗口下方分屏显示，关闭时删除临时窗口并恢复选中窗口/buffer/point。

## Faces 与显示选项

### Face 与 overlay

Face 表由 Rust 持有；内置保留 face id 0–7，名字依次是 `default`、`mode-line`、`mode-line-inactive`、`minibuffer`、`minibuffer-prompt`、`echo`、`echo-error`、`region`；用户 face 从 id 8 开始。同名重复定义保留原 id，因此已绘制 overlay 会跟随更新。`faces.scm` 在加载时定义：

- 语法高亮：`keyword`、`string`、`comment`、`number`、`constant`、`function`、`operator`、`delimiter`、`type`、`fold`、`virtual`；
- 手册/帮助：`doc-header`、`doc-heading-1`、`doc-heading-2`、`doc-heading-3`、`doc-code`、`doc-link`、`doc-strong`、`doc-em`、`doc-quote`、`doc-table-header`、`doc-rule`；
- 诊断：`error`、`warning`、`info`；
- 搜索：`isearch`、`isearch-lazy`、`isearch-fail`；
- 补全：`completion.scm` 定义 `completion-selection`（候选列表选中行）与 `completion-count`（提示行计数前缀）。

并通过 `%set-diagnostic-face!` 把严重级别 1/2/3 映射到 `error`/`warning`/`info`（Rust 渲染诊断时按此表取 face，而不是硬编码名字）。

直接使用原语时：

- `(%define-face name fg bg bold italic underline dim)` → face id（用户 face 从 8 开始；`name` 已存在则重定义）。颜色接受颜色名（`black`、`red`、`green`、`yellow`、`blue`、`magenta`、`cyan`、`gray`/`grey`、`dark-gray`/`dark-grey`、`light-red`/`light-green`/`light-yellow`/`light-blue`/`light-magenta`/`light-cyan`、`white`）或 `#RRGGBB`；`""`、`default`、`none` 表示不设置（背景同理）。未知颜色名或畸形十六进制抛 `"invalid colour: ..."`。
- `(%face-id name)` → id；未知 face 抛 `"unknown face: ..."`。
- `(%overlay-add buffer start end face-name)` → overlay id；范围越界或未知 face 抛错。`(%overlay-remove buffer id)` → 是否移除（幂等，未知/已移除返回 `#f`）；`(%overlay-clear buffer)` 清空该 buffer 的 overlay。Overlay 是临时显示装饰，不改变文本；`set-buffer-text!` 会清空 overlay。
- `(%buffer-diagnostics buffer)` 返回挂在 buffer 上的诊断行 `#(start end severity message source code)`（display 坐标，按 start/severity/source/message/end 排序）；`(%buffer-diagnostics-count buffer)` 返回诊断数。`diagnostics.scm` 把前者与 `%syntax-errors` 合并成统一诊断列表；`(%buffer-version buffer)` 用于列表跳转前的陈旧检查。

### 显示选项

- `(%set-display-option! name value)`：`name` 为 `"tab-width"` 时设置制表符宽度（非负整数，值 0 会被夹到 1，负数抛错）；为 `"truncate-lines"` 时设置截断开关（非负整数，0 为假、非 0 为真，负数抛错）；为 `"insert-spaces"` 时设置 LSP formatting 的 `insertSpaces`（非负整数，0 为假、非 0 为真，负数抛错）；未知选项抛 `"unknown display option: ..."`。默认 `tab_width = 8`、`truncate_lines = #t`、`insert_spaces = #t`。v1 不支持 soft wrap，长行由截断/水平滚动处理。

`%redisplay`、`%frame-text`、`%frame-snapshot`、`%frame-row`、`%frame-face`、`%frame-cursor`、`%frame-size`、`%resize-frame!` 等是显示/快照原语，详见[原语参考](reference-primitives.md)。

## 虚拟内容作者 API

虚拟内容分为 `Insert` span（在显示文本中额外插入文本，source 中不存在）与 `Replace` span（把 source 区间替换成显示文本，隐藏原文保留在 span 中）。Provider 操作不修改持久化 source，也不进入 undo；只有用户编辑或 `realize-virtual-region` 这类显式写回操作才走普通编辑/撤销路径。位置均为显示字符下标，除非名字含 `source-`；`region` 参数是 `#f`（Real）或 span id。

| 函数 | 返回/契约 |
|---|---|
| `(virtual-insert buffer at text face editable enterable)` | 在显示位置 `at` 插入 `text`，返回 span id。`face` 是 face 名字符串（空串表示无 face，未知 face 报错）。`editable` 为真时必须同时 `enterable` 为真，否则抛 `"editable virtual content must be enterable"`。 |
| `(virtual-replace buffer source-start source-end text face editable enterable)` | 用 `text` 替换 source 区间 `[source-start, source-end)` 的显示，返回 span id；访问策略约束同上。 |
| `(virtual-remove buffer id)` | 删除 span，返回 `#t`；span 不存在/无效抛错（lock 语义由 Buffer 校验）。 |
| `(virtual-policy! buffer id editable enterable)` | 更新 span 的访问策略；返回未指定（void）。 |
| `(virtual-text buffer id)` | 返回 span 显示文本；未知 span 抛错。 |
| `(virtual-range buffer id)` | 返回 span 显示范围向量 `#(start end)`；不存在时返回空向量 `#()`。 |
| `(virtual-source-range buffer id)` | 返回对应 source 范围向量 `#(start end)`；不存在或无 source 位置时抛错。 |
| `(virtual-spans buffer)` | 返回当前 buffer 的所有 span 行向量 `#(id start end enterable?)`（display 范围）。 |
| `(virtual-span-at buffer pos)` | 返回位置 `pos` 处 span 的 id 或 `#f`。 |
| `(source-text buffer)` | 返回 source 投影字符串（不含 Insert 文本，Replace 区间还原为隐藏原文）。 |
| `(source-line-range buffer line)` | 返回 0-based source 行内容的 `#(start end)`（不含行尾换行）；越界返回 `#()`。 |
| `(source-pos buffer display-pos)` | 显示位置 → source 字符位置；不可映射（例如只在 Insert span 内）返回 `#f`。 |
| `(display-pos buffer source-pos)` | source 字符位置 → 显示位置；不可映射返回 `#f`。 |
| `(point-region buffer)` | point 所在 region：`#f` 或 span id。 |
| `(set-point-region! buffer pos region)` | 设置 point 与 region，返回归一化后的显示位置。 |
| `(toggle-point-region! buffer)` | 在边界两侧切换 region，返回布尔值。 |
| `(buffer-mark-region buffer)` | mark 所在 region：`#f` 或 span id。 |
| `(selection-region buffer)` | mark/point 共享 region（`#f` 或 id）；无 mark 或 Real 返回 `#f`，mark 与 point 不同 region 时抛错。 |
| `(region-substring buffer start end region)` | 返回 region 内切片；越界或 region 不匹配抛错。 |
| `(region-line-bounds buffer pos region)` | 返回 `(start end)` 行范围列表。 |
| `(region-end buffer region)` | 返回 region 末尾位置。 |
| `(delete-region-in buffer start end region)` | 在指定 region 删除并返回被删文本；不自动吸收 fold span。 |
| `(delete-region-exact-in buffer start end region)` | 同上，但不吸收边界处纯 fold span。 |
| `(insert-region buffer pos text region)` | 在指定 region 插入并返回新末尾位置。 |

交互作者命令封装在 `virtual-commands.scm`：`insert-virtual-content`（`C-c v i`，读 `"Virtual text: "`）、`virtualize-region`（`C-c v v`）、`realize-virtual-region`（`C-c v r`）、`delete-virtual-region`（`C-c v d`）、`toggle-virtual-region`（`C-c v t`）、`next-virtual-region`（`C-c v n`）、`previous-virtual-region`（`C-c v p`），另有可直接调用的 `(insert-virtual-text text)`：空文本回显 `"Virtual text is empty"`，否则在当前 point 插入可编辑/可进入、face 为 `"virtual"` 的 Insert span，把 point-region 放到文本末尾并返回 span id。`fold-toggle` 与 `fold-open-all` 使用 Replace span（文本 `"…"`、face `"fold"`、不可编辑但可进入）实现折叠；`fold-toggle` 的候选来自 `(folds)`。

## 搜索与替换 helper

### isearch

导出的状态操作（`isearch.scm`）：

- 状态是 9 元向量 `#(mode direction query origin match failing wrapped error status)`：`mode` 为 `'literal`/`'regexp`，`direction` 为 `'forward`/`'backward`，`query` 为字符串，`origin` 为起始显示位置，`match` 为 `#(start end)` 或 `#f`，`failing`/`wrapped` 为布尔值，`error` 为错误字符串或 `#f`，`status` 为 `'active`/`'accepted`/`'cancelled`。
- 访问器：`isearch-state-mode`、`isearch-state-direction`、`isearch-state-query`、`isearch-state-origin`、`isearch-state-match`、`isearch-state-failing`、`isearch-state-wrapped`、`isearch-state-error`、`isearch-state-status`。
- `(isearch-case-sensitive? query)`：query 中出现大写字母时为 `#t`，否则 `#f`（smart-case）。
- `(isearch-initial-state mode direction origin)`：用该模式上次的搜索串构造初始状态，必要时自初始位置执行查找。
- `(isearch-transition state key)`：按键转移；`C-g`/`Esc` → `'cancelled`，`Enter` → `'accepted`，`C-s`/`C-r` 重复正向/反向，`Backspace` 删除最后一个字素，可打印字符追加到 query，无字符键返回原状态。
- 命令函数 `isearch-forward`、`isearch-backward`、`isearch-forward-regexp`、`isearch-backward-regexp` 运行完整嵌入式读键循环；接受后记住搜索串，取消抛 `"Quit"`，buffer 被切换时以 `"Search aborted: buffer changed"` 报错。高亮上限由顶层 `*isearch-highlight-limit*`（默认 1000）控制，两个方向的最近搜索串保存在 `*isearch-literal-string*`/`*isearch-regexp-string*`（box）。
- 非交互辅助：`(search-forward query)`、`(search-backward query)`、`(search-forward-regexp query)`、`(search-backward-regexp query)`。它们在当前 point-region 内查找，不环绕、不建 overlay、不读键；找到时移动 point（向前到匹配末尾，向后到匹配开头）并返回匹配向量 `#(start end)`，找不到返回 `#f`；无效正则抛出错误。

### query-replace

- `(query-replace-all mode from to)`：`mode` 为 `'literal` 或 `'regexp`；在当前 buffer 的 point 开始、当前 `point-region` 内替换全部匹配，返回替换次数。smart-case 由 `from` 决定（`from` 无大写则大小写不敏感；字面替换会按匹配文本的大小写样式调整替换串，正则替换不调整大小写）。字面模式按一次快照从后往前替换，正则模式逐个查找替换。`query-replace` 与 `query-replace-regexp` 命令使用交互式逐匹配循环，详见[命令参考](reference-commands.md)。
- `(query-replace-expand-regexp to groups matched)`：按 `\&`（整体匹配）、`\1`..`\9`、`\\`、`\?` 展开替换串；`groups` 是分组向量（下标 1 起）；非法转义或越界分组抛错。
- `(query-replace-upcase-initials text)`：把每个词的首字母大写、其余保持（类似 Emacs `upcase-initials`）。
- `(query-replace-case-action from matched)`：根据 `from` 与匹配文本决定 `'upcase`、`'capitalize` 或 `#f`。
- `(query-replace-adjust-case action text)`：按上述 action 调整替换文本大小写。

## 语言 profile、查询与语法消费者

### Profile 注册

- `(define-language id lsp-language-id grammar file-types queries capture-faces servers)`：注册/替换语言 profile，成功返回 `id`（注册失败时原生层抛错；wrapper 在原生返回假值时返回 `#f`）。参数：
  - `id`：zako 语言 id（buffer 绑定与缓存键）；
  - `lsp-language-id`：发给 LSP server 的 languageId；
  - `grammar`：内置名 `"scheme"`，或共享库路径 `"/path/lib..."`，或 `"/path/custom.dll|tree_sitter_symbol"` 显式符号；相对路径按会话 cwd 解析；
  - `file-types`：扩展名或裸文件名列表/向量（例如 `'("scm" "ss")`）；
  - `queries`：`((name . source) ...)` 关联列表；`source` 以 `.scm` 结尾时按会话 cwd 读取文件，否则作为内联 query 文本；
  - `capture-faces`：`((capture . face-name) ...)` 捕获名到 face 名的映射；
  - `servers`：server 向量列表，每个 `#(name command [args language-id auto-start timeout settings-json initialization-options-json])`，至少含 name 和 command；默认 `auto_start = #t`、`timeout_ms = 3000`，`args` 为字符串列表，后两项为 JSON 字符串（空串忽略）。
- 查询支持 `; inherits: parent` 继承与 `; extends` 扩展（同一 profile id 已有同名 query 时）；注册时会解析这些指令，失败抛错。同 id 注册是替换语义，并清除该 id 的旧 health 错误。
- `(define-language-alias alias language)`：注册注入 query 使用的语言别名，返回 `alias`；目标语言可稍后注册。名称解析顺序：profile id → 显式 alias → `lsp_language_id`。
- `(language-profiles)`：返回已注册 profile id 字符串列表。
- `(language-id)`：当前 buffer 的 profile id；没有可用 profile 时原生返回 void。
- `(language-health)`：返回并回显健康状态文本（`Language: OK` 或按行列出 `key: message`）；`%language-health` 原语返回排序后的 `#(key message)` 行向量。

### 结构消费者与导航

- `(folds)`：返回折叠候选行列表。若 `lsp.scm` 安装了 `*lsp-folds-source*` 且它返回真值则用 LSP 结果，否则返回 tree-sitter `%folds` 的列表；每行是 `#(start-line end-line kind)`，行号为 0-based source 行号。
- `(textobjects)`：返回当前 buffer 文本对象列表，每行 `#(object inner? start end kind)`（display 坐标），由 profile 的 `textobjects` query 生成。
- `(textobject-names)`：返回 `textobjects` 中出现过的对象名列表（去重，按首次出现顺序）。
- `(symbols)`：返回符号列表；优先使用 `*lsp-symbols-source*`，此时每行 `#(name kind start end selection-start selection-end depth parent)`（depth 顶层为 0，parent 为父行下标或 -1）；否则回退 `%symbols`，每行 `#(name kind start end selection-start selection-end)`（tree-sitter 行形状尚未带 depth/parent）。无 selection 时 selection 两项为 -1。
- `(symbol-at position)`：返回 point/位置处最小符号向量 `#(name kind start end)`，无则返回空向量 `#()`；优先使用 `*lsp-symbol-at-source*`，否则 `%symbol-at`。
- `(set-lsp-folds-source! source)`、`(set-lsp-symbols-source! source)`、`(set-lsp-symbol-at-source! source)`：安装 LSP 优先的源函数；源函数返回 `#f` 时回退到 tree-sitter。`lsp.scm` 加载时自动安装三个源。
- 命令：`language-health`、`check-syntax`、`mark-textobject`、`mark-textobject-inner`、`mark-symbol`、`show-folds`、`show-symbols`（见命令参考）。`check-syntax` 使用 `%syntax-errors` 的 `#(start end severity message source)` 行向量，跳到首个错误并回显 `Syntax: <message> at line N`。

底层查询入口 `%query-run` 对当前 buffer 执行任意命名 query，返回 `#(pattern captures metadata)` 行，capture 行是 `#(name kind start end)`；其它 `%language-*`、`%tree-*`、`%parse-partial-sexp`、`%scan-sexps`、`%defun-bounds` 等原语详见[原语参考](reference-primitives.md)。`scm-mode` 用 `%set-buffer-language!` 把 buffer 绑定到 `"scheme"`；`*lsp-*` 源由 LSP host 管理。

## 诊断

`diagnostics.scm` 提供语言无关的诊断列表与跳转（不按语言分支）：

- `(diagnostics-for-buffer buffer)`：合并 `(%buffer-diagnostics buffer)` 与 `(%syntax-errors buffer)`（语法错误 source 为 `"tree-sitter"`），返回按 start、severity、source、message、end 排序的条目列表；内部条目形状为 `(buffer version start end severity message source code)`。`%syntax-errors` 失败时不丢弃已有诊断，错误文本由 `diagnostics-list` 附带回显。
- `(diagnostics-list)`：打开或刷新只读 `*Diagnostics*`（`diagnostics-list-mode`），每行一条诊断，格式 `<buffer>:<line>:<col>: <severity>: <message>[ [source code]]`（消息内换行替换为空格），回显 `Diagnostics: N`；空列表显示 `No diagnostics`。从源 buffer 打开时记录返回 buffer/point；从列表调用时刷新原来源 buffer；来源 buffer 消失时回显 `Diagnostics source buffer is gone`。
- `(next-error)` / `(previous-error)`：源 buffer 中按 point 前后跳到最近诊断并环绕；在 `*Diagnostics*` 中按当前行跳到下一条/上一条；跳转前校验来源 buffer 存在且 `(%buffer-version buffer)` 与列表记录一致（否则回显 `Diagnostics are stale; run diagnostics-list again` 并留在原处），成功后回显 `Diagnostic: <severity>: <message>`；无诊断回显 `No diagnostics`。
- `(diagnostics-goto)`：跳到列表当前行对应诊断；无对应条目回显 `No diagnostic here`；非列表 buffer 回显 `Not in diagnostics list`。
- `(diagnostics-quit)`：回到打开列表前的 buffer/point（不存在则回退 `*scratch*`），回显 `Quit`。
- 严重级别名称：1 `error`、2 `warning`、3 `info`、4 `hint`，其余 `diagnostic`。

## imenu

`imenu.scm` 提供只读 `*Imenu*` 大纲；符号只来自 LSP `textDocument/documentSymbol`，不回退 tree-sitter：

- `(imenu)`（默认绑定 `M-g i`）：对当前 buffer（或 `*Imenu*` 的原来源 buffer）请求 documentSymbol。它调用 `*imenu-symbols-source*`（由 `lsp.scm` 通过 `set-imenu-symbols-source!` 安装；源返回 `#("task" task-id)` 或 `#("error" message)`，畸形返回值回显 `Imenu: invalid symbol list`），用 `%task-await` 等待后台 `symbols` 任务（C-g 可中断），并在请求前后校验 `%buffer-version`：版本变化时丢弃过期结果并回显 `Imenu: buffer changed; stale symbols discarded`。无会话、无能力、空结果、取消和请求错误分别回显 `Imenu: no language server`、`Imenu: server does not support textDocument/documentSymbol`、`Imenu: no symbols`、`Imenu: cancelled` 或 `Imenu: <error>`（超时/请求错误保留原文），不打开空列表。成功时在选中 window 中打开/刷新 locked 的 `*Imenu*`（模式 `imenu-mode`，mode line `Imenu`），每行是 `(两个空格 × depth)name  kind`，回显 `Imenu: N symbol(s)`。多个 server 绑定到 buffer 时沿用会话解析规则取第一个绑定。
- `*Imenu*` 局部键位：`Enter` → `imenu-goto`（回到来源 buffer 并定位到 `selectionRange` 起点，缺失时用 `range` 起点；目标 clamp 到 `[0, point-max]`，回显 `Imenu: <name>`）；`n`/`Down` → `imenu-next`，`p`/`Up` → `imenu-previous`（移动到相邻符号行首，越界回显 `No next symbol` / `No previous symbol`）；`g` → `imenu-refresh`（保持当前行刷新）；`q` → `imenu-quit`（恢复打开前的来源 buffer、point、选中 window 与 window-start，回显 `Quit`；不改动分屏布局）。
- 辅助 API：`(imenu-buffer?)`、`(imenu-line-text row)`、`(imenu-row-target row)`、`(imenu-error-message text)`、`(imenu-accept-result buffer version result)`、`(set-imenu-symbols-source! source)` / `(imenu-symbols-source)`、`document-symbol-unsupported`（能力不支持错误原文，`lsp.scm` 与 `imenu.scm` 共用）；`row` 是 `%lsp-symbols` 的 8 列形状。

## LSP

`lsp.scm` 由 `LspExtension` 在 core 之后加载，提供以下函数（同时注册同名命令）。默认情况下，共享且带文件的 buffer 在事件边界会被后台自动启动 `auto_start` 的 ServerSpec（profile 的 `servers` 为空时使用兜底 server）；顶层 box 变量 `*lsp-auto-start*`（默认 `(box #t)`，用 `unbox` 读取）控制总开关，在用户 init 中写 `(set-box! *lsp-auto-start* #f)` 可关闭自动启动，不停止已启动的会话；同一 `(server, root)` 只自动尝试一次。`didOpen`/`didSave`/`didClose` 立即发送，`didChange` 在最后一次编辑后等待 250 ms 再以最新版本发送；空闲 tick 会轮询扩展并在模型变化时提交新帧，因此无需额外输入即可看到新诊断。

- `(lsp-start)`：为当前 buffer 的 profile/server 启动或复用会话（会等待同 key 的自动启动结束并标记为已尝试）；捕获错误并回显 `"LSP: <status>"` 或 `"LSP: error: ..."`，返回回显文本。
- `(lsp-stop)`：停止所有会话、清空共享诊断并回显 `"LSP: <status>"`；不会触发后续自动重启。
- `(lsp-status)`：回显 `"LSP: <status>"`；会话退出原因会保留到下一次 start/stop。
- `(lsp-capabilities)`：回显 `"LSP: encoding=... save=... hover=... definition=... symbols=... references=... folding=... completion=... rename=... formatting=... range-formatting=... code-actions=... signature-help=... inlay-hints=... semantic-tokens=... workspace-symbols=... document-links=..."`（布尔值显示为 yes/no）；出错时回显错误文本。
- `(lsp-configuration section)`：向 server 查询 `workspace/configuration` 的指定 section（支持点路径，如 `"steel.diagnostics"`）；返回 JSON 字符串；捕获错误时回显 `"LSP: ..."` 并返回 `#f`。
- `(lsp-request method params)`：发送通用 LSP 请求并阻塞等待任务结果；返回任务结果向量（`#(kind status payload...)`，出错时状态为 `"error"`）；同时把结果或 `"LSP error: ..."` 回显。`method` 是字符串，`params` 是 JSON 字符串。
- `(lsp-goto-definition)`：等待 definition 任务结果；`"ok"` 时切换结果 buffer、`set-auto-mode`、跳到起点并回显 `"Definition"`；`"none"` → `"No definition"`；`"cancelled"` → `"Definition cancelled"`；否则 `"LSP error: ..."`。
- `(lsp-hover)`：等待 hover 任务；`"ok"` 时回显文本（空文本为 `"No hover information"`），取消/错误有对应消息。
- `(lsp-completion-candidates)`：等待 completion 任务，成功返回候选行列表，每行 `#(label kind detail documentation insert-text replace-start replace-end)`（display 坐标）；取消/错误回显后返回 `#f`。`(lsp-completion-items rows)` 把行转为按 label 去重的候选 item（value 为原始行索引，显示 kind/detail）；`(lsp-completion-select rows choice)` 在 choice 为数字时按行索引选择（重复 label 不塌缩），为字符串时按 label 回退；`(lsp-completion-apply row)` 用 `%buffer-apply-edits!` 应用一行的替换范围并回显 `Inserted <label>`。`(lsp-completion)` 命令（默认绑定 `C-c C-j`）：无候选回显 `No completions`；去重后单候选直接应用；多候选经 `completing-read-provider` 选择后按保存的行索引应用。
- `(lsp-references)`：等待 references 任务；无结果回显 `No references`；否则打开/刷新只读 `*References*`（`lsp-references-mode`），每行 `<path>:<start>-<end>`（display 坐标），回显 `References: N` 并返回行列表。`(lsp-references-goto)` 在列表中打开目标文件、设置 auto-mode 并跳到 start；`(lsp-references-next)`/`(lsp-references-previous)` 移动一行；`(lsp-references-quit)` 回到打开列表前的 buffer/point。
- `(lsp-prepare-rename)`：调用 `%lsp-prepare-rename`，返回 `#(start end placeholder)` 或 `#()`，错误时回显 `LSP error: ...` 并返回 `#()`。`(lsp-rename new-name)`：调用 `%lsp-rename` 应用 workspace edit，回显 `Renamed: <edits> edit(s) in <files> file(s)` 并返回 `#(files edits)`；错误回显并返回 `#f`。`(lsp-rename-interactive)` 用 placeholder 作为初始值读取 `"Rename to: "`，空输入回显 `Rename cancelled`。
- `(lsp-format)`：请求 `%lsp-format` 并把编辑行列表经 `%buffer-apply-edits!` 原子应用，回显 `Already formatted` 或 `Formatted: N edit(s)`；错误回显 `LSP error: ...` 并返回 `#f`。`(lsp-format-range start end)` 对 display 区间 [start, end) 做同样的事；交互包装 `lsp-format-range-interactive` 使用当前 `region`，无选区回显 `No region`。
- `(lsp-show-diagnostics)`：兼容入口，调用 `(diagnostics-list)` 打开当前 buffer 的诊断列表。
- `(lsp-imenu-symbols-source buffer)`：imenu 专用符号源；用 `%lsp-capabilities` 的 index 4（document-symbols）区分无能力，返回 `#("task" task-id)`（`%task-spawn-lsp "symbols"`）或 `#("error" message)`；不经过 `lsp-supports?` 的 `#f` 折叠，也不走 `languages.scm` 的 tree-sitter 回退。
- 文件加载末尾调用 `set-lsp-folds-source!`、`set-lsp-symbols-source!`、`set-lsp-symbol-at-source!`，并调用 `set-imenu-symbols-source!` 安装 LSP 的 imenu 符号源。
- LSP 原语（`%lsp-start`、`%lsp-stop`、`%lsp-status`、`%lsp-definition`、`%lsp-hover`、`%lsp-completion`、`%lsp-references`、`%lsp-prepare-rename`、`%lsp-rename`、`%lsp-format`、`%lsp-format-range`、`%lsp-request` 等）由 host 扩展在 `Extension::register` 中注册，详见[原语参考](reference-primitives.md)。

## 任务与异步事件

- `(task-list)`：返回当前可见任务的列表，每项向量 `#(id kind status)`；`status` 字符串为 `"running"`、`"done"` 或 `"cancelled"`。`tasks.scm` 为 `zako-task/done` 注册了处理函数：若任务仍在表中则回显 `"Task <kind>: <status>"`；已被 await 取走结果的任务不在表中，回调为空操作。
- 低层任务原语（见原语参考）：`%task-spawn-sleep`、`%task-spawn-lsp`、`%task-spawn-process`、`%task-await`、`%task-take-result`、`%task-cancel`、`%task-list`。`%task-await` 只等待目标任务且可被 C-g 中断（错误 `"Interrupted by user"`）；等待结果移除任务；`%task-take-result` 对仍在运行的任务返回 `#()`，未知任务抛错。任务结果向量统一为 `#(kind status payload...)`；`%task-spawn-lsp` 的 `"completion"`/`"references"`/`"symbols"` 任务返回 `Rows` 结果，payload 是行向量（`"symbols"` 为含 depth/parent 的 8 列符号行）；`%task-spawn-process` 返回 `#("process" "ok" exit-code stdout stderr)`（stdout/stderr 各最多 1 MiB）。
- 低层进程原语（见原语参考）：`%process-start`、`%process-write`、`%process-kill`、`%process-list`。句柄按发起 viewer 隔离；stdout/stderr/exit 通过 `zako-process/stdout`、`zako-process/stderr`、`zako-process/exit` 异步事件投递，payload 为 `"<id>\t<text>"` 或 `"<id>\t<exit-code>"`。
- `(on-async topic handler)`：注册主题处理函数 `(lambda (payload) ...)`；`topic` 可为字符串或 symbol，内部统一为 symbol；同一 topic 只保留一个 handler（覆盖旧的）；返回 symbol。
- `(off-async topic)`：移除处理函数，返回 symbol。
- `(dispatch-async! topic payload)`：调用该 topic 的 handler（在动态作用域内进入/离开 async scope 并结束 async 事件）；无 handler 时回显 `"Unhandled async event: <topic>"`。
- `(next-event)`：唯一阻塞事件入口。在阻塞前调用扩展 `poll`、提交状态；优先处理已到的异步事件（`zako-client/eval` 在内部走客户端 eval 生命周期，其余交给 `dispatch-async!`），刷新 mode line 后继续等待，直到返回真正的输入事件。返回向量：`#("key" key kind)`（kind 为 `"press"`/`"repeat"`/`"release"`）、`#("resize" width height)`、`#("paste" text)`、`#("focus" "in"|"out")`、`#("mouse" x y kind)`、`#("quit")`。
- `(key-triggers-command? event)`：key 事件且 kind 不是 `"release"` 时为真；用于过滤释放事件。
- 顶层 `*async-handlers*` 保存主题到 handler 的 alist。后台线程/扩展通过运行时 `post(topic, payload)` 投递事件，`%post-async` 原语也可投递字符串主题与负载。

## 状态文档与 CLI eval 辅助

`state.scm` 导出的 `(zako-state)` 返回一个显式 JSON 形状的向量文档，所有对象都是 `#(object key value ...)`，空值是 `'null` 符号或显式向量，方便 Rust 序列化：

- 顶层字段：`cwd`、`frame`（`#(object size #(width height))`）、`buffers`（`buffer-state` 列表）、`windows`（`window-state` 列表）、`tasks`（`task-state` 列表）、`echo`（`current-message`）、`minibuffer`（`null` 或 `#(object prompt input)`）、`lsp`（`#(object status <%extension-status "lsp" 或 "off">)`）。
- `buffer-state` 字段：`id`、`name`、`file`（无文件为 `""`）、`modified`、`point`、`line`（1-based）、`col`（1-based grapheme 列）、`mode`（原生 mode 名）、`size`、`diagnostics`（诊断数量）。
- `window-state` 字段：`id`、`buffer`、`selected`、`rect`（原生 `#(x y w h)`）、`start`、`modeline`、`width`、`height`。
- `task-state` 字段：`id`、`kind`、`status`。
- 顶层辅助 `json-object`、`buffer-state`、`window-state`、`minibuffer-state`、`task-state` 也定义在 `state.scm`（未列入 provide）。

`--eval SRC` 与 `--load FILE` 在一次性会话中求值并打印结果；一次性状态读取可用 `zako --eval "(zako-state)"`。`--connect` 会把 `--eval` 发给正在运行的 daemon（不能同时带 `--init`）。CLI/REPL 与 `--batch` 的选项见上文“用户 init 与 headless 入口”。

## Dish 目录编辑器

`dish.scm` 用可编辑的只读 buffer 提供类 dired 的目录浏览与文件操作；键位与
Emacs dired 对齐，细节见[功能指南](dish.md)。全局键 `C-x d` 绑定命令 `dish`；
`find-file` 遇到目录也转入 Dish。Dish buffer 名为规范化绝对路径，为 `read-only`
（modified 保持 `#f`），使用 `dish-mode`（mode line `Dish`）和 `dish-mode-map`。

Buffer-local 读取器：`(dish-directory)`（规范化绝对路径）、`(dish-entries)`（条目
向量列表）、`(dish-marks)`（`(name . marker)` alist，marker 为 `"*"` 或 `"D"`）、
`(dish-sort)`（`name`/`time`/`size`）。条目向量是
`#(name is-directory is-symlink size mtime mode)`，同名访问器见下表。

| 函数 | 契约 |
|---|---|
| `(dish-open path)` | 规范化路径，打开/复用该目录的共享 Dish buffer，切到它并刷新列表，回显 `Dish: <dir>`，返回 buffer id；不是目录时抛 `Not a directory: ...`。打开来源记录在 buffer-local 返回目标中以供 `dish-quit`。 |
| `(dish-read-directory initial)` | 用 `completing-read-provider` 与文件路径候选读目录；初值为 `initial` 规范化并补上结尾分隔符的绝对路径；返回输入或选中的路径字符串，`C-g` 抛 `Quit`。 |
| `(dish-buffer?)` | 当前 buffer 是否 `dish-mode`。 |
| `(dish-current-entry)` / `(dish-entry-path name-or-entry)` | 当前行条目向量或 `#f`；条目在当前目录中的路径。 |
| `(dish-entry-name e)` / `(dish-entry-directory? e)` / `(dish-entry-symlink? e)` / `(dish-entry-size e)` / `(dish-entry-mtime e)` / `(dish-entry-mode e)` | 条目向量字段访问器。 |
| `(dish-open-entry)` | 打开当前行：文件走 `visit-file` + `set-auto-mode` 并回显 `Opened <buffer>`；目录走 `dish-open`；无条目回显 `No file on this line` 并返回 `#f`。 |
| `(dish-up-directory)` | 打开父目录；不在 Dish 或已在根目录时回显并返回 `#f`。 |
| `(dish-refresh)` | 重新读取目录并刷新列表，保留当前条目/夹到有效行，回显 `Refreshed <dir>`；非 Dish buffer 报错。 |
| `(dish-quit)` | 切回记录的 buffer 与 point（目标已消失则回退 `*scratch*`），杀掉当前 Dish buffer 并回显 `Quit`。 |
| `(dish-mark)` / `(dish-unmark)` / `(dish-flag-delete)` | 对当前行设置 `*`、清除、设置 `D` 标记后再下移一行；无条目回显 `No file on this line`。 |
| `(dish-unmark-backward)` | 清除上一行条目的标记并上移；没有上一条目时回显 `No previous file`。 |
| `(dish-unmark-all)` / `(dish-toggle-marks)` | 清除全部标记 / 反转全部条目的标记（未标记标 `*`，已标记清空）。 |
| `(dish-delete-flagged recursive)` | 删除所有 `D` 标记条目，返回数量；无标记回显 `No files marked` 并返回 `0`；部分失败时刷新后抛 `Dish: ...`。 |
| `(dish-delete-marked recursive)` / `(dish-delete-entry name recursive)` | 删除所有已标记条目（`*` 与 `D`）/ 删除指定名字条目。 |
| `(dish-copy-entry name target)` | 复制单个条目到 `target`；`target` 是已存在目录时放入其中；源/目标相同或目标已存在时报错。 |
| `(dish-copy-names names target-directory)` / `(dish-copy-marked target-directory)` | 把多个条目复制到已存在目录，返回数量，回显 `Copied N entries`。 |
| `(dish-rename-entry old-name new-name)` | 在当前目录内重命名单个条目；原名回显 `No change`；目标已存在报错。 |
| `(dish-rename-names names target-directory)` / `(dish-rename-marked target-directory)` | 把多个条目移入已存在目录，返回数量，回显 `Renamed N entries`。 |
| `(dish-create-directory name)` | 在当前目录创建目录（支持绝对路径），返回目标路径，回显 `Created directory ...`；已存在报错。 |
| `(dish-sort-cycle)` | 按 `name -> time -> size -> name` 切换排序、重排列表并回显 `Sort: <key>`。 |
| `(dish-copy-filename-as-kill)` | 把当前条目名加入 kill ring，回显 `Killed <name>`。 |

交互包装 `dish-interactive`（经 `dish-read-directory` 读目录）、`dish-delete-flagged-interactive`、
`dish-delete-current-interactive`、`dish-copy-current-interactive`、
`dish-rename-current-interactive`、`dish-create-directory-interactive` 负责
minibuffer 提示与 `(y or n)` 确认；对应命令为 `dish`、`dish-delete-flagged`、
`dish-delete-current`、`dish-copy-current`、`dish-rename-current`、
`dish-create-directory`。有标记时 `D`/`C`/`R` 作用于全部已标记条目，否则作用于当前
条目（复制/重命名多条目时提示目标目录）。

## 欢迎页

`welcome.scm` 负责无参数启动时的只读欢迎页 `*Welcome*`（`welcome-mode`，mode line 显示 `Welcome`，`locked` 且 modified 为 `#f`）。正文指路内置文档：手册 `C-c h i`、新手教程 `C-c h t`、Steel Scheme 入门 `C-c h s`、帮助总览 `F1`，以及常用编辑/退出键和关闭欢迎页的配置写法。

| 函数 | 契约 |
|---|---|
| `(welcome-page-enabled?)` / `(set-welcome-page-enabled! value)` | 读取/设置无参数启动是否打开欢迎页；默认 `#t`，setter 规范化布尔值并返回结果。 |
| `(welcome-open)` | 打开或刷新 `*Welcome*` 并聚焦该 buffer，记录返回 buffer 与 point，回显 `Welcome to zako`；命令表同名命令可通过 `M-x` 调用。 |
| `(welcome-quit)` | 回到打开欢迎页前的 buffer 与 point（buffer 已消失则回退 `*scratch*`），杀掉 `*Welcome*`，回显 `Quit`。 |
| `(welcome-buffer?)` / `(welcome-mode)` | 判断当前 buffer 是否为 `*Welcome*` / 安装欢迎页 major mode 与 local map。 |

`welcome-mode-map` 绑定 `i` `doc-open-manual`、`t` `tutorial-open`、`s` `scheme-tutorial-open`、`?` `help-for-help`、`q` `welcome-quit`。顶层 `(zako-startup)` 检查配置与当前 buffer 是否访问文件，决定是否调用 `welcome-open`。

## 手册与帮助辅助

`doc.scm` 从 `lisp/doc/*.scm`（由 `cargo xtask docs` 从 `docs/*.md` 生成）读取手册。`doc-dir` 通过 `%doc-dir` 取得 `lisp/doc` 目录（缺失时返回 `#f`）。手册节点 id 形如 `"manual"`、`"isearch"`、`"isearch/1-行为约定"`；`*Manual*` 与 `*Help*` buffer 在渲染后设为 `locked` 且 modified 为 `#f`。每个 H2 拆成一个节点，因此 `docs/tutorial.md` 和 `docs/scheme-tutorial.md` 各自按页拆成 `tutorial`、`tutorial/<页>` 与 `scheme-tutorial`、`scheme-tutorial/<页>` 节点；章节根节点是教程第一页。

- `(doc-open-manual)`：打开 `manual` 节点；记录当前 buffer 与 point 以便 `doc-quit` 返回。
- `(tutorial-open)`：把 `tutorial` 章节第一页渲染进可编辑的 `*Tutorial*` buffer（`tutorial-mode`，mode line 显示 `Tutorial`），记录返回 buffer 与 point；已有 `*Tutorial*` 显示同一章时只切回并保留当前页。`(scheme-tutorial-open)` 对 `scheme-tutorial` 章节做同样的事；`(doc-show id push)` 遇到这两个章节的任意节点都会调用 `tutorial-open-node`，定位到对应页。
- `(tutorial-next)` / `(tutorial-prev)`：在当前教程章节内翻到下一页 / 上一页，只替换 `*Tutorial*` 内容并丢弃页内练习修改；越界时回显 `Already at the last page` / `Already at the first page`。渲染时在正文前后加上页眉（章节名、页码与页标题）和翻页提示页脚；Scheme 教程页会绑定 `"scheme"` 语言并开启 `electric-pair-mode`，因此可以直接在页面上用 `C-x C-e` 求值。
- `(tutorial-quit)`：回到打开教程前的 buffer 与 point，杀掉 `*Tutorial*` 并丢弃改动；教程 buffer 在 `post-command-hook` 里自动清掉 modified 标记，免得退出编辑器时询问是否保存它。
- `(doc-open id)`：打开节点（不压入历史）；`(doc-show id push)`：`push` 为真且当前在手册节点时把当前节点压入 `*doc-history*` 后再渲染。
- `(doc-node-text id)`：加载 index/章节后返回节点正文或 `#f`（索引缺失时抛 `"Manual is not installed"`，章节缺失抛 `"Manual chapter is missing: ..."`）。
- `(doc-current-node)`：当前 buffer 是 `*Manual*` 时返回 `*doc-node*`，否则 `#f`；`(doc-manual-buffer?)` 判断当前 buffer 名是否为 `"*Manual*"`。
- `(doc-meta id)`：返回节点元数据向量 `#(id title chapter source kind previous next up line)`；`(doc-order)` 返回扁平节点 id 列表；`(doc-history)` 返回历史栈；`(doc-links)` 返回当前手册 buffer 的链接列表 `(start end target)`；`(doc-link-at position)` 返回包含 position 的链接或 `#f`。
- `(doc-mode)` / `(help-mode)` / `(tutorial-mode)`：设置 `'doc-mode`（`"Manual"`）、`'help-mode`（`"Help"`）或 `'tutorial-mode`（`"Tutorial"`），安装对应 local map 并运行 `after-change-major-mode-hook`。
- `(doc-next)`、`(doc-prev)`、`(doc-up)`、`(doc-menu)`、`(doc-back)`、`(doc-quit)`、`(doc-follow-link)`、`(doc-next-link)`、`(doc-prev-link)`、`(doc-edit-source)`、`(doc-help)`、`(doc-goto-interactive)`、`(tutorial-open)`、`(scheme-tutorial-open)`、`(tutorial-next)`、`(tutorial-prev)`、`(tutorial-quit)` 同时是注册命令函数，行为见[命令参考](reference-commands.md)。
- `(describe-command symbol)`：在 `*Help*` 中显示命令文档、当前 local/global 键位与 `Manual: C-c h i` 提示；无文档时回显 `"No command: ..."`。`(describe-key)`、`(describe-bindings)`、`(apropos query)`、`(help-for-help)` 同样写入 `*Help*` 或回显帮助，契约见命令参考。

## Rust 扩展边界

### `Extension` trait

`crates/zako-lisp/src/extension.rs` 定义：

```rust
pub trait Extension: Send + Sync {
    fn name(&self) -> &'static str;
    fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>);
    fn load(&self, _engine: &mut Engine, _core_dir: &Path) -> Result<(), String> { Ok(()) }
    fn poll(&self, _editor: &mut Editor) -> bool { false }
    fn status(&self) -> Option<String> { None }
}

pub type Extensions = Arc<[Arc<dyn Extension>]>;
```

- `name`：稳定扩展名，用于 `%extension-status` 与 `zako-state` 的 `lsp.status` 查询，也用于 `load` 失败时的错误前缀。
- `register`：在 core 加载前调用，向 Steel `Engine` 注册本扩展的原语（此时 `native::register` 已注册完编辑器原语）；可保存 `Arc<Runtime>` 的弱引用供 `poll` 使用。当前 `LspExtension` 在此注册 `%lsp-*` 与 `%task-spawn-lsp`。
- `load`：在 core 加载之后调用，用 `core_dir` 找到并加载扩展自己的 Scheme 层（`LspExtension` 加载 `core_dir/lsp.scm`）；返回 `Err(message)` 时运行时把 `"extension <name>: <message>"` 写入 echo 与 stderr 但继续启动。
- `poll`：在事件边界被调用（`%next-event` 阻塞前、`%next-event` 等待循环的空闲 tick 以及 `Runtime::redisplay` 时），负责 I/O 泵入与模型更新（如 LSP 通知、诊断、workspace edit、文档同步、自动启动、状态更新）；返回 `#t` 表示可见模型变化，空闲 tick 据此提交新帧；绝不在绘制/纯 view 阶段做 I/O。
- `status`：返回扩展状态字符串，`None` 表示无状态；`%extension-status name` 把它暴露给 Scheme（无状态返回 `#f`）。

### Host 扩展接线

`crates/zako/src/main.rs` 的 `extensions()` 构造当前唯一的 host 扩展 `LspExtension`：

```rust
pub(crate) fn extensions() -> zako_lisp::Extensions {
    Arc::from([Arc::new(zako_lsp_host::LspExtension::new()) as Arc<dyn zako_lisp::Extension>])
}
```

该列表传给 `OwnerOptions` / `HeadlessOptions` / daemon 的 `Runtime`。顺序上：`Runtime` 保存 `Extensions`，`engine::create_engine` 先调用 `native::register`，再按 slice 顺序调用 `extension.register`；`engine::bootstrap` 在 `load_core_from` 之后按同一顺序调用 `extension.load`。`LspExtension::register` 保存运行时弱引用并注册 `crates/zako-lsp-host/src/native.rs` 中的原语；`load` 调用 `zako_lisp::engine::load_file(engine, &path)`；`poll` 在事件边界与空闲 tick 调用；`status` 返回会话/日志状态文本。`Runtime::poll_extensions` 遍历所有扩展调用 `poll(&mut editor)` 并返回是否有扩展报告可见变化。

### 添加原生原语

编辑器原生原语位于 `crates/zako-lisp/src/native/`，每个领域一个模块（`buffer.rs`、`window.rs`、`virtuals.rs`、`syntax.rs`、`tree.rs`、`language.rs`、`files.rs`、`search.rs`、`display.rs`、`events.rs`、`system.rs`、`tasks.rs`），由 `native.rs::register` 按固定顺序调用各模块的 `register`。新增步骤：

1. 在现有或新的 `native/<domain>.rs` 编写 `pub fn register(engine: &mut Engine, rt: Arc<Runtime>)`；
2. 使用 `crate::native::prim(engine, &rt, "%name", |rt| move |args...| -> Result<..., SteelErr> { ... })`（在 `zako-lisp` 外部写作 `zako_lisp::native::prim`；`prim` 会为闭包克隆独立 `Arc<Runtime>`，满足 Steel 的 `'static` 要求）；纯函数也可直接 `engine.register_fn`；
3. 复用 `native.rs` 的辅助函数：`err`/`core_err`/`missing_id`/`buffer_id`/`window_id`/`usize_arg`、返回值构造 `s`/`n`/`i`/`b`/`vector`；对无效句柄按约定报错而非返回哨兵；
4. 若新建模块，在 `native.rs` 声明 `pub mod` 并在 `register` 中调用；
5. 在 `lisp/core` 的对应模块添加 Scheme 包装，按顺序 `require` 依赖、在文件末尾 `provide` 导出；命令用 `register-command!` 注册；
6. Rust 侧不要持有 Scheme 值（闭包、SteelVal、hook 等语义状态都在 Scheme 侧）；原语只做数据操作并通过 `SteelErr` 把错误暴露给 Scheme；
7. 扩展自己的原语也可像 `zako-lsp-host` 一样在 `Extension::register` 中注册，在 `Extension::load` 中加载自己的 `.scm`。

### 构建与测试

常用命令（来自 `README.md`）：

| 命令 | 用途 |
|---|---|
| `cargo xtask build [--release]` | 构建 `zako` 二进制（Windows 会自动定位 clang-cl） |
| `cargo xtask test [--release]` | `cargo test --workspace`，含 Rust 单测与 Scheme `--batch` 行为测试 |
| `cargo xtask check` | `rustfmt --check` + `clippy -D warnings` |
| `cargo xtask ci` | `check` + `test` + `lsp-smoke` |
| `cargo xtask lsp-smoke` | 对 fake LSP server 运行诊断/定义/悬停端到端检查 |
| `cargo xtask smoke` | headless 端到端集成测试 |
| `cargo xtask fmt` / `cargo xtask run [--release] [-- args]` | 格式化 / 运行编辑器 |
| `cargo xtask docs [--check]` | 生成 / 校验内置手册 |
| `cargo xtask dist` | 构建 release 发行归档 |
| `cargo xtask install` | release 构建并安装到用户数据目录下的 `app/`（Windows：`%LOCALAPPDATA%\zako\app`，其他：`~/.local/share/zako/app`），在 `~/.local/bin` 创建 `zako` 命令入口 |
| `cargo xtask version` | 打印 workspace 版本 |
| `cargo xtask doctor` | 检查工具链、clang-cl、Python、core 目录等 |

新增原语时在该模块内写 `#[cfg(test)]` Rust 单测；编辑器行为测试放在 `lisp/tests/<feature>/*.scm`，用 `--batch`/`--load` 运行，测试直接调用命令/业务函数并用 `lookup-key-exact` 断言键位，不模拟按键（更多约定见[测试策略](testing.md)）。
