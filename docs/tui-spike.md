# TUI Spike（2026-12-08）

目标：只测编辑器真正依赖的终端行为，不重复验证 ratatui 的布局/控件。
代码：`crates/zako-spike/src/bin/tui_spike.rs`。最终设计见 [`design.md`](design.md)。

## 运行

```bash
# 编译
cargo build --offline --release --bin tui_spike

# 交互测试（在每个终端里分别跑）
target\release\tui_spike.exe

# 无终端 dump：验证 cell 宽度和布局
target\release\tui_spike.exe --dump

# 恢复测试：进入 alternate screen 后 panic，shell 必须完好
target\release\tui_spike.exe --panic
```

建议在 WT、Alacritty、WezTerm、noctty 各跑一遍。记录终端版本和字体。

## 最终结果（2026-12-08）

状态：cleanup 修复已由用户在目标终端验证通过。alternate screen 正常恢复，
panic 文本颜色/位置正常，不再残留 app 画面。结论如下。

### 根因

旧 build 把 `PopKeyboardEnhancementFlags` 和 `LeaveAlternateScreen` 放在同一个
`execute!` batch：

```rust
execute!(
    out,
    DisableMouseCapture,
    DisableBracketedPaste,
    DisableFocusChange,
    PopKeyboardEnhancementFlags, // Windows 返回 Unsupported
    LeaveAlternateScreen,        // 不会执行
    Show
);
```

Windows 上 Pop 返回 `Unsupported`，batch 提前返回，leave 被跳过。
WT 的 ConPTY 在进程退出时似乎会自动恢复 alternate screen，掩盖了问题；
WezTerm/Alacritty 没有这个兜底，所以残留。旧 build 也没有 reset SGR，
panic 文本继承了 footer 的 `DarkGray`，所以看起来是暗的。

### 最终 cleanup 契约

`zako-tui` 的 terminal guard 必须按这个顺序，且每类操作单独执行：

1. `disable_raw_mode()`，best-effort；
2. `LeaveAlternateScreen`，**单独、优先**；
3. `Show` cursor；
4. 分别关闭 mouse capture / bracketed paste / focus change；
5. `PopKeyboardEnhancementFlags`，best-effort，放在 leave 之后；
6. 现代 ANSI 终端再补 raw `\x1b[0m\x1b[?1049l\x1b[?25h`，以及关闭
   mouse/paste/focus 的 raw 序列；
7. **仅 WT** 使用 WinAPI 查询到的 cursor row 做 `MoveTo`；WezTerm/Alacritty
   依赖 `?1049l` 自带的 cursor 恢复，不做 `MoveTo`；
8. 正常退出、IO 错误、panic 都走同一个 cleanup（guard + panic hook）。

不要用 DECSC/DECRC 作为跨终端恢复手段；WT 用显式 `MoveTo` 更可控，其他终端
用 1049 的语义恢复。

### 终端差异

- **WT**：cleanup 正常；truecolor；无 kitty；`Ctrl-I`/`Ctrl-M`/`Ctrl-[` 需要 alias。
- **WezTerm**：cleanup 正常；IME commit 到达 app（`Char('我') Press`，`TYPE` 显示
  `我`），preedit 由 WezTerm 自己渲染、不内联；`ZWJ` family 实际渲染约 8 列，
  与 `unicode-width` 的 2 列不一致；无 kitty。
- **Alacritty**：cleanup 正常；默认无法区分 `Ctrl-I`/`Tab`、`Ctrl-M`/`Enter`、
  `Ctrl-[`/`Esc`；无 kitty；IME 能力以该终端为准。
- **noctty**：cleanup 已纳入同一套契约；其余项以实际终端行为为准。

## 已确认的 headless 结果

`--dump` 在当前环境（100×36 TestBackend）得到：

| 样本 | unicode-width | 说明 |
|---|---:|---|
| CJK `你好世界` | 8 | 每个 CJK 2 列 |
| ZWJ `👨‍👩‍👧‍👦` | 2 | unicode-width 0.2.3 把整个 grapheme 当 2 列 |
| Flag `🇨🇳` | 2 | 两个 regional indicator 合成一个 grapheme |
| Combining `e\u{301}` | 1 | 组合字符不额外占列 |
| Ambiguous `· ·` | 3 | `·` 按 1 列；CJK 终端可能显示 2 列 |
| Fullwidth `ＡＢ` | 4 | 每个 2 列 |
| Tab `a\tb` | 9 | tab stop 8 |
| Emoji `🙂 😀` | 5 | 2 + 1 + 2 |
| Kana `こんにちは` | 10 | 每个 2 列 |

ratatui 0.30.2 的 `Buffer::set_stringn` 会把宽字符放在一列，重置后续列；
`BufferDiff` 按 cell width 跳过 trailing column。单元测试
`ratatui_wide_cell` 验证了 `"你"` 占第一列、第二列是 reset cell。
所以“宽字符占两列、diff 不重复写”这条链路是通的；剩下的是终端实际渲染差异。

## 交互测试清单

### 1. 宽度对齐

看每行样本末尾的黄色 `|`：

