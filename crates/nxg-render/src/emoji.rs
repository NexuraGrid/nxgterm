//! Color emoji: flat layers (`COLR`, as in Segoe UI Emoji) and PNG bitmaps
//! (`CBDT` as in Noto Color Emoji, `sbix` as in Apple Color Emoji).
//!
//! These fonts are big, so none of it stays in memory: the file is mapped
//! while a glyph is made, and only the pixels are kept (by [`crate::Font`]).
//! Gradients (`COLR` version 1) are drawn in their mean color, and blend
//! modes other than the Porter-Duff ones paint over what is below.

use fontdb::{Database, FaceInfo, ID};
use nxg_core::image::decode;
use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RasterImageFormat, RgbaColor, Transform};

use crate::paint::CellSize;

/// A rasterized color glyph, placed like [`crate::font::Glyph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorGlyph {
    pub xmin: i32,
    /// Bitmap bottom relative to the baseline (negative below it).
    pub ymin: i32,
    pub width: usize,
    pub height: usize,
    /// Straight RGBA, row by row.
    pub rgba: Vec<u8>,
}

/// The room for a glyph: a box of cells and the baseline in it.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    /// The size of the box in pixels.
    pub size: CellSize,
    /// From its top to the baseline.
    pub baseline: i32,
    /// The font size.
    pub px: f32,
}

/// A font with color glyphs.
#[derive(Debug)]
pub struct EmojiFace {
    /// Holds just this face.
    db: Database,
    id: ID,
}

impl EmojiFace {
    pub fn new(info: FaceInfo) -> Self {
        let mut db = Database::new();
        let id = db.push_face_info(info);
        Self { db, id }
    }

    #[cfg(test)]
    pub fn from_bytes(data: Vec<u8>) -> Self {
        // The test fonts have no names, which loading them needs.
        Self::new(FaceInfo {
            id: ID::dummy(),
            source: fontdb::Source::Binary(std::sync::Arc::new(data)),
            index: 0,
            families: Vec::new(),
            post_script_name: String::new(),
            style: fontdb::Style::Normal,
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            monospaced: false,
        })
    }

    /// `ch` in color, as big as `room` and the font size allow, or `None`
    /// if the font has no color glyph for it.
    pub fn render(&self, ch: char, room: Room) -> Option<ColorGlyph> {
        self.db.with_face_data(self.id, |data, index| {
            let face = Face::parse(data, index).ok()?;
            let id = face.glyph_index(ch)?;
            layers(&face, id, room).or_else(|| bitmap(&face, id, room))
        })?
    }
}

/// The `COLR` glyph `id`, on the baseline at the font size, scaled down and
/// moved if the room asks for it.
fn layers(face: &Face<'_>, id: GlyphId, room: Room) -> Option<ColorGlyph> {
    if !face.is_color_glyph(id) {
        return None;
    }
    let CellSize { width, height } = room.size;
    let advance = f32::from(face.glyph_hor_advance(id)?.max(1));
    // The outline of the glyph without colors is about as tall.
    let (bottom, top) = match face.glyph_bounding_box(id) {
        Some(ink) if ink.y_max > ink.y_min => (ink.y_min, ink.y_max),
        _ => (face.descender(), face.ascender().max(face.descender() + 1)),
    };
    let (bottom, top) = (f32::from(bottom), f32::from(top));
    let scale = (room.px / f32::from(face.units_per_em()))
        .min(width as f32 / advance)
        .min(height as f32 / (top - bottom));
    let lowest = height as f32 + bottom * scale;
    let y = (room.baseline as f32).min(lowest).max(top * scale);
    let mut canvas = Canvas {
        face,
        width: width as usize,
        height: height as usize,
        pixels: vec![[0.0; 4]; width as usize * height as usize],
        outline: Vec::new(),
        clips: Vec::new(),
        layers: Vec::new(),
        transforms: vec![Transform {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: -scale,
            e: (width as f32 - advance * scale) / 2.0,
            f: y,
        }],
    };
    // The text color, which hardly any emoji uses.
    let text = RgbaColor::new(128, 128, 128, 255);
    face.paint_color_glyph(id, 0, text, &mut canvas)?;
    let rgba = straight(&canvas.pixels);
    rgba.iter().any(|&byte| byte > 0).then(|| ColorGlyph {
        xmin: 0,
        ymin: room.baseline - height as i32,
        width: canvas.width,
        height: canvas.height,
        rgba,
    })
}

