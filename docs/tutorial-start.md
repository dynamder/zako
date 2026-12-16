# 新手教程：第一次打开 zako

这一章假设你从没用过终端文本编辑器，也没用过 vim、Emacs 或 helix。读完后你会知道
zako 是什么、怎么启动、屏幕上的区域各表示什么，以及怎样打开文件、输入文字、保存、
安全退出和在手忙脚乱时恢复。后续章节依次是 [日常编辑](tutorial-editing.md)、
[用 scm-mode 写 Scheme](tutorial-scheme.md) 和 [扩展 zako](tutorial-extend.md)。

## 1. 终端编辑器是什么

终端（也叫命令行窗口）本来是用来输入命令的窗口。终端编辑器会临时接管整个终端窗口：
它把文字画满屏幕，接收你按下的键，并在退出时把屏幕和光标还给终端。zako 就是这样的
编辑器。

zako 没有菜单栏和工具栏，所有操作都是**命令**。比如“打开文件”是一条命令，“保存”也
是一条命令。你既可以直接按快捷键，也可以按 `M-x` 后输入命令名来执行。记不住快捷键
时，命令名和 `M-x` 可以兜底，`F1` 和 `C-c h i` 可以查帮助和内置手册。

这里的“buffer”（缓冲区）指编辑器内存里正在编辑的一份文本。它可以是磁盘上的一个
文件，也可以是不关联文件的临时文本，比如启动时看到的 `*scratch*`。

## 2. 从发布包启动

从发布页下载对应平台的压缩包，解压后运行其中的可执行文件。压缩包里已经带有
`lisp/`、`docs/`、README 和许可证，不需要安装 Rust 或源码。

Windows 示例（压缩包文件名以实际下载的为准）：

```powershell
Expand-Archive zako-v0.1.0-x86_64-pc-windows-msvc.zip -DestinationPath zako
.\zako\zako.exe
```

Linux 或 macOS 上解压 `.tar.gz` 后，进入解压出的目录，运行：

```sh
./zako
```

也可以启动时直接带上要打开的文件：

```powershell
.\zako\zako.exe notes.txt
```

```sh
./zako notes.txt
```

注意可执行文件和 `lisp/` 目录要保持在一起，因为 zako 会从磁盘上找 Scheme core。
如果 core 被放在别处，把环境变量 `ZAKO_CORE_DIR` 设为含 `init.scm` 的目录，或者用
`--core 目录` 启动。

## 3. 从源码启动

从源码运行需要 Rust 1.90+ 和一个现代终端（Windows Terminal、WezTerm 或
Alacritty 等）。在源码根目录执行：

```powershell
cargo xtask build --release
target\release\zako.exe
target\release\zako.exe path\to\file.scm
```

其他平台把可执行文件路径换成 `target/release/zako`。也可以不手动找路径，直接用：

```powershell
cargo xtask run --release -- path\to\file.scm
```

不带文件名启动时，zako 会打开一个名为 `*scratch*` 的可编辑临时 buffer，并进入
Scheme 模式；底部会显示一行欢迎信息：

```
zako <版本>  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands
```

## 4. 屏幕上的区域

整个屏幕从上到下大致分成三部分：

- **文本区（buffer）**：显示当前 buffer 的内容，光标所在处就是输入文字的位置。
  后面会讲到分屏，一个窗口一份文本区和一条 mode line。
- **mode line**：文本区下方的一条状态栏，显示当前 buffer 的名字、模式、光标位置
  （`L行:列`，从 1 开始）以及是否修改过。修改过显示 `*`，未修改显示 `-`。选中区域
  时还会显示 `R:字符数`，表示选区的长度。选中窗口的 mode line 会高亮。
- **最底下一行（echo area / minibuffer）**：平时显示消息、报错和命令结果；需要你
  输入路径、命令名或搜索词时，这里变成提示行（minibuffer），光标也会移到这里。
  在提示行里输入完后按 `Enter` 确认，按 `Tab` 尝试前缀补全，按 `Backspace` 修改，
  按 `C-g` 取消。

刚启动时，`*scratch*` 的 mode line 类似：

```
 *scratch*  Scheme  L1:1  -
```

其中 `*scratch*` 是 buffer 名，`Scheme` 是当前主模式，`L1:1` 是第 1 行第 1 列，
`-` 表示还没有未保存的修改。`*scratch*` 只在内存里，不自动写盘；可以拿它做实验，
需要保留内容时再另存为文件。

## 5. 按键记号

zako 借用 Emacs 的按键写法：

| 记号 | 含义 |
|---|---|
| `C-x` | 按住 `Ctrl` 再按 `x` |
| `M-x` | 按住 `Alt` 再按 `x`（`M` 来自 Meta） |
| `C-M-x` | 同时按住 `Ctrl` 和 `Alt` 再按 `x` |
| `C-x C-f` | 先按 `C-x`，松开后再按 `C-f`，是两次按键组成的序列 |
| `Enter`、`Tab`、`Backspace`、`Esc`、`F1`、`F10` | 键盘上的同名按键 |

`C-@` 通常对应 `Ctrl+Space`（`Ctrl+2` 或 `Ctrl+@` 通常也发送同一个键）。
符号键需要配合 `Shift`，例如在美式键盘上 `M-%` 是 `Alt+Shift+5`，`M-<` 是
`Alt+Shift+,`。如果某个 Alt 组合在你终端里没有反应，可以用 `M-x 命令名` 绕过。

按下 `C-x` 这类前缀后，底部会显示 `C-x -`，表示正在等待下一个键。此时按错或不想继续，
按 `C-g` 取消前缀。

## 6. 打开文件、新建文件与输入文字

在编辑器里打开文件用 `C-x C-f`（命令名 `find-file`）：

