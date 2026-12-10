# 手工验收清单（2026-12-08）

zako 0.1 原型的真人验收表。自动化（`cargo xtask ci`）覆盖 Rust 单测、Scheme 命令级
断言、整屏快照和 fake LSP；按键不再回放，keymap 绑定用 `lookup-key-exact` 断言。
剩下**只能在真终端里由人确认**的行为都列在这里。

> 本表的 `实测`/`结论` 是 2026-12-08 记录的。2026-12-09 的 P0–P4 重构改动了渲染、
> 输入与客户端路径，未回填的条目应重新跑一遍再采信。

终端能力本身的差异（kitty 协议、ambiguous width、alternate screen 恢复契约）在
[`tui-spike.md`](tui-spike.md) 有实测记录，本文不重复；这里只验**编辑器**的表现。
实现细节见 [`impl.md`](impl.md)、[`language.md`](language.md)、[`scheme-mode.md`](scheme-mode.md)。

## 怎么用

1. 先跑一遍自动化，确认基线干净：
   
   ```powershell
   cargo xtask ci --offline
   cargo xtask build --release --offline
   ```

2. 按组做，**A 组先做**——终端恢复有问题的话，后面每组都会污染你的 shell。

3. 每条填 `实测` 和 `结论`：
   
   - ✅ 与期望一致
   - ⚠️ 有偏差但可接受（写清现象）
   - ❌ 阻塞（写清现象 + 复现步骤）

4. 期望里写明「当前实现如此」的项是**已知限制，不是 bug**；但仍要判断是否可接受。
   拿不准就记 ⚠️ 并在 M 组汇总。

5. 同一项在不同终端上可以不同结论。建议至少跑 WT 和 WezTerm，Alacritty 可选；
   可以复制本文件为 `acceptance-wt.md` / `acceptance-wezterm.md` 分别填。

截图保存在本地 `docs/assets/`（已加入 `.gitignore`，随清单一起看但不入库）。
自动化能覆盖到哪、为什么这样切，见 [`testing.md`](testing.md)。已被
`lisp/tests/collab/*.scm` 覆盖的项不需要在这里重复验，改完跑 `cargo xtask test` 即可。

## 0. 环境

| 项                            | 值                           |
| ---------------------------- | --------------------------- |
| 日期                           | 2026.12.8                   |
| OS / 版本                      | Windows 11 25H2, 26200.9711 |
| 终端 / 版本                      | Wezterm nightly             |
| 终端字体                         | JetBrainsMonoNL Nerd Font   |
| `zako --version` 输出          | 0.1.0                       |
| `lisp/core` 来源               | 仓库内 / 与 exe 同目录（L 组）        |
| 是否装了 `steel-language-server` | 是（K 组）                      |

## A. 启动 / 退出 / 终端恢复

- [x] **A1 首帧内容**
  
  - 操作：在目标终端运行 `target\release\zako.exe`。
  - 期望：约 0.2 s（缓存热）/ 0.8 s（冷）内出现空白 `*scratch*`；mode-line 为
    ` *scratch*  Scheme  L1:1  -`；底部提示行
    `zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands`；无闪烁、无残影。
  - 实测：![](assets/2026-12-08-18-59-57-image.png)
  - 结论：时间对人类不可感知，体感是瞬间

- [x] **A2 正常退出 `C-x C-c`**
  
  - 操作：`*scratch*` 里输入几个字，按 `C-x C-c`。
  - 期望：回到 shell，cursor 在提示符处且可见，无 app 画面残留，能正常输入 `echo ok`。
    已知限制：未关联文件的 buffer 被直接放弃、不提示（`impl.md` 第 8 节第 7 条）——
    确认这就是实际行为。
  - 实测：![](assets/2026-12-08-19-00-45-image.png)![](assets/2026-12-08-19-01-04-image.png)
  - 结论：通过，但是退出时是有prompt提示的

- [x] **A3 兜底退出**
  
  - 操作：重开，按 `F10`；再重开，按 `Ctrl-Q`。
  - 期望：两条都直接退出并恢复终端，不保存、不提示（UI 层兜底，owner 卡住时 2 s 内也拆终端）。
  - 实测：![](assets/2026-12-08-19-01-56-image.png)
  - 结论：通过