/// The bitmap glyph `id`, centered in the room and as big as it allows.
fn bitmap(face: &Face<'_>, id: GlyphId, room: Room) -> Option<ColorGlyph> {
    // The largest one there is: it is only ever scaled down well.
    let image = face.glyph_raster_image(id, u16::MAX)?;
    if image.format != RasterImageFormat::PNG {
        return None;
    }
    let image = decode::png(image.data).ok()?;
    let (w, h) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let (box_w, box_h) = (room.size.width as f32, room.size.height as f32);
    let scale = (box_w / w as f32).min(box_h / h as f32);
    let fit = |len: usize, max: f32| (len as f32 * scale).round().clamp(1.0, max.max(1.0)) as usize;
    let (width, height) = (fit(w, box_w), fit(h, box_h));
    let top = (room.size.height as i32 - height as i32) / 2;
    Some(ColorGlyph {
        xmin: (room.size.width as i32 - width as i32) / 2,
        ymin: room.baseline - top - height as i32,
        width,
        height,
        rgba: resize(&image.pixels, (w, h), (width, height)),
    })
}

/// The straight RGBA `pixels` of a `from` image as a `to` one: each pixel is
/// the mean of the area it covers.
fn resize(pixels: &[u8], from: (usize, usize), to: (usize, usize)) -> Vec<u8> {
    // The pixels under each new one, and how much of them.
    let spans = |from: usize, to: usize| -> Vec<Vec<(usize, f32)>> {
        let step = from as f32 / to as f32;
        let span = |i: usize| {
            let (start, end) = (i as f32 * step, (i + 1) as f32 * step);
            let covered = |p: usize| (p as f32 + 1.0).min(end) - (p as f32).max(start);
            (start as usize..(end.ceil() as usize).min(from))
                .map(|p| (p, covered(p) / step))
                .collect()
        };
        (0..to).map(span).collect()
    };
    let (cols, rows) = (spans(from.0, to.0), spans(from.1, to.1));
    let mut out = Vec::with_capacity(to.0 * to.1);
    for row in &rows {
        for col in &cols {
            let mut sum = [0.0; 4];
            for &(y, tall) in row {
                for &(x, wide) in col {
                    let at = (y * from.0 + x) * 4;
                    let [r, g, b, a] = [0, 1, 2, 3].map(|i| f32::from(pixels[at + i]) / 255.0);
                    let weight = tall * wide;
                    for (sum, value) in sum.iter_mut().zip([r * a, g * a, b * a, a]) {
                        *sum += value * weight;
                    }
                }
            }
            out.push(sum);
        }
    }
    straight(&out)
}

/// Bytes of premultiplied `pixels`, with their alpha divided out.
fn straight(pixels: &[[f32; 4]]) -> Vec<u8> {
    let byte = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
    let bytes = |&[r, g, b, a]: &[f32; 4]| match byte(a) {
        0 => [0; 4],
        alpha => [byte(r / a), byte(g / a), byte(b / a), alpha],
    };
    pixels.iter().flat_map(bytes).collect()
}

/// What a `COLR` glyph is painted on.
struct Canvas<'a, 'f> {
    face: &'a Face<'f>,
    width: usize,
    height: usize,
    /// Premultiplied RGBA.
    pixels: Vec<[f32; 4]>,
    /// The coverage of the last glyph outlined.
    outline: Vec<f32>,
    clips: Vec<Vec<f32>>,
    /// What is below each layer being painted, and how the layer goes on it.
    layers: Vec<(Vec<[f32; 4]>, CompositeMode)>,
    /// Font units to pixels; the last one applies.
    transforms: Vec<Transform>,
}

