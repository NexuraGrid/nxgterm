//! Searching the history of a pane: the query, the match it is on and the
//! bar that shows both.
//!
//! The current match is the terminal's selection, so it is drawn, kept
//! and copied like any other; the app underlines the other matches in
//! view. Positions are absolute lines, so new output does not move them.

use nxg_core::selection::{Point, SelectionKind, Span};
use nxg_core::{TermSize, Terminal};

use crate::command_palette::Input;
use crate::ime::width_of;
use crate::panes::PaneId;

/// Longest query, in chars.
const MAX_QUERY: usize = 200;
/// The bar's width in cells, when the pane has room.
const BAR_COLS: u16 = 44;
const LABEL: &str = " Find: ";

/// What the app does after the search handled a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Close,
    Redraw,
    Ignore,
}

/// An open search.
#[derive(Debug)]
pub struct Search {
    /// The pane searched: the search ends when another one gets the focus.
    pub pane: PaneId,
    query: String,
    /// Where to look from: the current match, or the bottom of the view
    /// when the search opened.
    from: Point,
    /// The current match counted from the oldest (from 1) and how many
    /// there are, as of the last key.
    position: (usize, usize),
}

impl Search {
    /// A search of `pane`, showing `terminal`, from the bottom of the view.
    pub fn new(pane: PaneId, terminal: &Terminal) -> Self {
        let size = terminal.size();
        Self {
            pane,
            query: String::new(),
            from: terminal.point_at(size.cols() - 1, size.rows() - 1),
            position: (0, 0),
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Handles a key: typing finds the nearest match at or above the
    /// current one, Enter and Up go to older matches, Shift+Enter
    /// (`shift`) and Down to newer ones, both around the ends.
    pub fn handle(&mut self, input: Input, shift: bool, terminal: &mut Terminal) -> Outcome {
        match input {
            Input::Text(text) => {
                let room = MAX_QUERY.saturating_sub(self.query.chars().count());
                let typed = text.chars().filter(|c| !c.is_control()).take(room);
                self.query.extend(typed);
                self.go(terminal, |found, from| {
                    found.iter().rposition(|span| span.start <= from)
                });
            }
            Input::Backspace => {
                if self.query.pop().is_none() {
                    return Outcome::Ignore;
                }
                self.go(terminal, |found, from| {
                    found.iter().rposition(|span| span.start <= from)
                });
            }
            Input::Enter if shift => self.newer(terminal),
            Input::Down => self.newer(terminal),
            Input::Enter | Input::Up => self.go(terminal, |found, from| {
                found.iter().rposition(|span| span.start < from)
            }),
            Input::Escape => return Outcome::Close,
            Input::PageUp | Input::PageDown | Input::Home | Input::End => return Outcome::Ignore,
        }
        Outcome::Redraw
    }

    fn newer(&mut self, terminal: &mut Terminal) {
        self.go(terminal, |found, from| {
            let next = found.iter().position(|span| span.start > from);
            next.or(Some(0))
        });
    }

    /// Searches again and goes to the match `pick` chooses given where the
    /// search is; none picked means the newest one.
    fn go(&mut self, terminal: &mut Terminal, pick: impl Fn(&[Span], Point) -> Option<usize>) {
        let found = terminal.search(&self.query);
        if found.is_empty() {
            self.position = (0, 0);
            terminal.clear_selection();
            return;
        }
        let index = pick(&found, self.from).unwrap_or(found.len() - 1);
        let span = found[index];
        self.position = (index + 1, found.len());
        self.from = span.start;
        terminal.start_selection(SelectionKind::Simple, span.start);
        terminal.extend_selection(span.end);
        terminal.reveal(span.start.line);
    }

    /// The line to keep at the top of the view while output arrives: the
    /// one there now, if something was found or the view is on the history.
    /// None on the alternate screen, which does not scroll: the line would
    /// move the main screen when the program ends.
    pub fn held_top(&self, terminal: &Terminal) -> Option<u64> {
        let found = self.position.1 > 0 || terminal.display_offset() > 0;
        let held = found && !terminal.modes().alt_screen;
        held.then(|| terminal.point_at(0, 0).line)
    }

    /// The bar's width in cells over a pane `cols` wide.
    pub fn bar_cols(cols: u16) -> u16 {
        cols.clamp(1, BAR_COLS)
    }

    /// The one-row bar, `cols` wide on the color `surface`: the end of the
    /// query with the cursor after it, and the position among the matches.
    pub fn bar(&self, cols: u16, surface: (u8, u8, u8)) -> Terminal {
        let size = TermSize::new(cols.max(1), 1).expect("at least one cell");
        let mut bar = Terminal::new(size);
        let count = match (self.query.is_empty(), self.position) {
            (true, _) => String::new(),
            (false, (at, of)) => format!(" {at}/{of} "),
        };
        let count_cols = count.len() as u16;
        // One cell stays free for the cursor.
        let room = cols.saturating_sub(LABEL.len() as u16 + count_cols + 1);
        let mut shown = Vec::new();
        let mut used = 0;
        for ch in self.query.chars().rev() {
            used += width_of(&ch.to_string());
            if used > room {
                break;
            }
            shown.push(ch);
        }
        let shown: String = shown.into_iter().rev().collect();
        let (r, g, b) = surface;
        let blank = " ".repeat(usize::from(cols));
        let count_col = (cols + 1).saturating_sub(count_cols).max(1);
        bar.advance(
            format!(
                "\x1b[?7l\x1b[48;2;{r};{g};{b}m{blank}\x1b[1;{count_col}H{count}\x1b[1;1H{LABEL}{shown}"
            )
            .as_bytes(),
        );
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::PaneIds;

    /// Lines `0 foo` to `9 foo` on a screen three rows tall.
    fn terminal() -> Terminal {
        let mut terminal = Terminal::new(TermSize::new(10, 3).unwrap());
        let lines: Vec<String> = (0..10).map(|n| format!("{n} foo")).collect();
        terminal.advance(lines.join("\r\n").as_bytes());
        terminal
    }

    fn open(terminal: &Terminal) -> Search {
        Search::new(PaneIds::default().next(), terminal)
    }

    fn type_in(search: &mut Search, terminal: &mut Terminal, text: &str) {
        let outcome = search.handle(Input::Text(text.into()), false, terminal);
        assert_eq!(outcome, Outcome::Redraw);
    }

    fn current(terminal: &Terminal) -> Option<u64> {
        terminal.selection().map(|s| s.anchor().line)
    }

    fn text(bar: &Terminal) -> String {
        bar.row(0).iter().map(|cell| cell.ch).collect()
    }

    #[test]
    fn output_does_not_move_the_view_once_something_is_found() {
        let mut t = terminal();
        let mut search = open(&t);
        let print = |search: &Search, t: &mut Terminal| {
            let top = search.held_top(t);
            t.advance(b"\r\nnew\r\nnew\r\nnew\r\nnew");
            if let Some(top) = top {
                t.scroll_display_to(top);
            }
        };
        print(&search, &mut t);
        assert_eq!(t.display_offset(), 0, "nothing found: follows the output");
        type_in(&mut search, &mut t, "new");
        let top = t.point_at(0, 0).line;
        assert_eq!(t.display_offset(), 0, "found on the live screen");
        print(&search, &mut t);
        assert_eq!(t.point_at(0, 0).line, top);
        print(&search, &mut t);
        assert_eq!(t.point_at(0, 0).line, top);
    }

    #[test]
    fn leaving_a_full_screen_program_shows_the_live_screen() {
        let mut t = terminal();
        t.advance(b"\x1b[?1049hfull");
        let mut search = open(&t);
        type_in(&mut search, &mut t, "full");
        let top = search.held_top(&t);
        t.advance(b"\x1b[?1049l\r\nmore\r\nmore");
        if let Some(top) = top {
            t.scroll_display_to(top);
        }
        assert_eq!(t.display_offset(), 0);
    }

    #[test]
    fn typing_selects_the_newest_match_and_enter_goes_back_and_around() {
        let mut t = terminal();
        let mut search = open(&t);
        type_in(&mut search, &mut t, "foo");
        assert_eq!((current(&t), search.position), (Some(9), (10, 10)));
        assert_eq!(t.selection_text().as_deref(), Some("foo"));
        search.handle(Input::Enter, false, &mut t);
        assert_eq!((current(&t), search.position), (Some(8), (9, 10)));
        for _ in 0..8 {
            search.handle(Input::Up, false, &mut t);
        }
        assert_eq!(current(&t), Some(0));
        assert_eq!(t.point_at(0, 0).line, 0, "scrolled to it");
        search.handle(Input::Enter, false, &mut t);
        assert_eq!(current(&t), Some(9), "around to the newest");
        search.handle(Input::Enter, true, &mut t);
        assert_eq!(current(&t), Some(0), "shift: around to the oldest");
        search.handle(Input::Down, false, &mut t);
        assert_eq!(current(&t), Some(1));
    }

    #[test]
    fn editing_the_query_stays_near_the_current_match() {
        let mut t = terminal();
        let mut search = open(&t);
        type_in(&mut search, &mut t, "4");
        assert_eq!(current(&t), Some(4));
        search.handle(Input::Backspace, false, &mut t);
        assert_eq!((current(&t), search.position), (None, (0, 0)));
        type_in(&mut search, &mut t, "foo");
        assert_eq!(current(&t), Some(3), "the nearest one above");
        type_in(&mut search, &mut t, "x");
        assert_eq!((current(&t), search.position), (None, (0, 0)));
    }

    #[test]
    fn matches_that_arrive_later_are_found_and_keep_the_place() {
        let mut t = terminal();
        let mut search = open(&t);
        type_in(&mut search, &mut t, "foo");
        search.handle(Input::Enter, false, &mut t);
        t.advance(b"\r\nfoo\r\nbar");
        search.handle(Input::Down, false, &mut t);
        assert_eq!((current(&t), search.position), (Some(9), (10, 11)));
    }

    #[test]
    fn escape_closes_and_unused_keys_do_nothing() {
        let mut t = terminal();
        let mut search = open(&t);
        let mut press = |input| search.handle(input, false, &mut t);
        assert_eq!(press(Input::Backspace), Outcome::Ignore);
        assert_eq!(press(Input::PageUp), Outcome::Ignore);
        assert_eq!(press(Input::Escape), Outcome::Close);
    }

    #[test]
    fn the_bar_shows_the_query_cursor_and_position() {
        let mut t = terminal();
        let mut search = open(&t);
        let bar = search.bar(24, (1, 2, 3));
        assert_eq!(text(&bar).trim_end(), " Find:");
        assert_eq!(bar.cursor().col, 7);
        type_in(&mut search, &mut t, "foo");
        let bar = search.bar(24, (1, 2, 3));
        assert_eq!(text(&bar), " Find: foo        10/10 ");
        assert_eq!(bar.cursor().col, 10);
    }

    #[test]
    fn a_long_query_shows_its_end_and_a_narrow_bar_does_not_panic() {
        let mut t = terminal();
        let mut search = open(&t);
        type_in(&mut search, &mut t, "abcdef日本");
        // A wide char's second cell reads as a blank.
        assert_eq!(text(&search.bar(18, (0, 0, 0))), " Find: f日 本   0/0 ");
        for cols in 1..12 {
            search.bar(cols, (0, 0, 0));
        }
        type_in(&mut search, &mut t, &"x".repeat(1000));
        assert_eq!(search.query().chars().count(), MAX_QUERY);
        type_in(&mut search, &mut t, "\u{1b}[2J");
        assert!(!search.query().contains('\u{1b}'));
    }
}