- [x] **A4 panic 恢复（`--panic`）**
  
  - 操作：`target\release\zako.exe --panic`。
  - 期望：进入 alternate screen、画完首帧后 panic；回到 shell 时 app 画面已清除、
    cursor 可见、panic 文本是正常亮度（不是暗灰）、shell 可继续输入。
  - 实测：![](assets/2026-12-08-19-03-02-image.png)
  - 结论：通过，但是否进入alternate screen无法由人类观测到，panic发生很快

- [ ] **A5 `--panic` 的边界**
  
  - 操作：`target\release\zako.exe --panic > out.txt`；再试
    `target\release\zako.exe --panic --batch lisp\tests\core-test.scm`。
  - 期望：前者报 `not a terminal; use --cli or --batch`；
    后者报 `--panic only applies to the TUI`。都不进入 raw mode。
  - 实测：![](assets/2026-12-08-19-04-16-image.png)
  - 结论：存疑，前者期望行为不一致

- [ ] **A6 直接关闭终端窗口**
  
  - 操作：运行中直接关标签页 / Alt+F4。
  - 期望：不在保证范围（进程被杀不恢复，见 `design.md` 5.2）；仅记录 shell 是否残留异常状态。
  - 实测：
  - 结论：无法测试，杀掉窗口会一并杀掉shell，操作系统一定会清理

- [x] **A7 崩溃后再启动**
  
  - 操作：`--panic` 之后立刻再启动一次。
  - 期望：正常启动，无残留状态 / 锁文件 / 编码错误。
  - 实测：![](assets/2026-12-08-19-05-56-image.png)![](assets/2026-12-08-19-06-08-image.png)
  - 结论：通过

## B. 中文、宽字符与 grapheme

- [x] **B1 CJK 输入**
  
  - 操作：scratch 里用输入法输入 `你好世界`。
  - 期望：逐字出现，cursor 紧跟最后一字右侧（不落在字中间），无半字残影。
  - 实测：![](assets/2026-12-08-19-06-52-image.png)
  - 结论：通过

- [ ] **B2 emoji 与 ZWJ**
  
  - 操作：输入 `🙂`，再输入 ZWJ family `👨‍👩‍👧‍👦`（输入法支持的话）。
  - 期望：按 `unicode-width` 布局（ZWJ family 记 2 列）；WezTerm 实际约 8 列，
    后续字符会偏移——已接受的偏差（`impl.md` 第 8 节第 3 条）。记录偏移列数。
  - 实测：
  - 结论：无法测试，无法输入

- [ ] **B3 组合字符**
  
  - 操作：输入 `e` + `U+0301`（即 `e◌́`，可用输入法或粘贴）。
  - 期望：显示为单字符 `é`；cursor 移动/删除都当一个 grapheme。
  - 实测：![](assets/2026-12-08-19-09-17-image.png)
  - 结论：分别复制了上述的组合字符和单字符，组合字符会当成两个grapheme。但组合字符末尾键入backspace就能变成期望的单字符。但在这种情况下，后续backspace会有残留字符

- [x] **B4 删除不拆 cluster**
  
  - 操作：光标放在 `👨‍👩‍👧‍👦` 或 `é` 后面，连按 Backspace。
  - 期望：一次删一整个 grapheme；不会删出「半个」emoji 或孤立组合符。
  - 实测：![](assets/2026-12-08-19-10-09-image.png)
  - 结论：通过，特殊情况见上

- [x] **B5 移动单位**
  
  - 操作：CJK 行上按 `C-f`/`C-b`，再按 `M-f`/`M-b`。
  - 期望：`C-f/b` 一 grapheme 一步；`M-f/b` 一个词一步；cursor 不落在 cluster 中间。
  - 实测：![](assets/2026-12-08-19-12-46-image.png)
  - 结论：符合预期

- [ ] **B6 长行横向滚动**
  
  - 操作：输入 200+ 显示列的一行中文，把光标移到行尾。
  - 期望：不做 soft wrap（`impl.md` 明确不做），视图横向滚动（hscroll），
    行首缩进/对齐不错位。
  - 实测：![](assets/2026-12-08-19-15-09-image.png)![](assets/2026-12-08-19-15-41-image.png)
  - 结论：从超长行M-f到下一行时，左侧显示不全

