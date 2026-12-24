//! Images shown by kitty unicode placeholders.
//!
//! A program inside a multiplexer cannot place an image, since only the
//! multiplexer knows where its text ends up. It makes a virtual placement
//! (`U=1`) and prints [`PLACEHOLDER`] cells instead: text that scrolls, is
//! clipped and redrawn like any other. Each cell shows one cell of the image:
//! its foreground color is the image id, and up to three diacritics give the
//! row, the column and the high byte of the id. Those left out follow from
//! the cell to the left.

use std::collections::HashMap;
use std::ops::Range;

use super::Terminal;
use crate::cell::{Cell, Color, PLACEHOLDER};
use crate::image::Placement;

/// A rectangle of viewport cells that show a piece of an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePart {
    /// How the image is shown, anchored at cell 0, 0.
    pub placement: Placement,
    /// The viewport column and row of that anchor, maybe out of view.
    pub origin: (i32, i32),
    /// The cells that show it.
    pub cols: Range<u16>,
    pub rows: Range<u16>,
}

/// What a placeholder cell shows: a cell of image `id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    id: u32,
    row: u16,
    col: u16,
}

impl Piece {
    /// The piece `cell` shows, given that of the cell to its left; `None`
    /// for other cells.
    fn of(cell: &Cell, left: Option<Self>) -> Option<Self> {
        if cell.ch != PLACEHOLDER {
            return None;
        }
        let low = match cell.fg {
            Color::Default => 0,
            Color::Indexed(n) => u32::from(n),
            Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        };
        let [row, col, high] = cell.marks.numbers();
        // The next cell of the same image row, if nothing here denies it.
        let next = left
            .filter(|left| left.id & 0xff_ffff == low)
            .filter(|left| row.is_none_or(|row| row == left.row))
            .map(|left| Self {
                col: left.col.saturating_add(1),
                ..left
            })
            .filter(|next| col.is_none_or(|col| col == next.col));
        let high = match (high, next) {
            (Some(high), _) => u32::from(high) << 24,
            (None, Some(next)) => next.id & !0xff_ffff,
            (None, None) => 0,
        };
        Some(Self {
            id: high | low,
            row: row.or(next.map(|n| n.row)).unwrap_or(0),
            col: col.or(next.map(|n| n.col)).unwrap_or(0),
        })
    }
}

impl Terminal {
    /// The images that placeholder cells show in the viewport, as few
    /// rectangles as neighbouring cells allow.
    pub fn image_parts(&self) -> Vec<ImagePart> {
        let mut parts: Vec<ImagePart> = Vec::new();
        let images = self.images();
        if images.virtuals().is_empty() {
            return parts;
        }
        // The newest one of each image.
        let virtuals = images.virtuals().iter().map(|p| (p.image, *p));
        let virtuals: HashMap<u64, Placement> = virtuals.collect();
        // Parts from here on reach the row above.
        let mut above = 0;
        for row in 0..self.size().rows() {
            let start = parts.len();
            let mut left = None;
            for (col, cell) in (0u16..).zip(self.display_row(row)) {
                let last = left;
                left = Piece::of(cell, left);
                let Some(piece) = left else { continue };
                let origin = (
                    i32::from(col) - i32::from(piece.col),
                    i32::from(row) - i32::from(piece.row),
                );
                if let Some(part) = parts[start..].last_mut()
                    && last.is_some_and(|last| last.id == piece.id)
                    && (part.origin, part.cols.end) == (origin, col)
                {
                    part.cols.end += 1;
                    continue;
                }
                let key = images.by_id(piece.id).map(|image| image.key);
                if let Some(&placement) = key.and_then(|key| virtuals.get(&key)) {
                    parts.push(ImagePart {
                        placement,
                        origin,
                        cols: col..col + 1,
                        rows: row..row + 1,
                    });
                }
            }
            // Join each part to the one above that it goes on.
            let new = parts.split_off(start);
            let mut kept = above;
            for part in new {
                let same = |up: &&mut ImagePart| {
                    up.rows.end == row
                        && (up.origin, &up.cols) == (part.origin, &part.cols)
                        && up.placement == part.placement
                };
                match parts[above..].iter_mut().find(same) {
                    Some(up) => up.rows.end += 1,
                    None => parts.push(part),
                }
            }
            while parts.get(kept).is_some_and(|part| part.rows.end <= row) {
                kept += 1;
            }
            above = kept;
        }
        parts
    }

