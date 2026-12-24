//! Finding text in the history and the screen, and scrolling to it.
//!
//! Matches are [`Span`]s in absolute lines (see [`crate::selection`]), so
//! they stay valid while output scrolls the screen into the history. A
//! match may run through a soft wrap. The alternate screen has no history:
//! only the screen is searched there.

use std::ops::RangeInclusive;

use super::{State, Terminal};
use crate::cell::{Cell, Flags, wraps};
use crate::selection::{Lines, Point, Span, logical_first, logical_last};

/// A char of the searched text and the cells it came from.
struct Glyph {
    ch: char,
    start: Point,
    end: Point,
}

/// Text to look for: matches any case unless it has an uppercase letter.
struct Needle {
    chars: Vec<char>,
    any_case: bool,
}

impl Needle {
    /// `None` for blank text, which would match every empty cell.
    fn new(text: &str) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        let any_case = !text.chars().any(char::is_uppercase);
        let chars = text.chars().collect();
        Some(Self { chars, any_case })
    }

    /// The matches in `text`, in order and not overlapping.
    fn find(&self, text: &[Glyph], found: &mut Vec<Span>) {
        let len = self.chars.len();
        let mut at = 0;
        while at + len <= text.len() {
            let candidate = &text[at..at + len];
            if candidate.iter().map(|g| &g.ch).eq(&self.chars) {
                found.push(Span {
                    start: candidate[0].start,
                    end: candidate[len - 1].end,
                    block: false,
                });
                at += len;
            } else {
                at += 1;
            }
        }
    }
}

impl State {
    /// Every absolute line that can be shown.
    fn shown_lines(&self) -> RangeInclusive<u64> {
        let first = if self.alt_active {
            self.screen_base()
        } else {
            self.scrollback.dropped
        };
        first..=self.screen_base() + u64::from(self.last_row())
    }

    /// The matches of `text` that start in `lines`, which must begin and
    /// end with whole logical lines.
    fn search(&self, text: &str, lines: RangeInclusive<u64>) -> Vec<Span> {
        let mut found = Vec::new();
        let Some(needle) = Needle::new(text) else {
            return found;
        };
        let last = *lines.end();
        let mut glyphs = Vec::new();
        for number in lines {
            let Some(cells) = self.line(number) else {
                continue;
            };
            let wraps = wraps(cells);
            // The blanks after the text of a line are not part of it.
            let blank = |cell: &Cell| cell.ch == ' ' && cell.marks.is_empty();
            let len = match cells.iter().rposition(|cell| !blank(cell)) {
                _ if wraps => cells.len(),
                text_end => text_end.map_or(0, |last| last + 1),
            };
            for (col, cell) in cells[..len].iter().enumerate() {
                let filler = |flag| cell.flags.contains(flag);
                if blank(cell) && (filler(Flags::WIDE_SPACER) || filler(Flags::WIDE_LEADER)) {
                    continue;
                }
                let start = Point::new(number, col as u16);
                let wide = u16::from(cell.flags.contains(Flags::WIDE));
                let end = Point::new(number, start.col + wide);
                let mut push = |ch| glyphs.push(Glyph { ch, start, end });
                if cell.ch.is_ascii() && cell.marks.is_empty() {
                    push(if needle.any_case {
                        cell.ch.to_ascii_lowercase()
                    } else {
                        cell.ch
                    });
                    continue;
                }
                for ch in std::iter::once(cell.ch).chain(cell.marks.iter()) {
                    if needle.any_case {
                        ch.to_lowercase().for_each(&mut push);
                    } else {
                        push(ch);
                    }
                }
            }
            if !wraps || number == last {
                needle.find(&glyphs, &mut found);
                glyphs.clear();
            }
        }
        found
    }
}

impl Terminal {
    /// Every match of `text` in the history and the screen, oldest first.
    /// Case is ignored unless `text` has an uppercase letter; blank text
    /// matches nothing.
    pub fn search(&self, text: &str) -> Vec<Span> {
        self.state.search(text, self.state.shown_lines())
    }

    /// The matches of `text` that show in the viewport.
    pub fn search_viewport(&self, text: &str) -> Vec<Span> {
        let top = self.point_at(0, 0).line;
        let bottom = top + u64::from(self.size().rows() - 1);
        let first = logical_first(&self.state, top).max(*self.state.shown_lines().start());
        let last = logical_last(&self.state, bottom);
        let mut found = self.state.search(text, first..=last);
        found.retain(|span| *span.lines().end() >= top && *span.lines().start() <= bottom);
        found
    }

    /// Scrolls so that absolute `line` is the top row, or as near as the
    /// history allows. Does nothing on the alternate screen.
    pub fn scroll_display_to(&mut self, line: u64) {
        if self.state.alt_active {
            return;
        }
        let back = self.state.screen_base().saturating_sub(line);
        let scrollback = &mut self.state.scrollback;
        scrollback.offset = usize::try_from(back)
            .unwrap_or(usize::MAX)
            .min(scrollback.len());
    }

