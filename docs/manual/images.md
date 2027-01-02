# Images and video

[Manual](index.md)

KRT draws real pictures, and they get scanlines, glow and the colour of the phosphor like
everything else. Programs need the graphics protocol of kitty:

```sh
yazi                          # a file manager with previews
chafa -f kitty picture.png
timg -p kitty picture.png
kitten icat picture.png
mpv --vo=kitty video.mp4      # q ends it
```

Pictures scroll with the text, stay in the history and go away with `clear`.

With `mode = "mono"`, the default, a picture has only shades of the phosphor. For its own colours:

```toml
[screen]
mode = "color"
```

## In tmux

tmux only passes pictures on if you allow it in `~/.tmux.conf`:

```
set -g allow-passthrough on
```

The program has to support tmux as well; `yazi`, `chafa` and `kitten icat` do.

## Limits

- Sixel, the older protocol, is not supported.
- Programs have to send the picture itself. KRT does not open files that a program names, so that a
  program on another computer cannot find out which files you have.
- All pictures together take at most 256 MB; the oldest ones are dropped. One side can have
  10 000 pixels.
- Video redraws the screen all the time and needs more power.
