# zako v0.1 实现记录（原型）

对应设计：[`design.md`](design.md)。这里是“实际怎么落地的、和设计差在哪、怎么验”。
实现日期：2026-12-08。

行为取舍以 [`design.md`](design.md) 0.1 为准：借 Emacs 概念，不照搬其语义；
遇到不直觉的 Emacs 行为，按 zako 的使用场景调整并记录偏离，而不是以“兼容 Emacs”
为由保留。

## 1. 范围与状态

| 里程碑 | 状态 | 说明 |
|---|---|---|
| M0 双线程骨架 | 完成 | UI 主线程 + owner 线程 + 通道 + `FrameDisplay` + 正常退出/C-g/panic cleanup |
| M1 Buffer / 编辑 | 完成 | ropey、grapheme 编辑、undo、marker/overlay、UTF-8/16/GBK、CRLF/BOM |
| M2 Scheme 核心 | 完成 | command-loop、keymap alias、`*scratch*`、eval-last-sexp、load-file、`*messages*` |
| M3 窗口与模式 | 骨架+ | split/delete/other-window、minibuffer、mode-line、major/minor mode、buffer-local、hooks；scm-mode 缩进/配对/注释/sexp/求值完成 |
| M4 搜索/编辑体验 | 未做 | isearch、完整 kill ring、register 等留到下一轮 |
| M5 TUI polish | 部分 | paste/focus/resize 事件已接通；鼠标捕获暂不开启（保留终端选择）；颜色按终端默认；无 emoji 宽度策略 |

不做：GUI、soft wrap、tree-sitter/font-lock、LSP、包管理器、多 frame、indirect buffer。
按用户决定，**语法高亮本轮不做**，后续直接上 tree-sitter；scm-mode 的编辑语义
（缩进、配对、注释、sexp 导航、求值）已完成，细节见 [`scheme-mode.md`](scheme-mode.md)。

## 2. 线程与渲染

- 主线程 = UI：crossterm 事件循环 + `TerminalGuard` + `ratatui` 绘制。
- owner 线程 = Steel `Engine` + `Editor`：创建 engine、注册 native、加载 Scheme core、
  跑 `(command-loop)`。
- `Editor` 放在 `Arc<parking_lot::Mutex<Editor>>`；只有 owner 线程 lock。
- 快照走 `zako_render::RenderSlot`（`Mutex<Option<Arc<FrameDisplay>>> + Condvar`），
  latest-wins；owner 的 `publish` 永不阻塞。
- 输入走 crossbeam unbounded channel；`%next-event` 是唯一阻塞点。
- 终端清理：`TerminalGuard` + panic hook，严格按 design 5.2：
  `disable_raw_mode` → `LeaveAlternateScreen`（单独）→ `Show` → 分别关 mouse/paste/focus
  → `PopKeyboardEnhancementFlags` → 现代 ANSI 补 raw 序列 → 仅 WT `MoveTo`。
- `F10` / `Ctrl-Q` 是 UI 层兜底退出：设置共享 quit、`ThreadStateController::interrupt()`、
  发 `InputEvent::Quit`，owner 卡住时 2 秒后 UI 也会拆终端。
- `C-g`：UI 在 owner 空闲（不在 `%next-event`）时调用 `interrupt()`；否则只发 `C-g` 键事件。
  owner 顶层捕获 `Interrupted by user` 后 `resume()` 并重进命令循环。

## 3. Crate 映射

| crate | 内容 |
|---|---|
| `zako-core` | `buffer.rs` `grapheme.rs` `undo.rs` `marker.rs` `overlay.rs` `encoding.rs` `editor.rs` `window.rs` `frame.rs` `key.rs` `event.rs` |
| `zako-render` | `FrameDisplay` / `LineDisplay` / `TextLine`、`FaceTable`、`build_frame`、`RenderSlot` |
| `zako-tui` | `terminal.rs`（cleanup 契约）、`input.rs`（crossterm → canonical key）、`paint.rs` |
| `zako-lisp` | `engine.rs`（core 装载）、`native/*`（~70 个 primitive）、`runtime.rs`、`owner.rs` |
| `zako-platform` | `STEEL_HOME`/配置目录、剪贴板 |
| `zako` | CLI：TUI、`--batch`、`--keys`、`--dump-frame/buffer`、`--core` |

