# Decisions

1. **Licence: GPL-3.0-or-later.** Chosen with the user. cool-retro-term is a reference for
   ideas and looks only; no code, shader or asset is copied or translated.
2. **Podman for development, Nix only for packaging.** Requested by the user. The image
   includes lavapipe (software Vulkan) and headless sway/Xvfb, so GPU and window code is
   testable without a GPU or display.
3. **Dependencies** (versions checked on crates.io, 2027-01-01):
   - `winit` 0.30 — window, keyboard, IME. 0.31 is still a beta.
   - `wgpu` 31, Vulkan backend only — safe API and WGSL; Metal/DX12 can be enabled later.
     `glow` would be smaller but needs `unsafe` for every call.
   - `swash` — glyph rasterization in Rust. `fontdb` — system font lookup.
   - `portable-pty` — becoming session leader with a controlling terminal needs
     `pre_exec`, which is `unsafe`; this crate wraps it and also supports Windows/macOS.
     This replaces the `rustix` idea from the initial discussion.
   - `arboard` — clipboard and primary selection with a safe API on Wayland and X11.
   - `toml` + `serde` — configuration with line numbers in errors.
   - `lexopt` — tiny argument parser; there are only a handful of flags.
   - `unicode-width` — column widths. `unicode-normalization` — draws decomposed kana and
     accents (e.g. file names from macOS) with the composed glyph.
   - `bytemuck` (GPU structs as bytes), `pollster` (block on wgpu setup), `thiserror`,
     `anyhow`, `tracing`, `tracing-subscriber`; `proptest` for tests.
4. **Threads, no async runtime.** Three blocking PTY threads and one UI thread are enough.
5. **Monochrome is resolved on the CPU** in `theme`, not in a shader, so "effects off" is
   an exact copy and the mapping is unit-testable. Default mode is monochrome amber.
6. **Bundled font: IBM 3270** (BSD-3-Clause, OFL for parts; see `assets/fonts`). It starts
   without scanning system fonts; they are scanned only when a glyph is missing or the
   user configures a family. Chinese/Japanese glyphs come from system fonts, ordered by
   locale so each language gets its own glyph shapes.
7. (Replaced by 62.) **Emoji are drawn in the text colour** from the glyph's coverage. This fits a phosphor
   screen and keeps one single-channel atlas.
8. **OSC 52 can write but not read the clipboard.** Reading would let any program or
   remote host take clipboard contents.
9. **Text is never written to logs.**
10. **The PTY writer is never dropped** (`src/pty.rs`). portable-pty writes a newline and
    EOF when its writer is dropped; closing the window would then run a half-typed command.
    Safe Rust offers no other handle to the master side. Cost: one file descriptor until the
    process exits, which follows directly because KRT runs one program per process. This must
    be revisited before tabs are added.
11. **Shrinking the window can cut text below the cursor** on the primary screen when the
    cursor is high up. Keeping the cursor visible has priority; xterm behaves the same.
12. **Growing the window pulls lines back from the scrollback**, also above a cleared
    screen, as other terminals with reflow do.
13. **Application keypad mode is not implemented.** With Num Lock on, xterm also sends plain
    digits; without it the keypad acts as cursor keys. Nothing common depends on more.
14. **Bold and italic are derived from the regular face**, so every font has them and only
    one face is loaded.
15. **Pasted line ends become carriage returns**, also in bracketed paste, like xterm. All
    other control characters except tab are removed.
16. **GPU tests share one Vulkan connection per process.** libvulkan 1.4 in the image crashes
    sporadically (4 of 40 runs) in its debug-name bookkeeping when several threads create and
    destroy instances concurrently; serial runs never crashed (0 of 40). The program itself
    only ever has one instance.
17. **Scanlines follow monitor pixels, not the curvature.** Text stays sharp and no moire
    appears, at any size. Their height grows with the font.
18. **Work happens in `about_to_wait`, messages only set flags.** winit delivers all user
    messages before input, and on X11 a message sent from a message handler keeps that loop
    going forever: endless output froze the window and blocked Ctrl+C.
19. **Ctrl falls back to US key positions for non-Latin scripts** (Cyrillic, Greek, ...), as
    programs only know Latin letters. Latin layouts such as AZERTY are left alone.