- [x] **B7 ambiguous width**
  
  - 操作：输入 `·`（U+00B7）。
  - 期望：按 1 列渲染；若终端按 2 列显示，后续对齐会偏移——记录偏差（已知限制）。
  - 实测：![](assets/2026-12-08-19-17-39-image.png)
  - 结论：

## C. IME / paste / 鼠标 / focus / resize

- [x] **C1 IME 候选框位置**
  
  - 操作：在代码行里用输入法打 `nihao`，先不确认。
  - 期望：候选框贴着 cursor（preedit 是终端职责）；WT 最稳，WezTerm 的 preedit
    由终端自绘、不内联但位置跟随 cursor。
  - 实测：![](assets/2026-12-08-19-18-14-image.png)
  - 结论：通过

- [ ] **C2 IME commit**
  
  - 操作：选中 `你好` 上屏。
  - 期望：字符进入 buffer，mode-line 的 `L:C` 列号按显示列前进。
  - 实测：![](assets/2026-12-08-19-18-35-image.png)
  - 结论：通过

- [ ] **C3 粘贴多行中文**
  
  - 操作：复制 3 行含中文的文本，用终端粘贴（右键 / `Ctrl+Shift+V`；
    **注意 `C-v` 是翻页**，不是粘贴）。
  - 期望：整段一次性插入；不触发按键命令（不是逐字符回放）；不卡死、不花屏。
    记录：粘贴后按 `C-x u` 能撤销多少（整段还是分段）。
  - 实测：![](assets/2026-12-08-19-19-12-image.png)![](assets/2026-12-08-19-19-23-image.png)
  - 结论：整段撤销，但复制文本含有换行，粘贴丢失

- [x] **C4 鼠标**
  
  - 操作：左键点击文本、拖动、滚轮。
  - 期望：**当前不开启鼠标捕获**（`impl.md` M5：保留终端原生选择）；所以点击不会移动
    point、拖动是终端选区、滚轮滚终端历史。确认没有半开状态（不乱码、不跳行）。
  - 实测：![](assets/2026-12-08-19-20-30-image.png)![](assets/2026-12-08-19-20-45-image.png)
  - 结论：滚乱的上下会报Undefined，点击确实不会移动

- [x] **C5 focus 切换**
  
  - 操作：切到别的窗口再切回来，输入几个键。
  - 期望：不丢键、不重复键，画面不重绘错乱。
  - 实测：![](assets/2026-12-08-19-21-51-image.png)
  - 结论：符合预期

- [x] **C6 resize**
  
  - 操作：拖动改变窗口大小（宽、高各试），再 `C-x 2` 分屏后继续 resize。
  - 期望：立即重排；mode-line 贴底、echo 行在底部、cursor 位置正确、无残影。
  - 实测：![](assets/2026-12-08-19-22-09-image.png)![](assets/2026-12-08-19-22-36-image.png)![](assets/2026-12-08-19-23-04-image.png)
  - 结论：通过

- [ ] **C7 `C-g` 取消**
  
  - 操作：`M-x` 后按 `C-g`；再在 `C-x C-f` 提示里输一半按 `C-g`。
  - 期望：回到原 buffer，echo 显示 `Quit`，无残留前缀状态。
  - 实测：![](assets/2026-12-08-19-23-31-image.png)
  - 结论：有额外的显示信息，存疑

- [ ] **C8 `C-g` 中断长命令**
  
  - 操作：`M-x lsp-start`（未启动 server 时）或 `C-c C-h` hover 期间按 `C-g`。
  - 期望：尽量中断；已知 LSP 请求是同步等待（最长 3 s），期间 `C-g` 不生效
    （`impl.md` 第 8 节第 13 条）——记录实际等待时长与手感。
  - 实测：![](assets/2026-12-08-19-24-46-image.png)
  - 结论：无法测试

## D. 基础编辑

