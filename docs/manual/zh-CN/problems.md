# 遇到问题时

[使用手册](index.md)

**设置没有效果。** 看窗口标题，文件里的错误会显示在那里。`power_saving` 这类设置必须写在第一个 `[段落]` 之前。shell、回滚行数、开机画面和窗口大小只对新窗口生效。

**KRT 无法启动。** 从另一个终端启动，可以看到原因。KRT 需要 Vulkan 驱动，运行 `vulkaninfo` 可以检查是否已安装。

**文字发晕。** 调低 `glow`，也可以调低 `curvature`。窗口透明时，调高 `opacity`。

**中文或日语缺字，或字形不对。** 安装 Noto Sans CJK 等字体。字形不对时，在 `[font]` 下设置 `fallback`，例如 `["Noto Sans CJK SC"]`。

**输入法不能用。** Wayland 下需要桌面支持输入法；X11 下需要设置 `XMODIFIERS`，例如 `@im=fcitx`。选择模式里会特意关闭输入法。

**有 emoji 时光标位置不对。** KRT 把家庭、国旗这类 emoji 显示成一个，占两格。有些老程序会分别计算各个部分，光标就会偏右。

**没有声音。** 打字时在桌面的音量面板里找 KRT，检查音量。系统里需要有 `pw-cat`、`pacat` 或 `aplay`。

**复制命令输出或跳转提示符没有反应。** shell 需要[多加一行](commands.md)，然后打开新窗口。在 tmux 里不起作用。

**没有提醒。** 提醒默认关闭，见[提醒](commands.md#提醒)。

**背景透明但不模糊。** 模糊由桌面负责，见[玻璃](look.md#玻璃)。

**其他问题。** 从另一个终端运行 `KRT_LOG=krt=debug krt`，把输出的内容[报告给我们](https://github.com/find1dream/KRT/issues)。其中不包含终端里的文字。

## 不支持的功能

标签页和分屏（请用 tmux 或窗口管理器）、连字、Sixel 图片、闪烁文字、Windows 和 macOS。