- CJK、Kana、Fullwidth 的 `|` 应该紧贴最后一个字的右侧。
- ZWJ family、flag、emoji 的 `|` 是否和终端实际渲染宽度一致？
  - 如果 `|` 落在字形中间或离得很远，说明 `unicode-width` 和该终端的宽度策略不一致。
- Ambiguous `·`：`|` 是按 1 列算的；如果终端按 2 列渲染，会看到偏差。
- 顶部有一行 `0123456789...` 的 ruler，方便数格子。

**要记录**：哪个样本偏了、偏了几列、终端字体是什么（等宽/连字/CJK 字体）。

### 2. Cursor 与 IME

- 在 `TYPE (IME):` 行用中文输入法输入：`你好世界`、`中文`。
- 看终端 cursor 是否在最后一个字之后（不是字中间）。
- 看输入法候选框是否贴着 cursor，而不是跑到行首/屏幕角落。
- 输入 emoji（Win+句号 / IME emoji 面板）和组合字符（如果输入法支持）。
- 测试 Backspace 删除一个 CJK/emoji；当前实现按 `char` pop，emoji ZWJ 会被拆开，这是 v1 的已知限制。

**要记录**：WT / WezTerm / Alacritty / noctty 的候选框位置、preedit 显示、commit 后的 cursor。

### 3. 按键歧义

依次按，观察 `KEYS:` 区域最后一条：

- `Ctrl-I` vs `Tab`
- `Ctrl-M` vs `Enter`
- `Ctrl-[` vs `Esc`
- `Alt-x`
- `Ctrl-Alt-x`
- `Shift-Left` / `Shift-Right`
- `Ctrl-Backspace`
- `Ctrl-Space`
- `F1`（清空 log）
- `F2`（切换 kitty keyboard enhancement）
- `F12`（panic + 恢复）

**重点**：F2 打开 kitty 协议后再按一遍 `Ctrl-I` / `Ctrl-M` / `Ctrl-[`。
支持的终端会把它们区分成 `Char('i')+CONTROL`、`Char('m')+CONTROL`、
`Char('[')+CONTROL`；不支持的终端会继续报 `Tab` / `Enter` / `Esc`。
这会决定 v1 的 keymap 要不要为这些组合做别名，以及 GUI 前是否值得依赖 kitty 协议。

**Windows 上的结论**：crossterm 的 kitty 支持在 legacy Windows API 上恒为 false，
所以不能依赖它。TUI keymap 需要把终端歧义键做 canonical alias：

```
Tab      -> C-i
Enter    -> C-m
Esc      -> C-[
C-Space  -> C-@      （终端可能送 NUL/空格，按终端实测调整）
```

`Ctrl-Backspace`、`Shift-Left` 这类组合也按“终端实际送什么”建别名，不要假设所有终端都能区分。

### 4. 颜色

看 `COLORS:` 行：

- `RGB` 三个块：真彩色是否能显示渐变/sRGB 颜色，还是被量化。
- `256` 三个块：Indexed 196/46/21 是否正确。
- `16` 三个块：基础红绿蓝。
- 顶部 `color=` 是环境变量启发式：`COLORTERM` / `TERM` / `TERM_PROGRAM` / `WT_SESSION`。
  - 如果 `NO_COLOR` 被设置，会显示 `none (NO_COLOR)`；测试时可临时 unset 看真实能力。
  - `TERM=dumb` 也可能导致显示 `16`，即使终端实际支持 truecolor。

**要记录**：每个终端的 `COLORTERM`、`TERM`、`TERM_PROGRAM`，以及三个色块的实际效果。

### 5. Paste / Mouse / Focus / Resize

- 复制多行文本（含中文）粘贴：`paste:` 应显示字符数和 `⏎`，且不应触发按键命令。
- 鼠标左键点击、拖动、滚轮：`mouse:` 显示 kind/坐标/modifiers。
- 切换窗口再切回来：`focus: in/out` 变化。
- 拖动改变终端大小：顶部 `size=` 更新，画面不应残影/错位。
- 按 `Ctrl-R` 或 `F1` 清空日志。

### 6. 恢复

- 正常 `Ctrl-Q` / `F10` 退出：回到 shell，cursor 可见，无 raw mode 残留。
- `--panic`：panic 后回到 shell，cursor 可见，输入正常。
- 在 WT 里关掉标签页/Alt+F4 也要能恢复（panic hook 不一定覆盖，记录）。
- 回归检查：非 TTY 下跑 `--panic`，stdout 里应该能看到 `?1049l`（leave alt）和
  `?25h`（show cursor）。如果只有 `?2004l`/`?1004l`，说明 leave 又被 batch 里的
  best-effort 命令跳过了。

## TUI v1 的结论（基于本轮实测）

1. **不要依赖 kitty**。Windows 上 crossterm 直接不支持；Alacritty 默认也不区分。
   keymap lookup 当时先做 canonical alias，`Tab`/`Enter`/`Esc` 与 `C-i`/`C-m`/`C-[`
   视为同一键；该别名已在 M6 取消，见文末注记。