- [ ] **D1 自插入 / 换行 / Tab**
  
  - 操作：输入字母、数字、标点；Enter；Tab。
  - 期望：正确插入；Enter 在 scm-mode 代码上下文按 electric-indent 缩进，
    字符串/注释里不缩进；Tab 触发 `indent-for-tab-command`。Enter 细节见 I3。
  - 实测：scm下tab不会键入任何内容，除非自动换行缩进后按了backspace，之后可以tab，但是并不能调整的对齐的位置。fundamental tab会缩进![](assets/2026-12-08-19-26-30-image.png)![](assets/2026-12-08-19-50-50-image.png)
  - 结论：

- [x] **D2 undo / redo**
  
  - 操作：输入一行字，按 `C-x u`；再 `M-x redo`。
  - 期望：一次 undo 撤销连续自插入（合并成一组）；redo 恢复；`C-/`、`C-_` **未绑定**
    （README 说明）。已知：连续 Backspace 每次一个 boundary（`impl.md` 第 8 节第 5 条）——
    确认手感。
  - 实测：符合预期
  - 结论：通过

- [ ] **D3 kill / yank 与 region 显示**
  
  - 操作：`C-k` 行尾；在词上按 `M-d`、在词尾按 `M-Backspace`；移动后按 `C-M-w`
    再 kill；`Ctrl+Space`（送 `C-@`）设 mark，移动后 `C-w` kill、`M-w` copy、`C-y`
    yank，再按 `M-y` 循环。
  - 期望：kill 内容进共享 kill ring；任意相邻 kill 命令都合并（连续 `C-k`、连续
    `M-d`、`C-k` 后接 `M-d`、`M-Backspace` 反向接上）；`C-M-w` 能让下一条 kill 越过
    中间的非 kill 命令强制接上；`M-w` 在前一条是 kill 时会接上，但自身不延续链；
    `C-w` 反向选择或 `M-Backspace` 时前插；`C-y` 取最新，`M-y` 依次取更旧并回绕；
    `C-y M-y C-/` 一次撤掉整段。
    **region 目前没有高亮**（渲染层未接 mark）。若没有高亮无法确认选区，记 ⚠️。
  - 实测：
  - 结论：难以完成测试，但设mark的两个快捷键都不会有Mark Set，手动调用set-mark-command会有

- [ ] **D4 mark 语义**
  
  - 操作：`C-@` 后向后/向前移动再 `C-w`，重复几次。
  - 期望：region = mark..point，方向无关；kill 后 mark 失效（不会误伤下一次操作）。
  - 实测：
  - 结论：无法完成测试，同上

- [ ] **D5 翻页与首尾**
  
  - 操作：打开长文件，`C-v`/`M-v`/`M-<`/`M->`。
  - 期望：翻一屏、到文件首/尾，point 跟随可视区，mode-line 行列同步。
  - 实测：C-v, M-v的行为比较怪，首先他会往上，下移动一行，然后翻页，但翻页的时候两个页面没有任何重复的内容（emacs里是会留末尾的几行），如果连续C-v或M-v，第一次移动一行，后续正常，但只要没有连续，例如中间按了一次M-v在按C-v，又是先移动一行。光标总是在可视区域最后一行，保留相对的列位置
  - 结论：不通过

- [x] **D6 recenter**
  
  - 操作：`M-x recenter`。
  - 期望：point 回到屏幕中部（顶部/底部边界时行为合理）。
  - 实测：顶部recenter无变化，中间recenter会把当前光标行放在可视区域中间，末尾recenter会把最后一行放中间，下部空白。![](assets/2026-12-08-20-00-38-image.png)
  - 结论：通过

- [x] **D7 大文件输入手感**
  
  - 操作：用 J4 的命令生成 ~1 MB `.scm`，打开并连续输入。
  - 期望：超过 500k 字符自动关高亮；输入跟手，无每键几十毫秒迟滞；滚动正常。
  - 实测：均符合预期，没有观测到性能问题，额外采用了一份3M的中文文档，通用正常![](assets/2026-12-08-20-05-12-image.png)
  - 结论：通过

## E. 文件与编码

