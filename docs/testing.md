# 测试策略：原语、命令与显示

对应验收：[`acceptance.md`](acceptance.md)。

## 0. 分工

| 层 | 位置 | 测什么 |
|---|---|---|
| 原语 | `cargo test`（各 crate 单测） | 编码、grapheme、undo、tree-sitter、终端解码、协议序列化 |
| 命令 | `lisp/tests/collab/*.scm`，经 `zako --load` 跑 | 编辑器行为：buffer、point、mark、窗口、face、命令返回值 |
| 集成 | `crates/zako/tests/headless.rs` | CLI 参数、daemon、文件编码往返、LSP、core 查找 |
| 人工 | TUI | 真终端恢复、IME、鼠标捕获、拖拽 resize、手感 |

**测试不模拟按键。** 命令就是函数，测试直接调用它并传参数。按键只是快捷方式，
由 `keymap.scm` 用 `lookup-key-exact` 断言绑定。

这条规则比“用按键跑一遍更真实”重要：按键测试会把输入解码、keymap、命令逻辑
耦合成一个断言，坏了定位不到；而且 prompt 循环是同步的，测试无法在中间观察。

## 1. 命令 API

每个交互命令由两部分组成：

```scheme
;; 业务函数：参数齐全，不做 I/O，缺参由调用方处理
(define (find-file path) ...)
(define (save-buffers-and-quit answer paths) ...)

;; 交互包装：只负责 prompt，然后调用业务函数
(define (find-file-interactive)
  (find-file (read-from-minibuffer "Find file: " "")))
```

约定：

- 业务函数不调用 `read-from-minibuffer` / `completing-read`。
- 缺参数是函数的错误返回，由调用方决定是否 prompt。
- 交互包装统一 `*-interactive`，在 `register-command!` 里注册。
- 测试调用业务函数，例如 `(find-file "x")`、`(write-file "p")`、
  `(save-buffers-and-quit "n" '())`。

需要“函数告诉调用方还差什么”的场景用返回值表达，例如
`save-buffers-and-quit` 返回 `'quit`、`'canceled` 或 `(needs-path BUFFER)`；
交互包装看到 `needs-path` 才去 prompt。

## 2. 测试脚本

一个脚本是普通 Scheme 文件，测试前先加载 `harness.scm`：

```powershell
target\debug\zako.exe --load lisp/tests/collab/harness.scm --load lisp/tests/collab/movement.scm
```

脚本在 CLI eval 的私有 context buffer 里执行。要观察真实窗口/帧，用
`%session-focus-buffer!` 把当前 buffer 放进选中窗口；普通 `set-buffer` 只切换
eval context。

### 2.1 断言

| helper | 含义 |
|---|---|
| `check` | 通用相等断言 |
| `check-buffer` | 当前 buffer 全文 |
| `check-line` | 第 N 行（1 起） |
| `check-point` | point 的 1-based 行列 |
| `check-echo` / `check-echo-prefix` | echo area |
| `check-minibuffer` | `prompt + input` |
| `check-mode-line` | 选中窗口 mode-line（会先 `refresh-modelines`） |
| `check-window` | 窗口矩形、buffer、选中态 |
| `check-face` | 屏幕 1-based 行列的 face 名 |
| `check-cursor` | 屏幕光标 |
| `check-frame-row` | 渲染后第 N 行文本 |
| `file-text` | 读取文件到临时 buffer 后取文本 |

失败时 `error` 带实际值；CLI 退出码非 0，`headless.rs` 汇总失败脚本。

### 2.2 观察层

- 帧：`%frame-text`、`%frame-row`、`%frame-face`、`%frame-cursor`、
  `%frame-snapshot`。
- 窗口：`window-list`、`%window-rect`、`%window-modeline`。
- 私有 buffer：`%buffer-list`、`%buffer-find` 按 client 过滤。

### 2.3 整屏快照

`check-snapshot` 把 `%frame-snapshot` 的文本和
`lisp/tests/collab/snapshots/<name>.frame` 比较。基线是纯文本、可 diff：

```powershell
target\debug\zako.exe --eval "(%frame-snapshot)" |
  Out-File -Encoding utf8 lisp\tests\collab\snapshots\a1-first-frame.frame
```