    /// Scrolls absolute `line` to the middle unless it already shows below
    /// the first row (where a search bar may cover it).
    pub fn reveal(&mut self, line: u64) {
        let top = self.point_at(0, 0).line;
        let rows = u64::from(self.size().rows());
        if line <= top || line >= top + rows {
            self.scroll_display_to(line.saturating_sub(rows / 2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::Terminal;

    /// The matches as `(line, col)` of both ends.
    fn found(t: &Terminal, text: &str) -> Vec<[(u64, u16); 2]> {
        ends(&t.search(text))
    }

    fn ends(spans: &[crate::selection::Span]) -> Vec<[(u64, u16); 2]> {
        spans
            .iter()
            .map(|s| [(s.start.line, s.start.col), (s.end.line, s.end.col)])
            .collect()
    }

    #[test]
    fn matches_come_from_the_history_and_the_screen_in_order() {
        let mut t = term(8, 2);
        t.advance(b"one\r\nerror 1\r\ntwo\r\nerror 2");
        assert_eq!(t.scrollback_len(), 2);
        assert_eq!(found(&t, "error"), [[(1, 0), (1, 4)], [(3, 0), (3, 4)]]);
        assert!(found(&t, "three").is_empty());
    }

    #[test]
    fn case_counts_only_with_an_uppercase_letter() {
        let mut t = term(12, 1);
        t.advance("Ab ab ÁB".as_bytes());
        assert_eq!(found(&t, "ab").len(), 2);
        assert_eq!(found(&t, "Ab"), [[(0, 0), (0, 1)]]);
        assert_eq!(found(&t, "áb"), [[(0, 6), (0, 7)]]);
    }

    #[test]
    fn matches_run_through_soft_wraps_but_not_line_ends() {
        let mut t = term(4, 3);
        t.advance(b"abcdef\r\ngh");
        assert_eq!(found(&t, "de"), [[(0, 3), (1, 0)]]);
        assert!(found(&t, "fgh").is_empty());
    }

    #[test]
    fn wide_chars_and_marks_match_and_cover_their_cells() {
        let mut t = term(5, 2);
        // The second wide char does not fit in the first row.
        t.advance("ab日c日x\u{0301}".as_bytes());
        assert_eq!(found(&t, "日c日"), [[(0, 2), (1, 1)]]);
        assert_eq!(found(&t, "x\u{0301}"), [[(1, 2), (1, 2)]]);
    }

    #[test]
    fn matches_do_not_overlap_and_blank_text_finds_nothing() {
        let mut t = term(5, 1);
        t.advance(b"aaaaa");
        assert_eq!(found(&t, "aa").len(), 2);
        assert!(found(&t, "").is_empty());
        assert!(found(&t, "  ").is_empty());
        let mut t = term(5, 1);
        t.advance(b"a b");
        assert_eq!(found(&t, "a ").len(), 1);
        assert!(found(&t, "b ").is_empty(), "padding is not text");
    }

    #[test]
    fn the_alternate_screen_searches_only_itself() {
        let mut t = term(5, 2);
        t.advance(b"x\r\nx\r\nx\x1b[?1049h\x1b[Hx");
        assert_eq!(found(&t, "x"), [[(1, 0), (1, 0)]]);
        assert_eq!(ends(&t.search_viewport("x")), [[(1, 0), (1, 0)]]);
    }

    #[test]
    fn the_viewport_search_keeps_matches_wrapped_across_its_edges() {
        let mut t = term(4, 2);
        t.advance(b"xxab\r\n12abcd\r\nab\r\nzz");
        // Lines: xxab, 12ab|cd, ab, zz; the viewport shows cd and ab.
        t.scroll_display(1);
        assert_eq!(ends(&t.search_viewport("ab")), [[(3, 0), (3, 1)]]);
        assert_eq!(
            ends(&t.search_viewport("bc")),
            [[(1, 3), (2, 0)]],
            "its end shows"
        );
    }

    #[test]
    fn reveal_scrolls_only_when_the_line_is_out_of_sight() {
        let mut t = term(3, 4);
        for n in 0..20 {
            t.advance(format!("{n}\r\n").as_bytes());
        }
        let top = |t: &Terminal| t.point_at(0, 0).line;
        assert_eq!(top(&t), 17);
        t.reveal(18);
        assert_eq!(top(&t), 17, "already in view");
        t.reveal(10);
        assert_eq!(top(&t), 8);
        t.reveal(8);
        assert_eq!(top(&t), 6, "the first row counts as hidden");
        t.reveal(0);
        assert_eq!(top(&t), 0);
        t.reveal(20);
        assert_eq!(top(&t), 17, "never past the live screen");
        t.scroll_display_to(5);
        assert_eq!(top(&t), 5);
    }
}
