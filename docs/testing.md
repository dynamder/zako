# 测试策略：headless 能测什么（Emacs 调研）

对应验收：[`acceptance.md`](acceptance.md)。本文回答三件事：Emacs 怎么做无显示测试、
zako 该补什么、哪些行为永远只能人测。

调研基于本机 Emacs 31.1 的实测（`-batch -Q`），不是只读文档。

## 0. 结论

1. Emacs 在 `--batch` 里跑的是**真的 Emacs**：同一套 keymap、命令循环、undo、窗口模型，
   只是没有显示。它不模拟编辑器，而是**给编辑器喂事件**。
2. 它把测试拆成三层：**命令层**（按键/命令回放）、**环境层**（确定性 buffer、窗口尺寸、
   夹具）、**观察层**（buffer/point/echo/可见区断言）。zako 目前只有命令层的雏形
   （`--keys`）和文本 dump，缺后两层——所以 A–D 里约 10 条可自动化的项一条也覆盖不了。
3. batch 下**窗口内部变量不可靠**（2.3 实测），断言要打在**渲染结果**上。zako 的
   `FrameDisplay` 正好是这个东西，比照抄 Emacs 的 `window-start` 更稳。

## 1. Emacs 的三层

### 1.1 命令层

- 入口：`emacs -batch -l ert -l my-tests.el -f ert-run-tests-batch-and-exit`，
  失败非零退出（实测退出码 1）。
- `execute-kbd-macro`：把键序列喂给真实命令循环，因此测的是**绑定**，不是函数。
- `ert-simulate-keys`：把键塞进 `unread-command-events`，并追加 3 个 `C-g` 兜底、
  设置 `executing-kbd-macro`，避免 minibuffer 在 batch 里读 stdin。
- `ert-play-keys`（Emacs 31 新增）：`(funcall (kmacro keys))`，配合选中 buffer 使用；
  Emacs 自己的测试正在从 `execute-kbd-macro` 迁到它。
- `ert-simulate-command`：按命令循环的语义跑一个命令（pre/post-command-hook、
  `this-command`/`last-command`），不经过按键。

### 1.2 环境层

- `ert-with-test-buffer (:selected t)`：确定性 buffer + 选中窗口。
- `set-frame-size`：batch 里也生效。
- `ert-with-temp-directory` / `ert-resource-file`：临时目录与固定夹具。

### 1.3 观察层

- 直接断言 buffer/point：`(should (equal (buffer-string) "..."))`。
- echo area：`ert-with-message-capture` 把 `message` 输出收进字符串。
- 错误：`should-error`。
- 可见区：`window-start` / `window-end` / `pos-visible-in-window-p`——但见 2.3。
- 终端解码：`xt-mouse-tests.el` 把 SGR 鼠标转义序列塞进 `unread-command-events`，
  再 `read-key`，直接测"字节 → 事件"这一层。

## 2. 本机实测（Emacs 31.1）

### 2.1 环境

| 项 | 结果 |
|---|---|
| frame / body | 80x25 / 80x23（body = frame 减去 mode-line 与 echo area） |
| `(set-frame-size nil 100 30)` | 生效，body 变 100x28 |
| `ert-play-keys` / `ert-with-test-buffer` / `ert-simulate-keys` / `ert-with-message-capture` | 均可用（需 `require 'ert-x`） |
| `execute-kbd-macro` 在 temp buffer 打 `hello C-a C-f` | text=`"hello"`，point=2 |
| 失败测试的批处理退出码 | 1 |

### 2.2 滚动的语义（100 行、body 28 行）

| 操作 | window-start 行 | point 行 |
|---|---|---|
| 初始 | 1 | 1 |
| `C-v` | 22 | 22 |
| `C-v` ×2 | 32 | 32 |
| `M-v` | 1 | 23 |

关键不是数字，而是**方向**：`C-v` 移动的是窗口，point 只在被甩出视口时才跟着走
（这里 point 从 1 被夹到 22）。zako 现在的 `scroll-up` 是
`(%buffer-move-vertical! rows)`——移动 point 让视图跟随，所以没有重叠页、
光标永远停在可视区最后一行（验收 D5 的根因）。

### 2.3 caveat：batch 的窗口变量不可信

