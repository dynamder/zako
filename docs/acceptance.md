# 手工验收清单

zako 0.1 原型的真人验收表。自动化（`cargo xtask ci`）覆盖 Rust 单测、Scheme 命令级
断言、整屏快照和 fake LSP；按键不再回放，keymap 绑定用 `lookup-key-exact` 断言。
剩下**只能在真终端里由人确认**的行为都列在这里。

本文只验**编辑器**在真终端里的表现；终端能力本身的差异（kitty 协议、ambiguous
width、alternate screen 恢复契约）按实际终端判断。实现细节见
[`design.md`](design.md)、[`architecture.md`](architecture.md)、
[`scheme-mode.md`](scheme-mode.md)。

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

截图只留在本地 `docs/assets/`（已加入 `.gitignore`）；文档里不再嵌入图片，避免
GitHub 上出现坏图。自动化能覆盖到哪、为什么这样切，见 [`testing.md`](testing.md)。
已被 `lisp/tests/**/*.scm` 覆盖的项不需要在这里重复验，改完跑 `cargo xtask test`
即可；已经自动化覆盖的组在标题里标了「自动化覆盖」。

## 0. 环境

| 项                            | 值                           |
| ---------------------------- | --------------------------- |
| 日期                           | 2026.12.12（初版 2026.12.8）   |
| OS / 版本                      | Windows 11 25H2, 26200.9711 |
| 终端 / 版本                      | Wezterm nightly             |
| 终端字体                         | JetBrainsMonoNL Nerd Font   |
| `zako --version` 输出          | 0.1.1                       |
| `lisp/core` 来源               | 仓库内 / 与 exe 同目录（L 组）        |
| 是否装了 `steel-language-server` | 是（K 组）                      |

2026-12-12 用 release 构建复核了 A5 与 L1–L3；E/F 的等价行为已由自动化覆盖，
不再逐条手工验。A2/A3 的提示逻辑有自动化断言，终端恢复仍需真终端确认。

## A. 启动 / 退出 / 终端恢复

- [x] **A1 首帧内容**
  
  - 操作：在目标终端运行 `target\release\zako.exe`（不带文件参数）。
  - 期望：约 0.2 s（缓存热）/ 0.8 s（冷）内出现 `*Welcome*` 欢迎页，列出
    `C-c h i` 手册、`C-c h t` 新手教程、`C-c h s` Steel Scheme 入门、`F1` 帮助
    等文档入口；mode-line 为 ` *Welcome*  Welcome  L1:1  -`；底部提示行
    `zako 0.1.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x  C-c h i manual`；无闪烁、无残影。在用户 init 中写 `(set-welcome-page-enabled! #f)` 后重启，应出现空白 `*scratch*` 且 mode-line 为 ` *scratch*  Scheme  L1:1  -`。
  - 实测：
  - 结论：时间对人类不可感知，体感是瞬间

- [ ] **A2 正常退出 `C-x C-c`**
  
  - 操作：在 `*scratch*`（欢迎页按 `q` 返回，或配置关闭欢迎页）里输入几个字，按 `C-x C-c`。
  - 期望：先提示 `Save modified buffers? (y/n)`；直接 Enter 或非 `y`/`n` 回答会提示
    `Quit canceled` 并留在编辑器；回答 `n` 后还要在
    `Discard 1 unsaved buffer (*scratch*)? (y/n)` 输入 `y`（或 `yes`，大小写不敏感）
    才退出；输入 `n` 则取消退出。退出后
    回到 shell，cursor 在提示符处且可见，无 app 画面残留，能正常输入 `echo ok`。
  - 实测：
  - 结论：提示与回答逻辑由 `lisp/tests/session/quit-*.scm` 覆盖；退出后的终端恢复
    仍需真终端确认（2026-12-12 未复测）

