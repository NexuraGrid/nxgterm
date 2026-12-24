//! Grid cells and their colors and attributes.

use crate::diacritics::{self, DIACRITICS};

/// The char of a cell that shows a piece of an image (kitty unicode
/// placeholders). Its marks say which row and column of the image, and its
/// foreground color which image.
pub const PLACEHOLDER: char = '\u{10eeee}';

/// A cell color. `Default` lets the renderer pick the theme's fg/bg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    /// Palette index: 0-15 ANSI, 16-231 color cube, 232-255 grayscale.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Text attributes as a small bit set; the underline style takes three
/// bits of it (see [`Flags::underline`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u16);

impl Flags {
    pub const BOLD: Self = Self(1);
    pub const INVERSE: Self = Self(1 << 1);
    /// Underlined in any style (see [`Flags::underline`]).
    pub const UNDERLINE: Self = Self(1 << 2);
    pub const ITALIC: Self = Self(1 << 3);
    /// Set on the last cell of a row that autowrap continued on the next
    /// row (a soft wrap). It lives in the cell so that it moves with the
    /// row through scrolling and into the history, and disappears when that
    /// cell is rewritten or erased.
    pub const WRAPLINE: Self = Self(1 << 4);
    /// A double-width character; the next cell is its [`Flags::WIDE_SPACER`].
    pub const WIDE: Self = Self(1 << 5);
    /// The blank right half of the [`Flags::WIDE`] cell before it.
    pub const WIDE_SPACER: Self = Self(1 << 6);
    /// The blank last cell of a soft-wrapped row that a wide char did not
    /// fit in (it went to the next row). Not part of the text: a reflow
    /// drops it.
    pub const WIDE_LEADER: Self = Self(1 << 7);
    /// Faint: the foreground is drawn halfway to the background.
    pub const DIM: Self = Self(1 << 8);
    /// Concealed: the foreground is drawn in the background color.
    pub const HIDDEN: Self = Self(1 << 9);
    /// Crossed out.
    pub const STRIKE: Self = Self(1 << 10);
    pub const OVERLINE: Self = Self(1 << 11);
    /// Bits 12-14: the underline style beyond [`Underline::Single`].
    const STYLE_SHIFT: u16 = 12;
    const STYLE_MASK: u16 = 0b111 << Self::STYLE_SHIFT;

    /// The underline style, [`Underline::None`] without [`Flags::UNDERLINE`].
    pub fn underline(self) -> Underline {
        if !self.contains(Self::UNDERLINE) {
            return Underline::None;
        }
        match (self.0 & Self::STYLE_MASK) >> Self::STYLE_SHIFT {
            1 => Underline::Double,
            2 => Underline::Curly,
            3 => Underline::Dotted,
            4 => Underline::Dashed,
            _ => Underline::Single,
        }
    }

