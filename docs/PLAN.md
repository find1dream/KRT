# KRT plan

Kinescope Retro Terminal: a GPU terminal for everyday use that looks like an old CRT.
Old glass, fast shell.

## Requirements

- Linux on Wayland and X11. Platform-specific code stays in few places so Windows and
  macOS can follow, but nothing is built for them now.
- Pure Rust, no `unsafe` in this repository, light: one process, one static-ish binary,
  no async runtime. System libraries loaded at runtime (Wayland, X11, xkbcommon, Vulkan)
  are unavoidable.
- Own escape-sequence parser, grid, scrollback and key encoding.
- vim, tmux, htop and fish are usable. Truecolor, wide characters, scrollback with
  reflow, selection, clipboard, mouse reporting, bracketed paste.
- Chinese and Japanese display and input through the system input method, with preedit
  shown at the cursor.
- CRT effects, each adjustable and removable: curvature, scanlines, glow, persistence,
  vignette, noise, flicker.
- Monochrome phosphor mode (amber `#FFB000` by default, green `#33FF66`, or any colour)
  and full-colour mode.
- `power_saving`: cheap effects only, at most 30 frames per second.
- No redraw while nothing changes. Noise and flicker are off by default.
- TOML configuration. Skippable power-on banner drawn by KRT, never sent through the PTY.
- Development and checks run in podman. `flake.nix` packages the program for Nix.

## Not in version 1

Tabs, splits, Windows/macOS builds, ligatures and complex-script shaping, image
protocols, plugins, a settings window, the kitty keyboard protocol, colour emoji
(emoji are drawn in the text colour), SGR blink (drawn steady), audible bell. Version 2 below has images and
colour emoji.

## Acceptance examples (never change these)

All live in `tests/acceptance.rs`.

| # | Input | Expected | Slice |
|---|---|---|---|
| 1 | Feed `\x1b[31mKRT\x1b[0m` to an 80x24 terminal | First three cells are `KRT` with the red colour attribute; cursor at row 0, column 3 | 1 |
| 2 | Run `sh -c 'stty size'` in a 100x30 terminal | Screen shows `30 100` | 1 |
| 3 | Render off-screen with every effect off; then with glow on | Off: identical, pixel for pixel, to the plain text render. Glow: background pixels around glyphs become brighter | 7 |
| 4 | Invalid UTF-8 and truncated escape sequences | No crash, invalid bytes become U+FFFD, following text is normal | 1 |
| 5 | `--config` names a file with a syntax error | Non-zero exit; the message has the file name and line number | 2 |
| 6 | The requested shell does not exist | Non-zero exit with a readable message, no empty window | 2, 4 |
| 7 | Feed `中文かな` | Uses 8 columns, cursor at column 8 | 1 |
| 8 | Input method preedit `ni`, then commit `你` | The PTY receives exactly `E4 BD A0` | 5 |
| 9 | Feed `\x1b[=5u` | No visible character | 1 |
| 10 | Animated effects off and persistence faded out | No further redraw is requested | 7 |

Examples not yet implemented are added by their slice; before completion all ten must be
enabled and pass.

## Modules

One package: library `krt` plus a thin binary.

| Module | Responsibility | IO |
|---|---|---|
| `vt` | `Parser`: bytes → `Action` (print, control, CSI, ESC, OSC). Bounded buffers | no |
| `term` | `Terminal`: applies actions to grids, modes, scrollback, tab stops, selection; collects replies and events | no |
| `input` | `Key`/`Modifiers` → bytes, mouse → bytes, paste framing, IME state | no |
| `config` | TOML → validated `Config` | file read at the edge |
| `cli` | Argument parsing | no |
| `theme` | `Color` attribute → RGB, phosphor mapping | no |
| `geometry` | Cell/pixel layout, curvature mapping and its inverse | no |
| `frame` | Decides when the next frame is due | no |
| `pty` | Spawns the child; reader, writer and waiter threads | yes |
| `font` | Font lookup, fallback, glyph rasterization | yes |
| `render` | Scene (instances from a `Terminal`), atlas, GPU passes, WGSL | yes |
| `clipboard` | Clipboard thread | yes |
| `graphics` | Kitty images: commands, decoding, animation, where they are in the text | no |
| `session` | A program and its terminal: budgets for output, end of the program | through `pty` |
| `bar` | The line for searching and for the address of a link | no |
| `banner`, `tube` | What is shown when the window opens and closes | no |
| `watch` | Changes of the configuration file and the power supply | yes |
| `open` | Starts `xdg-open` | yes |
| `app` | winit event loop that connects everything | yes |

### Core types

