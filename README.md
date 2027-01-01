# KRT — Kinescope Retro Terminal

*Old glass, fast shell.*

A retro CRT terminal with warm phosphor, written in Rust. It looks like an old monitor and
works like a current terminal: vim, tmux and htop, 24-bit colour, Chinese and Japanese text
and input methods, and no redrawing while nothing changes.

![KRT showing text in amber](image/amber.png)

## Install

KRT runs on Linux with Wayland or X11 and needs a Vulkan driver.

With Nix:

```sh
nix run .          # try it
nix profile install .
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

| Keys | Action |
|---|---|
| Ctrl+Shift+C, Ctrl+Shift+V | Copy, paste |
| Shift+Insert, middle click | Paste the clipboard, paste the selection |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Text size |
| Shift+PageUp/PageDown/Home/End | Scroll |
| Double click, triple click | Select a word, a line |
| Shift+mouse | Select text while a program uses the mouse |

## Configure

Copy [`config.example.toml`](config.example.toml) to `~/.config/krt/config.toml`. Every
effect has a strength from 0 to 1 and can be turned off:

```toml
[screen]
mode = "mono"        # or "color" to keep the colours of programs
phosphor = "green"   # "amber", "white" or "#rrggbb"

[effects]
curvature = 0
scanlines = 0.2
```

### Colours

Any `#rrggbb` works as phosphor. Some examples:

| | | |
|---|---|---|
| ![](image/amber.png) `"amber"` | ![](image/green.png) `"green"` | ![](image/white.png) `"white"` |
| ![](image/blue.png) `"#4db8ff"` | ![](image/red.png) `"#ff4433"` | ![](image/violet.png) `"#c58cff"` |

With `mode = "color"` programs keep their colours and the phosphor is used for plain text:

| | | |
|---|---|---|
| ![](image/color-amber.png) `"amber"` | ![](image/color-green.png) `"green"` | ![](image/color-white.png) `"white"` |

Noise and flicker are off by default because they redraw the screen all the time.

Set `KRT_LOG=krt=debug` for diagnostics. Logs never contain terminal contents.

## Develop

Everything runs in a podman container:

```sh
scripts/dev scripts/check           # format, lints, tests
scripts/dev scripts/gui-smoke       # the real window under Wayland
scripts/dev scripts/gui-smoke-x11   # and under X11
scripts/dev scripts/images          # draw the pictures above again
```

See [`PLAN.md`](PLAN.md) and [`DECISIONS.md`](DECISIONS.md).

## Licence

GPL-3.0-or-later. The bundled IBM 3270 font has its own
[licence](assets/fonts/3270-LICENSE.txt).

Inspired by [cool-retro-term](https://github.com/Swordfish90/cool-retro-term); no code or
assets are taken from it.