    /// Sets the underline style ([`Underline::None`] removes it).
    pub fn set_underline(&mut self, style: Underline) {
        let bits = match style {
            Underline::None | Underline::Single => 0,
            Underline::Double => 1,
            Underline::Curly => 2,
            Underline::Dotted => 3,
            Underline::Dashed => 4,
        };
        self.0 = (self.0 & !Self::STYLE_MASK) | (bits << Self::STYLE_SHIFT);
        if style == Underline::None {
            self.remove(Self::UNDERLINE);
        } else {
            self.insert(Self::UNDERLINE);
        }
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

/// How a cell is underlined (SGR 4, `4:x` and 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// The zero-width chars (combining marks, ZWJ, variation selectors) that
/// follow a cell's char, in input order. It holds at most
/// [`Marks::CAPACITY`]; further marks are dropped. Each mark is packed in
/// three bytes (a char fits in 21 bits) so that a cell stays small.
///
/// The last slot of a linked cell holds its [`LinkId`] instead of a mark,
/// for the same reason; see [`Cell::link`].
///
/// The marks of a [`PLACEHOLDER`] cell are up to three diacritics that
/// stand for numbers. They are kept as numbers, ten bits each, over both
/// slots; see [`Marks::numbers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks([[u8; 3]; Marks::CAPACITY]);

/// Names an address in the terminal's table of links.
pub type LinkId = u16;

/// The third byte of a slot that holds a [`LinkId`]; higher than that of
/// any char.
const LINK_TAG: u8 = 0x80;

/// The third byte of both slots of a [`PLACEHOLDER`] with numbers; also
/// higher than that of any char.
const NUMBERS_TAG: u8 = 0x40;

impl Marks {
    pub const CAPACITY: usize = 2;

    /// No marks, on a cell that links to `link`.
    pub(crate) fn linked(link: Option<LinkId>) -> Self {
        let mut marks = Self::default();
        if let Some([a, b]) = link.map(LinkId::to_le_bytes) {
            marks.0[Self::CAPACITY - 1] = [a, b, LINK_TAG];
        }
        marks
    }

    /// Appends `mark`; returns `false` (dropping it) when full.
    pub fn push(&mut self, mark: char) -> bool {
        let Some(slot) = self.0.iter_mut().find(|slot| **slot == [0; 3]) else {
            return false;
        };
        let [a, b, c, _] = u32::from(mark).to_le_bytes();
        *slot = [a, b, c];
        true
    }

    pub fn iter(self) -> impl Iterator<Item = char> {
        let mut chars = [None; 3];
        if self.0[0][2] == NUMBERS_TAG {
            chars = self.numbers().map(|n| Some(DIACRITICS[usize::from(n?)]));
        } else {
            let used = |slot: &[u8; 3]| *slot != [0; 3] && slot[2] != LINK_TAG;
            let slots = self.0.into_iter().take_while(used);
            for (ch, [a, b, c]) in chars.iter_mut().zip(slots) {
                *ch = char::from_u32(u32::from_le_bytes([a, b, c, 0]));
            }
        }
        chars.into_iter().flatten()
    }

    /// The numbers the marks of a [`PLACEHOLDER`] stand for: the row and the
    /// column of the image, and the high byte of its id.
    pub fn numbers(self) -> [Option<u16>; 3] {
        let [[a, b, tag], [c, d, _]] = self.0;
        if tag != NUMBERS_TAG {
            return [None; 3];
        }
        let packed = u32::from_le_bytes([a, b, c, d]);
        [0, 10, 20].map(|shift| ((packed >> shift & 0x3ff) as u16).checked_sub(1))
    }

    /// Appends the number `mark` stands for; anything else is dropped.
    fn push_number(&mut self, mark: char) -> bool {
        let numbers = self.numbers();
        let free = numbers.iter().position(Option::is_none);
        let (Some(at), Some(number)) = (free, diacritics::index(mark)) else {
            return false;
        };
        let [[a, b, _], [c, d, _]] = self.0;
        let packed = u32::from_le_bytes([a, b, c, d]) | u32::from(number + 1) << (10 * at);
        let [a, b, c, d] = packed.to_le_bytes();
        self.0 = [[a, b, NUMBERS_TAG], [c, d, NUMBERS_TAG]];
        true
    }

    pub fn is_empty(self) -> bool {
        self.0[0] == [0; 3]
    }
}

/// One character cell of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    /// Zero-width chars drawn over `ch` and copied after it.
    pub marks: Marks,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            marks: Marks::default(),
            fg: Color::Default,
            bg: Color::Default,
            flags: Flags::default(),
        }
    }
}

/// Whether `ch` takes no cell of its own (a combining mark, ZWJ, a
/// variation selector): the terminal stores it in the previous cell's
/// [`Marks`].
pub fn is_zero_width(ch: char) -> bool {
    unicode_width::UnicodeWidthChar::width(ch) == Some(0)
}

