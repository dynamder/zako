# 开始使用

zako 是一个终端编辑器：Rust 提供底层原语，Steel Scheme 实现命令、键位、模式和大部分
编辑器行为。这一章先建立核心概念，再完成第一次打开、编辑、保存和退出。之后读
[核心编辑](tutorial-editing.md) 掌握日常操作，读 [Scheme 与扩展](tutorial-extend.md)
学会配置和扩展 zako。

## 1. 启动

从发布页下载对应平台的压缩包，解压后直接运行可执行文件；保持可执行文件与 `lisp/`
目录相邻，core 会被自动找到。若 core 在别处，用 `--core 目录` 启动或把
`ZAKO_CORE_DIR` 设为含 `init.scm` 的目录。建议使用 Windows Terminal、WezTerm 或
Alacritty 这类现代终端。

从源码运行时，需要 Rust 1.90+，在源码根目录执行：

```powershell
cargo xtask build --release
target\release\zako.exe
target\release\zako.exe notes.txt
```

其他平台把路径换成 `target/release/zako`。也可以运行 `cargo xtask install` 安装到
用户目录，之后直接执行 `zako`。启动时可以带上要打开的文件；不带文件时
会打开临时的 `*scratch*` buffer，并进入 Scheme 模式。

## 2. 核心概念

zako 借用 Emacs 的术语，先记住这一层关系：

```
frame（整个终端界面）
├─ window：一块文本视口，自带一条 mode line
│    └─ buffer：窗口里显示的文本，可以被多个 window 同时显示
└─ echo area / minibuffer：最底部一行，显示消息、错误和输入提示
```

- **frame**：整个终端界面，大小等于终端窗口，包含若干 window 和底部一行。
  zako 目前只有一个 frame；终端缩放会改变它的大小。
- **window**：frame 里的一块矩形区域，显示某个 buffer 的可见部分。每个 window
  下方都有一条 **mode line**，显示 buffer 名、主模式、行列位置（`L行:列`，从 1
  开始）以及修改状态（`*` 已修改，`-` 未修改）；选中窗口的 mode line 会高亮。
  分屏和切换窗口只改变显示方式，不创建新文本。
- **buffer**：内存里的一份文本。它可以关联磁盘文件（如 `notes.txt`），也可以
  是临时的（如启动时的 `*scratch*`、帮助 `*Help*`、手册 `*Manual*`）。编辑、
  撤销、mark/region 和 buffer-local 变量都属于 buffer。打开过的 buffer 即使不在
  当前窗口显示，未保存的内容也会保留。
- **mode**：每个 buffer 有自己的主模式，决定缩进、语法高亮和局部键位等行为。
  mode line 上的 `Scheme` 表示当前主模式是 `scm-mode`；`.scm` 文件和启动时的
  `*scratch*` 都默认使用它。
- **命令与键位**：所有操作都是命令。你既可以直接按快捷键，也可以按 `M-x` 输入
  命令名执行。快捷键到命令的映射保存在 keymap 中；局部 keymap 可以覆盖全局绑定。
- **Scheme 与扩展**：zako 的用户态是用 Steel Scheme 写的，命令循环、keymap、
  minibuffer、模式、hook 和手册阅读器都在 `lisp/core/` 里。用 Scheme 写用户
  配置或加载脚本，就能注册新命令、绑定键位、定义模式和 hook、定义 face，从而
  扩展编辑器。`*scratch*` 就是随手求值 Scheme 的试验场，详见
  [Scheme 与扩展](tutorial-extend.md)。

光标所在位置叫 **point**；先设置 mark，再移动 point，两者之间的文本就是活动的
**选区**（region）。

## 3. 屏幕与按键

屏幕从上到下是窗口文本区、mode line 和最底部的 echo area / minibuffer。平时
echo area 显示消息和报错；需要输入路径、命令名或搜索词时，它变成提示行
（minibuffer）。在提示行里按 `Enter` 确认，`Tab` 尝试前缀补全，`Backspace`
修改，`C-g` 取消。

启动后的 mode line 类似：

```
 *scratch*  Scheme  L1:1  -
```

其中 `*scratch*` 是 buffer 名，`Scheme` 是主模式，`L1:1` 是第 1 行第 1 列，`-`
表示还没有未保存的修改。修改后 `-` 会变成 `*`。

zako 使用 Emacs 风格的按键记号：

| 记号 | 含义 |
|---|---|
| `C-x` | 按住 `Ctrl` 再按 `x` |
| `M-x` | 按住 `Alt` 再按 `x` |
| `C-M-x` | 同时按住 `Ctrl` 和 `Alt` 再按 `x` |
| `C-x C-f` | 先按 `C-x`，松开后再按 `C-f`，是由两次按键组成的序列 |
| `Enter`、`Tab`、`Backspace`、`Esc`、`F1` | 键盘上的同名按键 |

`C-@` 通常对应 `Ctrl+Space`。符号键需要配合 `Shift`，例如美式键盘上 `M-%` 是
`Alt+Shift+5`。如果某个 Alt 组合在终端里没有反应，可以用 `M-x 命令名` 绕过。
按下 `C-x` 这类前缀后，底部会显示 `C-x -` 等待下一个键；不想继续时按 `C-g` 取消。

## 4. 第一次编辑：打开、保存、退出

打开文件用 `C-x C-f`（`find-file`）：底部出现 `Find file: ` 后输入路径并回车。
相对路径相对于启动 zako 时的目录；文件不存在时会新建一个关联该路径的空 buffer，
并按后缀选择模式（例如 `.scm` 进入 Scheme 模式）。

进入 buffer 后：

- 普通字符直接插入在 point 处；方向键或 `C-f`/`C-b`/`C-n`/`C-p` 移动光标，
  `Backspace` 删除前一个字符，`C-d` 删除当前字符，`Enter` 换行。
- 输入错了按 `C-x u`（`undo`）撤销；重做用 `M-x redo`。
- 此时修改还在内存里，mode line 显示 `*`。

保存与退出：

- `C-x C-s`（`save-buffer`）保存当前 buffer；第一次保存没有文件名的 buffer（如
  `*scratch*`）时会提示 `Write file: `，输入路径即可。
- `C-x C-w`（`write-file`）另存到新路径。
- `C-x C-c`（`save-buffers-and-quit`）退出。有未保存的 buffer 时会询问是否保存；
  选择丢弃还要再确认一次。看到 mode line 的 `*` 就记得先保存。
- 编辑器完全卡住时，在 1.5 秒内连按两次 `F10` 或 `C-q` 可强制退出，**不会保存**
  任何修改；平时用 `C-x C-c`。

## 5. 打开帮助手册

随时按 `C-c h i`（`doc-open-manual`）打开内置手册 `*Manual*`；启动时最底部的
提示行也写着 `C-c h i manual`。手册里常用键：

- `n` / `p`：下一节 / 上一节
- `u`：上一层
- `m`：回到目录
- `Enter`：跟随光标处的链接
- `g`：按名字跳转
- `l`：返回上一个节点
- `s`：在手册里搜索
- `q`：退出手册，回到原来的 buffer

想查某个键或命令：`F1` 打开帮助入口；`C-c h k`（`describe-key`）输入按键，
`C-c h f`（`describe-command`）输入命令名，`C-c h a`（`apropos`）按关键词搜索
命令，`C-c h b` 列出当前键位。在帮助 buffer 里按 `q` 返回。按错键或迷路时先按
`C-g`。

接下来读 [核心编辑](tutorial-editing.md)：移动、选择、搜索替换以及 buffer 和
window 操作。
