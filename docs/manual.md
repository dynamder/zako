# zako 手册

第一次使用 zako？按 `n` 打开新手教程。教程按页讲解，一步一步带你操作，不需要先记住任何按键。

需要查资料时，把光标移到下面的链接上按 `Enter` 打开，按 `q` 关闭手册。

## 教程

- [新手教程：从第一次打开到扩展 zako](tutorial.md)
- [Steel Scheme 入门：Lisp 的思考方式与扩展 zako](scheme-tutorial.md)

## 手册

### API 参考

- [原语参考：Rust 暴露给 Scheme 的原语](reference-primitives.md)
- [命令参考：内置命令、键位、keymap 与 minibuffer](reference-commands.md)
- [Scheme 用户态 API：缓冲区、模式、Hook、文件、任务与扩展](reference-scheme-api.md)

### 功能指南

- [搜索：在当前 buffer 里增量查找](isearch.md)
- [替换：query-replace 与 regexp](query-replace.md)
- [kill ring：剪切、复制与 yank](kill-ring.md)
- [虚拟内容：可编辑的显示文本层](virtual-content.md)
- [Dish：类 dired 的目录编辑器](dish.md)
- [scm-mode：编辑 Scheme](scheme-mode.md)

### 操作指南

#### 补全与候选列表

凡是带补全的 minibuffer 提示都用同一套候选列表：

- `M-x`：命令名；左列是命令名和首个全局键位 ` (键位)`，右列是命令说明首行。
- `C-x b` / `C-x k`：buffer 名；`C-x C-f` / `C-x C-w` / `C-x i`：文件路径。
- `C-c C-j`：当前 buffer 的 LSP 补全（需要 buffer 关联文件且 LSP 会话已启动；`*scratch*` 没有关联文件，`lsp-start` 回显 `LSP: error: buffer has no file`，`C-c C-j` 回显 `LSP error: no language server`）。没有候选时回显 `No completions`；单个候选直接应用，多个候选进入同一候选列表并由 `Completion: ` 提示选择。

输入阶段提示行只显示 `prompt + input`；按 `Tab`、`S-Tab` 或 `Up`/`Down`/`C-p`/`C-n` 才会打开候选列表：`Tab` 先补全公共前缀（多候选时同时打开列表，唯一候选直接补全输入而不弹列表；公共前缀没有变长时选中第一项并记录 `Incomplete`，无候选记录 `No match`），再次 `Tab` 或 `Down` 循环选择；已打开时继续输入会实时过滤（先按前缀匹配，没有前缀匹配时回退到子串匹配）。`Enter` 接受选中项（没有选中项时接受当前输入），`C-g`/`Esc` 取消；没有候选时 `Up`/`Down`/`C-p`/`C-n` 浏览历史，`M-p`/`M-n` 始终浏览历史；`Backspace` 删除最后一个字素。

默认位置 `below-prompt`：

- 候选列表复用底部 minibuffer window：最上面是提示行「计数前缀 + prompt + input」，候选紧贴其下每行一个；选中行整行高亮。
- 计数前缀占 7 个显示列（`%-6s `）：`cur/total` 表示选中第 `cur` 个候选（从 1 开始），`*/total` 表示正在补全但还没有选中候选，`!/total` 表示当前提示不提供补全（例如普通确认或读取一行的提示）。
- 候选每行两列：左列 = 候选名，若提供 kind 则追加 ` (kind)`（命令候选的 kind 是首个全局键位）；右列 = detail/docstring 的首行。超过列宽的内容用 `…` 截断，且保证省略号留在屏内；左列宽度按可见候选自适应且在本次补全会话内不缩小，右列最多占半屏或 80 列。
- 有候选时 minibuffer 高度按「提示行数 + 候选上限」预留，默认候选上限 17 行（`(set-completion-candidate-limit! N)` 可改成正整数，非正整数报错 `completion candidate limit must be a positive integer: <值>`）；本次补全会话内有候选时高度只增不减，受 frame 高度限制（超出时滚动保持选中行可见）。
- 0 候选时 `below-prompt` 只保留提示行（计数 `*/0` 或 `!/0`，提示行可能因换行占多行），不显示候选行。
- 退出补全（`Enter` 或 `C-g`/`Esc`）后 minibuffer 高度恢复为 1 行并清空内容。

长输入换行：提示行的 point 按显示列宽计算：`1 + prompt 宽 + input 宽`（宽字符按 2 列，计数前缀不计入）。当 point 达到 minibuffer 窗宽（与 frame 同宽）的 80%，且整行显示宽度超过窗宽时，提示行按显示列宽在字符边界显式换行（不拆宽字符）；换行后的各行都能显示，minibuffer 高度随提示行数增长（受 frame 高度限制，显示最后几行以保持光标行可见）。否则保持单行，超出部分被裁剪。**有意偏离 Emacs vertico**：Emacs 的 `(point)` 是字符位置，zako 用显示列宽；ASCII 下一致，CJK 长输入下阈值不同，两者不等价。

位置配置：`(set-completion-popup-position! position)` 默认 `'below-prompt`，可改为：

- `'above-minibuffer`：用浮窗在 minibuffer 上方占满 frame 宽显示单列候选，最多 8 行。
- `'at-point`：用浮窗在 point 附近的 40 列单列显示候选，最多 8 行；优先放在 point 所在行下方，下方放不下时放上方。
- 返回 rect 的函数 `(lambda (state) rect-or-#f)`：`state` 是补全状态；返回 4 元素列表 `(x y width height)`（0-based 显示坐标）表示浮窗候选区，返回 `#f` 表示本次不弹窗。返回其他值会报错 `completion popup position function must return a rect or #f`；rect 会被 clamp 到 minibuffer 以上的内容区，宽或高超过可用区域时按不弹窗处理。