- [ ] **A3 兜底退出**
  
  - 操作：重开，按一次 `F10`；再按一次 `F10`。再用 `Ctrl-Q` 重做一遍。
  - 期望：第一次按键只在底部提示
    `Press F10 again to force quit; unsaved changes will be lost` 并保持运行；
    1.5 s 内再按一次才直接退出并恢复终端，不保存（UI 层兜底，owner 卡住时
    2 s 内也拆终端）。
  - 实测：
  - 结论：双击强退的状态机由 `zako-tui` 单测覆盖；终端恢复仍需真终端确认
    （2026-12-12 未复测）

- [x] **A4 panic 恢复（`--panic`）**
  
  - 操作：`target\release\zako.exe --panic`。
  - 期望：进入 alternate screen、画完首帧后 panic；回到 shell 时 app 画面已清除、
    cursor 可见、panic 文本是正常亮度（不是暗灰）、shell 可继续输入。
  - 实测：
  - 结论：通过，但是否进入alternate screen无法由人类观测到，panic发生很快

- [x] **A5 `--panic` 的边界**
  
  - 操作：`target\release\zako.exe --panic > out.txt`；再试
    `target\release\zako.exe --panic --batch lisp\tests\core-test.scm`。
  - 期望：前者报 `not a terminal; use --cli or --batch`；
    后者报 `--panic only applies to the TUI`。都不进入 raw mode。
  - 实测：2026-12-12 release 构建，两条命令分别输出上述文案，退出码都是 1。
  - 结论：通过；旧记录的「存疑」已消除

- [ ] **A6 直接关闭终端窗口**
  
  - 操作：运行中直接关标签页 / Alt+F4。
  - 期望：不在保证范围（进程被杀不恢复，见 `design.md` 5.2）；仅记录 shell 是否残留异常状态。
  - 实测：
  - 结论：无法测试，杀掉窗口会一并杀掉shell，操作系统一定会清理

- [x] **A7 崩溃后再启动**
  
  - 操作：`--panic` 之后立刻再启动一次。
  - 期望：正常启动，无残留状态 / 锁文件 / 编码错误。
  - 实测：
  - 结论：通过

## B. 中文、宽字符与 grapheme

- [x] **B1 CJK 输入**
  
  - 操作：scratch 里用输入法输入 `你好世界`。
  - 期望：逐字出现，cursor 紧跟最后一字右侧（不落在字中间），无半字残影。
  - 实测：
  - 结论：通过

- [ ] **B2 emoji 与 ZWJ**
  
  - 操作：输入 `🙂`，再输入 ZWJ family `👨‍👩‍👧‍👦`（输入法支持的话）。
  - 期望：按 `unicode-width` 布局（ZWJ family 记 2 列）；WezTerm 实际约 8 列，
    后续字符会偏移——已接受的偏差。记录偏移列数。
  - 实测：
  - 结论：无法测试，无法输入

- [ ] **B3 组合字符**
  
  - 操作：输入 `e` + `U+0301`（即 `e◌́`，可用输入法或粘贴）。
  - 期望：显示为单字符 `é`；cursor 移动/删除都当一个 grapheme。
  - 实测：
    历史人工记录：分别复制了上述的组合字符和单字符，组合字符会当成两个grapheme。但组合字符末尾键入backspace就能变成期望的单字符。但在这种情况下，后续backspace会有残留字符
    2026-12-28 headless 复核：`e` + U+0301 作为单个 grapheme 移动（`C-f` 0→2→3，`C-b` 3→2→0），一次 Backspace 删除整个 cluster 且无残留；ZWJ family 行为相同。自动化只覆盖插入与 Backspace 删除，不含光标移动断言：`lisp/tests/unicode/combining-cluster.scm`、`lisp/tests/unicode/delete-zwj.scm`。
  - 结论：上述历史结论已不复现；2026-12-28 复核通过（自动化/headless，未在真终端人工复测）。实现见 `crates/zako-core/src/grapheme.rs:54-86`（`next_boundary`，移动）与 `crates/zako-core/src/grapheme.rs:26-51`（`prev_boundary`，Backspace 删除），修复于 `31135af`（2026-12-11）。

