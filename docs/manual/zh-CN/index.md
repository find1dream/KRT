# KRT 使用手册

[English](../index.md) | 简体中文 | [日本語](../ja/index.md)

![琥珀色的 KRT](https://raw.githubusercontent.com/find1dream/KRT/main/image/color-amber.png)

1. 入门（本页）
2. [选择、搜索和标签](select.md)
3. [命令、提醒和新窗口](commands.md)
4. [图片和视频](images.md)
5. [外观和声音](look.md)
6. [全部设置](settings.md)
7. [全部快捷键](keys.md)
8. [遇到问题时](problems.md)

## 入门

按 [README](https://github.com/find1dream/KRT/blob/main/docs/README.zh-CN.md#安装) 安装后，从菜单启动，或运行 `krt`。
开机画面约显示一秒，按任意键可以跳过。之后它就和其他终端一样：里面运行你的 shell，shell 结束时窗口关闭。

```
krt                      启动你的 shell
krt -e htop              运行一个程序；-e 后面的内容都属于它
krt -d ~/src             在指定目录中启动
krt -c other.toml        使用另一个配置文件
```

第一天知道这些快捷键就够了：

| 按键 | 作用 |
|---|---|
| Ctrl+Shift+C、Ctrl+Shift+V | 复制、粘贴 |
| Ctrl+加号、Ctrl+减号、Ctrl+0 | 放大、缩小、恢复字号 |
| Shift+PageUp、Shift+PageDown | 翻看历史 |
| Ctrl+Shift+F | 搜索 |
| Ctrl+Shift+O | 按字母打开或复制屏幕上的目标 |

## 改成你喜欢的样子

KRT 读取 `~/.config/krt/config.toml`。这个文件一开始并不存在，新建一个，只写想改的内容：

```toml
[screen]
phosphor = "green"
opacity = 0.9

[effects]
curvature = 0.15
```

保存后，已打开的窗口立即变化。写错时，窗口标题会提示，并继续使用原来的设置。[外观和声音](look.md)里有可以直接复制的例子。

## 默认开启和关闭的功能

弧面玻璃、扫描线、辉光、余辉、开机画面和开窗动画默认开启。声音、提醒、透明、噪点和闪烁默认关闭，关闭时不消耗任何资源。笔记本用电池时，KRT 会自动省电。
