# zako 手册

这是 zako 的内置手册。按 `C-c h i` 随时回到这里，用 `n` / `p` 翻到下一节/上一节，
`RET` 跟随链接，`q` 返回原来的 buffer。

第一次使用，建议从“搜索”和“剪切环”看起：它们覆盖最常用的编辑动作。需要改 zako
本身时，直接跳到最后的“Hacking zako”。

## 使用 zako

- [搜索：在当前 buffer 里增量查找](isearch.md)
- [替换：query-replace 与 regexp](query-replace.md)
- [kill ring：剪切、复制与 yank](kill-ring.md)
- [虚拟内容：可编辑的显示文本层](virtual-content.md)
- [scm-mode：编辑 Scheme](scheme-mode.md)

## Hacking zako

这一部分收设计、架构、测试和各功能的实现说明，面向想改 zako 本身的读者。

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