- [x] **B4 删除不拆 cluster**
  
  - 操作：光标放在 `👨‍👩‍👧‍👦` 或 `é` 后面，连按 Backspace。
  - 期望：一次删一整个 grapheme；不会删出「半个」emoji 或孤立组合符。
  - 实测：
  - 结论：通过，特殊情况见上（历史人工记录）。原「特殊情况」指 B3；B3 已于 2026-12-28 复核修复，由 `lisp/tests/unicode/combining-cluster.scm` 与 `lisp/tests/unicode/delete-zwj.scm` 覆盖。

- [x] **B5 移动单位**
  
  - 操作：CJK 行上按 `C-f`/`C-b`，再按 `M-f`/`M-b`。
  - 期望：`C-f/b` 一 grapheme 一步；`M-f/b` 一个词一步；cursor 不落在 cluster 中间。
  - 实测：
  - 结论：符合预期

- [ ] **B6 长行横向滚动**
  
  - 操作：输入 200+ 显示列的一行中文，把光标移到行尾。
  - 期望：不做 soft wrap，视图横向滚动（hscroll），
    行首缩进/对齐不错位。
  - 实测：
    历史人工记录：从超长行M-f到下一行时，左侧显示不全
    2026-12-28 自动化复核：`lisp/tests/display/hscroll-scroll-back.scm` 通过，两行都从第 0 列开始显示。
  - 结论：上述历史结论已不复现；2026-12-28 复核通过（自动化，未在真终端人工复测）。修复于 `914c81d`（2026-12-08）。

- [x] **B7 ambiguous width**
  
  - 操作：输入 `·`（U+00B7）。
  - 期望：按 1 列渲染；若终端按 2 列显示，后续对齐会偏移——记录偏差（已知限制）。
  - 实测：
  - 结论：

## C. IME / paste / 鼠标 / focus / resize

- [x] **C1 IME 候选框位置**
  
  - 操作：在代码行里用输入法打 `nihao`，先不确认。
  - 期望：候选框贴着 cursor（preedit 是终端职责）；WT 最稳，WezTerm 的 preedit
    由终端自绘、不内联但位置跟随 cursor。
  - 实测：
  - 结论：通过

- [ ] **C2 IME commit**
  
  - 操作：选中 `你好` 上屏。
  - 期望：字符进入 buffer，mode-line 的 `L:C` 列号按显示列前进。
  - 实测：
  - 结论：通过

- [ ] **C3 粘贴多行中文**
  
  - 操作：复制 3 行含中文的文本，用终端粘贴（右键 / `Ctrl+Shift+V`；
    **注意 `C-v` 是翻页**，不是粘贴）。
  - 期望：整段一次性插入；不触发按键命令（不是逐字符回放）；不卡死、不花屏。
    记录：粘贴后按 `C-x u` 能撤销多少（整段还是分段）。
  - 实测：
  - 结论：整段撤销，但复制文本含有换行，粘贴丢失

- [x] **C4 鼠标**
  
  - 操作：左键点击文本、拖动、滚轮。
  - 期望：**当前不开启鼠标捕获**（保留终端原生选择）；所以点击不会移动
    point、拖动是终端选区、滚轮滚终端历史。确认没有半开状态（不乱码、不跳行）。
  - 实测：
  - 结论：滚乱的上下会报Undefined，点击确实不会移动

- [x] **C5 focus 切换**
  
  - 操作：切到别的窗口再切回来，输入几个键。
  - 期望：不丢键、不重复键，画面不重绘错乱。
  - 实测：
  - 结论：符合预期

- [x] **C6 resize**
  
  - 操作：拖动改变窗口大小（宽、高各试），再 `C-x 2` 分屏后继续 resize。
  - 期望：立即重排；mode-line 贴底、echo 行在底部、cursor 位置正确、无残影。
  - 实测：
  - 结论：通过