- `Size { cols, rows }`, at least 2x1 so wide characters fit, built by a clamping constructor.
- `Color::{Default, Indexed(u8), Rgb(u8, u8, u8)}`; `Cell { c, fg, bg, flags, extra }`.
  The cell after a wide character carries `WIDE_SPACER`.
- `Row { cells, wrapped }`; `wrapped` drives reflow and copying.
- `Level(f32)`: effect strength, always within `0..=1`.
- `Wake::{Idle, At(Instant), Now}`: when the next frame is needed.

### Data flow and limits

- PTY reader thread → bounded channel → UI thread: parser → terminal → scene → GPU.
  One pending wakeup at a time. Each loop turn parses at most a fixed time budget, then
  handles input and drawing, so a flood of output cannot starve Ctrl+C.
- UI thread → byte-capped queue → PTY writer thread. A paste
  that does not fit is refused as a whole and logged; replies that do not fit are dropped.
- A waiter thread reports child exit. Output is then drained until EOF or a short
  deadline, because a background process may keep the PTY open. On close the receiver is
  dropped and the child is hung up; threads are never joined without a limit.
- The clipboard lives on its own thread; a hung clipboard owner cannot block the UI.
- System fonts are scanned on a background thread; affected glyphs appear when it is done.
- Limits: combining marks per cell, OSC size, title length, repeat counts (clamped to the
  screen), reply buffer, scrollback lines.

### Terminal compatibility

`TERM=xterm-256color`, `COLORTERM=truecolor`. Required: DA1/DA2, DSR/CPR, DECRQM,
XTVERSION, OSC 0/2 titles, OSC 4/10/11 queries, OSC 52 write, alternate screen
(47/1047/1049), scroll regions, origin and insert mode, tab stops, DEC line drawing,
background-colour erase, REP, DECSCUSR, application cursor keys, focus events,
mouse 1000/1002/1003 with SGR 1006, bracketed paste, synchronized output 2026 (with a
timeout). Titles are stripped of controls and never reported back. Pasted text is
stripped of ESC and other controls except tab and newline. The cursor never blinks.

### Render passes

Textures are 8-bit sRGB (16-bit float for the afterglow), so blending and filtering happen in linear light.

1. Text: backgrounds, glyphs, cursor, decorations.
2. Persistence (if enabled): `max(text, previous * decay - floor)`, one texture changed by blending.
   The old image counts as lit until the moment it changes. The last frame of a fade
   clears the history, so nothing can stay behind.
3. Glow (if enabled): downsample, horizontal blur, vertical blur.
4. Composite: curvature, glow, scanlines, vignette, noise, flicker. With all effects off
   it copies texels exactly (example 3 compares against the text pass on its own).

Frames are drawn only on `RedrawRequested`; occluded, outdated, lost and timed-out
surfaces are handled. Atlas full → clear and refill. A lost GPU is opened again. Monochrome mode guarantees a minimum
foreground/background contrast.

## Errors

Each IO module has a `thiserror` enum (`ConfigError`, `PtyError`, `FontError`,
`RenderError`). The binary uses `anyhow` for context. Configuration errors and a shell
that cannot start are detected before a window is created. Malformed terminal output is
never an error. Exit status: 0 normally, 1 on failure, 2 for bad arguments.

## Slices

CI, lints and the pre-commit hook exist from the first commit.

- [x] 1. **Terminal core and PTY.** `vt`, `term`, `pty`. Examples 1, 2, 4, 7, 9. Runnable
  end to end as `cargo run --example headless -- CMD`, which prints the final screen.
- [x] 2. **CLI and configuration.** Examples 5, 6.
- [x] 3. **Text rendering.** `theme`, `geometry`, `font`, text pass, tested off-screen.
- [x] 4. **Window.** `app`, keyboard, resize, shutdown. Smoke test under headless sway;
  example 6 is checked again with the real program.
- [x] 5. **Input method.** IME with preedit. Example 8, through a raw-mode PTY.
- [x] 6. **Mouse, selection, clipboard, scrollback navigation.**
- [x] 7. **CRT effects and frame scheduling.** Examples 3, 10; idle frames are also
  counted in the real program under sway.
- [x] 8. **Polish.** Banner, font zoom, scale changes, README, icon, desktop entry.
- [x] 9. **Packaging and release review.** `flake.nix` with the runtime libraries wrapped
  and a launch test; full codebase review; audit, machete, mutants; measurements.

## Version 2

Agreed with the user on 2027-01-01, in this order; everything is for everyday comfort.