Rust 侧不存 `SteelVal`；native 只做数据操作。`Editor` 里没有 Scheme 值。
所有 Scheme 执行都在 owner 线程的命令循环/嵌套 minibuffer 循环里，没有 Rust→Scheme 回调。

## 4. Buffer / 编辑

- 内部 UTF-8 + `\n`；`ropey` char index。
- 光标移动、`C-d`、`Backspace`、选区端点都按 grapheme cluster；组合字符/ZWJ 不拆。
- Undo 是逆操作日志；命令循环在命令前插 boundary，连续 self-insert 合并成一组。
- marker/overlay 保留插入/删除调整逻辑；本轮没有 overlay 的 Scheme API（高亮后做）。
- 文件读：BOM 检测 → UTF-8 校验 → chardetng 兜底；写回原编码/EOL/BOM。
  UTF-16 的编码是手写的（`encoding_rs` 只支持解码 UTF-16，不支持编码）。
- 保存后 `modified = #f`；`save-buffer` 对未关联文件的 buffer 走 `write-file` 提示。

## 5. Scheme 用户态

`lisp/core` 按依赖顺序加载：`util → vars → messages → hooks → keymap → buffer →
window → undo → files → modes → minibuffer → commands → scm → command-loop → init`。

- 命令表存 `(symbol doc)`，调用时 `(eval symbol)` 解析；`define-command` 宏
  （本轮 core 自己改用 `register-command!`，避免和 helper 重名递归）。
- keymap：可变 vector `#(keymap ALIST)`；global + buffer-local，key 是 canonical
  chord 串（`"C-x C-s"`）；prefix 查询 local/global 取并集。
- `kbd` 走 Rust `%kbd`（`zako_core::key::parse_kbd`），TUI 与 `kbd` 共用同一套
  canonical alias：`Tab→C-i`、`Enter→C-m`、`Esc→C-[`、`C-Space→C-@`。
- minibuffer：普通 Scheme 循环，内部调 `%next-event`/`%redisplay`；支持 C-g、Backspace、
  TAB 公共前缀补全、paste、resize。
- buffer-local：显式表 + `define-buffer-local` / `setq-local` / `with-buffer-locals`。
- hooks：symbol → 函数列表；命令后跑 `post-command-hook`。
- 错误：`with-handler` 包住命令/ eval；错误进 echo area，不再杀命令循环。
- 热重载：`M-x load-file` 重跑文件；C-x C-e 在 scratch 里定义命令后 M-x 立即可见。

## 6. 与 design 的差异（已确认或实现性取舍）

1. **LineDisplay 用“已展开 tab、已裁剪的显示串 + face runs”**，不是 `chars: Range`。
   原因：tab 展开/hscroll 需要列宽，owner 侧算最稳；UI 仍不持锁不碰 Editor。
2. **`FrameDisplay` 增加 cursor 字段**（绝对 cell 坐标）。design 没列，但 UI 需要。
3. **scheme-mode 高亮不做**（用户决定，后续 tree-sitter）；`FaceTable` 目前只有
   modeline/minibuffer/echo 等 chrome 样式，Rust 侧固定深色主题。
4. **Scheme core 默认 `include_str!` 内嵌**；`ZAKO_CORE_DIR` 或 `--core DIR` 改为从磁盘
   `load`，开发时不用重编译就能改 Scheme。用户 `init.scm` 仍从
   `%APPDATA%\zako\init.scm` 加载。
5. **单 frame；point 按 buffer 而不是按 window**。split 后两个窗口共享 point，
   这是原型范围（Emacs 是 per-window point）。
