# The look and the sound

[Manual](index.md)

Everything here goes into `~/.config/krt/config.toml` and changes as soon as you save.

## Colours

```toml
[screen]
mode = "mono"        # one colour, like an old terminal
phosphor = "amber"   # "green", "white" or any "#rrggbb"
```

With `mode = "color"` programs keep their colours and the phosphor is only used for plain text.
`"white"` is the most neutral then. Choose it if you read a lot of diffs: with one colour, red and green
only differ in brightness.

## Old machines

One line at the top of the file imitates a screen of the past:

```toml
machine = "vt220"
```

| | |
|---|---|
| `"ibm3278"` | Green, fades slowly |
| `"vt100"` | White, strongly curved |
| `"vt220"` | Amber |
| `"apple2"` | Green, coarse lines |
| `"ibm5153"` | The colour monitor of the first PCs |
| `"trinitron"` | A late, almost flat colour tube |

Settings under `[screen]` and `[effects]` are stronger than the machine, so remove those it should
decide.

## Examples

Calm, for a whole day of work:

```toml
[effects]
curvature = 0.1
scanlines = 0.2
glow = 0.25
persistence = 0
vignette = 0.15
```

A worn-out tube, which redraws all the time and needs power:

```toml
[effects]
curvature = 0.5
scanlines = 0.6
glow = 0.8
persistence = 0.7
noise = 0.3
flicker = 0.2
```

Everything off: set all effects to 0.

## Glass

```toml
[screen]
opacity = 0.8
```

The desktop shines through where nothing is lit. If the text looks blurred on a bright desktop, lower
`glow` to about 0.3 or raise `opacity`. Cells with a background colour of their own stay opaque. If
vim fills the screen with one, `:hi Normal ctermbg=NONE guibg=NONE` removes it.

Blurring what is behind is up to the desktop. KDE does it by itself, GNOME has no setting for it, and niri 26.04 or
newer needs this rule:

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

## Sound

```toml
[sound]
start = 0.3   # the tube is switched on
keys = 0.3    # each key
hum = 0.1     # the mains, while the window has the focus
```

The numbers are volumes from 0 to 1, and 0 is off. KRT makes the sounds itself and plays them with
`pw-cat`, `pacat` or `aplay`. The volume control of your desktop lists them as KRT. All keys
sound alike, so nobody can hear what you type. The hum plays all the time and costs a little power.
