# zako 文档

这是 zako 的内置文档，分为**教程**和**手册**两部分。

- **教程**面向新手：先讲清 frame、window、buffer、Scheme 与扩展这些核心概念，再
  覆盖核心编辑操作和用 Scheme 定制 zako。
- **手册**用于快速查阅：原语和 Scheme 函数的 API、内置命令、默认键位、
  各功能的规则，以及想改 zako 本身时需要的架构与实现说明。

按 `C-c h i` 随时回到这一页。用 `n` / `p` 翻到下一节/上一节，`u` 回到上一层，
`Enter` 跟随链接，`Tab` / `S-Tab` 跳到下一个/上一个链接，`g` 按名字跳转，
`l` 返回上一节点，`s` 在节点内搜索，`q` 返回原来的 buffer。

## 教程

第一次使用请按顺序阅读：

- [开始使用：核心概念与第一次编辑](tutorial-start.md)
- [核心编辑：移动、选择、搜索与窗口](tutorial-editing.md)
- [Scheme 与扩展：scm-mode、求值与配置](tutorial-extend.md)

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