- [ ] **C7 `C-g` 取消**
  
  - 操作：`M-x` 后按 `C-g`；再在 `C-x C-f` 提示里输一半按 `C-g`。
  - 期望：回到原 buffer，echo 显示 `Quit`，无残留前缀状态。
  - 实测：
  - 结论：有额外的显示信息，存疑

- [ ] **C8 `C-g` 中断长命令**
  
  - 操作：`M-x lsp-start`（手动启动 server 时）或 `C-c C-h` hover 期间按 `C-g`。
  - 期望：尽量中断；已知 LSP 请求是同步等待（最长 3 s），期间 `C-g` 不生效
    ——记录实际等待时长与手感。
  - 实测：
  - 结论：无法测试

## D. 基础编辑

- [ ] **D1 自插入 / 换行 / Tab**
  
  - 操作：输入字母、数字、标点；Enter；Tab。
  - 期望：正确插入；Enter 在 scm-mode 代码上下文按 electric-indent 缩进，
    字符串/注释里不缩进；Tab 触发 `indent-for-tab-command`。Enter 细节见 I3。
  - 实测：历史人工记录：scm下tab不会键入任何内容，除非自动换行缩进后按了backspace，之后可以tab，但是并不能调整的对齐的位置。fundamental tab会缩进
    2026-12-28 自动化复核（headless）：在 scm-mode 的 `)` 行按 Tab，缩进到 5 个空格。
  - 结论：上述历史问题已不复现；2026-12-28 复核通过（headless，未在真终端人工复测）。`lisp/core/scm.scm:572` 设置 `indent-line-function` 为 `scm-indent-line`，`lisp/core/init.scm:82` 将 Tab 绑定到 `indent-for-tab-command`。

- [x] **D2 undo / redo**
  
  - 操作：输入一行字，按 `C-x u`；再按 `C-x U`（或 `M-x redo`）。
  - 期望：一次 undo 撤销连续自插入（合并成一组）；redo 恢复，默认键 `C-x U`
    （与 `C-x u` 镜像）；`C-/`、`C-_` **未绑定**（README 说明）。已知：连续
    Backspace 每次一个 boundary——确认手感。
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
    `C-y M-y C-x u` 一次撤掉整段。
    region 现在有背景高亮（`region` face，低于搜索/诊断/overlay 的背景），
    mode-line 显示选中字符数 `R:n`；`C-g` 取消 mark。跨 Real/虚拟层的 region
    不高亮。
  - 实测：
  - 结论：历史记录：region 高亮在 #16 中实现，需重测；2026-12-28 自动化复核：`lisp/tests/editing/region-highlight.scm` 通过，但该脚本只断言 mode-line 的 `R:3` 与 `C-g` 清 mark，不覆盖背景高亮与 kill ring 合并；真终端人工仍待复测。

- [ ] **D4 mark 语义**
  
  - 操作：`C-@` 后向后/向前移动再 `C-w`，重复几次；再设 mark 后按 `C-g`。
  - 期望：region = mark..point，方向无关；kill 后 mark 失效（不会误伤下一次操作）；
    `C-g` 清掉 mark，高亮和 mode-line 的 `R:n` 一起消失。
  - 实测：
  - 结论：历史记录：C-g 取消 mark 在 #16 中实现，需重测；2026-12-28 自动化复核：`lisp/tests/editing/mark-cleared.scm` 通过（kill region 后 mark 失效，再次 kill 报 `No mark set`），`C-g` 清 mark 由 `lisp/tests/editing/region-highlight.scm` 覆盖；真终端人工仍待复测。

