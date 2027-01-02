# KRT — Kinescope Retro Terminal

[English](../README.md) | 简体中文 | [日本語](README.ja.md)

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
| Shift+Insert、鼠标中键 | 粘贴剪贴板内容、粘贴选中的文本 |
| Ctrl+加号、Ctrl+减号、Ctrl+0 | 调整字号 |
| Shift+PageUp/PageDown/Home/End | 滚动 |
| Ctrl+Shift+F | 搜索；回车和 ↑ 找更早的，↓ 找更新的，Esc 结束 |
| Ctrl+Shift+Space | 用 vim 按键选择：`h j k l w b e 0 $ gg G` 移动，`v`、`V`、Ctrl+V 选择，`y` 复制，`/` 和 `n` 搜索，Esc 结束，右上角会显示当前模式 |
| Ctrl+Shift+O | 给屏幕上的网址、路径和提交号标上字母，按字母即可打开网址，或复制路径和提交号。目标多时是两个字母，Esc 取消；真实地址与文字不符的链接要再按回车才打开。选择时按 `F` 效果相同，按 `f` 则一律复制 |
| Ctrl+Shift+↑、Ctrl+Shift+↓ | 跳到上一个或下一个提示符 [*](#命令) |
| Ctrl+Shift+Y | 复制上一条命令的输出 [*](#命令) |
| Ctrl+Shift+N | 在同一目录打开新窗口 |
| Ctrl+单击 | 打开网址（程序占用鼠标时用 Ctrl+Shift+单击） |
| 双击、三击 | 选中一个词、一行 |
| Shift+鼠标 | 在程序占用鼠标时选择文本 |

快捷键可以自定义，见配置示例中的 `[keys]`。

### 命令

KRT 能在提示符之间跳转、复制一条命令的输出，还能在你看别的窗口时，用桌面通知告诉你长命令结束了。提醒默认关闭：设置 `notify_after = 10`，运行 10 秒以上的命令就会提醒（需要 `notify-send`）。这些功能要靠 shell 告诉终端命令从哪里开始。fish 4 自带这个功能；zsh 请在 `~/.zshrc` 末尾加上下面这行，bash（5.1 以上）则把 `zsh` 换成 `bash`，加到 `~/.bashrc`：

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
```

## 配置

把 [`config.example.toml`](../assets/config.example.toml) 复制到
`~/.config/krt/config.toml`。保存后立即生效；写错时，窗口标题会显示原因。每种效果的强度从 0 到 1，设为 0 即关闭：

```toml
[screen]
mode = "mono"        # 改成 "color" 可保留程序自己的颜色
phosphor = "green"   # 也可以是 "amber"、"white" 或 "#rrggbb"

[effects]
curvature = 0
scanlines = 0.2
```

| 效果 | 默认值 | 说明 |
|---|---|---|
| `curvature` | 0.3 | 玻璃的弧度，鼠标位置会随之校正 |
| `scanlines` | 0.35 | 暗色横线，与显示器像素对齐，文字保持清晰 |
| `glow` | 0.5 | 明亮文字周围的光晕 |
| `persistence` | 0.3 | 旧文字逐渐淡出，而不是立刻消失 |
| `vignette` | 0.3 | 四角变暗 |
| `mask` | 0 | 彩色显像管的红绿蓝条纹 |
| `noise` | 0 | 流动的噪点，会让屏幕一直重绘 |
| `flicker` | 0 | 亮度闪烁，会让屏幕一直重绘 |

在文件最上方写 `machine = "vt220"` 会换掉这些默认值；想让它决定的项目，请从文件里删掉。窗口打开时画面会展开，关闭时会收成一个亮点，不喜欢可以设置 `animation = false`。

笔记本用电池时，KRT 会自动省电。在文件最上方设置 `power_saving = true` 则一直省电，设为 `false` 则从不省电。
省电时会关闭余辉、辉光、噪点、闪烁和嗡鸣，有输出时每秒最多绘制 30 次。不省电时，每次画面变化后，淡出的文字会以每秒 30 次的频率
绘制约三分之一秒，之后直到下次变化都不再绘制。

shell、字体、窗口大小、回滚行数和开机画面也在这个文件里设置；除字体外，只对新窗口生效。

### 声音

默认关闭。可以打开三种声音：开机声、按键声，以及窗口有焦点时的电流嗡鸣。需要系统里有 `pw-cat`（PipeWire）、`pacat` 或 `aplay`。

```toml
[sound]
start = 0.5   # 开机
keys = 0.5    # 按键
hum = 0.2     # 嗡鸣
```

### 透明背景

在 `[screen]` 下设置 `opacity = 0.8`，桌面就会从玻璃后面透出来。文字和辉光的亮度不变，程序自己
设了背景色的地方仍然不透明。

窗口后面的模糊效果由桌面负责。KDE 不需要额外设置；niri 26.04 或更新版本需要在它的配置里加一条规则：

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

## 已知限制

KRT 还很年轻，目前是 0.2.0 版。它没有标签页和分屏（可以用 tmux），不支持连字、Sixel 图片和闪烁文字，也不支持 Windows 和 macOS。较小的取舍见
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