20. **A program that streams synchronized updates without any pause may be drawn in the
    middle of one** after 150 ms. Waiting for a gap could mean never drawing at all; the
    alternative is throttling such programs to the frame rate. Review finding, accepted.
21. **Glyphs stay missing if one screen needs more than the atlas holds** (2048x2048, e.g.
    more than about 2500 different Chinese characters at 40 pixels). Emptying the atlas does
    not help then and would repeat forever.
22. **A clipboard owner that never answers costs one waiting thread.** arboard has no
    timeout. Each paste has its own thread, at most 8 wait at once, and answers that come
    after 3 seconds are ignored. Copying is separate and never waits for other programs.
23. **`?1049h` on the alternate screen clears it again.** Checked in the source of xterm 398: it clears
    the screen after every `?1049h`. The code did not do this until the review before
    publication.
24. **The banner is not shown with `-e`** or for screens it does not fit on.
25. **The afterglow uses 16-bit float textures.** With 8 bits the loss per frame at 240 Hz was
    rounded away and ghosts stayed. Cost: about 66 MB instead of 33 MB of graphics memory on
    a 4K monitor, only while persistence is on.
26. **A lost GPU is opened again in the same window**, so the session survives. There is no
    automatic test, because losing a device needs a hook in the program: it was checked by
    hand under sway with a patched copy that destroys the device after 4 seconds. It is opened at most
    every 2 seconds, so a GPU that keeps failing does not block input. If none can be opened,
    KRT exits with an error.
27. **`cargo mutants` needs its own target directory.** The container sets
    `CARGO_TARGET_DIR`, which would make all parallel builds overwrite each other. Use
    `scripts/mutants`.
28. **Held mouse buttons survive a loss of focus**, because the release normally still arrives
    and the program or the selection needs it. If the window system never sends it, the drag
    lasts until the next click.
29. **Mutation tests**: in the last sample (every fourth mutant of the parser, terminal, input
    and theme, 260 in total) 250 of 254 usable mutants were caught. Three of the other four
    have tests now; the last one (`col > 0` in `add_mark`) cannot change the behaviour, as the
    first column never holds the right half of a character.
30. **The afterglow is drawn 30 times per second**, not at the rate of the monitor, to save
    power; changes still show at once. Requested by the user after measuring the real window
    at 120 Hz. Two unit tests in `frame.rs` demanded a frame at every refresh and were changed
    for this reason.
31. **Power saving is one switch in the configuration.** It keeps the effects that need a single
    cheap pass (curvature, scanlines, vignette). It follows the battery if asked
    to, see 51.
32. **The font thread draws the newest request first, skips stale ones and keeps at most 4096
    waiting.** A file full of characters that no font has delayed everything after it for most
    of a minute. Glyphs that were given up are asked for again when they are next drawn. The
    test `glyphs_of_an_old_size_are_not_delivered` waited for one notification per request,
    also for the stale one, which now may never be drawn; it waits for the current glyph
    instead and still demands that no other one arrives.
33. **Any GPU error replaces the connection**, like a lost GPU. wgpu otherwise ends the
    program, and a surface that could not be configured must not be used at all.
    KRT gives up after five connections in a row that did not show a single picture. Like for
    26 there is no automatic test of the recovery itself; a reviewer checked it in a headless
    sway session with injected faults. `tests/gpu_error.rs` covers the error report.
34. **The history may have up to four times its limit in rows after rewrapping**, because those
    rows are shorter. Otherwise making a window narrow for a moment deletes old lines. It
    never has more cells than the limit allows for full rows, so memory stays bounded.
35. **The README has Chinese and Japanese translations**, requested by the user as an exception
    to the English-only rule. The English one is the original.
36. **The top level holds only what tools look for there.** `CLAUDE.md` is in `.claude/`, the
    plan and decisions are in `docs/`, the example configuration is in `assets/`.
37. **Images use the kitty graphics protocol**, not Sixel: it has true colours and
    transparency, and the programs the user wants (yazi, mpv) support it.
38. **Images are accepted only inside the escape code** (`t=d`). Files and shared memory are
    refused without looking at the payload, as the specification allows, so that remote
    programs cannot learn anything about local files. mpv and remote programs work this way.
