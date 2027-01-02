# All settings

[Manual](index.md)

The file is `~/.config/krt/config.toml`, or what you name with `krt -c FILE`. Every line can be left
out. The [example file](https://github.com/find1dream/KRT/blob/main/assets/config.example.toml) has all of
them with their defaults.

Changes take effect when you save, except for those marked *new*, which only apply to new windows.

## At the top of the file

These lines have to come before the first `[section]`.

| Setting | Default | |
|---|---|---|
| `machine` | none | Old screen to imitate, see [the look](look.md#old-machines) |
| `shell` | `[]` | Program and arguments to run instead of your shell, such as `["fish", "-l"]` (*new*) |
| `scrollback` | `10000` | Lines kept above the screen, up to 1000000 (*new*) |
| `banner` | `true` | Greeting when a shell starts (*new*) |
| `animation` | `true` | The picture opens with the window and collapses when it closes |
| `power_saving` | `"battery"` | `true`, `false`, or only while the computer runs on its battery |
| `notify_after` | `0` | Seconds after which the end of a [command](commands.md) is announced; 0 is off |

10 000 lines of usual output take about 11 MB of memory. A million lines take 1 GB, or more than twice
that if all of them are full.

## `[window]`

| Setting | Default | |
|---|---|---|
| `columns`, `rows` | `100`, `30` | Size in characters (*new*) |

## `[font]`

| Setting | Default | |
|---|---|---|
| `family` | IBM 3270, included | An installed font, such as `"JetBrains Mono"` |
| `size` | `20` | Size of the text |
| `fallback` | `[]` | Fonts to try first for characters the main one lacks, such as `["Noto Sans CJK JP"]` |

Chinese and Japanese share characters that look different. Your locale decides which form you see;
`fallback` overrides it.

## `[screen]`

| Setting | Default | |
|---|---|---|
| `mode` | `"mono"` | `"color"` keeps the colours of programs |
| `phosphor` | `"amber"` | `"green"`, `"white"` or `"#rrggbb"` |
| `opacity` | `1.0` | Less lets the desktop shine through. Under X11, changing it from 1 needs a new window |

## `[effects]`

Strengths from 0, which is off, to 1.

| Setting | Default | |
|---|---|---|
| `curvature` | `0.3` | Bulge of the glass; the mouse follows it |
| `scanlines` | `0.35` | Dark lines |
| `glow` | `0.5` | Light around bright text |
| `persistence` | `0.3` | Old text fades instead of disappearing |
| `vignette` | `0.3` | Darker corners |
| `mask` | `0` | Red, green and blue stripes of a colour tube |
| `noise` | `0` | Moving grain; redraws all the time |
| `flicker` | `0` | Unsteady brightness; redraws all the time |

## `[sound]`

Volumes from 0, which is off, to 1: `start`, `keys` and `hum`, see [the sound](look.md#sound).

## `[keys]`

Your own shortcuts, see [All shortcuts](keys.md#your-own).

## Using less power

Nothing is drawn while nothing changes, so a resting window needs no processor or GPU time. To
need less while you work:

1. `power_saving = true` helps most. It turns off persistence, glow, noise, flicker and the hum, and draws
   at most 30 pictures per second.
2. If you want to keep the glow, set only `persistence = 0`. Then a change is drawn once and not for a
   third of a second.
3. Keep `noise`, `flicker` and `hum` at 0.
4. A blurred background makes the desktop work whenever something moves behind the window.