- [ ] **E1 打开 UTF-8**
  
  - 操作：`C-x C-f` 输入一个 UTF-8 `.scm` 路径回车。
  - 期望：内容正确；mode-line 变成该文件名、mode 显示 `Scheme`；未修改标志为 `-`。
  - 实测：
  - 结论：

- [ ] **E2 修改标志与保存**
  
  - 操作：改一个字，看 mode-line；`C-x C-s`。
  - 期望：改动后标志变 `*`；保存后回到 `-`；echo 有保存提示（记录文案）。
  - 实测：
  - 结论：

- [ ] **E3 CRLF 往返**
  
  - 操作：准备全 CRLF 的文件并提交 git；打开、改一行、保存。
  - 期望：`git diff` 只显示改动那一行（不是整文件重写）；
    `[IO.File]::ReadAllBytes("f.txt")` 里仍是 `0D 0A`。
  - 实测：
  - 结论：

- [ ] **E4 GBK 往返**
  
  - 操作：准备 GBK 编码的中文文件（VS Code 另存为 GBK），打开、改一行、保存。
  - 期望：中文正确显示；保存后仍是 GBK（VS Code 重开确认编码；git diff 只有一行）。
  - 实测：
  - 结论：

- [ ] **E5 UTF-16LE + BOM 往返**
  
  - 操作：准备 UTF-16LE+BOM 文件，打开、改、保存。
  - 期望：解码正确；保存后仍 UTF-16LE + BOM（不是 UTF-8）。
  - 实测：
  - 结论：

- [ ] **E6 未命名 buffer 保存**
  
  - 操作：`*scratch*` 输入内容后 `C-x C-s`。
  - 期望：提示路径（走 `write-file`），输入后创建文件并关联到 buffer。
  - 实测：
  - 结论：

- [ ] **E7 `C-x C-w` 另存**
  
  - 操作：打开文件后 `C-x C-w` 输入新路径。
  - 期望：写新文件，mode-line 名字更新，之后 `C-x C-s` 写新文件。
  - 实测：
  - 结论：

- [ ] **E8 打开不存在的路径**
  
  - 操作：`C-x C-f` 一个不存在的路径。
  - 期望：要么创建空 buffer 等你保存，要么明确报错——记录实际行为；
    错误必须可见，不能静默。
  - 实测：
  - 结论：

- [ ] **E9 `C-x b` / `C-x k`**
  
  - 操作：开两个文件，`C-x b` 切换，`C-x k` 杀掉一个。
  - 期望：`C-x b` 能按名字切换；杀掉后窗口落到另一个 buffer。
    对**已修改** buffer 是否提示保存：记录实际行为（若不提示，记 ⚠️）。
  - 实测：
  - 结论：

- [ ] **E10 写权限错误**
  
  - 操作：打开一个没有写权限的文件，改后保存。
  - 期望：echo 显示明确错误，不崩溃、不丢 buffer、不留下半个文件。
  - 实测：
  - 结论：

## F. 窗口与 mode-line

- [ ] **F1 分屏**
  
  - 操作：`C-x 2`，再 `C-x 3`。
  - 期望：上下/左右分屏；每个窗口有自己的 mode-line；活动窗口与不活动窗口的
    mode-line 颜色不同。
  - 实测：
  - 结论：

- [ ] **F2 切窗口**
  
  - 操作：`C-x o` 若干次。
  - 期望：焦点按顺序轮转，活动高亮跟随。point 是 **per-buffer**：两个窗口看同一
    buffer 时共享 point（`impl.md` 第 6 节第 5 条）——确认行为一致。
  - 实测：
  - 结论：

- [ ] **F3 关窗口**
  
  - 操作：`C-x 0` 关当前；`C-x 1` 只留当前。
  - 期望：剩余窗口占满屏幕，mode-line 与 echo 行位置正确。
  - 实测：
  - 结论：

- [ ] **F4 窄终端**
  
  - 操作：把终端拉到约 40 列再分屏。
  - 期望：不 panic，布局退化合理（mode-line 截断而不是换行错位）。
  - 实测：
  - 结论：

- [ ] **F5 mode-line 内容**
  
  - 操作：看几个不同 buffer 的 mode-line。
  - 期望：格式为 ` 名字  mode  L行:列  标志`（`*` 已修改 / `-` 未修改，只读另有 `%%`）；
    CJK 文件名不破坏对齐。
  - 实测：
  - 结论：