39. **`png` and `flate2` decode images.** Both are pure Rust with the `miniz_oxide` backend;
    `png` needs `flate2` anyway. Own decoders would only add risk, since images come from
    untrusted programs.
40. **Decompressing images has an allowance**: 512 MB at once and 256 MB per second after that;
    beyond it images are refused with `EBUSY`. A reviewer kept the processor busy for minutes
    with a few kilobytes. Uncompressed data is not limited, as it costs the program as much.
    Compressed video beyond that, 1080p at more than about 30 frames per second, loses frames.
    Images that are kept take at most 256 MB; while one is decoded it needs memory of its own.
41. **Palettes of odd length are refused before `png` sees them**, because png 0.18.1 panics on
    them, which would end KRT. To be removed when the library is fixed.
42. **Transparency only applies to glass where nothing is lit.** Text, glow and images are light
    that is added to what is behind the window; cells with a background of their own are
    opaque, so that status lines stay readable. The frame around curved glass is opaque.
43. **Blurring is left to the desktop**, as a program cannot see what is behind its window.
    winit 0.30 only speaks the protocol of KDE. niri 26.04 has window rules for it, so the newer
    `ext-background-effect` protocol is not worth an implementation of its own.
44. **Placements are anchored to line numbers** that never change while a line exists, so that
    scrolling into the history costs nothing. Without a history, lines that leave the top
    keep their numbers too.
45. **Details the graphics specification leaves open** follow kitty: the cursor ends to the
    right of the last row of the image, or in the next row at the edge. Images without
    an id or number are freed with their last placement, as nothing can refer to them. One
    image scrolls at most 500 rows, and a screen keeps 1024 placements; both limit what a few
    bytes can cost. Relative placements are refused.
    Unlike in kitty, inserted and deleted lines move images like other scrolling between
    margins, and the two screens share images; commands only delete placements on the
    current one.
46. **An opaque image without a name replaces one in the same place.** mpv sends every frame of
    a video like that; kitty keeps them all until its limit, which took 450 MB here and drew
    all of them for each frame.
47. **Images are drawn together with the text**, before the effects, so that scanlines, glow and
    afterglow need no special case. Only images in view have a texture. Shrunk images are
    averaged in the shader, up to 8x8 pixels, which needs no mipmaps for each video frame.
48. **Every frame of an animation is kept complete**, not as the difference to another one.
    That is simpler and makes showing any frame cheap; all frames together may take
    512 MB, for example 280 frames of 800x600, and one image has at most 4096. What does not fit
    gets `ENOSPC`; other images are only removed for it if they are animations that are not
    displayed. Small commands that
    change large frames share the allowance for decompression.
49. **Animations only run while their image is visible**, and nothing is drawn for them
    otherwise. Frames are skipped if they are less than 0.1 s late; after a longer break the
    animation goes on where it was. Deleting frames never deletes the image, as the
    specification only mentions the frames.
50. **The configuration is read again when its file changes**, without a key or signal for it.
    inotify watches the directories of the file and of what it links to, because editors and
    home-manager replace files. A mistake keeps the old settings and is shown in the window
    title, as KRT has no other place for messages. If `~/.config/krt` does not exist when the
    window opens, it is not watched.
51. **`power_saving = "battery"`** follows the kernel: a battery with the status
    `Discharging`, read again after each kernel event about power supplies. That needs no
    service such as UPower and no timer. Not tested on a laptop yet, only with copies of the
    files.
52. **`rustix` is a direct dependency** for inotify and kernel events. It was in the program
    already, through winit, and its interface is safe. `notify` would add several crates.
53. **Only changed rows are drawn.** Every frame is compared with the previous one, and each pass
    is limited to the rows that can be different, widened by the reach of the blur and the
    curvature. The finished picture is kept and copied to the window, where the system allows
    that; noise and flicker change everything and are drawn directly. A test compares partial
    with full drawing. Measured with software rendering and small changes five times per
    second: 147 instead of 1090 ms of processor time per second with the default effects, 25
    instead of 146 ms without afterglow. On an RTX 5080 no difference was measurable, neither in
    processor time nor in GPU memory.
54. **Limits for drawing images.** For one frame, images are read at most 96 times per pixel of the
    window; if there are more on top of each other, the lowest are missing. An image that the GPU
    has no memory for is not shown, instead of counting as a failure of the GPU. Textures of up to
    64 MB stay on the GPU while their images are out of view.
