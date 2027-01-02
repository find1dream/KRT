# 命令、提醒和新窗口

[使用手册](index.md)

## 让 KRT 认识你的命令

shell 需要告诉终端提示符和命令输出从哪里开始。fish 4 自带这个功能。zsh 请把下面这行加到 `~/.zshrc` 末尾，放在 starship 等提示符设置之后：

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
```

bash 5.1 以上请把这行加到 `~/.bashrc` 末尾：

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration bash)"
```

然后打开一个新窗口。其他终端不受影响。

## 有什么用

| 按键 | 作用 |
|---|---|
| Ctrl+Shift+↑、Ctrl+Shift+↓ | 跳到上一个、下一个提示符 |
| Ctrl+Shift+Y | 复制上一条命令的全部输出 |

在 tmux 里不起作用，因为屏幕内容由 tmux 自己绘制。

## 提醒

你在看别的窗口时，KRT 可以在长命令结束后提醒你。把这行写在配置文件最上方：

```toml
notify_after = 10   # 秒；0 为关闭
```

这需要 `notify-send` 程序，以及上面为 shell 添加的那一行。提醒会写明命令用了多久、是否失败，但不会写是哪条命令。

## 在同一目录打开新窗口

Ctrl+Shift+N 会再开一个窗口，目录和你正在使用的程序相同。这个功能不需要任何设置。