impl Canvas<'_, '_> {
    fn trace(&self) -> Trace {
        Trace {
            transform: self.transforms[self.transforms.len() - 1],
            width: self.width,
            height: self.height,
            // A line ends in the pixel after its last one.
            cover: vec![0.0; (self.width + 2) * self.height],
            start: (0.0, 0.0),
            at: (0.0, 0.0),
        }
    }
}

impl<'f> Painter<'f> for Canvas<'_, 'f> {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        let mut trace = self.trace();
        self.face.outline_glyph(glyph_id, &mut trace);
        self.outline = trace.coverage();
    }

    fn paint(&mut self, paint: Paint<'f>) {
        let coords = self.face.variation_coordinates();
        let color = match paint {
            Paint::Solid(color) => channels(color),
            Paint::LinearGradient(g) => mean(g.stops(0, coords).map(|stop| stop.color)),
            Paint::RadialGradient(g) => mean(g.stops(0, coords).map(|stop| stop.color)),
            Paint::SweepGradient(g) => mean(g.stops(0, coords).map(|stop| stop.color)),
        };
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let covered = |mask: &Vec<f32>| mask.get(i).copied().unwrap_or(0.0);
            // Version 1 clips to the outline before painting it.
            let shape: f32 = if self.clips.is_empty() {
                covered(&self.outline)
            } else {
                self.clips.iter().map(covered).product()
            };
            let alpha = color[3] * shape;
            let source = [color[0], color[1], color[2], 1.0];
            for (under, over) in pixel.iter_mut().zip(source) {
                *under = over * alpha + *under * (1.0 - alpha);
            }
        }
    }

    fn push_clip(&mut self) {
        self.clips.push(self.outline.clone());
    }

    fn push_clip_box(&mut self, clipbox: ClipBox) {
        let mut trace = self.trace();
        trace.move_to(clipbox.x_min, clipbox.y_min);
        trace.line_to(clipbox.x_max, clipbox.y_min);
        trace.line_to(clipbox.x_max, clipbox.y_max);
        trace.line_to(clipbox.x_min, clipbox.y_max);
        trace.close();
        self.clips.push(trace.coverage());
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let clear = vec![[0.0; 4]; self.pixels.len()];
        let below = std::mem::replace(&mut self.pixels, clear);
        self.layers.push((below, mode));
    }

    fn pop_layer(&mut self) {
        let Some((below, mode)) = self.layers.pop() else {
            return;
        };
        for (over, under) in self.pixels.iter_mut().zip(below) {
            let (source, backdrop) = shares(mode, over[3], under[3]);
            for (over, under) in over.iter_mut().zip(under) {
                *over = (*over * source + under * backdrop).min(1.0);
            }
        }
    }

    fn push_transform(&mut self, inner: Transform) {
        let outer = self.transforms[self.transforms.len() - 1];
        let (e, f) = apply(outer, (inner.e, inner.f));
        self.transforms.push(Transform {
            a: outer.a * inner.a + outer.c * inner.b,
            b: outer.b * inner.a + outer.d * inner.b,
            c: outer.a * inner.c + outer.c * inner.d,
            d: outer.b * inner.c + outer.d * inner.d,
            e,
            f,
        });
    }

    fn pop_transform(&mut self) {
        // The first one is not the font's to pop.
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }
}

