# When something is wrong

[Manual](index.md)

**A setting does nothing.** Look at the title of the window, which shows mistakes in the file. Lines
such as `power_saving` have to stand above the first `[section]`. The shell, scrollback, banner and window
size only apply to new windows.

**KRT does not start.** Start it from another terminal to see the reason. It needs a Vulkan driver;
`vulkaninfo` tells whether there is one.

**The text looks blurred.** Lower `glow`, and `curvature` too. With a transparent window, raise
`opacity`.

**Chinese or Japanese characters are missing or have the wrong shape.** Install a font such as
Noto Sans CJK. For the shape, set `fallback` under `[font]`, for example `["Noto Sans CJK JP"]`.

**The input method does not work.** Under Wayland the desktop has to support input methods, and under
X11 `XMODIFIERS` has to be set, for example to `@im=fcitx`. Input methods are off on purpose in the
selection mode.

**Emoji and the cursor do not match.** KRT shows a family or a flag as one picture two columns wide.
Some older programs count its parts and put the cursor too far to the right.

**No sound.** Look for KRT in the volume control of your desktop while you type. `pw-cat`, `pacat` or
`aplay` has to be installed.

**Copying the output of a command or jumping to prompts does nothing.** The shell needs
[one more line](commands.md), and a new window after that. It does not work inside tmux.

**No notifications.** They are off by default, see [Notifications](commands.md#notifications).

**The background is transparent but not blurred.** That is up to the desktop, see [Glass](look.md#glass).

**Something else.** Start `KRT_LOG=krt=debug krt` from another terminal and
[report](https://github.com/find1dream/KRT/issues) what it prints. It contains no text from the terminal.

## Not supported

Tabs and splits (use tmux or your window manager), ligatures, sixel images, blinking text, Windows and
macOS.