同一轮实测里 `window-end` **恒为 buffer 末尾**（101），即使 `(window-end nil t)`
强制更新；`window-start` 的跳变也不符合"一屏减重叠"的预期；`pos-visible-in-window-p`
会返回 nil 而 point 明明在视口内。batch 没有真正的 redisplay，窗口簿记是近似的。

两种对策：

- 像 Emacs 那样断言"逻辑状态"（point、buffer 文本），不碰视口；
- 或者断言"渲染结果"——zako 有 `FrameDisplay`，`--dump-frame` 出来就是屏幕上那几行，
  这是比 `window-start` 更可靠的一层。

zako 采用后者：可见区问题（B6 左侧截断、D5 翻页重叠）本来就是**显示**问题，
断言渲染文本比断言滚动偏移更贴近用户看到的东西。

## 3. 映射到 zako

| Emacs | zako 现状 | 缺口 |
|---|---|---|
| `-batch` | `--batch` / `--keys` | 有 |
| `execute-kbd-macro` | `.zkeys` 回放 | 有 |
| `ert-play-keys` + 选中 buffer | 无 | 确定性初始 buffer（`open:`） |
| `set-frame-size` | 启动时取终端尺寸，之后固定 | `resize:` 指令 |
| `should` 断言 | 只有退出码 | `expect-*` 指令 |
| `ert-with-message-capture` | 消息进 `*messages*` buffer | `expect-echo` / `expect-message` |
| `ert-resource-file` | 脚本里写相对路径 | `open:` 即可 |
| `unread-command-events` 原始解码 | `input.rs` 的部分单测 | 补 NUL、方向键等真实键码 |

## 4. 设计（已实现）：`.zkeys` 升级为 session 脚本

不新建框架，保持一个解析器：事件与断言交错，逐条执行。实现在
`crates/zako-lisp/src/session.rs`；夹具在 `lisp/tests/sessions/`。

```
# lisp/tests/sessions/scroll-overlap.zkeys
open: lisp/tests/fixtures/lines-100.txt
resize: 80x24
C-v
expect-frame-row: 24 "line 24"
expect-point: 22:1
```

指令集（第一版）：

| 类别 | 指令 |
|---|---|
| 事件 | `open: PATH`（首个事件之前访问文件）、`text:`、`paste:`（支持 `\n` `\t` `\\` `\"` 转义）、裸 chord（`kbd` 语法） |
| 断言 | `expect-buffer:`（全文）、`expect-line: N "..."`、`expect-point: L:C`、`expect-frame-row: N "..."`、`expect-mode-line:`、`expect-echo:`、`expect-minibuffer:` |
| 待补 | `resize:`、`mouse:`、`focus:` |

行号与列号都从 1 开始，和 mode-line 一致；`expect-echo: ""` 表示"没有消息"。

失败时退出码 1，消息定位到脚本行：

```
zako: lisp/tests/sessions/typing.zkeys:5: line 1: 期望 "ello 你好"
  实际 "hello 你好"
```

执行位置在 `zako --keys` 的 headless 路径：`%next-event` 在拉取下一个事件之前求值
已到期的断言，脚本末尾的断言在命令循环结束后求值。`headless.rs` 的
`session_scripts_pass` 遍历 `lisp/tests/sessions/*.zkeys`，所以 `cargo xtask test`
会跑全部脚本。

手工跑一条：

```powershell
target\debug\zako.exe --keys lisp/tests/sessions/typing.zkeys
```

**为什么不用 Scheme 写测试**：命令循环由 Rust 驱动，事件注入和多点断言要访问中间状态；
放在 Rust 侧改动最小。等真出现"必须在 Scheme 里构造场景"的需求，再加
`(headless-send ...)` 原语，而不是提前上框架。

## 5. 永远只能人测的

IME 候选框与预编辑、alternate screen 与 panic 之后的真实终端状态、真实鼠标捕获、
拖拽 resize 的抖动、输入手感与性能。这些留在 `acceptance.md`，不要试图自动化。

## 6. 落地顺序

