# Steel Spike（2026-12-08）

第一个 spike 的目标：在真正搭编辑器骨架之前，确认 Steel 0.8.3 在 Windows 上能承担
“Rust 内核 + Scheme 用户态 + 可就地 eval / 热重载 / C-g 打断”这套设计。
最终设计见 [`design.md`](design.md)。

代码：`crates/zako-spike/src/bin/steel_spike.rs`

## 环境

- Windows，Rust 1.100.0（edition 2024）
- `steel-core = "=0.8.3"`，启用 `interrupt` feature
- 162 个依赖包；release 全量编译约 29s，debug 增量编译约 1s

首次 `cargo build` 需要完整沙箱权限：schannel 在 workspace-write 下拿不到 Windows
证书存储，`crates.io` 拉取会报 `SEC_E_NO_CREDENTIALS`。依赖进缓存后，日常用
`cargo build --offline` 即可。

## 运行

```bash
cargo run --offline --bin steel_spike
cargo run --offline --release --bin steel_spike
```

## 结果

| 检查 | 结果 | 备注 |
|---|---|---|
| Windows 上编译 Steel | 通过 | 162 包，release 29s |
| `Engine::new()` debug | 1.35–1.41s | 主要成本是 prelude 编译 |
| `Engine::new()` release | 122–131ms | 达到“<150ms”目标，余量不大 |
| `register_fn` 捕获 `Arc<Mutex<T>>` | 通过 | 闭包满足 `Send + Sync + 'static` |
| 原生函数返回 `SteelErr` | 通过 | 映射回 Scheme error，引擎可继续用 |
| `eval` 定义全局 | 通过 | `(eval '(define spike-x 123))` 后 `spike-x` = 123 |
| `eval` 定义函数 | 通过 | `spike-add` 调用返回 42 |
| `read` + `eval` | 通过 | `(eval (read (open-input-string "(+ 1 2)")))` = 3 |
| `load` 文件 | 通过 | 定义保留，`loaded-value` = 777 |
| `load` 二次执行（热重载） | 通过 | 文件改成 2 后再次 `load`，`hot-value` = 2 |
| `load` 内报错的 source span | 通过 | 带文件路径和行号 |
| `eval` 内报错的 source span | 缺失 | Steel `eval` 不携带 source，只有 error 文本 |
| `C-g` 打断死循环 | 通过 | 100ms 后 `controller.interrupt()`，实际约 100.2–100.8ms 返回 |
| 打断后恢复 | 通过 | `(+ 1 2)` 仍返回 3 |
| `with_interrupted` | **无效** | 0.8.3 只保存字段，VM 从不读取 |

## 关键结论

### 1. C-g 必须用 `ThreadStateController`，不能用 `with_interrupted`

`Engine::with_interrupted(Arc<AtomicBool>)` 在 0.8.3 里只写了 `self.interrupted`，
整个 crate 没有任何地方读取它。真正生效的是：

```rust
let controller = engine.get_thread_state_controller(); // Send + Sync
// UI/看门狗线程:
controller.interrupt(); // paused = true, state = Interrupted
// VM 每条指令检查 safepoint_or_interrupt()，返回 "Interrupted by user"
// 回到 owner 线程后:
controller.resume();
```

Steel 自带的 `InterruptHandler` 用的也是这个机制。`ThreadStateController` 是
`Send + Sync`，可以安全地交给 UI 线程持有；`Engine` 本身是 `!Send + !Sync`，
只能留在 owner 线程。

对编辑器的直接结论：

- UI 线程 C-g：`controller.interrupt()` + 往输入通道发一个 `Interrupt` 事件。
- owner 顶层捕获打断错误后：`controller.resume()`，并清掉队列里残留的 `Interrupt`。
- 如果 VM 正在执行一个长 Rust 原生函数，controller 只能等原生函数返回后在下一条
  VM 指令生效。长原生操作（大文件搜索、正则、IO）要自己检查一个
  `Arc<AtomicBool>`，不能只依赖 controller。

### 2. `Engine` 的线程归属和原生函数约束

- `Engine: !Send + !Sync`，所以它必须在 owner 线程创建、使用、销毁。
- `register_fn` 的闭包要求 `Send + Sync + 'static`，所以捕获
  `Arc<parking_lot::Mutex<Editor>>`；只有 owner 线程会 lock，实际无竞争。
- 这反过来要求 `Editor: Send`。`Editor` 里不能放 `SteelVal`、`Rc`、裸指针；
  文本、slotmap、`PathBuf`、`Arc<Rope>` 都没问题。
- 这个约束和“Rust 不持有 Scheme 值”的设计一致，不是障碍。

### 3. `eval` / `load` / 热重载都成立

- `eval` 可以定义全局变量和全局函数，后续顶层形式能直接引用。
- `load` 会真正重新执行文件；同一个文件改完再 `load`，定义会更新。这直接支撑
  `init.scm` 的 `load-file` 和热重载。
- `load` 的错误带文件路径、行号、列号和代码片段，足够做 `*backtrace*`。
- `eval` 的错误没有 source span，只有 message。v1 可以接受：scratch 里报错显示
  “at *scratch*” + error；文件/包的错误走 `load`，有完整位置。
- Steel 0.8.3 没有 `read-string`；用 `(read (open-input-string s))`，已验证可配合
  `eval` 使用。`eval-last-sexp` 需要自己实现“取 point 前一个 sexp”的扫描器。

### 4. `STEEL_HOME`

`Engine::new()` 默认会尝试创建 `%USERPROFILE%\.steel`；沙箱下会打印访问拒绝警告。
应用启动时应在创建 Engine 之前把 `STEEL_HOME` 指到可写目录，例如
`%LOCALAPPDATA%\zako\steel` 或 workspace 的 `target/steel-home`。spike 里用的是后者。

### 5. 启动成本

release 下 `Engine::new()` 约 122ms，已经接近 150ms 预算；再加上 zako 自己的
Scheme 核心（command-loop、keymap、minibuffer、modes），冷启动会超过 150ms。
后续优化顺序：

1. 先测加载 zako core 后的真实启动时间。
2. 试 `Engine::new_base()` + 精简 prelude，看能否砍掉不需要的 stdlib。
3. 如果还不够，缓存编译后的 core Scheme（Steel 有 serializable program image 的
   基础设施），或把 core 拆成懒加载模块。
4. debug 构建的 1.35s 不适合 dogfood；开发时用 release，或给 `steel-core` 单独
   设 `opt-level`。

## 对设计的修改

- C-g 设计从“`Arc<AtomicBool>` + `with_interrupted`”改为
  “`ThreadStateController` + `Interrupt` 事件 + 长原生操作自检 flag”。
- `Editor` 明确要求 `Send`；原生闭包统一捕获 `Arc<Mutex<Editor>>`。
- `eval-last-sexp` 使用 `read` + `open-input-string`，并补一个 sexp 边界扫描器；
  错误显示以 `load` 的 source span 为主。
- 启动预算从“<150ms”调整为“Engine <150ms，整体先接受 <250ms，再优化”。
- `STEEL_HOME` 作为启动早期配置，必须在任何线程创建前设置。

## 尚未验证

> 其中「zako core 全部加载后的启动时间」和「`load` 与 `provide`/`require` 的模块缓存」
> 后续已在 [`language.md`](language.md) 4.4 / 4.6 验证。

- `Engine::new_base()` + 自定义 prelude 的启动成本和可用性。
- 长原生函数中 `ThreadStateController` 的实际行为（预期要自己检查 flag）。
- TUI 宽字符、IME、终端恢复（第二个 spike，见 [`tui-spike.md`](tui-spike.md)）。