    /// Whether the viewport may show images.
    pub fn shows_images(&self) -> bool {
        !self.images().placements().is_empty() || !self.image_parts().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::diacritics::DIACRITICS;

    /// Stores a 1x1 image `id` with a virtual placement of 4x3 cells.
    fn image(t: &mut Terminal, id: u32) {
        t.advance(format!("\x1b_Ga=T,U=1,i={id},s=1,v=1,c=4,r=3,q=2;AAAAAA==\x1b\\").as_bytes());
    }

    fn color(id: u32) -> String {
        let [_, r, g, b] = id.to_be_bytes();
        format!("\x1b[38;2;{r};{g};{b}m")
    }

    fn cell(numbers: &[usize]) -> String {
        let marks = numbers.iter().map(|&n| DIACRITICS[n]);
        std::iter::once(PLACEHOLDER).chain(marks).collect()
    }

    type Shown = ((i32, i32), Range<u16>, Range<u16>);

    fn parts(t: &Terminal) -> Vec<Shown> {
        let parts = t.image_parts().into_iter();
        parts.map(|p| (p.origin, p.cols, p.rows)).collect()
    }

    #[test]
    fn a_virtual_placement_shows_only_through_its_cells() {
        let mut t = term(8, 4);
        image(&mut t, 0x01_0203);
        assert!(t.images().placements().is_empty() && !t.shows_images());
        assert_eq!((t.cursor().col, t.cursor().row), (0, 0), "no advance");
        t.advance(color(0x01_0203).as_bytes());
        for row in 0..3 {
            let cells: String = (0..4).map(|col| cell(&[row, col])).collect();
            t.advance(format!("\x1b[{};3H{cells}", row + 2).as_bytes());
        }
        assert_eq!(parts(&t), [((2, 1), 2..6, 1..4)], "one rectangle");
        t.advance(b"\x1b[3;4H\x1b[X");
        assert_eq!(
            parts(&t),
            [
                ((2, 1), 2..6, 1..2),
                ((2, 1), 2..3, 2..3),
                ((2, 1), 4..6, 2..3),
                ((2, 1), 2..6, 3..4)
            ],
            "an erased cell shows nothing"
        );
    }

    #[test]
    fn numbers_left_out_follow_from_the_cell_to_the_left() {
        let id = 0x2a00_0007;
        let mut t = term(8, 5);
        image(&mut t, id);
        image(&mut t, 7);
        let row = |cells: &[&[usize]]| cells.iter().map(|n| cell(n)).collect::<String>();
        // The 256-color form of an id below 256.
        let lines = [
            row(&[&[1, 0, 42], &[], &[1], &[1, 3]]),
            row(&[&[], &[]]),
            row(&[&[2, 1], &[]]),
            row(&[&[1, 0, 42], &[1, 2]]),
        ];
        t.advance(format!("\x1b[38;5;7m{}", lines.join("\r\n")).as_bytes());
        let ids: Vec<u32> = t
            .image_parts()
            .iter()
            .map(|p| t.images().image(p.placement.image).unwrap().id)
            .collect();
        assert_eq!(ids, [id, 7, 7, id, 7]);
        assert_eq!(
            parts(&t),
            [
                ((0, -1), 0..4, 0..1),
                ((0, 1), 0..2, 1..2),
                ((-1, 0), 0..2, 2..3),
                ((0, 2), 0..1, 3..4),
                ((-1, 2), 1..2, 3..4),
            ]
        );
    }

    #[test]
    fn placeholders_scroll_into_the_history_and_stay_text() {
        let mut t = term(4, 2);
        image(&mut t, 5);
        t.advance(format!("{}{}{}", color(5), cell(&[0, 0]), cell(&[0, 1])).as_bytes());
        t.select_all();
        let text = format!("{}{}\n", cell(&[0, 0]), cell(&[0, 1]));
        assert_eq!(t.selection_text(), Some(text));
        t.advance(b"\r\n\n\n");
        assert!(!t.shows_images());
        t.scroll_display(9);
        assert_eq!(parts(&t), [((0, 0), 0..2, 0..1)]);
    }

    #[test]
    fn only_deleting_by_image_removes_a_virtual_placement() {
        let mut t = term(4, 2);
        let show = |t: &mut Terminal| {
            image(t, 5);
            t.advance(format!("\x1b[H{}{}", color(5), cell(&[0, 0])).as_bytes());
            assert!(t.shows_images());
        };
        show(&mut t);
        for keys in ["d=a", "d=A", "d=C", "d=P,x=1,y=1", "d=X,x=1", "d=Z"] {
            t.advance(format!("\x1b_Ga=d,{keys}\x1b\\").as_bytes());
            assert!(t.shows_images(), "{keys}");
        }
        t.advance(b"\x1b_Ga=d,d=i,i=5,p=3\x1b\\");
        assert!(t.shows_images(), "another placement");
        t.advance(b"\x1b_Ga=d,d=i,i=5\x1b\\");
        assert!(!t.shows_images() && t.images().by_id(5).is_some());
        for keys in ["d=I,i=5", "d=R,x=1,y=9"] {
            show(&mut t);
            t.advance(format!("\x1b_Ga=d,{keys}\x1b\\").as_bytes());
            assert!(t.images().is_empty(), "{keys}");
        }
        show(&mut t);
        t.advance(b"\x1bc");
        assert!(t.images().virtuals().is_empty(), "RIS");
    }

    #[test]
    fn the_underline_color_does_not_change_other_attributes() {
        let mut t = term(4, 1);
        t.advance(b"\x1b[58;5;4ma\x1b[58;2;1;7;9mb\x1b[58:2::1:2:3mc\x1b[59md");
        for cell in t.row(0) {
            assert_eq!((cell.fg, cell.flags), Default::default());
        }
    }
}