/// Whether `row` continues on the next row (see [`Flags::WRAPLINE`]).
pub fn wraps(row: &[Cell]) -> bool {
    row.last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

/// Blanks every half of a wide pair in `row` whose other half is gone, so
/// that edits never leave a wide character without its spacer or a spacer
/// without its character. The orphan keeps its colors.
pub fn repair_wide(row: &mut [Cell]) {
    let is = |cell: Option<&Cell>, flag| cell.is_some_and(|c| c.flags.contains(flag));
    for i in 0..row.len() {
        let orphan = (is(row.get(i), Flags::WIDE) && !is(row.get(i + 1), Flags::WIDE_SPACER))
            || (is(row.get(i), Flags::WIDE_SPACER) && !(i > 0 && is(row.get(i - 1), Flags::WIDE)));
        if orphan {
            row[i].unwide();
        }
    }
}

impl Cell {
    /// Appends a zero-width char to the cell; returns `false` when it is
    /// dropped (no room, or a [`PLACEHOLDER`] it says nothing to).
    pub fn push_mark(&mut self, mark: char) -> bool {
        if self.ch == PLACEHOLDER {
            self.marks.push_number(mark)
        } else {
            self.marks.push(mark)
        }
    }

    /// The link the cell belongs to, if any.
    pub fn link(&self) -> Option<LinkId> {
        let [a, b, tag] = self.marks.0[Marks::CAPACITY - 1];
        (tag == LINK_TAG).then(|| LinkId::from_le_bytes([a, b]))
    }

    /// Turns either half of a wide pair into a plain blank, keeping colors.
    pub fn unwide(&mut self) {
        self.ch = ' ';
        self.marks = Marks::default();
        self.flags.remove(Flags::WIDE);
        self.flags.remove(Flags::WIDE_SPACER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_cell_keeps_one_mark_beside_its_link() {
        for link in [0, 7, u16::MAX] {
            let mut cell = Cell {
                marks: Marks::linked(Some(link)),
                ..Cell::default()
            };
            assert_eq!(cell.link(), Some(link));
            assert!(cell.marks.is_empty());
            assert_eq!(cell.marks.iter().count(), 0);
            assert!(cell.marks.push('\u{10ffff}'));
            assert!(!cell.marks.push('\u{0301}'), "the other slot is the link");
            assert_eq!(cell.marks.iter().collect::<String>(), "\u{10ffff}");
            assert_eq!(cell.link(), Some(link));
        }
        let mut cell = Cell::default();
        assert!(cell.marks.push('\u{0301}') && cell.marks.push('\u{10ffff}'));
        assert_eq!(cell.link(), None);
    }

    #[test]
    fn a_placeholder_keeps_three_numbers_and_the_cell_its_size() {
        assert_eq!(std::mem::size_of::<Cell>(), 20);
        let mut cell = Cell {
            ch: PLACEHOLDER,
            ..Cell::default()
        };
        assert_eq!(cell.marks.numbers(), [None; 3]);
        assert!(!cell.push_mark('\u{301}'), "not a number");
        let marks = [DIACRITICS[0], DIACRITICS[296], DIACRITICS[255]];
        for (i, mark) in marks.into_iter().enumerate() {
            assert!(cell.push_mark(mark));
            assert!(!cell.marks.is_empty());
            assert!(cell.marks.iter().eq(marks[..=i].iter().copied()));
        }
        assert_eq!(cell.marks.numbers(), [Some(0), Some(296), Some(255)]);
        assert!(!cell.push_mark(DIACRITICS[1]), "full");
        assert_eq!(cell.link(), None);
    }

    #[test]
    fn flags_insert_and_remove() {
        let mut flags = Flags::default();
        flags.insert(Flags::BOLD);
        flags.insert(Flags::INVERSE);
        assert!(flags.contains(Flags::BOLD) && flags.contains(Flags::INVERSE));
        flags.remove(Flags::BOLD);
        assert!(!flags.contains(Flags::BOLD) && flags.contains(Flags::INVERSE));
    }

    fn cell(ch: char, flags: Flags) -> Cell {
        Cell {
            ch,
            bg: Color::Indexed(1),
            flags,
            ..Cell::default()
        }
    }

    #[test]
    fn repair_wide_blanks_orphan_halves_and_keeps_whole_pairs() {
        let (wide, spacer, none) = (Flags::WIDE, Flags::WIDE_SPACER, Flags::default());
        let mut row = [
            cell('日', wide),
            cell(' ', spacer),
            cell('本', wide),
            cell('x', none),
            cell(' ', spacer),
            cell('語', wide),
        ];
        repair_wide(&mut row);
        let blank = cell(' ', none);
        assert_eq!(row[..2], [cell('日', wide), cell(' ', spacer)]);
        assert_eq!(row[2..], [blank, cell('x', none), blank, blank]);
    }

    #[test]
    fn marks_keep_their_order_up_to_the_capacity() {
        let mut marks = Marks::default();
        assert!(marks.is_empty());
        assert!(marks.push('\u{301}') && marks.push('\u{10ffff}'));
        assert!(!marks.push('\u{302}'), "full");
        assert_eq!(marks.iter().collect::<String>(), "\u{301}\u{10ffff}");
        assert!(!marks.is_empty());
    }

    #[test]
    fn marks_keep_a_cell_at_twenty_bytes() {
        assert_eq!(std::mem::size_of::<Cell>(), 20);
    }

    #[test]
    fn combining_marks_and_joiners_are_zero_width() {
        assert!(is_zero_width('\u{301}') && is_zero_width('\u{200d}'));
        assert!(!is_zero_width('e') && !is_zero_width('日'));
        assert!(!is_zero_width('\n'), "controls have no width at all");
    }

    #[test]
    fn unwide_drops_the_marks() {
        let mut wide = cell('日', Flags::WIDE);
        wide.marks.push('\u{301}');
        wide.unwide();
        assert_eq!(wide, cell(' ', Flags::default()));
    }

    #[test]
    fn default_cell_is_blank() {
        let cell = Cell::default();
        assert_eq!(
            (cell.ch, cell.fg, cell.bg),
            (' ', Color::Default, Color::Default)
        );
        assert!(cell.marks.is_empty());
    }
}