1. ~~解析器 + 执行器 + 四类断言~~ 已完成，另加 mode-line/echo；见第 4 节。
2. 把 A–D 里确认的 bug 各写一条红用例
3. 逐条修，绿一条就把对应清单项从"人测"里删掉
4. 再补 `resize:` / `mouse:` / `focus:` 断言

## 7. 覆盖对照（2026-12-08）

`lisp/tests/sessions/*.zkeys` 目前覆盖验收清单的这些项：

| 验收项 | 脚本 |
|---|---|
| A1 首帧 | `a1-first-frame.zkeys` |
| A2 退出前询问 | `a2-quit-modified-prompt.zkeys` |
| B1 CJK 输入 | `b1-cjk-input.zkeys` |
| B3 组合字符 | `b3-combining-cluster.zkeys` |
| B4 删除 cluster | `b4-delete-zwj.zkeys` |
| B5 移动单位 | `b5-movement.zkeys` |
| B6 超长行 hscroll | `b6-hscroll.zkeys`、`b6b-scroll-back.zkeys` |
| C3 粘贴换行 | `paste.zkeys` |
| C4 方向键 | `c4-arrow-keys.zkeys` |
| C7 `C-g` 取消 | `c7-cg-cancel.zkeys` |
| D2 undo | `undo.zkeys` |
| D3 / D4 mark 双向 | `d3-mark.zkeys`、`d4-mark-reverse.zkeys` |
| D5 翻页重叠 | `d5-scroll.zkeys` |
| E1 打开文件 | `e1-open-file.zkeys` |
| F1 / F3 分屏与关窗 | `f1-split.zkeys` |
| G1 补全 / 未知命令 | `g1-mx-completion.zkeys`、`minibuffer-echo.zkeys` |
| H1 求值 | `h1-eval-last-sexp.zkeys` |
| I2 配对 | `i2-electric-pair.zkeys` |
| I3 注释 | `i3-comment.zkeys` |
| 帧 / mode-line / echo | `frame.zkeys`、`mode-line.zkeys`、`minibuffer-echo.zkeys` |

### 写用例时顺手修掉的 bug

- **C4**：方向键完全没绑定——终端把滚轮翻译成方向键时，echo 刷 `Up is undefined`。
  现在 `Up/Down/Left/Right` 绑到移动命令。
- **C7**：`(error "Quit")` 经 `%value->string` 变成 `Error: Generic:  Quit`，
  与 `"Quit"` 比较失配，echo 里出现错误串。现在格式化时剥掉 Steel 的
  `Error: <Kind>: ` 头（`car 1` 之类的错误消息也因此变干净）。
- **D5**：`C-v`/`M-v` 现在是滚动视图（保留 2 行重叠），point 只在被甩出视口时
  才夹进来，不再是"移动 point 让视图跟随"。
- **B6**：两处。其一，横向滚动偏移算到 `column + 1 - width`，落在宽字符中间，
  渲染层为避免画半个字把行首那个字符整个丢掉；现在 hscroll 会向左对齐到 grapheme
  起点（`snap_hscroll`）。其二，point 从右边回到视口内时只把它顶到最左边，
  于是左边从半个词开始；现在放得下就归零，放不下就居中。

### 还没自动化的

- **D1 Tab 缩进**：`scm-indent-line` 在"上一行以 `)` 结尾"之后把正文行算成 0 缩进
  （`(define (f x)` → `C-j` → `x)` → `C-j` → 新行顶格）。这是缩进上下文的 bug，
  修好之前写不出稳定用例。
- 其余是真终端 / IME / 鼠标 / 性能，见第 5 节。

## 参考

- [ERT: Running Tests in Batch Mode](https://www.gnu.org/software/emacs/manual/html_node/ert/Running-Tests-in-Batch-Mode.html)
- [ERT: Helper Functions](https://www.gnu.org/software/emacs/manual/html_node/ert/Helper-Functions.html)
- [ert-x.el 源码](https://raw.githubusercontent.com/emacs-mirror/emacs/master/lisp/emacs-lisp/ert-x.el)
- [xt-mouse-tests.el](https://raw.githubusercontent.com/emacs-mirror/emacs/master/test/lisp/xt-mouse-tests.el)
- [Frame Size](https://www.gnu.org/software/emacs/manual/html_node/elisp/Frame-Size.html)