6. **kill ring 只有一条**（`*kill-ring*` 字符串），不是 ring；M4 再做。
7. **补全只做公共前缀**，没有 `*Completions*` buffer。
8. **face 主题硬编码**，没有 `faces.scm` / `%set-face!`；等 font-lock 一起做。
9. **STEEL_HOME 回退**：优先 `%LOCALAPPDATA%\zako\steel`，沙箱不可写时退到
   `target/steel-home`；`ZAKO_STEEL_HOME` 可覆盖。

## 7. 实测

- 全工作区 `cargo test --workspace --offline`：56 个 Rust 测试 + Scheme core-test 全过。
- release（内嵌 core，含进程启动）：热缓存约 200–205 ms，冷启动一次约 750 ms；
  debug 约 228 ms（`steel-core` 在 dev 下 `opt-level = 2`）。
- 按键回放覆盖：CJK 输入、grapheme 删除、undo、M-x、minibuffer C-g、分屏、
  CRLF/GBK/UTF-16LE 往返、C-x C-s/C-x C-c。
- CRLF 往返：`one\r\ntwo\r\n` + 追加 → 仍全 CRLF；GBK/UTF-16LE+BOM 保持原编码。

## 8. 已知问题 / 下一轮

1. **终端交互项需要真人验收**：alternate screen 恢复、panic、IME、paste、鼠标、缩放。
   建议按 `docs/tui-spike.md` 的清单在 WT/WezTerm/Alacritty 各跑一遍。
2. **C-g 与 `%next-event` 的竞争**：UI 判断“owner 空闲”与 native 真正进入等待之间有
   微秒级窗口；极小概率 C-g 键事件被 VM safepoint 吞掉。下一轮可以加 pending-key
   槽位或把 busy 标记前移。
3. **emoji ZWJ 宽度**：仍按 `unicode-width`（2 列）；WezTerm 实际约 8 列，和设计一致
   接受视觉偏差。
4. **`--dump-frame` 的宽字符会多出空格**：cell dump 把宽字符的续列也拼进去了；
   真实 TUI 渲染正常。后续可让 dump 跳过续列。
5. **删除操作的 undo 不合并**：连续 Backspace 是一组一个 boundary；M4 再优化。
6. **没有 isearch / 真正的 kill ring / register / 矩形操作**（M4）。
7. **`C-x C-c` 只保存有文件的 buffer**；未命名 buffer 会被直接放弃，后续应逐 buffer 询问。
8. **owner panic 时**：`QuitOnDrop` 会通知 UI 退终端；但如果 panic 发生在 native 持锁
   期间，`parking_lot::Mutex` 不会 poison，后续无人再访问，安全。
9. **Steel 跨编译单元重定义**：`load` 新单元不会更新旧单元已编译的调用点。命令表
   存 symbol + 调用时 `eval` 让命令级重定义生效；改 helper/macro 需重启进程。
   详见 [`scheme-mode.md`](scheme-mode.md) 第 1 节。

## 9. 验证命令

```powershell
cargo test --workspace --offline
target\debug\zako.exe --batch lisp\tests\core-test.scm
target\debug\zako.exe --batch lisp\tests\scm-test.scm
target\debug\zako.exe --keys lisp\tests\keys\scm-indent.zkeys --dump-buffer lisp\tests\scm\indent-input.scm
target\debug\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-buffer
target\debug\zako.exe --keys lisp\tests\keys\split.zkeys --dump-frame
.\scripts\smoke.ps1
```

手工验收（TUI）：

1. `target\release\zako.exe`，输入中文/emoji，确认光标不拆 cluster。
2. `C-x C-f` 打开 UTF-8/GBK/CRLF 文件，编辑后 `C-x C-s`，检查字节。
3. `C-x 2`/`C-x 3`/`C-x o`/`C-x 0`，确认 modeline 和 cursor 正确。
4. `M-x` 输入命令前缀按 TAB，确认补全；`C-g` 取消。
5. `C-x C-e` 在 scratch 里 `(define (hello) (message "hi"))`，再 `M-x hello`。
6. `F10`、`C-x C-c`、panic（暂时没有 F12，可用 Ctrl-C 之外的异常）后 shell 完好。