- [ ] **D5 翻页与首尾**
  
  - 操作：打开长文件，`C-v`/`M-v`/`M-<`/`M->`。
  - 期望：翻一屏、到文件首/尾，point 跟随可视区，mode-line 行列同步。
  - 实测：历史人工记录：C-v, M-v的行为比较怪，首先他会往上，下移动一行，然后翻页，但翻页的时候两个页面没有任何重复的内容（emacs里是会留末尾的几行），如果连续C-v或M-v，第一次移动一行，后续正常，但只要没有连续，例如中间按了一次M-v在按C-v，又是先移动一行。光标总是在可视区域最后一行，保留相对的列位置
    2026-12-28 headless 复核：`C-v` 前进 20 行且没有预先移动一行；连续翻页恰好重叠 2 行（`1-22 → 21-42 → 41-62 → 61-82`）；向前翻页后 point 停在首个可见行；打断后的序列（`C-v C-n C-v`、`C-v M-v C-v`）与连续操作一致。旧记录中「保留相对的列位置」已修复：point 在第 4 列时按 `C-v` 仍在第 4 列（`scroll_window` 保留原列）。
  - 结论：原「不通过」已不复现；2026-12-28 headless 复核符合期望；`lisp/tests/display/scroll-page.scm` 只断言一次 `scroll-up` 后第 21/22 行仍可见且 point 为 21:1（重叠与 point 位置），无预移一行、打断序列与列位置重置来自 headless 测量；真终端人工待复测。实现见 `crates/zako-core/src/editor.rs:702-731`（`Editor::scroll_window`），重叠常量 `SCROLL_CONTEXT_LINES=2` 见 `crates/zako-lisp/src/native/window.rs:19,271`；修复于 `b35cfac`（2026-12-08）与 `31135af`（2026-12-11）。

- [x] **D6 recenter**
  
  - 操作：`M-x recenter` / `C-l`。
  - 期望：首次调用把 point 回到屏幕中部；连续调用在中间/顶部/底部间循环（顶部/底部边界时行为合理）。
  - 实测：顶部recenter无变化，中间recenter会把当前光标行放在可视区域中间，末尾recenter会把最后一行放中间，下部空白。
  - 结论：通过；连续 `C-l` 的中间/顶部/底部循环由 `lisp/tests/display/recenter.scm` 覆盖。

- [x] **D7 大文件输入手感**
  
  - 操作：用 J4 的命令生成 ~1 MB `.scm`，打开并连续输入。
  - 期望：超过 500k 字符自动关高亮；输入跟手，无每键几十毫秒迟滞；滚动正常。
  - 实测：均符合预期，没有观测到性能问题，额外采用了一份3M的中文文档，通用正常
  - 结论：通过

## E. 文件与编码（自动化覆盖）

打开、保存、编码往返、stale 检测、write-as、未命名 buffer 和写失败都有行为测试，
不再逐条手工验：

- `lisp/tests/files/encoding-roundtrip.scm`：UTF-8/CRLF、GBK、UTF-16LE+BOM 往返
- `lisp/tests/files/open-file.scm` / `open-missing.scm`：打开文件与不存在的路径
- `lisp/tests/files/save.scm` / `write-as.scm` / `untitled-save.scm` / `write-error.scm`
- `lisp/tests/files/stale-save.scm`：外部修改、force 和退出前的 stale 报告
- `zako-core` 的编码、原子写入和符号链接/权限测试

真终端里只需确认保存后的 echo 文案在窄终端里可读。

## F. 窗口与 mode-line（自动化覆盖）

分屏、关闭、切换、窄窗口和 mode-line 内容由 `lisp/tests/windows/*.scm` 断言，
包括 CJK 对齐以及活动/非活动窗口的 face。窄终端退化用
`zako --size 40x10 --query frame` 覆盖，不需要人工。真终端只需确认配色在当前
主题下可读（见 J2）。

## G. minibuffer / `M-x`