1. 按 `C-x C-f`，底部出现 `Find file: `。
2. 输入路径，例如 `notes.txt` 或完整的绝对路径。相对路径相对于启动 zako 时所在的
   目录；文件路径输入框没有自动补全。
3. 按 `Enter`。如果文件不存在，zako 会新建一个空的、关联该路径的 buffer，并根据
   后缀选择模式（例如 `.scm` 进入 Scheme 模式）；底部显示 `Opened 文件名`。

也可以一开始就用 `zako notes.txt` 打开或新建文件。想建一个不关联文件的临时文本，可以
直接切换到 `*scratch*`，或者用 `C-x b` 输入一个新名字（详见
[日常编辑](tutorial-editing.md)）。

现在随便输入几行字：

- 普通字符直接插入在光标处；
- `Backspace` 删除光标前一个字符，`C-d` 删除光标处的字符；
- 方向键或 `C-f`/`C-b`/`C-n`/`C-p` 移动光标，`Enter` 换行；
- 改过之后 mode line 的 `-` 会变成 `*`，表示有未保存的修改。

输入错了可以先按 `C-x u` 撤销，再继续输入。此时内容还在内存里的 buffer 中，磁盘上
的文件还没变，所以接着要保存。

## 7. 保存与另存为

- **保存 `C-x C-s`**（`save-buffer`）：保存当前 buffer。如果它已经关联文件，直接写回
  原文件，底部显示 `Wrote 路径`，mode line 恢复为 `-`。如果打开后文件在磁盘上被别的
  程序改过，zako 会先在底部问 `File changed on disk; save anyway? (y/n) `，回答
  `y` 才覆盖。
- **另存为 `C-x C-w`**（`write-file`）：底部提示 `Write file: `，输入新路径并回车，
  内容写到新文件，当前 buffer 之后也关联到这个新路径。输入空行或按 `C-g` 取消。
- 对于 `*scratch*` 这种还没关联文件的 buffer，`C-x C-s` 会像另存为一样先问
  `Write file: `，输入路径回车即可保存。保存后，再按 `C-x C-s` 就会直接写回该文件。
  保存成 `.scm` 时，如果之前是 Fundamental 模式，会自动换成 Scheme 模式。

## 8. 安全退出

正常退出用 `C-x C-c`（`save-buffers-and-quit`）：

- 如果没有修改过的 buffer，zako 直接退出，终端恢复原样。
- 如果有未保存的修改，底部会问 `Save modified buffers? (y/n) `：
  - 按 `y`：保存所有修改过的 buffer。没有文件名的 buffer 会继续提示
    `Save buffer 名字 to file: `，输入路径即可；如果某个文件在磁盘上被改过，还会
    确认是否覆盖。全部保存成功后退出。保存失败会取消退出并显示原因。
  - 按 `n`：不保存，接着会再确认一次
    `Discard N unsaved buffer(s) (名字...)? (y/n) `。再按 `y` 才真正丢弃修改并退出，
    按 `n` 则取消退出。
  - 按其他键，或在任何提示中按 `C-g`，都会取消退出，回到编辑器。

mode line 里的 `*` 是你的安全提示：看到 `*` 就说明还有内容没保存。

如果编辑器卡住、任何响应都没有，可以用紧急强退：按两次 `F10` 或两次 `C-q`。
第一次按会在底部提示 `Press ... again to force quit; unsaved changes will be lost`，
在 1.5 秒内再按一次（`F10` 或 `C-q` 均可）会立刻退出，**不保存任何修改**。平时
不要用它代替 `C-x C-c`。

## 9. 迷路了怎么办

- **取消当前操作：`C-g`**。它可以取消按键前缀、路径/搜索等提示行、正在进行的搜索或
  替换，也能中断耗时命令。按完后底部通常显示 `Quit`。在提示行里只有 `C-g` 能取消；
  在按键前缀和搜索里 `Esc` 也有类似作用。
- **撤销误操作：`C-x u`**。连续按可以一步步退回；重做用 `M-x redo`。
- **按了不存在的键**：底部会显示类似 `C-x q is undefined`，不会插入奇怪字符。按
  `C-g` 或直接继续即可。
- **按快捷方式没反应**：比如某些终端发不出 `M-%` 或 `C-M-s`，可以按 `M-x`，输入
  命令名（如 `query-replace`、`isearch-forward-regexp`）再回车。
- **查看最近消息**：`M-x view-messages` 会打开 `*messages*`，里面是最近的提示和报错；
  看完用 `C-x b` 切回原来的 buffer。
- **查帮助：`F1` 或 `C-c h h`**（`help-for-help`）。它会打开 `*Help*` buffer 列出
  帮助入口，按 `q` 返回。
- **查某个键：`C-c h k`**（`describe-key`）。输入按键写法（如 `C-x C-s`）回车，会
  显示对应命令、说明和现有绑定。
- **按命令名查：`C-c h f`**（`describe-command`）、`C-c h a`（`apropos`，按名称或
  说明搜索命令）、`C-c h b`（列出当前键位绑定）。帮助 buffer 里按 `q` 返回。
- **查内置手册：`C-c h i`**（`doc-open-manual`）。手册在 `*Manual*` 里打开，常用键：
  `n` 下一节、`p` 上一节、`u` 上一层、`m` 菜单、`g` 按名字跳转、`Enter` 跟随链接、
  `Tab` 下一个链接、`l` 返回刚才节点、`q` 退出并回到原来的 buffer。

现在可以在 `*scratch*` 或自己的文件里按上面的步骤试一遍。下一步是
[日常编辑](tutorial-editing.md)：移动、选择、复制粘贴、搜索替换和窗口操作。