未知的位置符号在设置时报错 `unknown completion popup position: <值>`。`above-minibuffer` 与 `at-point` 复用浮窗（见下方「浮窗」）；空间不足、或 rect 无法避开 minibuffer 时不弹窗、不报错。浮窗位置下若触发显示且当前为 0 候选，会弹出一个 1 行的 `*Completions*` 浮窗显示 `No matches`（`below-prompt` 则是只保留提示行）。`(completion-popup-rect state)` 返回当前候选区几何：`below-prompt` 下返回候选区的真实 `(x y width height)`，没有候选行时返回 `#f`。

在用户 init 中配置的例子：

```scheme
(set-completion-popup-position! 'above-minibuffer)
(set-completion-candidate-limit! 10)
```

#### imenu

`M-g i`（`imenu`）用 LSP 的 `textDocument/documentSymbol` 生成当前 buffer 的符号大纲：

- 前提：当前 buffer 关联了文件，并且对应语言的 LSP 会话已启动（`M-x lsp-status` 查看状态）、服务器支持 documentSymbol（`M-x lsp-capabilities` 查看，`symbols=yes`）。`*scratch*` 没有关联文件，按 `M-g i` 回显 `Imenu: no language server`，不打开 `*Imenu*`。
- 成功时在当前选中的 window 打开/刷新只读的 `*Imenu*`（不新建分屏，也不改动现有分屏布局；mode line 显示 `Imenu`）。每行是 `(两个空格 × 深度)name  kind`，回显 `Imenu: N symbol(s)`。
- `*Imenu*` 内按键：`Enter` 跳回来源 buffer 的对应符号位置（优先 selectionRange 起点，否则 range 起点，越界时 clamp 到 buffer 末尾）并回显 `Imenu: <name>`；`n` / `Down` 下一个符号，`p` / `Up` 上一个符号，越过首尾回显 `No next symbol` / `No previous symbol`；`g` 重新请求并刷新，保留当前行；`q` 恢复打开前的来源 buffer、point、选中 window 与 window-start（不改动分屏布局），回显 `Quit`。
- 在 `*Imenu*` 中再按 `M-g i` 会刷新大纲并保留当前行。
- 失败时不打开空列表，回显具体原因：`Imenu: no language server`、`Imenu: server does not support textDocument/documentSymbol`、`Imenu: no symbols`、`Imenu: cancelled`、`Imenu: buffer changed; stale symbols discarded`（请求期间 buffer 被修改）、`Imenu: source buffer is gone`、`Imenu: invalid symbol list` 或 `Imenu: <LSP 错误原文>`；不在 `*Imenu*` 中调用 `imenu-goto` / `imenu-refresh` / `imenu-quit` 回显 `Not in imenu`，光标不在符号行时 `Enter` 回显 `No symbol here`。

#### 浮窗

浮窗（floating window）是叠在普通分屏之上的叠加层：直接指定屏幕矩形 `(x y width height)` 和 z 序，不参与分屏布局。

- 绘制与布局：浮窗按 z 升序绘制（z 大的在上，窗口不透明），矩形限制在 minibuffer 以上的内容区；frame 尺寸变化或 minibuffer 高度变化时浮窗矩形自动 clamp 到新内容区，不会盖住 minibuffer。浮窗不出现在 `window-list`，不能通过 `C-x o` 选中，也不能用 `C-x 2`/`C-x 0` 等布局命令操作；没有 mode line；只能显示共享 buffer（CLI 客户端的私有 context buffer 不能放进浮窗）。
- Scheme 接口：`float-window-open!`、`float-window-move!`、`float-window-close!`、`float-window-z`、`float-window-rect`、`float-window?`（`lisp/core/float.scm`）。普通键位不直接创建任意浮窗；目前主要用户入口是候选列表的位置配置。
- 与候选列表：`lisp/core/init.scm` 默认使用 `(set-completion-carrier! completion-popup-carrier)`。把候选位置设为 `'above-minibuffer`、`'at-point` 或自定义 rect 函数时，候选由浮窗承载：共享只读 buffer `*Completions*`（单列，每行 `label  kind  detail`，不按两列排版），最多 8 行；`at-point` 宽 40 列并贴近 point，`above-minibuffer` 占满 frame 宽并贴在 minibuffer 上方。关闭补全时浮窗关闭并删除 `*Completions*`，恢复之前的 buffer/point，普通分屏窗口和布局不变。
- 与 minibuffer：提示行始终属于底部 minibuffer window（真实 window + 内部 `*minibuffer*` buffer），浮窗不会遮住它，也不会抢输入焦点；补全打开浮窗时候选计数仍显示在 minibuffer 的提示行上。空间不足（例如 frame 太矮）或候选 rect 无法放进 minibuffer 以上的内容区时不弹窗，也不报错。
- 想回到「候选列在 minibuffer 下方」的默认体验，把位置设为 `'below-prompt`；想用分屏 `*Completions*` 列表替代弹出式候选载体，可 `(set-completion-carrier! completion-list-carrier)`，用 `(set-completion-carrier! completion-popup-carrier)` 恢复默认。

### 实现与架构

这一部分面向想修改 zako 本身或理解内部约束的读者。

- [zako 的设计](design.md)
- [架构：边界、Model/View 与客户端](architecture.md)
- [语言架构：tree-sitter、query/consumer 与 LSP](language-architecture.md)
- [测试策略：原语、命令与显示](testing.md)
- [协作模型：单会话、CLI 与私有 context buffer](collaboration.md)
- [搜索实现](isearch-internals.md)
- [替换实现](query-replace-internals.md)
- [kill ring 实现](kill-ring-internals.md)
- [虚拟内容实现](virtual-content-internals.md)
- [scm-mode 实现](scm-mode-internals.md)