- [ ] **G1 补全**
  
  - 操作：`M-x` 输入 `lsp-` 按 TAB；再输入 `lp` 按 TAB。
  - 期望：补全到公共前缀（`lsp-` 已是公共前缀，TAB 不再变化）；没有 `*Completions*`
    ；无匹配时记录提示文案。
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
  - 期望：已加载过的模块**只在首次生效**（模块缓存）——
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
  
  - 操作：在含 `.scm` 的项目里打开文件（默认自动启动），以及手动 `M-x lsp-start` 重试。
  - 期望：打开匹配文件后无需手动命令即在后台启动 default server（`lsp-status` 可见），不阻塞编辑；手动命令 echo `LSP: <状态>`；首次启动可能等 server 索引工作区（超时 15 s），记录耗时。
  - 实测：
  - 结论：

- [ ] **K2 诊断**
  
  - 操作：写一个未定义符号 / 少括号，停止输入等一会儿（无需再按键，约 250 ms 去抖后 server 诊断随空闲 tick 出现）。
  - 期望：诊断面出现在对应位置（error 红、warning 黄）；`C-c C-d` 打开 `*Diagnostics*` 并回显计数，`M-g n`/`M-g p` 或列表内 `Enter` 可跳转。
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
  
  - 操作：没有 `steel-language-server` 时打开 `.scm` 文件（自动启动失败）或 `M-x lsp-start`。
  - 期望：明确报错（`LSP: error: ...`）且只提示一次，不崩溃、不反复重试，其他功能不受影响。
  - 实测：
  - 结论：

- [ ] **K6 阻塞手感**
  
  - 操作：server 正常时连续 `M-.`/`C-c C-h`，期间按 `C-g`。
  - 期望：正常时毫秒级返回；同步等待期间 `C-g` 不生效——
    记录是否可感知。
  - 实测：
  - 结论：

- [ ] **K7 stop / status**
  
  - 操作：`M-x lsp-stop`、`M-x lsp-status`。
  - 期望：echo 显示对应状态；停掉后诊断清空。
  - 实测：
  - 结论：

## L. 发布布局

- [x] **L1 exe + `lisp/` 一起分发**
  
  - 操作：解压发行归档到 `target/l-check`，在另一个 cwd（`target/l-work`）运行
    `...\zako.exe --eval "(+ 1 2)"`。
  - 期望：正常启动（按可执行文件祖先找到 `lisp/core`）。
  - 实测：2026-12-12 release 归档，输出 `3`，退出码 0。
  - 结论：通过

- [x] **L2 缺 core**
  
  - 操作：只拷 exe 到系统临时目录，在空目录运行。
  - 期望：明确报错说找不到 core（提示 `ZAKO_CORE_DIR`），不是黑屏/panic。
  - 实测：2026-12-12，stderr 为
    `zako: cannot find lisp/core; set ZAKO_CORE_DIR to the directory holding init.scm`，
    退出码 1。
  - 结论：通过

- [x] **L3 `ZAKO_CORE_DIR` 覆盖**
  
  - 操作：把 `lisp/core` 复制到 `target/l-core`，在副本 `init.scm` 末尾加
    `(define l3-marker 42)`，设 `ZAKO_CORE_DIR` 后运行 `--eval "l3-marker"`。
  - 期望：使用副本的 core。
  - 实测：2026-12-12，输出 `42`，退出码 0。
  - 结论：通过；颜色变化同理由副本 core 决定

## M. 汇总

| 组                           | ✅   | ⚠️  | ❌   | 备注  |
| --------------------------- | ---:| ---:| ---:| --- |
| A 启动 / 退出 / 恢复              |     |     |     |     |
| B 中文与宽字符                    |     |     |     |     |
| C IME / paste / 鼠标 / resize |     |     |     |     |
| D 基础编辑                      |     |     |     |     |
| E 文件与编码                     |     |     |     | 自动化覆盖，见 E 组 |
| F 窗口与 mode-line             |     |     |     | 自动化覆盖，见 F 组 |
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