/// How much of a source with alpha `s` and of a backdrop with alpha `d` stay
/// in `mode`.
fn shares(mode: CompositeMode, s: f32, d: f32) -> (f32, f32) {
    match mode {
        CompositeMode::Clear => (0.0, 0.0),
        CompositeMode::Source => (1.0, 0.0),
        CompositeMode::Destination => (0.0, 1.0),
        CompositeMode::DestinationOver => (1.0 - d, 1.0),
        CompositeMode::SourceIn => (d, 0.0),
        CompositeMode::DestinationIn => (0.0, s),
        CompositeMode::SourceOut => (1.0 - d, 0.0),
        CompositeMode::DestinationOut => (0.0, 1.0 - s),
        CompositeMode::SourceAtop => (d, 1.0 - s),
        CompositeMode::DestinationAtop => (1.0 - d, s),
        CompositeMode::Xor => (1.0 - d, 1.0 - s),
        CompositeMode::Plus => (1.0, 1.0),
        _ => (1.0, 1.0 - s),
    }
}

fn apply(t: Transform, (x, y): (f32, f32)) -> (f32, f32) {
    (t.a * x + t.c * y + t.e, t.b * x + t.d * y + t.f)
}

fn channels(color: RgbaColor) -> [f32; 4] {
    [color.red, color.green, color.blue, color.alpha].map(|value| f32::from(value) / 255.0)
}

fn mean(colors: impl Iterator<Item = RgbaColor>) -> [f32; 4] {
    let mut sum = [0.0; 4];
    let mut count = 0.0_f32;
    for color in colors {
        for (sum, value) in sum.iter_mut().zip(channels(color)) {
            *sum += value;
        }
        count += 1.0;
    }
    sum.map(|value| value / count.max(1.0))
}

/// Turns an outline into the share of each pixel inside it. Every line adds
/// the area to its right in the rows it crosses, down positive and up
/// negative, as a change from the pixel before; adding these up along a row
/// gives the coverage.
struct Trace {
    transform: Transform,
    width: usize,
    height: usize,
    cover: Vec<f32>,
    start: (f32, f32),
    at: (f32, f32),
}

/// Lines a curve is drawn with: emoji are small.
const CURVE_LINES: u8 = 8;

impl Trace {
    /// The coverage of `width x height` pixels, by the nonzero rule.
    fn coverage(self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.width * self.height);
        for row in self.cover.chunks_exact(self.width + 2) {
            let mut sum = 0.0_f32;
            for change in &row[..self.width] {
                sum += change;
                out.push(sum.abs().min(1.0));
            }
        }
        out
    }

    fn line(&mut self, to: (f32, f32)) {
        let from = std::mem::replace(&mut self.at, to);
        if from.1 == to.1 || ![from.0, from.1, to.0, to.1].iter().all(|v| v.is_finite()) {
            return;
        }
        let (sign, top, bottom) = if from.1 < to.1 {
            (1.0, from, to)
        } else {
            (-1.0, to, from)
        };
        let slope = (bottom.0 - top.0) / (bottom.1 - top.1);
        let first = top.1.max(0.0) as usize;
        let last = (bottom.1.ceil().max(0.0) as usize).min(self.height);
        for y in first..last {
            let (start, end) = (top.1.max(y as f32), bottom.1.min(y as f32 + 1.0));
            let x = |y: f32| (top.0 + (y - top.1) * slope).clamp(0.0, self.width as f32);
            let (a, b) = (x(start), x(end));
            let row = &mut self.cover[y * (self.width + 2)..][..self.width + 2];
            across(row, a.min(b), a.max(b), sign * (end - start));
        }
    }

    fn curve(&mut self, point: impl Fn(f32) -> (f32, f32)) {
        for i in 1..=CURVE_LINES {
            self.line(point(f32::from(i) / f32::from(CURVE_LINES)));
        }
    }
}

/// Adds a line that crosses `height` of a pixel row between `left` and
/// `right`.
fn across(row: &mut [f32], left: f32, right: f32, height: f32) {
    // The area right of the line in the pixels up to `x`, per height.
    let area = |x: f32| {
        if x <= left {
            0.0
        } else if x >= right {
            x - (left + right) / 2.0
        } else {
            (x - left).powi(2) / (2.0 * (right - left))
        }
    };
    // The change of the coverage of each pixel from the one before.
    let mut before = 0.0;
    let first = left as usize;
    for (x, change) in row.iter_mut().enumerate().skip(first) {
        let here = area(x as f32 + 1.0) - area(x as f32);
        *change += (here - before) * height;
        before = here;
        if x as f32 >= right {
            break;
        }
    }
}