## G. minibuffer / `M-x`

- [ ] **G1 补全**
  
  - 操作：`M-x` 输入 `lsp-` 按 TAB；再输入 `lp` 按 TAB。
  - 期望：补全到公共前缀（`lsp-` 已是公共前缀，TAB 不再变化）；没有 `*Completions*`
    （`impl.md` 第 6 节第 7 条）；无匹配时记录提示文案。
  - 实测：
  - 结论：

- [ ] **G2 执行命令**
  
  - 操作：`M-x view-messages` 回车。
  - 期望：切到 `*messages*` 并显示历史。
  - 实测：
  - 结论：

- [ ] **G3 未知命令**
  
  - 操作：`M-x zzz` 回车。
  - 期望：echo 显示 `No command: zzz`，buffer 不受影响。
  - 实测：
  - 结论：

- [ ] **G4 取消**
  
  - 操作：`M-x` 按 `C-g`。
  - 期望：echo `Quit`，回到原 buffer。
  - 实测：
  - 结论：

- [ ] **G5 minibuffer 编辑**
  
  - 操作：在 `C-x C-f` 提示里试 Backspace、粘贴路径、resize。
  - 期望：都能正常工作（minibuffer 是普通 Scheme 循环）。
  - 实测：
  - 结论：

- [ ] **G6 求值错误**
  
  - 操作：scratch 输入 `(car 1)`，`C-x C-e`。
  - 期望：echo 显示 `Eval error at line N: ...`；命令循环不死，能继续输入。
  - 实测：
  - 结论：

## H. Scheme 用户态

- [ ] **H1 `C-x C-e`**
  
  - 操作：scratch 输入 `(+ 1 2)`，`C-x C-e`。
  - 期望：echo `=> 3`。
  - 实测：
  - 结论：

- [ ] **H2 `define-command` + `M-x`**
  
  - 操作：求值 `(define-command hello () (message "hi"))`，再 `M-x hello`。
  - 期望：echo `hi`；命令立刻可见（命令表存闭包）。
  - 实测：
  - 结论：

- [ ] **H3 `load-file`**
  
  - 操作：改 `lisp/core/commands.scm` 里某个命令实现，`M-x load-file` 加载它，再调用。
  - 期望：重跑顶层注册后命令生效；echo 有加载提示。
  - 实测：
  - 结论：

- [ ] **H4 `C-c C-l`**
  
  - 操作：在打开的 core 文件里 `C-c C-l`。
  - 期望：已加载过的模块**只在首次生效**（模块缓存，`impl.md` 第 8 节第 10 条）——
    记录实际行为，确认是否可接受。
  - 实测：
  - 结论：

- [ ] **H5 `*messages*`**
  
  - 操作：`M-x view-messages`。
  - 期望：显示 message 与错误历史，最近的在后；可读、可切回原 buffer。
  - 实测：
  - 结论：

- [ ] **H6 用户 init 文件**
  
  - 操作：在 `%APPDATA%\zako\init.scm` 加 `(message "init loaded")`，重启。
  - 期望：`*messages*` 里能看到。init 出错时不阻塞启动，且错误可见。
  - 实测：
  - 结论：

## I. scm-mode

- [ ] **I1 自动启用**
  
  - 操作：打开任意 `.scm`。
  - 期望：mode-line 显示 `Scheme`，高亮生效；`*scratch*` 也是 scm-mode。
  - 实测：
  - 结论：

- [ ] **I2 缩进规则**
  
  - 操作：逐条试，每条后按 `C-j`：
    `(define (f x)` / `(let ((a 1)` / `(if test` / `(cond`；
    再把光标放到行首 `)` 上按 TAB。
  - 期望：按 `scheme-mode.md` 4.2 的规则——body open+2；`if` 的 test/then 对齐；
    `cond` clause 对齐第一个 clause；闭括号行对齐开括号；字符串/注释内不动。
  - 实测：
  - 结论：