第一次生成时去掉输出末尾多余的空行；提交基线和脚本。快照只用于稳定、整屏的
用例（首帧），其余断言用 `check-frame-row` / `check-face` 更易定位。

### 2.3 夹具

- 纯文本 fixture 放 `lisp/tests/fixtures/`。
- 二进制编码、超大文件由 Rust 测试先写进 `target/`，再调用对应 collab 脚本；
  脚本用 `file-exists?` 判断是否执行，这样单独跑整个 collab 目录也不会失败。
- 临时目录统一 `target/`，CI 不提交。

### 2.4 LSP

`lisp/tests/collab/lsp-session.scm` 和 `lsp-missing-server.scm` 检查
`ZAKO_LSP_COMMAND`；Rust 测试设置 `ZAKO_LSP_*` 后调用它们，没有环境变量时脚本
直接跳过。

## 3. 异步

`%next-event` 的顺序：

1. 已到达的 async 事件先返回；
2. 再处理 client mailbox；
3. 都没有就阻塞等待，100 ms tick 检查 quit。

`session-eval.scm` 直接调用 `%next-event` + `dispatch-async!` 验证顺序；
不需要按键，也不需要 `sleep` 的固定窗口。

## 4. 集成测试（`crates/zako/tests/headless.rs`）

| 测试 | 覆盖 |
|---|---|
| `collab_scheme_tests_pass` | 遍历 `lisp/tests/collab/*.scm` |
| `cli_queries_and_evals_the_local_session` | REPL、`:version`、裸行 eval |
| `cli_eval_uses_a_private_context_buffer` | 多 client 私有 context |
| `daemon_serves_private_context_to_remote_clients` | daemon、`tcp://`、私有 buffer、Detach |
| `one_shot_eval_*` / `one_shot_query_*` | `--eval`、`--load`、`--query` |
| `encoding_roundtrips_keep_bytes` | CRLF / GBK / UTF-16LE 字节级往返 |
| `large_files_disable_highlighting` | 大文件阈值 |
| `lsp_session_*` / `missing_lsp_server_*` | Python fake server、缺失 server |
| `core_override_is_used` / `distributed_binary_*` / `missing_core_*` | core 查找 |
| `init_file_is_loaded_*` / `init_errors_*` | `--init` |
| `quit_can_save_a_modified_buffer` | 退出保存到文件 |
| `panic_requires_a_real_terminal` / `panic_is_rejected_in_headless_modes` | `--panic` 边界 |

## 5. 手工验收

```powershell
target\debug\zako.exe --batch lisp\tests\core-test.scm --dump-frame=ansi
```

`--dump-frame=ansi` 用 TestBackend 重放 paint，颜色与真终端一致。
真终端恢复、IME、鼠标拖拽仍需人工。

## 6. 实现位置

- 断言与 harness：`lisp/tests/collab/harness.scm`
- 帧快照：`crates/zako-lisp/src/frame_text.rs`
- 帧查询原语：`crates/zako-lisp/src/native/display.rs`
- 事件泵：`crates/zako-lisp/src/native/events.rs`
- headless 入口：`crates/zako-lisp/src/owner.rs`
- 集成测试：`crates/zako/tests/headless.rs`

`cargo xtask test` 会跑 collab 脚本并注入 `STEEL_HOME=target/steel-home`；
直接 `cargo test` 没有这层保护。`cargo xtask smoke` 只跑 headless 集成测试。

## 7. 仍然只能人测

- alternate screen 进入/退出、panic 后的终端状态；
- IME 候选框与预编辑；
- 真实鼠标捕获（当前 mouse 事件是 no-op）；
- 拖拽 resize 抖动、字体/emoji 偏差；
- 连续输入与 LSP 等待的可感知延迟。

## 参考

- [ERT: Running Tests in Batch Mode](https://www.gnu.org/software/emacs/manual/html_node/ert/Running-Tests-in-Batch-Mode.html)
- [ERT: Helper Functions](https://www.gnu.org/software/emacs/manual/html_node/ert/Helper-Functions.html)
