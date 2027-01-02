# KRT — Kinescope Retro Terminal

English | [简体中文](docs/README.zh-CN.md) | [日本語](docs/README.ja.md)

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
| Shift+Insert, middle click | Paste the clipboard, paste the selection |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Text size |
| Shift+PageUp/PageDown/Home/End | Scroll |
| Ctrl+Shift+F | Search; Enter and Up go to older matches, Down to newer ones, Esc ends it |
| Ctrl+Shift+Space | Select with the keys of vim: move with `h j k l w b e 0 $ gg G`, select with `v`, `V` or Ctrl+V, copy with `y`, search with `/` and `n`; Esc ends it. The upper right corner shows the mode |
| Ctrl+Shift+O | Put a letter on every address, path and commit in view: typing it opens the address or copies the rest. Some have two letters, Esc cancels, and an address that the text does not show needs Enter. While selecting, `F` does the same and `f` always copies |
| Ctrl+Shift+Up, Ctrl+Shift+Down | Go to the previous or the next prompt [*](#commands) |
| Ctrl+Shift+Y | Copy the output of the last command [*](#commands) |
| Ctrl+Shift+N | Another window in the same directory |
| Ctrl+click | Open an address (Ctrl+Shift+click while a program uses the mouse) |
| Double click, triple click | Select a word, a line |
| Shift+mouse | Select text while a program uses the mouse |

The keys can be changed, see `[keys]` in the example configuration.

### Commands

KRT can find prompts, copy the output of a command, and notify you when a long one ends while
you look at another window. That is off by default: `notify_after = 10` announces those that took
10 seconds or more, with `notify-send`. The shell has to tell where commands begin. fish 4 does; for zsh add this to the end of
`~/.zshrc`, and for bash 5.1 or later the same with `bash` to `~/.bashrc`:

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
```

## Configure

Copy [`config.example.toml`](assets/config.example.toml) to `~/.config/krt/config.toml`.
Changes take effect as soon as you save the file; a mistake is shown in the window title. Every
effect has a strength from 0 to 1 and can be turned off:

```toml
[screen]
mode = "mono"        # or "color" to keep the colours of programs
phosphor = "green"   # "amber", "white" or "#rrggbb"

[effects]
curvature = 0
scanlines = 0.2
```

| Effect | Default | |
|---|---|---|
| `curvature` | 0.3 | Bulge of the glass; the mouse follows it |
| `scanlines` | 0.35 | Dark lines, aligned to the pixels of the monitor so text stays sharp |
| `glow` | 0.5 | Light around bright text |
| `persistence` | 0.3 | Old text fades instead of disappearing |
| `vignette` | 0.3 | Darker corners |
| `mask` | 0 | Red, green and blue stripes of a colour tube |
| `noise` | 0 | Moving grain; redraws the screen all the time |
| `flicker` | 0 | Unsteady brightness; redraws the screen all the time |

`machine = "vt220"` at the top of the file changes these defaults; remove the lines it should decide
from your file. The picture opens with the window and collapses when it closes, unless you set
`animation = false`.

KRT saves power while a laptop runs on its battery. `power_saving = true` at the top of the file
does so always, and `false` never. Persistence, glow, noise, flicker and the hum are off then, and
at most 30 pictures per second are drawn while there is output. Without it, the fading text is drawn 30 times per second for about a third of
a second after each change; then nothing is drawn until something changes again.

The same file sets the shell, font, window size, scrollback and banner. Except for the font, these
apply to new windows.

### Sound

Off unless you want it: the tube being switched on, every key, and the hum of the mains while
the window has the focus. Needs `pw-cat` (PipeWire), `pacat` or `aplay`.

```toml
[sound]
start = 0.5
keys = 0.5
hum = 0.2
```

### Transparency

With `opacity = 0.8` under `[screen]` the desktop shines through the glass. Text and glow stay
as bright as before, and cells with a background colour of their own stay opaque. Under X11, changing
it from 1 needs a new window.

Blurring what is behind the window is up to the desktop. KDE does it without further settings;
niri 26.04 or newer needs a rule in its configuration:

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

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
