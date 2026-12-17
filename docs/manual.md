# zako 手册

第一次使用 zako？按 `n` 打开新手教程。教程按页讲解，一步一步带你操作，不需要先记住任何按键。

需要查资料时，把光标移到下面的链接上按 `Enter` 打开，按 `q` 关闭手册。

## 教程

- [新手教程：从第一次打开到扩展 zako](tutorial.md)
- [Steel Scheme 入门：Lisp 的思考方式与扩展 zako](scheme-tutorial.md)

## 手册

### API 参考

- [原语参考：Rust 暴露给 Scheme 的原语](reference-primitives.md)
- [命令参考：内置命令、键位、keymap 与 minibuffer](reference-commands.md)
- [Scheme 用户态 API：缓冲区、模式、Hook、文件、任务与扩展](reference-scheme-api.md)

### 功能指南

- [搜索：在当前 buffer 里增量查找](isearch.md)
- [替换：query-replace 与 regexp](query-replace.md)
- [kill ring：剪切、复制与 yank](kill-ring.md)
- [虚拟内容：可编辑的显示文本层](virtual-content.md)
- [Dish：类 dired 的目录编辑器](dish.md)
- [scm-mode：编辑 Scheme](scheme-mode.md)

### 实现与架构

这一部分面向想修改 zako 本身或理解内部约束的读者。

- [zako 的设计](design.md)
- [架构：边界、Model/View 与客户端](architecture.md)
- [语言架构：tree-sitter、query/consumer 与 LSP](language-architecture.md)
- [测试策略：原语、命令与显示](testing.md)
- [协作模型：单会话、CLI 与私有 context buffer](collaboration.md)
- [搜索实现](isearch-internals.md)
- [替换实现](query-replace-internals.md)
- [kill ring 实现](kill-ring-internals.md)
- [虚拟内容实现](virtual-content-internals.md)
- [scm-mode 实现](scm-mode-internals.md)
