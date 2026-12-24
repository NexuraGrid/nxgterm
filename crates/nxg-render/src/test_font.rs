//! A minimal TrueType font built in memory, so font tests do not depend
//! on the fonts installed on the machine.
//!
//! Every mapped character draws the same filled box; anything else maps
//! to an empty `.notdef` glyph. Sizes are in font units, 1000 per em.

/// Units per em of the generated font.
const UNITS_PER_EM: u16 = 1000;

/// The bytes of a font mapping each of `chars` to a box glyph `advance`
/// units wide (at least 300) whose ink spans x 100..advance-100 and
/// y 0..700.
pub fn box_font(chars: &[char], advance: u16) -> Vec<u8> {
    ink_font(chars, advance, 100, advance as i16 - 100)
}

/// Like [`box_font`], with the ink spanning x `left..right` (relative to
/// the pen, may be negative) and y 0..700. A combining mark is drawn like
/// in real fonts with `advance` 0 and the ink left of the pen.
pub fn ink_font(chars: &[char], advance: u16, left: i16, right: i16) -> Vec<u8> {
    font_with(chars, advance, left, right, Vec::new())
}

/// A [`box_font`] of `ch` whose box is also a color layer of `rgba`.
pub fn layered_font(ch: char, [r, g, b, a]: [u8; 4]) -> Vec<u8> {
    let mut colr = Vec::new();
    push16(&mut colr, 0); // version
    push16(&mut colr, 1); // color glyphs
    push32(&mut colr, 14); // their offset
    push32(&mut colr, 20); // offset of the layers
    push16(&mut colr, 1); // layers
    for value in [1, 0, 1, 1, 0] {
        // Glyph, first layer, layers; then the glyph and color of the layer.
        push16(&mut colr, value);
    }
    let mut cpal = Vec::new();
    for value in [0, 1, 1, 1] {
        push16(&mut cpal, value); // version, entries, palettes, colors
    }
    push32(&mut cpal, 14); // offset of the colors
    push16(&mut cpal, 0); // first color of the palette
    cpal.extend_from_slice(&[b, g, r, a]);
    font_with(
        &[ch],
        1000,
        100,
        900,
        vec![(b"COLR", colr), (b"CPAL", cpal)],
    )
}

/// A [`box_font`] of `ch` that also has it as a bitmap (`sbix`).
pub fn bitmap_font(ch: char, width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut image = Vec::new();
    let mut encoder = png::Encoder::new(&mut image, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
    let mut sbix = Vec::new();
    push16(&mut sbix, 1); // version
    push16(&mut sbix, 1); // flags
    push32(&mut sbix, 1); // strikes
    push32(&mut sbix, 12); // offset of the strike
    push16(&mut sbix, height as u16); // pixels per em
    push16(&mut sbix, 72); // pixels per inch
    // Glyph 0 is empty.
    for offset in [16, 16, 16 + 8 + image.len() as u32] {
        push32(&mut sbix, offset);
    }
    push32(&mut sbix, 0); // origin
    sbix.extend_from_slice(b"png ");
    sbix.extend_from_slice(&image);
    font_with(&[ch], 1000, 100, 900, vec![(b"sbix", sbix)])
}

/// [`ink_font`] with `extra` tables.
fn font_with(
    chars: &[char],
    advance: u16,
    left: i16,
    right: i16,
    extra: Vec<(&[u8; 4], Vec<u8>)>,
) -> Vec<u8> {
    let mut chars = chars.to_vec();
    chars.sort_unstable();
    chars.dedup();
    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"cmap", cmap(&chars)),
        (b"glyf", glyf(left, right)),
        (b"head", head(left, right)),
        (b"hhea", hhea(advance, left, right)),
        (b"hmtx", hmtx(advance, left)),
        (b"loca", loca(left, right)),
        (b"maxp", maxp()),
    ];
    tables.extend(extra);
    tables.sort_by_key(|(tag, _)| *tag);
    let mut out = Vec::new();
    push32(&mut out, 0x0001_0000);
    push16(&mut out, tables.len() as u16);
    // Binary search hints; parsers do not rely on them.
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + 16 * tables.len();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        push32(&mut out, 0); // checksum, unchecked by parsers
        push32(&mut out, offset as u32);
        push32(&mut out, data.len() as u32);
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

