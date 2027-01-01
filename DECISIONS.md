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
7. **Emoji are drawn in the text colour** from the glyph's coverage. This fits a phosphor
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
23. **`?1049h` on the alternate screen clears it again.** A reviewer flagged this; it was kept
    from knowledge of xterm and not compared with a running xterm.
24. **The banner is not shown with `-e`** or for screens it does not fit on.
25. **The afterglow uses 16-bit float textures.** With 8 bits the loss per frame at 240 Hz was
    rounded away and ghosts stayed. Cost: about 130 MB instead of 65 MB of graphics memory on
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
