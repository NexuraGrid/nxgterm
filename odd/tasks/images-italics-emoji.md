# Feature: 0.19 images in multiplexers, italics and color emoji

Branches: `feat/unicode-placeholders` (T1), `feat/italics` (T2), `feat/color-emoji` (T3, T4). Delivery: ask-on-risk, stacked to main.
Checks: `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo fmt --all --check`.

## Specs

- S1 Images. User words: "imágenes en ngmux". RECOMMENDATIONS #11: "render cells containing `U+10EEEE` with row/column diacritics and the image id in the foreground color".
  - `U=1` placements are virtual: kept, and shown only where placeholder cells ask for them, on both renderers, also in the history.
  - Missing diacritics are inherited from the cell to the left; the third one is the high byte of the image id.
  - Only `d=i`, `d=n` and `d=r` delete virtual placements.
  - Assumption: the placement id in the underline color is not read (cells have no room for it); any virtual placement of the image is used.
- S2 Italics. User words: "itálicas". RECOMMENDATIONS #8: "italic face selection".
  - SGR 3 text uses the italic (and bold italic) face of the family; without one, the upright face is slanted.
  - Assumption: fallback, built-in and icon glyphs stay upright.
- S3 Emoji. User words: "emojis".
  - Assumption: emoji show in color: COLR v0 (Segoe UI Emoji), CBDT (Noto Color Emoji) and sbix (Apple Color Emoji), on both renderers.
  - Assumption: a double-width char is an emoji if the color font has it; a narrow one only when followed by U+FE0F. U+FE0E asks for text.
  - Assumption: joined sequences (families, flags, skin tones) stay as separate chars, since the grid holds one char per cell.

## Tasks

- T1 [S1] Unicode placeholders (inline) — done — Risk: none — commit: d3e8c78
- T2 [S2] Italic faces and slant (inline) — done — Risk: none — commit: d895b33
- T3 [S3] Color emoji (inline) — done — Risk: none — commit: 5cfd2a9
- T4 [S1, S2, S3] Specs, README, full checks (inline) — done — Risk: none — commit: 96cb468

## Log

- L1 (user, verbatim, 2026-12-23): "Si merguea todo lo que llevamos por favor y despues continuamos con - 0.19: imágenes en ngmux, itálicas y emojis."
- L2 (evidence): PRs #90 and #91 merged into main (b2c824a, 8f5fe07).
- L3 (finding): ngmux (364e918) drops APC strings and gives every combining mark a cell (`internal/vt10x/{str,width}.go`), so images inside ngmux also need changes in that repository. Not in the scope of this branch.
- L4 (finding): Segoe UI Emoji of Windows 10 is COLR version 0: flat colored layers, drawable with fontdue and no new dependency.
- L5 (evidence): emoji rendered by the CPU renderer with the real Segoe UI Emoji (COLR v0), Noto Color Emoji (CBDT) and Noto COLRv1 fonts, looked at by eye; sbix only with a synthetic font. GPU parity with a synthetic COLR font.
- L6 (evidence, 2026-12-23): fmt, clippy and the whole workspace suite pass on Linux. Native review assess of the branch: medium, `under_budget`, no review due.
- L7 (finding, already on main): `rust-toolchain.toml` overrides the toolchain of the "MSRV (1.87)" CI job, so it checks stable; main already uses `let` chains, stable since 1.88.
- L8 (next): the user decides on push and pull requests (over 400 lines: ask for the chain strategy), the version, and the changes in ngmux.
- L9 (user, 2026-12-23): "Si" to pushing and opening three stacked pull requests: images, italics, and emoji with the docs.
- L10 (evidence, 2026-12-23): real app (X11, CPU renderer) with ngmux from ng_mux#42 (ee495a8): Yazi (`TERM_PROGRAM=ghostty`) shows a PNG in its preview, also in a split. It is cropped because ngmux gives the pane no pixel size; the same Yazi without ngmux scales it to fit. Fixed in ng_mux#42 (b9f71ed) and seen whole, to scale, also in a split and after a font size change.
- L11 (2026-12-23): ng_mux#42 merged (1b111d1) with the user's approval; docs updated. The user also approved merging #92-#94 once macOS CI passes.
- L12 (2026-12-23): released in ngmux v0.12.0 and nxgterm v0.19.0 (both checksummed after publishing); macOS CI passed on main.
- L13 (user, 2026-12-23): "Si" to making Yazi recognize nxgterm. Finding: Yazi 26.9.1 shows images in nxgterm with no trick (Sixel, found by probing); only inside ngmux it finds nothing. #98 adds a `yazi` wrapper to the tools profile (Linux and macOS).
- L14 (finding, 2026-12-23): with an ngmux 0.11.0 server the wrapper garbled Yazi's whole screen, seen in the real app. `ngmux version` tells the version of the binary, not of the running server, so #99 looks at the pane's size in pixels, which only servers since 0.12.0 set. Checked in the real app on Linux with 0.11.0 (bash) and the code of 0.12.0 (bash and fish).
- L15 (2026-12-23): #97, #98 and #99 merged; #97 and #99 without waiting for the macOS test job, with the user's approval. The wrapper is not in 0.19.0: it ships with the next release.
- L16 (open): the size check has not been run in a real macOS terminal; the wrapper does not cover Windows. A permanent fix belongs in Yazi (`TERM_PROGRAM=nxgterm` using the driver of Ghostty); its AI policy asks for an issue written by a person first. Publishing to AUR, Homebrew and winget is manual.
- L17 (user, 2026-12-23): "la release debe tener todo lo nuevo no debe faltar nada". 0.19.1 ships #98-#100; the program itself is the one of 0.19.0.