2. **IME 是终端职责**。TUI 不能控制 preedit；WT 目前最稳。WezTerm 的 preedit 由 WezTerm
   自己渲染，app 只拿 commit；截图已确认 commit 到达（`Char('我') Press`，`TYPE` 行显示
   `我`），所以 WezTerm 的 TUI 中文输入可用，只是 preedit 不内联。GUI 才能完全控制 preedit。
3. **panic/exit 必须保证 `LeaveAlternateScreen` 执行**。不能把它和
   `PopKeyboardEnhancementFlags` 这类 Windows 上会返回 `Unsupported` 的命令放进同一个
   `execute!` batch；否则 batch 提前返回，leave 被跳过。旧 build 除 WT 这种 ConPTY
   自动兜底的终端外都会残留 app 画面。`cleanup_terminal` 应 leave 优先、每个 best-effort
   命令单独执行，并在现代 ANSI 终端上再补 raw `?1049l`/`?25h` 和 `SGR 0`（否则 panic
   文本会继承 footer 的 `DarkGray`）。
4. **panic/exit 的 cursor 恢复要分终端**。WT 用 WinAPI 查询 cursor row 再 `MoveTo`；
   WezTerm/Alacritty 不做 `MoveTo`，依赖 `?1049l` 自带的 cursor 恢复，因为它们的 WinAPI
   cursor row 可能是 buffer 坐标，直接 MoveTo 会把 panic 文本送到很远的位置。Unix 同样
   依赖 DECSET 1049。
5. **宽字符策略先按 `unicode-width`**。ZWJ/flag 在终端间可能有差异；WezTerm 截图里 ZWJ
   family 实际渲染约 8 列，而 unicode-width 报 2，marker 被盖住。v1 接受，后续再加
   `ambiguous-width`/emoji 策略。
6. **buffer 编辑要 grapheme-aware**。spike 的 `Backspace` 按 char 删除已经暴露了问题；
   v1 的 `delete-char` / 移动/选区都应以 grapheme cluster 为最小单位，至少不能让 cursor
   停在 cluster 中间。
7. **cleanup 归 UI 线程**。owner 线程永远不碰 terminal；`zako-tui` 用 RAII guard +
   panic hook，正常退出、IO 错误、panic 都走同一个 cleanup。用户直接关闭终端窗口/进程
   被杀不在保证范围。

## 已验证结果

| 项 | 结果 |
|---|---|
| alternate screen / cleanup | 通过：WT、WezTerm、Alacritty 均能恢复；noctty 按同一契约 |
| WT panic 空白 | 通过：leave + WT-only cursor 恢复后不再出现 |
| WezTerm IME commit | 通过：`Char('我') Press`，`TYPE` 行显示 `我` |
| WezTerm preedit | 终端自己渲染，不内联；TUI 只拿 commit |
| CJK / combining / fullwidth 对齐 | 通过：headless 宽度表 + WezTerm 截图 |
| ZWJ family | WezTerm 实际约 8 列，`unicode-width` 报 2；v1 接受视觉偏差 |
| Alacritty 歧义键 | 无法区分；当时用 canonical alias，M6 已取消 |
| kitty（Windows） | 不支持；F2 只显示 note，不退出 |
| truecolor | WezTerm 正常；其余终端按实际渲染 |
| paste / mouse / focus / resize | spike 事件已接通；逐终端细项未全部记录 |
| Backspace / grapheme | spike 按 char 删除会拆 cluster；已列入 M1 修复 |

## 已知限制/待决策

1. **Emoji ZWJ 宽度**：`unicode-width` 报 2；WezTerm 实际渲染约 8 列。v1 决定按
   `unicode-width` 布局，接受 emoji sequence 的视觉偏差；后续加 `emoji-width` 配置。
2. **Ambiguous width**：`·` 等字符在 CJK 终端可能 2 列。以后要加 `ambiguous-width` 配置，
   和终端保持一致；v1 先按 `unicode-width` 默认。
3. **IME 预编辑**：终端自己画 preedit，应用只收到 commit。cursor 位置正确，候选框才会跟着走；
   如果某个终端候选框不跟随，考虑在 GUI 前不把它当阻塞项。WezTerm 的
   `ime_preedit_rendering` 默认 `Builtin`，preedit 不进入终端 app 的输入流。
4. **Kitty 协议**：Windows 上 crossterm 直接 `Unsupported`，所以 Windows TUI 不依赖；
   Unix 上可用 `supports_keyboard_enhancement()` 做 feature-detect，F2 只做 best-effort。
5. **Backspace 按 char 删除**：会拆开 ZWJ emoji/组合字符；M1 的 buffer 编辑 API 改为
   grapheme cluster。
6. **颜色检测是启发式**：最终应支持 `--color=truecolor|256|16` 覆盖，并读取终端能力
   （Windows Terminal 可用 OSC 查询，但跨终端复杂）。

> 注：上表的 `Enter→C-m` / `Tab→C-i` / `Esc→C-[` 别名已在 M6 取消，命名键保留自己的
> 拼写，理由见 [`design.md`](design.md) 5.3。本文其余部分是当时的实测记录，未改动。