- [ ] **I3 Enter 与 `C-j`**
  
  - 操作：代码上下文按 Enter；字符串里按 Enter；注释里按 Enter；
    `M-x electric-indent-mode` 关掉后再按 Enter。
  - 期望：代码上下文自动缩进；字符串/注释不缩进；关掉 minor mode 后 Enter 只换行，
    但 `C-j` 仍显式缩进。point 在 `|)` 前时回车应换行并缩进，`）` 留在行尾。
  - 实测：
  - 结论：

- [ ] **I4 electric pair**
  
  - 操作：输入 `(`、`[`、`"`；在 `()` 之间输入 `)`；Backspace 删一对；
    在字符串/注释里输入 `(`。
  - 期望：自动补闭合；输入已有闭合时跳过；成对之间 Backspace 删一对；
    字符串/注释里不配对。
  - 实测：
  - 结论：

- [ ] **I5 注释**
  
  - 操作：`M-;` 单行；选中 region 后 `M-;`；再按一次。
  - 期望：加 `;` 后缩进保持；已注释则取消；region 整体注释/取消。
  - 实测：
  - 结论：

- [ ] **I6 sexp 导航**
  
  - 操作：`C-M-f`/`C-M-b`、`C-M-k`、`C-M-a`/`C-M-e`、`C-M-h`。
  - 期望：按 sexp/defun 跳；kill sexp 后 `C-y` 能粘回；mark defun 后 region 正确
    （region 无高亮，见 D3）。
  - 实测：
  - 结论：

- [ ] **I7 节点导航**
  
  - 操作：`C-M-n`/`C-M-p`/`C-M-u`，`M-x describe-node`。
  - 期望：按语法节点移动；describe-node 在 echo 显示 kind 与范围。
  - 实测：
  - 结论：

- [ ] **I8 check-parens**
  
  - 操作：删掉一个 `)`，`C-c C-k`。
  - 期望：报第一个不平衡位置并跳过去；平衡时不报错。
  - 实测：
  - 结论：

- [ ] **I9 match-paren**
  
  - 操作：光标放在 `(` 上按 `C-c C-p`。
  - 期望：跳到匹配的 `)`（反之亦然）；无匹配时记录提示。
  - 实测：
  - 结论：

- [ ] **I10 indent-region**
  
  - 操作：选中多行乱缩进的代码，`C-c C-i`。
  - 期望：每行按规则重新缩进，point 相对位置基本不变。
  - 实测：
  - 结论：

- [ ] **I11 求值命令**
  
  - 操作：`C-M-x`、`C-c C-r`、`C-c C-b`、`C-c C-e`。
  - 期望：结果进 echo；错误带行号；不阻塞命令循环。
  - 实测：
  - 结论：

## J. 高亮与 face

- [ ] **J1 配色**
  
  - 操作：打开 `lisp/core/init.scm`。
  - 期望：keyword 青、string 绿、comment 灰斜体、number 洋红、constant 浅洋红、
    function 浅蓝、operator 浅黄、delimiter 深灰（`lisp/core/faces.scm`）；
    普通符号保持默认色（`variable` 故意无 face）。
  - 实测：
  - 结论：

- [ ] **J2 可读性**
  
  - 操作：终端切浅色主题再看一遍。
  - 期望：没有 face 与背景撞色到不可读，尤其 `delimiter`（深灰）和 `comment`（灰）。
  - 实测：
  - 结论：

- [ ] **J3 滚动稳定**
  
  - 操作：长文件里连续 `C-v`/`M-v`、`M-<`/`M->`；分屏后两边滚动。
  - 期望：高亮不漂移、不闪烁、无残影；各窗口各自高亮。
  - 实测：
  - 结论：

- [ ] **J4 大文件阈值**
  
  - 操作：生成大文件并打开（约 96 万字符）：
    
    ```powershell
    $block = "(define (f x) (+ x 1))`n"; [IO.File]::WriteAllText("$PWD\big.scm", ($block * 40000))
    ```
  
  - 期望：超过 500k 字符后高亮自动关闭（纯文本无色）；输入不卡；滚动正常。
    记录实际手感与文件大小。
  
  - 实测：
  
  - 结论：

- [ ] **J5 语法边界**
  
  - 操作：写 `#| 块注释 |#`、字符串里含 `;`、嵌套字符串转义、`#(vector)`。
  - 期望：face 不串色（注释不吞字符串、字符串里的 `;` 不当注释）。
  - 实测：
  - 结论：

