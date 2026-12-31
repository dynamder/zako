# Dish：类 dired 的目录编辑器

Dish 是 Emacs dired 的轻量类似物：把目录内容列进只读 buffer，用单键导航、标记、
复制、重命名和删除文件。键位尽量与 dired 对齐；实现位于 `lisp/core/dish.scm`，
文件系统操作通过 `%file-stat`、`%delete-path`、`%rename-path`、`%copy-path` 等原语完成。

## 1. 打开与关闭

- `C-x d`（`dish` 命令）：用 `completing-read-provider` 与文件路径候选读
  `"Dish directory: "`，初值为会话 cwd（规范化并补上平台结尾分隔符，Tab 补全目录项）；
  输入目录后打开。空输入回显 `Cancelled`，`C-g` 取消并回显 `Quit`。
- `find-file` 在目标路径是目录时自动转到 Dish，不再把目录当文件读取。
- 每个规范化后的绝对目录对应一个共享 buffer（buffer 名就是该目录路径）；再次打开
  同一目录会复用并刷新它。
- `q` 回到打开该 Dish buffer 前的 buffer 与 point 并杀掉当前 Dish buffer；返回目标
  已不存在时回退到 `*scratch*`，回显 `Quit`。从子目录进入父目录再回来时，每个 Dish
  buffer 各自记录最近一次打开来源。
- `^` 打开父目录；到根目录时回显 `At root directory`。
- `Enter` / `f` 打开当前行：文件用 `find-file` 的方式访问（自动模式、回显
  `Opened <buffer>`），目录则打开它自己的 Dish buffer。
- `g` 重新读取磁盘并刷新列表，保留当前条目（条目消失时夹到邻近条目），回显
  `Refreshed <directory>`。列表不会自动监听磁盘变化。

## 2. 列表格式与状态

Dish buffer 是 `dish-mode`（mode line 显示 `Dish`），编辑模式为 `read-only`，
modified 恒为 `#f`。内容固定三行头部加条目行：

```text
  /path/to/directory/
  N entries  |  Sort: name  |  Marks: M

* -rw-r--r--       12  2026-12-17 23:55  a.txt
D drwxr-xr-x        -  2026-12-17 23:55  sub/
  lrwxrwxrwx        5  2026-12-17 23:55  link@
```

- 第 1 行是目录路径，第 2 行是条目数、当前排序和标记数，第 3 行空行；条目从第 4 行
  开始。空目录在第 4 行显示 `  (empty)`。
- 每行依次是标记列（空、`*` 或 `D`）、权限字符串、大小、修改时间和名字。目录大小
  显示 `-`；目录名追加 `/`，符号链接名追加 `@`（符号链接到目录时只显示 `@`）。
- 修改时间按 UTC 显示为 `YYYY-MM-DD HH:MM`；权限在 Unix 显示 `rwx` 位，在其他平台
  按只读/可写显示。
- 头部用 `dish-header` face，目录名用 `dish-directory`，已标记条目整行用
  `dish-marked`。这些 face 定义在 `lisp/core/faces.scm`。
- 标记与排序是 buffer-local 状态，切换 buffer 不影响其他目录。

## 3. 键位

全局键位只有 `C-x d`（`dish`）。以下绑定在 `dish-mode-map`：

| 键 | 命令 | 行为 |
|---|---|---|
| `Enter`、`f` | `dish-open-entry` | 打开当前文件或进入当前目录 |
| `^` | `dish-up-directory` | 打开父目录 |
| `g` | `dish-refresh` | 重新读取列表 |
| `q` | `dish-quit` | 返回并杀掉当前 Dish buffer |
| `m` | `dish-mark` | 用 `*` 标记当前条目并下移一行 |
| `d` | `dish-flag-delete` | 用 `D` 标记待删除条目并下移一行 |
| `u` | `dish-unmark` | 清除当前条目的标记/删除旗标并下移 |
| `Delete`、`Backspace` | `dish-unmark-backward` | 上移一行并清除该行标记 |
| `U` | `dish-unmark-all` | 清除全部标记与删除旗标 |
| `t` | `dish-toggle-marks` | 对所有条目反转标记（未标记的标 `*`，已标记的清空） |
| `x` | `dish-delete-flagged` | 删除所有用 `D` 旗标标记的条目（确认后） |
| `D` | `dish-delete-current` | 删除当前条目；有标记时删除全部已标记条目（确认后） |
| `C` | `dish-copy-current` | 复制当前条目；有标记时复制全部标记条目到目标目录 |
| `R` | `dish-rename-current` | 重命名当前条目；有标记时把标记条目移入目标目录 |
| `+` | `dish-create-directory` | 在当前目录创建子目录 |
| `s` | `dish-sort-cycle` | 在按名字、时间、大小排序之间循环 |
| `w` | `dish-copy-filename-as-kill` | 把当前条目名放入 kill ring |
| `SPC`、`n` | `next-line` | 下移一行 |
| `p`、`S-SPC` | `previous-line` | 上移一行 |
| `<`、`>` | `move-beginning-of-buffer`、`move-end-of-buffer` | 列表首/尾 |

