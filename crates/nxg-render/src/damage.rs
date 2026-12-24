//! What changed since the last frames, so the CPU renderer repaints only
//! that.
//!
//! [`Damage`] remembers the rows it was last given and compares: nothing in
//! the terminal has to report its changes. The unit is a band of pixel
//! rows across the window. Whatever is not a plain change of rows (another
//! size, layout, style or set of panes, images, shapes) repaints it all.

use std::collections::VecDeque;
use std::ops::Range;

use nxg_core::{Cell, Cursor, TermSize, Terminal};

use crate::paint::{Layout, Look};
use crate::shape::Shape;
use crate::style::{Header, Overlay, PaneView};

/// Frames remembered: buffers older than this are repainted whole.
const HISTORY: usize = 3;

/// Bands of pixel rows, in order and apart; `None` is the whole frame.
pub type Bands = Option<Vec<Range<u32>>>;

/// The last frame, and what changed in the last few.
#[derive(Debug, Default)]
pub struct Damage {
    window: Option<Window>,
    layers: Vec<Layer>,
    /// Newest first.
    recent: VecDeque<Bands>,
}

/// What repaints everything when it changes.
#[derive(Debug, PartialEq)]
struct Window {
    size: (u32, u32),
    layout: Layout,
    band: u32,
    shapes: Vec<Shape>,
    images: bool,
}

/// One terminal of the frame: the header, a pane or the overlay.
#[derive(Debug)]
struct Layer {
    place: Place,
    rows: Vec<Row>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    kind: Kind,
    layout: Layout,
    size: TermSize,
    look: Look,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Header,
    Pane(u64),
    Overlay,
}

/// All that the look of a row depends on.
#[derive(Debug, Default)]
struct Row {
    cells: Vec<Cell>,
    selected: Option<Range<u16>>,
    cursor: Option<Cursor>,
}

impl Row {
    /// Takes the state of `row`; returns whether it was another.
    fn update(&mut self, terminal: &Terminal, row: u16) -> bool {
        let cells = terminal.display_row(row);
        let selected = terminal.selected_cols(row);
        let cursor = Some(terminal.display_cursor()).filter(|c| c.visible && c.row == row);
        if self.cells == cells && self.selected == selected && self.cursor == cursor {
            return false;
        }
        self.cells.clear();
        self.cells.extend_from_slice(cells);
        self.selected = selected;
        self.cursor = cursor;
        true
    }
}