impl OutlineBuilder for Trace {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = apply(self.transform, (x, y));
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(apply(self.transform, (x, y)));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let [a, b, c] = [
            self.at,
            apply(self.transform, (x1, y1)),
            apply(self.transform, (x, y)),
        ];
        self.curve(|t| {
            let s = 1.0 - t;
            let at = |a: f32, b: f32, c: f32| s * s * a + 2.0 * s * t * b + t * t * c;
            (at(a.0, b.0, c.0), at(a.1, b.1, c.1))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let [a, b, c, d] = [
            self.at,
            apply(self.transform, (x1, y1)),
            apply(self.transform, (x2, y2)),
            apply(self.transform, (x, y)),
        ];
        self.curve(|t| {
            let s = 1.0 - t;
            let at = |a: f32, b: f32, c: f32, d: f32| {
                s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
            };
            (at(a.0, b.0, c.0, d.0), at(a.1, b.1, c.1, d.1))
        });
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_font;

    const ROOM: Room = Room {
        size: CellSize {
            width: 20,
            height: 20,
        },
        baseline: 15,
        px: 10.0,
    };

    fn trace(width: usize, height: usize) -> Trace {
        Trace {
            transform: Transform::default(),
            width,
            height,
            cover: vec![0.0; (width + 2) * height],
            start: (0.0, 0.0),
            at: (0.0, 0.0),
        }
    }

    fn polygon(size: (usize, usize), points: &[(f32, f32)]) -> Vec<f32> {
        let mut t = trace(size.0, size.1);
        t.move_to(points[0].0, points[0].1);
        points[1..].iter().for_each(|p| t.line_to(p.0, p.1));
        t.close();
        t.coverage()
    }

    #[test]
    fn coverage_is_the_share_of_each_pixel_inside() {
        let close = |found: &[f32], wanted: &[f32]| {
            let same = found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-4);
            assert!(same && found.len() == wanted.len(), "{found:?}");
        };
        let rect = [(0.5, 0.5), (2.25, 0.5), (2.25, 2.0), (0.5, 2.0)];
        let wanted = [0.25, 0.5, 0.125, 0.0, 0.5, 1.0, 0.25, 0.0];
        close(&polygon((4, 2), &rect), &wanted);
        let mut reversed = rect;
        reversed.reverse();
        close(&polygon((4, 2), &reversed), &wanted);
        let triangle = [(0.0, 0.0), (4.0, 2.0), (0.0, 2.0)];
        close(
            &polygon((4, 2), &triangle),
            &[0.75, 0.25, 0.0, 0.0, 1.0, 1.0, 0.75, 0.25],
        );
        // Parts outside are cut, not folded back in.
        let big = [(-9.0, -9.0), (9.0, -9.0), (9.0, 9.0), (-9.0, 9.0)];
        close(&polygon((2, 2), &big), &[1.0; 4]);
        let left = [(-9.0, 0.0), (1.0, 0.0), (1.0, 2.0), (-9.0, 2.0)];
        close(&polygon((2, 2), &left), &[1.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_circle_of_curves_has_its_area() {
        let mut t = trace(20, 20);
        t.move_to(18.0, 10.0);
        let k = 8.0 * 0.5523;
        t.curve_to(18.0, 10.0 + k, 10.0 + k, 18.0, 10.0, 18.0);
        t.curve_to(10.0 - k, 18.0, 2.0, 10.0 + k, 2.0, 10.0);
        t.curve_to(2.0, 10.0 - k, 10.0 - k, 2.0, 10.0, 2.0);
        t.curve_to(10.0 + k, 2.0, 18.0, 10.0 - k, 18.0, 10.0);
        t.close();
        let area: f32 = t.coverage().iter().sum();
        assert!((area - 201.06).abs() < 2.0, "{area}");
    }

    #[test]
    fn layers_are_painted_in_their_colors_on_the_baseline() {
        // A box from x 100 to 900 and y 0 to 700, of 1000 units.
        let face = EmojiFace::from_bytes(test_font::layered_font('🙂', [10, 200, 30, 255]));
        let glyph = face.render('🙂', ROOM).unwrap();
        assert_eq!((glyph.width, glyph.height), (20, 20));
        // The pen is at 5 and a unit is a hundredth of a pixel.
        for y in 0..20 {
            for x in 0..20 {
                let at = (y * 20 + x) * 4;
                let inside = (6..14).contains(&x) && (8..15).contains(&y);
                let wanted = if inside { [10, 200, 30, 255] } else { [0; 4] };
                assert_eq!(glyph.rgba[at..at + 4], wanted, "{x} {y}");
            }
        }
        assert_eq!(glyph.ymin, -5, "the box ends below the baseline");
        assert!(face.render('x', ROOM).is_none());
        let small = Room {
            size: CellSize {
                width: 5,
                height: 4,
            },
            baseline: 3,
            ..ROOM
        };
        let glyph = face.render('🙂', small).unwrap();
        assert_eq!((glyph.width, glyph.height), (5, 4), "scaled to fit");
    }

    #[test]
    fn layers_are_composited_in_their_mode() {
        let data = test_font::layered_font('🙂', [0; 4]);
        let face = Face::parse(&data, 0).unwrap();
        let (red, faint) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.5, 0.5]);
        let shown = |mode| {
            let mut canvas = Canvas {
                face: &face,
                width: 2,
                height: 1,
                pixels: vec![red, [0.0; 4]],
                outline: Vec::new(),
                clips: Vec::new(),
                layers: Vec::new(),
                transforms: Vec::new(),
            };
            canvas.push_layer(mode);
            canvas.pixels = vec![faint; 2];
            canvas.pop_layer();
            canvas.pop_layer();
            canvas.pixels
        };
        let mixed = [0.5, 0.0, 0.5, 1.0];
        assert_eq!(shown(CompositeMode::SourceOver), [mixed, faint]);
        assert_eq!(shown(CompositeMode::SourceIn), [faint, [0.0; 4]]);
        assert_eq!(shown(CompositeMode::SourceAtop), [mixed, [0.0; 4]]);
        assert_eq!(shown(CompositeMode::Multiply), [mixed, faint]);
    }

    #[test]
    fn bitmaps_are_scaled_to_the_room_and_centered() {
        // 4x2 pixels: the left half red, the right half clear.
        let red = [255, 0, 0, 255];
        let row = [red, red, [0; 4], [0; 4]].concat();
        let face = EmojiFace::from_bytes(test_font::bitmap_font('🙂', 4, 2, &row.repeat(2)));
        let glyph = face.render('🙂', ROOM).unwrap();
        assert_eq!((glyph.width, glyph.height), (20, 10));
        assert_eq!((glyph.xmin, glyph.ymin), (0, 15 - 5 - 10));
        assert_eq!(glyph.rgba[..4], red);
        assert_eq!(glyph.rgba[19 * 4..20 * 4], [0; 4]);
        assert!(face.render('x', ROOM).is_none());
    }

    #[test]
    fn scaling_down_keeps_the_color_of_half_clear_edges() {
        let pixels = [[255, 0, 0, 255], [0, 255, 0, 0]].concat();
        assert_eq!(resize(&pixels, (2, 1), (1, 1)), [255, 0, 0, 128]);
        let three = [[0, 0, 0, 255], [90, 0, 0, 255], [255, 0, 0, 255]].concat();
        // Each covers one pixel and half of the middle one.
        assert_eq!(
            resize(&three, (3, 1), (2, 1)),
            [30, 0, 0, 255, 200, 0, 0, 255]
        );
    }
}