55. **The cursor, selected text and text that is being composed stay visible on images.** The first
    two are above images below the text, the last one is above all of them.
56. **`machine` only replaces defaults.** What the file sets itself is stronger, so a machine can
    be a starting point. The looks were chosen by eye and do not claim to be measured.
57. **The animation never delays a program.** It runs beside everything else when the window opens.
    When it closes, the program is already gone or is hung up 0.26 s later; closing a second time
    ends at once. Without effects, while saving power or when the window cannot be seen there is
    none.
58. **A match becomes the selection**, so it needs no display of its own and can be copied. The
    bar is drawn over a row and never reaches the program. Capital letters only matter if there
    are some in what is looked for.
59. **Only `https`, `http` and `mailto` addresses are opened**, with `xdg-open` and only by Ctrl
    and a click. Programs, also on other computers, decide where links lead; `file:` could start
    something here. The bar shows the real address first, as the text may say something else.
    Chinese and Japanese characters end an address, since they often follow without a space.
60. **Mistakes in the configuration are quoted in the title of the window, but not in the log.**
    The title is where the user sees them; the file may contain what does not belong in a log.
61. **Running out of GPU memory for images has no automatic test.** It was tried once with a memory
    budget of wgpu: the image was refused and the GPU stayed usable. How much memory is left
    depends on the computer, so a test would fail by chance.
62. **Colour emoji are in the glyph atlas as four separate channels**, next to each other. That
    needs no second texture, which would take 16 MB although most screens have no emoji. Fonts
    with "emoji" in their name come first for characters that are pictures by default.
63. **Addresses show whose they are, and only what is visible opens.** Programs in the terminal are
    not trusted. Addresses with a name before the host (`https://bank.example@evil.example`),
    with a backslash are not links, nor are mail addresses with anything but the recipient. A long address is
    shortened so that the host stays. A click opens an address only if the last picture showed
    it. Addresses of programs use at most 32 MB, later ones are plain text then.
64. **Searching takes turns with everything else**, 5 ms at a time, and compares each character a
    constant number of times. Before, a history of a million lines made from unfortunate text
    could block the window for a minute.
65. **Two kinds of queues have no bound in the channel itself.** Input for the program is limited
    by its size in bytes instead, and the writer only waits for the program. Glyph requests are
    limited by the font thread, which drops old ones, and by the cells on the screen.
66. **`term` and `graphics` use types of each other.** Images are part of the text they are in, so
    a border between them would mostly consist of conversions.
67. **Images on the alternate screen do not move when the window changes its size.** Full-screen
    programs draw everything again then. A review suggested to move them like the text; the test
    `the_alternate_screen_does_not_move_images_on_resize` states the opposite on purpose: moving
    would delete images of programs that only draw their text again.
68. **What an input method repeats is not a change.** With fcitx, each picture told it where the
    cursor is, its answer caused the next picture, and a resting window with the focus was drawn
    120 times per second. Version 0.1.0 has this mistake. The containers have no input method, so
    the window tests cannot show it; it was measured on a desktop with fcitx before and after.
69. **Selecting with the keyboard follows Alacritty and vim.** Ctrl+Shift+Space starts and ends it,
    `y` copies and stays, Escape first ends the selection and then the mode. Words also end
    where Chinese and Japanese change the script, as they have no spaces. The input method is
    off meanwhile, as it would take the letters, and on again while text to search for is typed.
    Output goes on below, but the text at the cursor stays in view. Pasting, or selecting with
    the mouse, ends the mode. Enter opens an address only if the bar shows where it leads, as with
    the pointer (63). Keys typed while a search goes on wait for its end, as they are meant for the
    place of the match. What is selected stays with its text when the size changes, and ends
    when a program replaces the text. One key looks at 100,000 characters at most.
70. **Chosen shortcuts add to the usual ones.** A table from keys to actions, as in the request;
    `none` gives a key back to programs. Keys that are needed for typing are refused, so that a
    mistake cannot lock anybody out. For signs Shift does not matter unless it is written, as it
    depends on the keyboard whether they need it.