头部行不是文件：在这些行执行标记、打开或文件操作会回显 `No file on this line`。

## 4. 标记、删除与确认

- `m` 和 `d` 是两种不同的标记字符：`m` 写 `*`，`d` 写 `D`。同一文件只保留最新一种
  标记；`u`、`U` 和刷新时清理失效标记。
- `x` 只删除带 `D` 的文件，普通 `*` 标记不会被误删；没有 `D` 标记时回显
  `No files flagged for deletion`。
- `D` 在有标记（`*` 或 `D`）时作用于全部已标记条目，否则作用于当前行条目。提示会
  说明数量以及是否包含目录（目录会递归删除）。
- 删除目录时使用 `%delete-path` 的递归模式；符号链接只删除链接本身，不删除目标。
- 删除前都在 minibuffer 用 `(y or n)` 确认，以 `y`（不区分大小写）开头才执行；
  取消回显 `Delete cancelled`。`C-g` 取消整个命令。
- 删除多个条目时若中途失败，已完成部分保留，列表仍会刷新，随后用 `Dish: ...`
  错误把失败暴露给用户。

## 5. 复制、重命名与创建目录

- 没有标记时，`C` 提示 `"Copy <name> to: "`（初值为当前名），`R` 提示
  `"Rename <name> to: "`（初值为当前名）；目标按当前 Dish 目录解析，也可直接输入
  绝对路径。复制到已存在目录时会把源文件的 basename 放进该目录。
- 有标记时，`C`/`R` 提示输入目标目录；所有标记条目以原 basename 复制/移动到该目录。
  目标目录必须已经存在，否则报 `Not a directory: ...`。
- 目标已存在时报 `Destination exists: ...`，不会静默覆盖；复制源和目标是同一路径时
  报 `Source and destination are the same`。重命名为原名回显 `No change`。
- 复制目录会递归复制内容；拒绝把目录复制进它自身（`cannot copy a directory into
  itself`）。复制符号链接时跟随链接目标；重命名符号链接只移动链接本身。
- `+` 读 `"Create directory: "`，在当前目录创建（相对名）或按绝对路径创建；目标已存
  在时报 `Already exists: ...`。
- 成功后回显 `Copied ...`、`Renamed ...`、`Created directory ...`，刷新列表并把
  point 放到对应条目上。

## 6. 刷新与排序

- `g` 重新读取目录项和文件属性；当前条目仍存在时 point 跟随它，否则夹到新列表中的
  有效条目行；标记只保留仍存在的条目。
- `s` 依次切换 `name -> time -> size -> name`。大小按字节升序，时间按
  `YYYY-MM-DD HH:MM` 升序，相同键按名字排序；排序只改变当前显示顺序，不写磁盘。
  回显 `Sort: <key>`。

## 7. Scheme API

业务函数使用显式参数，不读 minibuffer；交互包装负责提示与确认。入口与主要操作
（均从 `dish.scm` 导出）：

