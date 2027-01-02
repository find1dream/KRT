# KRT — Kinescope Retro Terminal

English | [简体中文](docs/README.zh-CN.md) | [日本語](docs/README.ja.md)

**Manual: <https://find1dream.github.io/KRT/>**

*Old glass, fast shell.*

A retro CRT terminal with warm phosphor, written in Rust. It looks like an old monitor and
works like a current terminal: vim, tmux and htop, 24-bit colour, Chinese and Japanese text
and input methods, and no redrawing while nothing changes.

![KRT showing amber text and program colours](image/color-amber.png)

## Colours

Any `#rrggbb` works as phosphor. Some examples:

| | | |
|---|---|---|
| ![Amber](image/amber.png) `"amber"` | ![Green](image/green.png) `"green"` | ![White](image/white.png) `"white"` |
| ![Blue](image/blue.png) `"#4db8ff"` | ![Red](image/red.png) `"#ff4433"` | ![Violet](image/violet.png) `"#c58cff"` |

With `mode = "color"` programs keep their colours and the phosphor is used for plain text:

| | | |
|---|---|---|
| ![Program colours with amber](image/color-amber.png) `"amber"` | ![Program colours with green](image/color-green.png) `"green"` | ![Program colours with white](image/color-white.png) `"white"` |

`machine` imitates a screen of the past, with everything still adjustable:

| | | |
|---|---|---|
| ![IBM 3278](image/machine-ibm3278.png) `"ibm3278"` | ![DEC VT100](image/machine-vt100.png) `"vt100"` | ![DEC VT220](image/machine-vt220.png) `"vt220"` |
| ![Apple II monitor](image/machine-apple2.png) `"apple2"` | ![IBM 5153](image/machine-ibm5153.png) `"ibm5153"` | ![Trinitron](image/machine-trinitron.png) `"trinitron"` |

## Features

- **The look**: curved glass, scanlines, glow, afterglow and darker corners; noise and
  flicker if you want them. Each effect is adjustable and can be turned off.
- **Any phosphor**: amber, green, white or a colour of your own, with program colours turned
  into brightness or kept as they are.
- **A full terminal**: 24-bit colour, mouse, scrollback that reflows when the window is
  resized, selection, clipboard (also over SSH through OSC 52) and bracketed paste.
- **Images and video on the phosphor**: programs such as `yazi`, `timg`, `kitten icat`,
  `chafa -f kitty` and `mpv --vo=kitty` draw real pictures, with scanlines and glow. They use
  the kitty graphics protocol.
- **Chinese, Japanese and emoji**: wide characters, system fonts chosen by locale, and input methods
  such as fcitx and IBus with the text shown at the cursor while you type it.
- **Finding things**: search the screen and its history, and open addresses with Ctrl and a click.
- **Light**: one program without a runtime, and no redrawing while nothing changes.
- **Careful**: no `unsafe` code in this repository, no terminal contents in logs, and programs
  cannot read your clipboard.

## Power use

Nothing is drawn while nothing changes, so a resting window uses no processor or GPU time.
With output, compared with Alacritty on the same desktop:

| | KRT | KRT, `power_saving` | Alacritty |
|---|---|---|---|
| At rest: processor, GPU | 0, 0 % | 0, 0 % | 0, 0 % |
| 5 lines per second: processor time per second | 16 ms | 3 ms | 3 ms |
| 5 lines per second: GPU load | 2 % | about 0 | about 0 |
| Fast output: processor time per second | 36 ms | 13 ms | 89 ms |
| Fast output: GPU load | 19 % | 1 % | 23 % |
| Graphics memory | 84 MB | 52 MB | 28 MB |
| Main memory | about 65 MB | about 65 MB | about 40 MB |

Fast output means up to 200 lines per second. KRT limits how often it draws, which is why it
can need less than a terminal without effects. Measured with Alacritty 0.17.0 on a GeForce RTX
5080 and a 3440x1440 monitor at 120 Hz under niri, one run of about 7 seconds each, while
another program also used the GPU: read the numbers as orders of magnitude. Watts were not
measured. The numbers are those of version 0.1.0.

## Install

KRT runs on Linux with Wayland or X11 and needs a Vulkan driver.

For x86_64, the [latest release](https://github.com/find1dream/KRT/releases/latest) has an archive
with the program, its desktop entry and an example configuration. It needs glibc 2.36 or newer, as
in Debian 12 or Ubuntu 24.04, and the libraries of the desktop: Wayland or X11, xkbcommon and the
Vulkan loader.

With Nix (flakes enabled):

```sh
nix run github:find1dream/KRT              # try it
nix profile install github:find1dream/KRT  # install it with its desktop entry
```

With Cargo and Rust 1.99 or newer, with a C linker, the Wayland or X11 libraries, xkbcommon
and the Vulkan loader installed:

```sh
git clone https://github.com/find1dream/KRT
cd KRT
cargo build --release
./target/release/krt
```

As a flake input, use `packages.<system>.default` or `overlays.default`.

Chinese, Japanese and other characters missing from the built-in font come from installed
fonts, for example Noto Sans CJK.

## Use

```
krt                      start your shell
krt -e htop              run a program
krt -d ~/src             start in a directory
krt -c other.toml        use another configuration file
```

A banner greets you for a second when KRT starts a shell; any key skips it.

| Keys | Action |
|---|---|
| Ctrl+Shift+C, Ctrl+Shift+V | Copy, paste |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Text size |
| Shift+PageUp, Shift+PageDown | Scroll |
| Ctrl+Shift+F | Search the screen and the history |
| Ctrl+Shift+Space | Select with the keys of vim |
| Ctrl+Shift+O | Open or copy an address, path or commit by typing its letter |
| Ctrl+Shift+Up, Ctrl+Shift+Down, Ctrl+Shift+Y | Go from prompt to prompt, copy the output of the last command (needs [a line for your shell](docs/manual/commands.md)) |
| Ctrl+Shift+N | Another window in the same directory |

**The [manual](docs/manual/index.md) has the rest**: selecting, images, old machines, glass and blur,
sounds, notifications, every setting and shortcut, and what to do when something is wrong.

## Configure

Put what you want to change into `~/.config/krt/config.toml`. Open windows change as soon as you save:

```toml
[screen]
mode = "mono"        # or "color" to keep the colours of programs
phosphor = "green"   # "amber", "white" or "#rrggbb"
opacity = 0.9        # glass

[effects]            # from 0, off, to 1
curvature = 0.2
glow = 0.3
```

Sounds, notifications, transparency, noise and flicker are off by default, and KRT saves power while a
laptop runs on its battery. [All settings](docs/manual/settings.md)

## Limits

KRT is young: version 0.2.0. It has no tabs or splits (use tmux), ligatures, sixel
images or blinking text. Windows and macOS are not supported. [`DECISIONS.md`](docs/DECISIONS.md) lists the smaller trade-offs.

Set `KRT_LOG=krt=debug` for diagnostics. Logs never contain terminal contents.

## Develop

Everything runs in a podman container:

```sh
scripts/dev scripts/check           # format, lints, tests
scripts/dev scripts/gui-smoke       # the real window under Wayland
scripts/dev scripts/gui-smoke-x11   # and under X11
scripts/dev scripts/images          # draw the pictures above again
```

See [`PLAN.md`](docs/PLAN.md) and [`DECISIONS.md`](docs/DECISIONS.md).

## Licence

GPL-3.0-or-later. The bundled IBM 3270 font has its own
[licence](assets/fonts/3270-LICENSE.txt).

Inspired by [cool-retro-term](https://github.com/Swordfish90/cool-retro-term); no code or
assets are taken from it.