71. **A line that leaves the screen is copied to a place of exactly its size.** Shortening it where it
    was left pieces of memory that nothing else could use: a million lines of 47 characters in 100
    columns took 2334 MB and now take 1113 MB, and printing them takes 0.90 s instead of 1.18 s.
72. **Labels work as in Vimium, as the user asked,** so `f` and `F` no longer look for a character;
    `t` and `T` still do. What is furthest down gets the letters that are easiest to reach. An
    address opens at once only if it is what the text shows. Otherwise the cursor goes there,
    the bar says where it leads, and Enter opens it (63). An address
    also needs Enter if it is not completely in view, if parts of it are hidden or have another
    colour or marks, or if there are pictures. Only what was in a picture on the screen with its
    label can be chosen, and it is what was shown that opens, whatever came later. When output replaces
    everything that had a label, keys are still taken until Escape, as the next letter may be on
    its way, and a key that is held never goes on into the program. Paths are words with a slash; whether they exist is not checked, as
    they may be on another computer.
73. **Labels are letters that shine more than the rest.** The user wanted neither the yellow patches of
    Vimium nor any other background. They are only almost white, as phosphor that gets too
    much. Everything that has no label gets darker, and the text below a label is left
    out. They stand before what they name if there is space, and cover the beginning otherwise.
74. **`f` copies and `F` opens, and a sign shows the mode,** both as the user asked. The sign looks
    the same, in the upper right corner: ◆ VIM, ► VISUAL, ≡ LINE, ■ BLOCK, ↓ COPY, ↗ OPEN, all in the font that
    comes with KRT. It moves down a row instead of hiding the cursor, the bar or something with a
    label. Ctrl+Shift+O still opens, so that both take one step.
75. **Selected text has a little light behind it and keeps its colour.** In reverse, as it was, many
    lines were far too bright, which the user noticed. The cursor stays in reverse.
76. **Emoji of several characters are one, two columns wide,** as in kitty, foot and Ghostty: flags,
    skin colours, people and things joined by U+200D, and characters that U+FE0F turns into
    pictures. Programs that add up the widths of the parts may put the cursor elsewhere; those
    that ask for mode 2027 learn that it is always on. Characters only join if nothing but text
    came between them, so a program that moves the cursor never changes what is there. If two
    emoji are joined that no font has together, only the first one is shown, and copying gives both. Repeating
    the last character (CSI b) repeats only the first part.
77. **`skrifa` reads the ligatures of emoji fonts.** It was in the program already, below `swash`. The
    shaper of `swash` 0.2.11 overflows when a font removes a glyph, as for a flag that does not
    exist, and any output can contain one; a panic ends the whole terminal. Looking up ligatures
    in order is all that emoji fonts need. Without one, flags show their letters.
78. **Shells are not changed behind the user's back.** `krt --integration zsh` prints a few lines
    that the user loads, instead of KRT starting the shell in another way. The marks are those of
    OSC 133, which fish sends by itself. Any output can contain them; all it gains is a wrong place
    to scroll to, a wrong text when the user copies the output, or a notification with a fixed text.
79. **Notifications use `notify-send`,** as addresses use `xdg-open`, instead of a D-Bus library.
    Without it nothing happens but a line in the log. KRT measures the time itself.
80. **A new window starts where the program in the foreground is,** which the system knows, and not
    where output says (OSC 7): that needs help from the shell and can name another machine.
81. **Sounds are made by KRT and played by `pw-cat`, `pacat` or `aplay`,** whichever is there, through
    a pipe. An audio library such as `cpal` would have to be linked, and KRT would not start where
    it is missing. The pipe is kept small so that a key is heard at once. The player runs only
    while there is something to hear and four seconds longer. It says that it is KRT: as a
    "notification" it would share a volume that the user may have turned down for others.
82. **All sounds are off unless the user wants them.** Every key sounds alike but for a random
    pitch, so that nobody can hear what is typed. Only the window with the focus hums, and none
    while saving power.
83. **What is not needed for a terminal is off by default and costs nothing then:** sounds,
    notifications, transparency, noise, flicker. Shortcuts cost nothing until they are used.
84. **Power is saved on battery by default.** The user wants the lowest consumption above all. A
    desktop computer looks as before; waiting for the kernel's events costs nothing. `false`
    brings the full picture back on battery.