impl Damage {
    /// Forgets the last frames: the next one is painted whole.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// What to paint to turn a buffer into this frame, given that it holds
    /// the one from `age` frames ago (0: anything). Call it once per frame.
    #[allow(clippy::too_many_arguments)]
    pub fn next(
        &mut self,
        age: u8,
        size: (u32, u32),
        layout: Layout,
        header: Header<'_>,
        panes: &[PaneView<'_>],
        overlay: Option<Overlay<'_>>,
        shapes: &[Shape],
    ) -> Bands {
        let changed = self.update(size, layout, header, panes, overlay, shapes);
        self.recent.push_front(changed);
        self.recent.truncate(HISTORY);
        let age = usize::from(age);
        if age == 0 || age > self.recent.len() {
            return None;
        }
        let mut bands = Vec::new();
        for changed in self.recent.iter().take(age) {
            bands.extend(changed.as_ref()?.iter().cloned());
        }
        Some(merge(bands))
    }

    /// Takes this frame; returns what changed from the last one.
    fn update(
        &mut self,
        size: (u32, u32),
        layout: Layout,
        header: Header<'_>,
        panes: &[PaneView<'_>],
        overlay: Option<Overlay<'_>>,
        shapes: &[Shape],
    ) -> Bands {
        let grid = header.grid(layout);
        let top = header
            .rows
            .map(|t| (Kind::Header, t, header.layout(layout), Look::ACTIVE));
        let middle = panes.iter().map(|pane| {
            let at = grid.at(pane.col, pane.row);
            (Kind::Pane(pane.id), pane.terminal, at, pane.look())
        });
        let over = overlay.map(|o| {
            (
                Kind::Overlay,
                o.terminal,
                grid.at(o.col, o.row),
                Look::ACTIVE,
            )
        });

        let window = Window {
            size,
            layout,
            band: header.top,
            shapes: shapes.to_vec(),
            images: panes.iter().any(|pane| pane.terminal.shows_images()),
        };
        // Images may change without their rows doing so.
        let mut whole = window.images || self.window.as_ref() != Some(&window);
        self.window = Some(window);

        let mut bands = Vec::new();
        let mut count = 0;
        for (kind, terminal, layout, look) in top.into_iter().chain(middle).chain(over) {
            let place = Place {
                kind,
                layout,
                size: terminal.size(),
                look,
            };
            if self.layers.get(count).is_none_or(|l| l.place != place) {
                whole = true;
                self.layers.truncate(count);
                let rows = (0..place.size.rows()).map(|_| Row::default()).collect();
                self.layers.push(Layer { place, rows });
            }
            for (row, kept) in (0..).zip(&mut self.layers[count].rows) {
                if kept.update(terminal, row) {
                    bands.push(layout.reach(row));
                }
            }
            count += 1;
        }
        if self.layers.len() != count {
            whole = true;
            self.layers.truncate(count);
        }
        (!whole).then(|| merge(bands))
    }
}

/// `bands` in order, joining those that touch.
fn merge(mut bands: Vec<Range<u32>>) -> Vec<Range<u32>> {
    bands.sort_unstable_by_key(|band| band.start);
    let mut merged: Vec<Range<u32>> = Vec::new();
    for band in bands {
        match merged.last_mut() {
            Some(last) if band.start <= last.end => last.end = last.end.max(band.end),
            _ => merged.push(band),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Font;
    use crate::frame::Frame;
    use crate::palette::Palette;
    use crate::renderer::CpuRenderer;
    use crate::style::Style;
    use crate::test_font::box_font;

    const SIZE: (u32, u32) = (200, 160);

    fn test_font() -> Font {
        let chars: Vec<char> = ('!'..='~').collect();
        Font::from_bytes(box_font(&chars, 600), 0, None, 12.0).unwrap()
    }

    fn renderer(font: Font) -> CpuRenderer {
        CpuRenderer::new(Style {
            font,
            palette: Palette::default(),
            padding: 3,
            background_opacity: 1.0,
        })
    }

    fn terminal(cols: u16, rows: u16) -> Terminal {
        Terminal::new(TermSize::new(cols, rows).unwrap())
    }

    /// A window of `N` buffers used in turn, each checked against a frame
    /// painted from scratch.
    struct Window<const N: usize> {
        renderer: CpuRenderer,
        damage: Damage,
        buffers: [Vec<u32>; N],
        frames: usize,
    }

    impl<const N: usize> Window<N> {
        fn new(font: Font) -> Self {
            Self {
                renderer: renderer(font),
                damage: Damage::default(),
                buffers: std::array::from_fn(|_| vec![0xdead; (SIZE.0 * SIZE.1) as usize]),
                frames: 0,
            }
        }

        fn draw(
            &mut self,
            header: Header<'_>,
            panes: &[PaneView<'_>],
            overlay: Option<Overlay<'_>>,
            shapes: &[Shape],
        ) -> Bands {
            let age = if self.frames < N { 0 } else { N as u8 };
            let layout = self.renderer.layout();
            let bands = self
                .damage
                .next(age, SIZE, layout, header, panes, overlay, shapes);
            let pixels = &mut self.buffers[self.frames % N];
            self.frames += 1;
            let mut frame = Frame::new(pixels, SIZE.0, SIZE.1).unwrap();
            self.renderer.render_bands(
                header,
                panes,
                overlay,
                shapes,
                bands.as_deref(),
                &mut frame,
            );
            let mut whole = vec![0; pixels.len()];
            let mut frame = Frame::new(&mut whole, SIZE.0, SIZE.1).unwrap();
            self.renderer
                .render_layers(header, panes, overlay, shapes, &mut frame);
            assert!(*pixels == whole, "frame {} by {bands:?}", self.frames);
            bands
        }

        fn draw_one(&mut self, terminal: &Terminal) -> Bands {
            self.draw(Header::default(), &[PaneView::single(terminal)], None, &[])
        }
    }

    /// Output of all kinds, one frame after each piece.
    const OUTPUT: [&str; 18] = [
        "hello",
        " world",
        "\r\nsecond line\r\nthird",
        "\x1b[2;3H",
        "\x1b[31;44mcolor\x1b[0m",
        "\x1b[4;9mlines\x1b[0m",
        "\x1b[?25l",
        "\x1b[?25h",
        "\x1b[4 q",
        "",
        "\x1b[1;1H\x1b[K",
        "\x1b[2;5r\x1b[5;1H\nregion\n",
        "\x1b[r\x1b[99;1Hbottom\nscrolls\n",
        "a\n\n\n\n\n\n\n\n\n\n\n\n\n",
        "\x1b[?1049hfull screen",
        "\x1b[?1049l",
        "\x1b[2J",
        "e\u{301}\u{302} gÅj|Ñ\x1b[5;5Hxgj",
    ];

    fn check_output<const N: usize>(font: Font) {
        let mut window = Window::<N>::new(font);
        let mut t = terminal(20, 8);
        for piece in OUTPUT {
            t.advance(piece.as_bytes());
            window.draw_one(&t);
        }
        t.scroll_display(3);
        window.draw_one(&t);
        let (start, end) = (t.point_at(2, 1), t.point_at(4, 3));
        t.start_selection(nxg_core::selection::SelectionKind::Simple, start);
        t.extend_selection(end);
        window.draw_one(&t);
        t.clear_selection();
        window.draw_one(&t);
        t.scroll_display_to_bottom();
        window.draw_one(&t);
    }

    #[test]
    fn partial_frames_equal_whole_ones_on_one_two_and_three_buffers() {
        // Real glyphs overhang their row; the test font's never do.
        for font in [Some(test_font()), Font::system(17.0).ok()] {
            let Some(font) = font else { continue };
            check_output::<1>(font.clone());
            check_output::<2>(font.clone());
            check_output::<3>(font.clone());
            check_output::<4>(font); // More than remembered.
        }
    }

    #[test]
    fn only_the_rows_around_a_change_are_painted() {
        let mut window = Window::<1>::new(test_font());
        let mut t = terminal(20, 8);
        assert_eq!(window.draw_one(&t), None, "the first frame");
        assert_eq!(window.draw_one(&t), Some(vec![]), "nothing changed");
        t.advance(b"\x1b[4;1Hx");
        let layout = window.renderer.layout();
        // The cursor left row 0.
        let expected = merge(vec![layout.reach(0), layout.reach(3)]);
        assert_eq!(window.draw_one(&t), Some(expected));
        t.advance(b"y");
        assert_eq!(window.draw_one(&t), Some(vec![layout.reach(3)]));
    }

    #[test]
    fn panes_header_overlay_and_shapes_match_whole_frames() {
        let mut window = Window::<2>::new(test_font());
        let (mut left, mut right) = (terminal(9, 7), terminal(9, 7));
        let (mut bar, mut over) = (terminal(20, 1), terminal(6, 2));
        for step in 0..40 {
            left.advance(format!("l{step} ").as_bytes());
            if step % 3 == 0 {
                right.advance(format!("r{step}\r\n").as_bytes());
            }
            if step % 7 == 0 {
                bar.advance(format!("\rtab {step}").as_bytes());
            }
            over.advance(format!("\ro{step}").as_bytes());
            let focused = step / 10 % 2 == 0;
            let view = |id, terminal, col, focused| PaneView {
                id,
                terminal,
                col,
                row: 0,
                focused,
                dim: if focused { 0.0 } else { 0.3 },
            };
            let panes = [view(1, &left, 0, focused), view(2, &right, 10, !focused)];
            let header = Header {
                top: 5,
                rows: (step % 20 < 15).then_some(&bar),
            };
            let overlay = (step % 9 > 4).then_some(Overlay {
                terminal: &over,
                col: 4,
                row: step / 9,
            });
            let shapes = [Shape::Rect {
                x: 60,
                y: 0,
                width: 2,
                height: 150,
                color: 0xff00 + u32::from(step / 13),
            }];
            window.draw(header, &panes, overlay, &shapes);
        }
    }

    #[test]
    fn a_reset_and_images_paint_everything() {
        let mut window = Window::<1>::new(test_font());
        let mut t = terminal(20, 8);
        window.draw_one(&t);
        window.damage.reset();
        assert_eq!(window.draw_one(&t), None);
        t.advance(b"\x1b_Ga=T,f=32,s=1,v=1,c=2,r=2,C=1;/wAA/w==\x1b\\");
        assert_eq!(t.images().placements().len(), 1);
        assert_eq!(window.draw_one(&t), None);
        assert_eq!(window.draw_one(&t), None);
        t.advance(b"\x1b_Ga=d\x1b\\");
        assert_eq!(window.draw_one(&t), None, "the image is gone");
        assert_eq!(window.draw_one(&t), Some(vec![]));
        t.advance(crate::images::tests::placeholders(5, (4, 4), &[]).as_bytes());
        assert_eq!(window.draw_one(&t), None);
        assert_eq!(window.draw_one(&t), None);
        t.advance(b"\x1b[2J");
        assert_eq!(window.draw_one(&t), None, "its cells are gone");
        assert_eq!(window.draw_one(&t), Some(vec![]), "though not the image");
    }
}
