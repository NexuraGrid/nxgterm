# Inline Images Specification

## Purpose

Inline images from programs such as Yazi, `kitten icat`, `chafa`, `timg` and
`img2sixel`: a subset of the kitty graphics protocol and DEC sixel, decoded
in `nxg-core` into a bounded image store with placements anchored to the
grid, and drawn by both renderers.

Known exception to core purity: file transmission (`kitty/file.rs`) uses
`std::fs` directly inside `nxg-core` (see RECOMMENDATIONS #4 and #16).

Sources: `crates/nxg-core/src/{kitty/*,sixel.rs,image/*,apc.rs,terminal.rs}`,
`crates/nxg-render/src/{images.rs,gpu/image.rs}`,
`crates/nxg-render/tests/inline_images.rs`.

## Requirements

### Requirement: Kitty graphics commands

APC strings `ESC _ G <keys>;<payload> ESC \` MUST be parsed as kitty graphics
commands; unknown keys MUST be ignored and malformed values MUST be an
`EINVAL` error naming the key. Supported actions SHALL be transmit (`a=t`),
transmit and display (`a=T`), place (`a=p`), delete (`a=d`) and query
(`a=q`). Formats `f=24` (RGB), `f=32` (RGBA) and `f=100` (PNG) MUST be
supported, optionally zlib-compressed (`o=z`). Media `t=d` (direct base64,
chunked with `m=1`), `t=f` (file) and `t=t` (temp file) MUST be supported.
Shared memory (`t=s`), animation actions and other formats/compressions MUST
be refused with `EINVAL`. Giving both non-zero `i` and `I` MUST fail.

#### Scenario: Chunked PNG transmit and display
- GIVEN a PNG sent as `a=T,f=100,i=7,m=1` followed by chunks ending with `m=0`
- WHEN the last chunk arrives
- THEN image 7 is stored and placed at the cursor
- AND the reply is `ESC _ G i=7;OK ESC \`

#### Scenario: Shared memory refused
- GIVEN `a=t,t=s,i=1`
- WHEN handled
- THEN the reply is an `EINVAL` error and nothing is stored

### Requirement: Replies

Replies MUST be `ESC _ G i=<id>[,I=<n>][,p=<p>];OK ESC \` or
`...;<CODE>:<message> ESC \` with control characters stripped from the
message. Error codes SHALL include `EINVAL`, `ENOENT`, `EBADF`, `EFBIG`,
`ENODATA` and `EBADPNG`. `q=1` MUST suppress OK replies and `q=2` all
replies. No reply MUST be sent when the client named neither `i` nor `I`.
When a command fails to parse, the reply MUST still echo a readable `i`.
`a=q` MUST validate and decode without storing anything.

#### Scenario: Query support
- GIVEN `a=q,i=31,s=1,v=1,f=24;AAAA`
- WHEN handled
- THEN the reply is `i=31;OK` and the store stays empty

### Requirement: Placement geometry and cursor

A placement MUST anchor at the cursor cell with source rectangle `x,y,w,h`
(clamped to the image), pixel offset `X,Y` (clamped inside the cell), cell
size `c,r` and z-index `z`. Without `c`/`r` the source keeps its pixel size;
with one, the other follows the aspect ratio; with both, the image MUST be
fitted inside the box keeping its aspect ratio and centered. Unless `C=1`,
the cursor MUST move right by the placement's columns and down by rows - 1,
scrolling as needed. A non-zero placement id `p` MUST replace that image's
placement with the same id. Unicode placeholder placements (`U=1`) MUST
be kept apart and SHALL NOT be displayed at the cursor or move it.

#### Scenario: Cursor advance
- GIVEN 10x20-pixel cells and a 25x30-pixel image displayed at (0,0)
- WHEN `a=T` completes without `C=1`
- THEN the cursor is at column 3 of row 1

### Requirement: Unicode placeholders

A cell with `U+10EEEE` MUST show its piece of the image whose id is in the
foreground color, when that image has a `U=1` placement, and nothing
otherwise; both renderers MUST match. The first two combining marks are the
row and column of the piece and the third one the high byte of the id;
missing ones MUST be taken from the placeholder to the left. The pieces MUST
follow the text: into the scrollback, through reflow and when erased. Only
`d=i`, `d=n` and `d=r` (and their capitals) delete a `U=1` placement. The
placement id in the underline color is not read: any `U=1` placement of the
image is used.

#### Scenario: An image printed as text
- GIVEN image 42 with `U=1,c=2,r=1`
- WHEN `CSI 38;5;42 m`, `U+10EEEE U+0305 U+0305` and `U+10EEEE` are printed
- THEN the two cells show the left and right halves of the image

### Requirement: Deletion

`a=d` MUST support `d=a` (all), `i` (by id, optionally one placement `p`),
`n` (newest image with number `I`), `r` (id range `x..=y`), `c` (at cursor),
`p` (at cell `x,y`, 1-based), `q` (at cell with z), `x` (column), `y` (row)
and `z` (z-index). Lowercase MUST remove placements only; uppercase MUST also
free images left without placements. Frame deletion is not supported.

#### Scenario: Uppercase frees data
- GIVEN image 5 with one placement
- WHEN `a=d,d=I,i=5` is handled
- THEN the placement and the image data are gone

### Requirement: File transmission safety

For `t=f`/`t=t` the base64 payload MUST decode to an absolute path without
NUL, which MUST be canonicalized. Only regular files MUST be read (checked
before opening, so FIFOs never block); on Unix, paths under `/proc`, `/sys`
and `/dev` (except `/dev/shm`) MUST be refused. Reads MUST honor offset `O`
and size `S` and MUST be capped at 128 MiB. A temp file MUST be inside the
system temp directory (or `/tmp`, `/dev/shm` on Unix), MUST contain
`tty-graphics-protocol` in its path, and MUST be deleted after reading even
when unreadable. On Windows only paths starting at a drive (`C:\`) MUST be
accepted; UNC, verbatim and device paths MUST be refused before any
filesystem call, since resolving them connects to the named host. With
`[images] file_transmission = false` no file MUST be touched; RIS MUST NOT
turn it back on. Raw pixels (`f=24`, `f=32`) MUST be read only from files
that meet the temp file rules, since any file is valid raw data. Every failure, decoding included, MUST get the same reply
(`EBADF:cannot use file`), so that it tells nothing about files that are not
PNG images.

#### Scenario: Device refused
- GIVEN `a=t,t=f` with the path `/dev/zero`
- WHEN handled
- THEN the reply is `EBADF` and nothing is read

#### Scenario: Temp file outside temp dir
- GIVEN `t=t` with `/home/u/tty-graphics-protocol.png`
- WHEN handled
- THEN the reply is `EBADF:cannot use file` and the file is kept

#### Scenario: Missing and existing files look the same
- GIVEN `a=q,t=f,f=100` with a missing path, then with a text file
- WHEN handled
- THEN both replies are `EBADF:cannot use file`

### Requirement: Decoding limits

Decoding MUST be bounded: images larger than 10,000 pixels on either side
MUST be refused, and raw, zlib or PNG output larger than 128 MiB MUST fail
with `EFBIG`. Raw data shorter than `width x height x channels` MUST fail
with `ENODATA`. APC payloads over 4 MiB are dropped before parsing.

#### Scenario: Zlib bomb
- GIVEN a zlib payload that inflates past 128 MiB
- WHEN decoded
- THEN decoding stops with `EFBIG`

### Requirement: Memory budget and eviction

The store MUST keep at most 256 MiB of decoded pixels, 4096 images and 4096
placements. Inserting MUST evict the oldest images (and their placements)
until the budget holds; an image larger than the whole budget MUST be
refused with `EFBIG`. Re-using a client id MUST replace and unplace the old
image. Excess placements MUST drop the oldest first.

#### Scenario: Budget eviction
- GIVEN a store full to its budget
- WHEN a new image is inserted
- THEN the oldest images are freed first and the new one is kept

### Requirement: Sixel

DCS `P1;P2;P3 q ... ST` MUST be decoded with raster attributes (`"`), color
registers (`#`, HLS and RGB, 256 registers with wrap-around, VT340 default
palette), repeats (`!`), graphics CR (`$`) and new line (`-`). Pixels never
drawn MUST be transparent when `P2=1`, otherwise color register 0. Aspect
ratio parameters SHALL be ignored (square pixels). Images MUST be limited to
4096x4096; pixels beyond are dropped. With sixel scrolling on (default,
DECSDM reset `CSI ? 80 l`) the image MUST be placed at the cursor and the
cursor moved down by the image's rows; with DECSDM set (`CSI ? 80 h`) it MUST
be placed at the origin without moving the cursor.

#### Scenario: Sixel at the cursor
- GIVEN sixel scrolling on and the cursor at row 2
- WHEN a 40-pixel-tall sixel completes with 20-pixel cells
- THEN it is placed at row 2 and the cursor moves down 2 rows

### Requirement: Scrolling, clearing and resize

Placements MUST belong to a screen. Entering the alternate screen MUST stash
the main placements and start with none; leaving MUST drop the alternate
placements and restore the main ones. Deleting an image MUST also remove its
stashed placements. When the whole grid scrolls (no partial region),
placements MUST move up with it and be dropped once entirely off screen.
When a partial scroll region scrolls, only placements anchored inside the
region MUST move, and they MUST be dropped once entirely outside it;
placements outside the region MUST NOT move. ED 2/3 and RIS MUST remove all
placements of the active screen (RIS also the stashed ones) but keep image
data (except as removed by deletion).

#### Scenario: Image scrolls away
- GIVEN a one-row image placed on row 0
- WHEN the screen scrolls up one line
- THEN the placement is removed

#### Scenario: Alternate screen hides main placements
- GIVEN an image placed on the main screen
- WHEN `CSI ? 1049 h` is fed
- THEN no placements are visible
- AND after `CSI ? 1049 l` the original placement is back

#### Scenario: Alternate placements dropped on leave
- GIVEN an image placed while on the alternate screen
- WHEN `CSI ? 1049 l` is fed
- THEN that placement is gone

#### Scenario: Deleted image leaves no stashed placement
- GIVEN image 5 placed on main, then `?1049h`
- WHEN `a=d,d=I,i=5` is handled and `?1049l` is fed
- THEN no placement of image 5 exists

#### Scenario: Partial region scroll
- GIVEN region rows 3-6, placements on row 1 and row 4, and a LF at row 6
- WHEN the region scrolls up one line
- THEN the row-1 placement is unmoved and the row-4 placement is on row 3

### Requirement: Drawing and z-order

Both renderers MUST draw placements clipped to the grid area (never over the
padding), with nearest-neighbor scaling sampled at pixel centers using
integer math identical in the CPU blit and the GPU shader. Placements with
`z < 0` MUST be drawn below text and the cursor but above cell backgrounds;
others above text. Within a level, order MUST be by z then creation. The GPU
renderer SHALL cache textures by the image key, which is never reused.

#### Scenario: Negative z under text
- GIVEN `W` in a cell and an opaque red image over it with `z=-1`
- WHEN rendered
- THEN both red pixels and glyph pixels are visible
- AND with `z=0` the cell is entirely red

### Requirement: Images in panes

Placements MUST be positioned and clipped relative to their pane's rect on
both renderers, honoring the pane's horizontal cell offset (`layout.left`)
as well as vertical. An image MUST NOT draw outside its pane, over a
divider or over the padding. Each pane's images MUST keep the existing z-order
relative to that pane's text. Placements MUST remain per pane terminal.

#### Scenario: Image in the right pane
- GIVEN panes A | B and a red image placed at B's cell (0,0)
- WHEN rendered on CPU
- THEN red pixels start at B's left edge and none appear in A

#### Scenario: Clipped at pane edge
- GIVEN an image wider than B
- WHEN rendered
- THEN pixels beyond B's rect, including the divider and padding, stay unchanged

#### Scenario: Origin pane unchanged
- GIVEN an image in a pane at column 0
- WHEN rendered
- THEN output equals the pre-change frame
