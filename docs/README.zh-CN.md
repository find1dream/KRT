# KRT — Kinescope Retro Terminal

[English](../README.md) | 简体中文 | [日本語](README.ja.md)

**[使用手册](https://find1dream.github.io/KRT/manual/zh-CN/)**

*老玻璃，快终端。*

KRT 是一个用 Rust 编写的复古 CRT 终端，有着温暖的荧光。它看起来像一台老显示器，用起来却是
一个现代终端：vim、tmux、htop 都能正常使用，支持 24 位真彩色，支持中文和日文的显示与输入，
画面不变时也不会重绘。

![KRT 的琥珀色文字和程序颜色](../image/color-amber.png)

## 颜色

荧光色可以是任意 `#rrggbb`，例如：

| | | |
|---|---|---|
| ![琥珀色](../image/amber.png) `"amber"` | ![绿色](../image/green.png) `"green"` | ![白色](../image/white.png) `"white"` |
| ![蓝色](../image/blue.png) `"#4db8ff"` | ![红色](../image/red.png) `"#ff4433"` | ![紫色](../image/violet.png) `"#c58cff"` |

设置 `mode = "color"` 后，程序保留自己的颜色，荧光色只用于普通文字：

| | | |
|---|---|---|
| ![彩色模式，琥珀色文字](../image/color-amber.png) `"amber"` | ![彩色模式，绿色文字](../image/color-green.png) `"green"` | ![彩色模式，白色文字](../image/color-white.png) `"white"` |

`machine` 可以模仿老机器的屏幕，各项仍可自己调：

| | | |
|---|---|---|
| ![IBM 3278](../image/machine-ibm3278.png) `"ibm3278"` | ![DEC VT100](../image/machine-vt100.png) `"vt100"` | ![DEC VT220](../image/machine-vt220.png) `"vt220"` |
| ![Apple II 显示器](../image/machine-apple2.png) `"apple2"` | ![IBM 5153](../image/machine-ibm5153.png) `"ibm5153"` | ![Trinitron](../image/machine-trinitron.png) `"trinitron"` |

## 特性

- **复古画面**：弧面玻璃、扫描线、辉光、余辉和暗角；喜欢的话还可以加上噪点和闪烁。每种效果
  都能单独调节或关闭。
- **荧光颜色任选**：琥珀色、绿色、白色，或任何自定义颜色。程序自己的颜色可以转换成明暗，也可以
  原样保留。
- **完整的终端功能**：24 位真彩色、鼠标、随窗口宽度重新换行的回滚历史、文本选择、剪贴板
  （通过 OSC 52，在 SSH 里也能用）和括号粘贴模式。
- **荧光屏上的图片和视频**：`yazi`、`timg`、`kitten icat`、`chafa -f kitty`、`mpv --vo=kitty`
  等程序可以直接显示图片，同样带有扫描线和辉光。使用的是 kitty 图形协议。
- **中文、日文和表情**：支持宽字符和彩色表情，按系统语言选择字体；支持 fcitx、IBus 等输入法，正在输入的文字
  直接显示在光标处。
- **查找**：搜索屏幕和历史内容；按住 Ctrl 单击即可打开网址。
- **轻量**：只有一个程序，不依赖额外的运行环境；画面不变时不重绘。
- **谨慎**：本仓库没有 `unsafe` 代码，日志不记录终端内容，程序无法读取你的剪贴板。

## 功耗

画面不变时完全不绘制，所以静止的窗口不占用 CPU 和显卡。有输出时，与同一桌面上的 Alacritty 对比：

| | KRT | KRT，开启 `power_saving` | Alacritty |
|---|---|---|---|
| 静止：CPU、显卡 | 0、0% | 0、0% | 0、0% |
| 每秒 5 行：每秒占用的 CPU 时间 | 16 毫秒 | 3 毫秒 | 3 毫秒 |
| 每秒 5 行：显卡占用 | 2% | 约 0 | 约 0 |
| 快速输出：每秒占用的 CPU 时间 | 36 毫秒 | 13 毫秒 | 89 毫秒 |
| 快速输出：显卡占用 | 19% | 1% | 23% |
| 显存 | 84 MB | 52 MB | 28 MB |
| 内存 | 约 65 MB | 约 65 MB | 约 40 MB |

“快速输出”指每秒最多 200 行。KRT 会限制绘制频率，所以开销有时比没有特效的终端还低。测试环境：
Alacritty 0.17.0，GeForce RTX 5080，3440x1440、120 Hz 显示器，niri 桌面；每项只测一次，约 7 秒，期间
有其他程序也在使用显卡，因此数字只适合看量级。没有测量实际瓦数。以上是 0.1.0 版的数据。

## 安装

KRT 运行在使用 Wayland 或 X11 的 Linux 上，需要 Vulkan 驱动。

x86_64 可以从[最新版本](https://github.com/find1dream/KRT/releases/latest)下载压缩包，里面有程序、桌面菜单项和
配置示例。需要 glibc 2.36 或更新版本（如 Debian 12、Ubuntu 24.04），以及桌面环境的库：Wayland 或 X11、
xkbcommon 和 Vulkan loader。

使用 Nix（需启用 flakes）：

```sh
nix run github:find1dream/KRT              # 试用
nix profile install github:find1dream/KRT  # 安装，包含桌面菜单项
```

使用 Cargo：需要 Rust 1.99 或更新版本，并安装 C 链接器、Wayland 或 X11 的库、xkbcommon 和
Vulkan loader：

```sh
git clone https://github.com/find1dream/KRT
cd KRT
cargo build --release
./target/release/krt
```

作为 flake 输入时，使用 `packages.<system>.default` 或 `overlays.default`。

内置字体不包含中文、日文等字符，它们由系统中安装的字体显示，例如 Noto Sans CJK。

## 使用

```
krt                      启动你的 shell
krt -e htop              运行一个程序
krt -d ~/src             在指定目录中启动
krt -c other.toml        使用另一个配置文件
```

KRT 启动 shell 时会显示约一秒的开机画面，按任意键可以跳过。

| 按键 | 作用 |
|---|---|
| Ctrl+Shift+C、Ctrl+Shift+V | 复制、粘贴 |
| Ctrl+加号、Ctrl+减号、Ctrl+0 | 调整字号 |
| Shift+PageUp、Shift+PageDown | 滚动 |
| Ctrl+Shift+F | 搜索屏幕和历史 |
| Ctrl+Shift+Space | 用 vim 按键选择 |
| Ctrl+Shift+O | 按字母打开或复制屏幕上的网址、路径和提交号 |
| Ctrl+Shift+↑、Ctrl+Shift+↓、Ctrl+Shift+Y | 在提示符之间跳转、复制上一条命令的输出（需要[为 shell 加一行](manual/zh-CN/commands.md)） |
| Ctrl+Shift+N | 在同一目录打开新窗口 |

**其他内容都在[使用手册](manual/zh-CN/index.md)里**：选择、图片、老机器、透明和模糊、声音、提醒、全部设置和快捷键，以及遇到问题时怎么办。

## 配置

把想改的内容写进 `~/.config/krt/config.toml`，保存后，已打开的窗口立即变化：

```toml
[screen]
mode = "mono"        # 改成 "color" 可保留程序自己的颜色
phosphor = "green"   # 也可以是 "amber"、"white" 或 "#rrggbb"
opacity = 0.9        # 透明玻璃

[effects]            # 从 0（关闭）到 1
curvature = 0.2
glow = 0.3
```

声音、提醒、透明、噪点和闪烁默认关闭；笔记本用电池时，KRT 会自动省电。[全部设置](manual/zh-CN/settings.md)

## 已知限制

KRT 还很年轻，目前是 0.3.0 版。它没有标签页和分屏（可以用 tmux），不支持连字、Sixel 图片和闪烁文字，也不支持 Windows 和 macOS。较小的取舍见
[`DECISIONS.md`](DECISIONS.md)（英文）。

需要诊断信息时，设置环境变量 `KRT_LOG=krt=debug`。日志不会包含终端内容。

## 开发

所有工作都在 podman 容器中进行：

```sh
scripts/dev scripts/check           # 格式、lint、测试
scripts/dev scripts/gui-smoke       # 在 Wayland 下测试真实窗口
scripts/dev scripts/gui-smoke-x11   # 在 X11 下测试真实窗口
scripts/dev scripts/images          # 重新生成上面的图片
```

另见 [`PLAN.md`](PLAN.md) 和 [`DECISIONS.md`](DECISIONS.md)（均为英文）。

## 许可证

GPL-3.0-or-later。内置的 IBM 3270 字体有自己的[许可证](../assets/fonts/3270-LICENSE.txt)。

灵感来自 [cool-retro-term](https://github.com/Swordfish90/cool-retro-term)；没有使用它的代码和
素材。
