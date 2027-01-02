# 全部快捷键

[使用手册](index.md)

| 按键 | 作用 | 名称 |
|---|---|---|
| Ctrl+Shift+C | 复制 | `copy` |
| Ctrl+Shift+V、Shift+Insert | 粘贴 | `paste` |
| Ctrl+Shift+F | [搜索](select.md#搜索) | `search` |
| Ctrl+Shift+Space | [用 vim 按键选择](select.md#用-vim-按键) | `select` |
| Ctrl+Shift+O | [标签](select.md#标签) | `labels` |
| Ctrl+Shift+↑、Ctrl+Shift+↓ | [上一个、下一个提示符](commands.md) | `previous-prompt`、`next-prompt` |
| Ctrl+Shift+Y | [复制上一条命令的输出](commands.md) | `copy-output` |
| Ctrl+Shift+N | 在同一目录打开新窗口 | `new-window` |
| Ctrl+加号、Ctrl+减号、Ctrl+0 | 字号 | `zoom-in`、`zoom-out`、`zoom-reset` |
| Shift+PageUp、Shift+PageDown | 翻一页 | `page-up`、`page-down` |
| Shift+Home、Shift+End | 历史的开头、结尾 | `top`、`bottom` |

| 鼠标 | 作用 |
|---|---|
| 拖动、双击、三击 | 选择文字、一个词、一行 |
| 中键 | 粘贴选中的文字 |
| Ctrl+单击 | 打开网址 |
| 同时按住 Shift | 程序占用鼠标时，仍执行以上操作 |

## 自定义

在 `[keys]` 下用表格里的名称添加快捷键。原有的快捷键会保留；`"none"` 把按键还给程序：

```toml
[keys]
"alt+c" = "copy"
"f11" = "search"
"ctrl+shift+f" = "none"
```

- 修饰键是 `ctrl`、`alt` 和 `shift`。
- 按键可以是字符，或 `f1` 到 `f12`、`space`、`plus`、`enter`、`tab`、`backspace`、`escape`、`up`、`down`、`left`、`right`、`home`、`end`、`insert`、`delete`、`pageup`、`pagedown`。
- 写实际出现的字符：写 `ctrl+@`，不写 `ctrl+shift+2`。
- 只给下一个字母加重音的按键不能用。

选择模式里的按键不能修改。