0. A transparent background, blurred by the desktop. Small, so it comes before placing images.
1. Images through the kitty graphics protocol, which also lets `mpv --vo=kitty` play video.
2. Configuration that takes effect at once; power saving that follows the battery.
3. Drawing only what changed; less graphics memory.
4. Presets that imitate real machines, power-on and power-off animations, a shadow mask.
5. Searching the scrollback, opening links, colour emoji.
6. Releases to download, AUR, nixpkgs.

Still not planned: tabs, splits, Windows and macOS.

### Transparency

- [x] 15. **Transparent glass.** `opacity` for the background from 0 to 1, default 1. Text,
  glow and images keep their full brightness; cells with a background colour of their own stay
  opaque. The corners outside the curved glass stay as they are. Blur is done by the desktop:
  requested through winit where it can (KDE), through a window rule in niri. At an opacity of
  1 nothing changes, also not in cost.

### Images

Specification: <https://sw.kovidgoyal.net/kitty/graphics-protocol/>, read on 2027-01-01.

`graphics` is core logic without IO: it parses commands, decodes pixels and keeps images
within a memory limit. Placements are anchored to lines of the grid, so that they scroll and
reflow with the text. Images pass through the phosphor and the CRT effects like text.

- [x] 10. **Receiving images.** APC strings in `vt`; transmission of RGB, RGBA and PNG, also
  compressed and in chunks; queries; replies; memory limit; the window size in pixels
  (`CSI 14 t`, `CSI 16 t`, `TIOCGWINSZ`). Data inside the escape code only.
- [x] 11. **Placements.** Display, cursor movement, scrolling, scrollback, erasing, reflow,
  deletion.
- [x] 12. **Drawing.** GPU textures, source rectangles, scaling, stacking order, phosphor.
- [x] 13. **Placeholders and feature queries**, for tmux and programs that redraw text.
- [x] 14. **Animation.**

### Comfort

- [x] 16. **Live configuration and battery.** Saving the file changes open windows; mistakes
  keep the old settings. `power_saving = "battery"`.

### Less work

- [x] 17. **Drawing only what changed.** Rows of the picture that stay the same are not drawn
  again, through all passes; the result is identical to drawing everything.

### The machine

- [x] 18. **Machines.** `machine` imitates a screen of the past by other defaults; `mask` adds the
  stripes of a colour tube.
- [x] 19. **Switching on and off.** The picture opens with the window and collapses when it
  closes.

### Finding things

- [x] 20. **Search.** Ctrl+Shift+F looks through the screen and the history.
- [x] 21. **Links.** Addresses in the text and links made by programs (OSC 8) open with Ctrl and
  a click.
- [x] 22. **Colour emoji**, or shades of the phosphor on a screen with one colour. Emoji made of
  several characters, such as flags, are shown as their parts.

### Releases

- [x] 23. **Archives to download.** A tag `v*` makes a draft release with a program that runs on
  distributions with glibc 2.36 or newer. Publishing it, AUR and nixpkgs are up to the user.

## Version 3

Agreed with the user on 2027-01-02. Selecting comes first, as it was asked for in detail.

- [x] 24. **Selecting with the keyboard.** Ctrl+Shift+Space as in Alacritty, then the keys of
  vim: moving, `v`, `V`, Ctrl+V, `y`, `/`, `?`, `n`, `N`.
- [x] 25. **Shortcuts of your own** in the configuration.
- [x] 26. **Labels** for addresses, paths and commits in the view, as in Vimium: `f` copies,
  `F` opens addresses and copies the rest, and so does Ctrl+Shift+O without the mode.
- [x] 27. **Emoji made of several characters** as one, with the width programs expect.
- [x] 28. **Sound**: switching on, a hum and keys, made by the program, off by default.
- [x] 29. **A manual.** One page per topic for people who use KRT: first steps, selecting and
  searching, images, looks, every setting, shortcuts, problems. English, Chinese and Japanese;
  Markdown in the repository that GitHub Pages shows as a site. The README becomes shorter.
- [x] 30. **Commands.** Shells say where prompts and output begin (OSC 133). Shortcuts go to the
  previous and the next prompt and copy the output of the last command. Marks follow their text
  when the window gets another size and are forgotten with it. Snippets for zsh and bash are
  included; fish does it by itself. Without marks nothing changes.
- [x] 31. **Long commands tell when they end.** A desktop notification if a command took longer than
  a time that can be set and the window does not have the focus. It names the duration and whether
  the command failed, never the command or anything else that programs wrote.
- [x] 32. **New window in the same directory.** A shortcut starts another KRT in
  the directory of the program in the foreground, which the system knows. The shell does not
  have to help, and output cannot pretend anything.
