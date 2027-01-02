# KRT manual

English | [简体中文](zh-CN/index.md) | [日本語](ja/index.md)

![KRT in amber](https://raw.githubusercontent.com/find1dream/KRT/main/image/color-amber.png)

1. First steps (this page)
2. [Selecting, searching and labels](select.md)
3. [Commands, notifications and new windows](commands.md)
4. [Images and video](images.md)
5. [The look and the sound](look.md)
6. [All settings](settings.md)
7. [All shortcuts](keys.md)
8. [When something is wrong](problems.md)

## First steps

Install KRT as the [README](https://github.com/find1dream/KRT#install) describes and start it
from your menu or with `krt`. A banner greets you for a second; any key skips it. After that it
is a terminal like others: your shell runs in it, and the window closes when the shell ends.

```
krt                      start your shell
krt -e htop              run a program; everything after -e belongs to it
krt -d ~/src             start in a directory
krt -c other.toml        use another configuration file
```

These shortcuts are enough for the first day:

| Keys | Action |
|---|---|
| Ctrl+Shift+C, Ctrl+Shift+V | Copy, paste |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Larger, smaller, usual text |
| Shift+PageUp, Shift+PageDown | Scroll through the history |
| Ctrl+Shift+F | Search |
| Ctrl+Shift+O | Open or copy something in view by typing its letter |

## Make it yours

KRT reads `~/.config/krt/config.toml`. It does not exist at first; make one with the lines you
want to change:

```toml
[screen]
phosphor = "green"
opacity = 0.9

[effects]
curvature = 0.15
```

Save it, and open windows change at once. If there is a mistake, the title of the window says
so and the old settings stay. [The look and the sound](look.md) has examples to copy.

## What is on and what is off

Curved glass, scanlines, glow, afterglow, the banner and the opening picture are on. Sounds,
notifications, transparency, noise and flicker are off until you turn them on, and cost nothing
until then. While a laptop runs on its battery, KRT saves power by itself.