## K. LSP（需要 `steel-language-server`；没装只做 K5）

- [ ] **K1 启动**
  
  - 操作：在含 `.scm` 的项目里 `M-x lsp-start`。
  - 期望：echo `LSP: <状态>`；首次启动可能等 server 索引工作区（超时 15 s），记录耗时。
  - 实测：
  - 结论：

- [ ] **K2 诊断**
  
  - 操作：写一个未定义符号 / 少括号，等一会儿。
  - 期望：诊断面出现在对应位置（error 红、warning 黄）；`C-c C-d` 显示计数。
  - 实测：
  - 结论：

- [ ] **K3 跳转定义**
  
  - 操作：光标放在调用处，`M-.`。
  - 期望：跳到定义；找不到时 echo `No definition`。
  - 实测：
  - 结论：

- [ ] **K4 hover**
  
  - 操作：`C-c C-h`。
  - 期望：echo 显示签名/文档；无信息时 `No hover information`。
  - 实测：
  - 结论：

- [ ] **K5 未安装 server**
  
  - 操作：没有 `steel-language-server` 时 `M-x lsp-start`。
  - 期望：明确报错（`error: ...`），不崩溃，其他功能不受影响。
  - 实测：
  - 结论：

- [ ] **K6 阻塞手感**
  
  - 操作：server 正常时连续 `M-.`/`C-c C-h`，期间按 `C-g`。
  - 期望：正常时毫秒级返回；同步等待期间 `C-g` 不生效（`impl.md` 第 8 节第 13 条）——
    记录是否可感知。
  - 实测：
  - 结论：

- [ ] **K7 stop / status**
  
  - 操作：`M-x lsp-stop`、`M-x lsp-status`。
  - 期望：echo 显示对应状态；停掉后诊断清空。
  - 实测：
  - 结论：

## L. 发布布局

- [ ] **L1 exe + `lisp/` 一起分发**
  
  - 操作：把 `target\release\zako.exe` 和整个 `lisp\` 拷到 `C:\tmp\zako-dist\`，
    在**别的 cwd**（如 `C:\Windows\Temp`）运行 `C:\tmp\zako-dist\zako.exe`。
  - 期望：正常启动（按可执行文件祖先找到 `lisp/core`）。
  - 实测：
  - 结论：

- [ ] **L2 缺 core**
  
  - 操作：只拷 exe、不拷 `lisp\`，在空目录运行。
  - 期望：明确报错说找不到 core（提示 `ZAKO_CORE_DIR`），不是黑屏/panic。
  - 实测：
  - 结论：

- [ ] **L3 `ZAKO_CORE_DIR` 覆盖**
  
  - 操作：`$env:ZAKO_CORE_DIR = "C:\tmp\core-copy"`，改副本里 `faces.scm` 的颜色后启动。
  - 期望：使用副本的 core，颜色变化可见。
  - 实测：
  - 结论：

## M. 汇总

| 组                           | ✅   | ⚠️  | ❌   | 备注  |
| --------------------------- | ---:| ---:| ---:| --- |
| A 启动 / 退出 / 恢复              |     |     |     |     |
| B 中文与宽字符                    |     |     |     |     |
| C IME / paste / 鼠标 / resize |     |     |     |     |
| D 基础编辑                      |     |     |     |     |
| E 文件与编码                     |     |     |     |     |
| F 窗口与 mode-line             |     |     |     |     |
| G minibuffer / M-x          |     |     |     |     |
| H Scheme 用户态                |     |     |     |     |
| I scm-mode                  |     |     |     |     |
| J 高亮与 face                  |     |     |     |     |
| K LSP                       |     |     |     |     |
| L 发布布局                      |     |     |     |     |
| **总计**                      |     |     |     |     |

### 偏差与阻塞记录

| 编号  | 现象  | 复现步骤 | 终端  | 严重度 |
| --- | --- | ---- | --- | --- |
|     |     |      |     |     |