| 函数 | 契约 |
|---|---|
| `(dish-open path)` | 规范化路径并打开/复用 Dish buffer，返回 buffer id；不是目录时报 `Not a directory: ...`；回显 `Dish: <dir>`。 |
| `(dish-read-directory initial)` | 用 `completing-read-provider` 与文件路径候选读目录；初值为 `initial` 规范化并补上结尾分隔符的绝对路径；返回输入或选中的路径字符串，`C-g` 抛 `Quit`。 |
| `(dish-buffer?)` | 当前 buffer 是否为 `dish-mode`。 |
| `(dish-open-entry)` | 打开当前行文件或目录；目录交给 `dish-open`，文件走 `visit-file` + `set-auto-mode`。 |
| `(dish-up-directory)` | 打开父目录；根目录或非 Dish buffer 时回显并返回 `#f`。 |
| `(dish-refresh)` | 重新读取并刷新当前 Dish buffer，回显 `Refreshed <dir>`；非 Dish buffer 报错。 |
| `(dish-quit)` | 回到记录的 buffer/point 并杀掉当前 Dish buffer，回显 `Quit`。 |
| `(dish-mark)` / `(dish-unmark)` / `(dish-flag-delete)` | 设置 `*` / 清除 / 设置 `D` 标记并下移。 |
| `(dish-unmark-backward)` / `(dish-unmark-all)` / `(dish-toggle-marks)` | 清除上一行标记 / 清除全部 / 全量反转。 |
| `(dish-delete-flagged recursive)` | 删除所有 `D` 标记条目，返回删除数量；空列表回显 `No files marked` 并返回 `0`。 |
| `(dish-delete-marked recursive)` | 删除所有已标记条目（`*` 和 `D`）。 |
| `(dish-delete-entry name recursive)` | 删除当前目录下名为 `name` 的条目。 |
| `(dish-copy-entry name target)` | 复制单个条目到 `target`（已存在目录则放入其中）。 |
| `(dish-copy-names names target-directory)` / `(dish-copy-marked target-directory)` | 把多个条目复制到已存在目标目录。 |
| `(dish-rename-entry old-name new-name)` | 在当前目录内重命名单个条目。 |
| `(dish-rename-names names target-directory)` / `(dish-rename-marked target-directory)` | 把多个条目移动/重命名到已存在目标目录。 |
| `(dish-create-directory name)` | 创建目录并返回目标路径。 |
| `(dish-sort-cycle)` | 切换排序并返回新排序符号。 |
| `(dish-copy-filename-as-kill)` | 把当前条目名加入 kill ring，回显 `Killed <name>`；返回条目名。 |

交互包装为 `dish-interactive`（经 `dish-read-directory` 读目录）、`dish-delete-flagged-interactive`、
`dish-delete-current-interactive`、`dish-copy-current-interactive`、
`dish-rename-current-interactive`、`dish-create-directory-interactive`，分别注册为命令
`dish`、`dish-delete-flagged`、`dish-delete-current`、`dish-copy-current`、
`dish-rename-current`、`dish-create-directory`。

Buffer-local 读取器：`(dish-directory)`（规范化绝对路径）、`(dish-entries)`（当前条目
列表）、`(dish-marks)`（`(name . marker)` alist，marker 为 `"*"` 或 `"D"`）、
`(dish-sort)`（`name`/`time`/`size`）。条目向量为
`#(name is-directory is-symlink size mtime-text mode)`；辅助访问器为
`dish-entry-name`、`dish-entry-directory?`、`dish-entry-symlink?`、
`dish-entry-size`、`dish-entry-mtime`、`dish-entry-mode`，以及
`(dish-entry-path name-or-entry)`、`(dish-current-entry)`、`(dish-marked-entries)`。

## 8. 限制

- 没有插入子目录（`i`）、树状展开、wdired 批量改名、正则标记/批量改名、shell 命令
  （`!`）、chmod/touch/symlink 创建、预览/查看（`v`）或外部打开。
- 删除与移动不进入 buffer undo，也不提示保存；文件操作立即作用于磁盘。
- 目录列表不是实时视图；外部变化需要 `g`。文件操作失败通过错误回显暴露，不自动重试。
- 时间使用 UTC；符号链接复制会跟随目标。
- 复制/重命名多个标记条目要求目标目录已存在，且不自动创建目标目录树。
- 复制目录跟随符号链接且不检测环：目录中含符号链接环时 `C` 会一直递归到系统路径长度
  上限，报 IO 错误并在磁盘留下部分目录树。
- 重命名/复制的预检拒绝任何已存在的目标，因此在 Windows 等不区分大小写的文件系统上
  把 `a.txt` 重命名为 `A.TXT` 会报 `Destination exists`。

## 9. 试一下

- 交互：启动 TUI 后按 `C-x d`，直接 Enter 打开当前目录。
- 非交互演示：`target/debug/zako.exe --batch lisp/demo/dish.scm --dump-frame=text`
  会把当前目录渲染成一帧 Dish 列表：标记首个条目、按时间排序、mode line 显示
  `Dish`，并回显 `Dish demo: first entry marked, sorted by time`。