fn push16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// A format 12 subtable (Windows, full Unicode) mapping `chars` to glyph 1.
fn cmap(chars: &[char]) -> Vec<u8> {
    let mut out = Vec::new();
    push16(&mut out, 0); // version
    push16(&mut out, 1); // number of subtables
    push16(&mut out, 3); // platform: Windows
    push16(&mut out, 10); // encoding: Unicode full repertoire
    push32(&mut out, 12); // subtable offset
    push16(&mut out, 12); // format
    push16(&mut out, 0); // reserved
    push32(&mut out, 16 + 12 * chars.len() as u32); // length
    push32(&mut out, 0); // language
    push32(&mut out, chars.len() as u32);
    for &ch in chars {
        push32(&mut out, ch as u32);
        push32(&mut out, ch as u32);
        push32(&mut out, 1);
    }
    out
}

/// Glyph 0 is empty; glyph 1 is the box.
fn glyf(left: i16, right: i16) -> Vec<u8> {
    let mut out = Vec::new();
    for value in [1, left, 0, right, 700] {
        push16(&mut out, value as u16); // contours, then the bounding box
    }
    push16(&mut out, 3); // last point of the contour
    push16(&mut out, 0); // no instructions
    out.extend_from_slice(&[1; 4]); // on-curve points, 16-bit coordinates
    for dx in [left, 0, right - left, 0] {
        push16(&mut out, dx as u16);
    }
    for dy in [0_i16, 700, 0, -700] {
        push16(&mut out, dy as u16);
    }
    out
}

fn head(left: i16, right: i16) -> Vec<u8> {
    let mut out = Vec::new();
    push32(&mut out, 0x0001_0000); // version
    push32(&mut out, 0x0001_0000); // font revision
    push32(&mut out, 0); // checksum adjustment
    push32(&mut out, 0x5F0F_3CF5); // magic number
    push16(&mut out, 0); // flags
    push16(&mut out, UNITS_PER_EM);
    out.extend_from_slice(&[0; 16]); // created, modified
    for value in [left, 0, right, 700] {
        push16(&mut out, value as u16); // bounding box
    }
    push16(&mut out, 0); // mac style
    push16(&mut out, 8); // lowest readable size
    push16(&mut out, 2); // direction hint
    push16(&mut out, 1); // long `loca` offsets
    push16(&mut out, 0); // glyph data format
    out
}

fn hhea(advance: u16, left: i16, right: i16) -> Vec<u8> {
    let mut out = Vec::new();
    push32(&mut out, 0x0001_0000);
    for value in [800_i16, -200, 0] {
        push16(&mut out, value as u16); // ascender, descender, line gap
    }
    push16(&mut out, advance);
    let rsb = advance as i16 - right;
    for value in [left.min(0), rsb.min(0), right, 1, 0, 0, 0, 0, 0, 0, 0] {
        // min left/right bearing, max extent, caret, reserved, data format
        push16(&mut out, value as u16);
    }
    push16(&mut out, 2); // horizontal metrics
    out
}

fn hmtx(advance: u16, left: i16) -> Vec<u8> {
    let mut out = Vec::new();
    for lsb in [0, left] {
        push16(&mut out, advance);
        push16(&mut out, lsb as u16);
    }
    out
}

fn loca(left: i16, right: i16) -> Vec<u8> {
    let mut out = Vec::new();
    for offset in [0, 0, glyf(left, right).len() as u32] {
        push32(&mut out, offset);
    }
    out
}

fn maxp() -> Vec<u8> {
    let mut out = Vec::new();
    push32(&mut out, 0x0000_5000); // version 0.5: glyph count only
    push16(&mut out, 2);
    out
}
