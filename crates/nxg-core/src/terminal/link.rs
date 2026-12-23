//! Links: OSC 8 hyperlinks (`ESC ] 8 ; params ; uri ST`) and plain URLs in
//! the text.
//!
//! The text shown for an OSC 8 link can say anything, so only web and mail
//! addresses count as links: a `file:` URL would let any output offer to
//! run a program. Everything else prints as plain text.
//!
//! Cells hold a [`LinkId`] into a table of addresses. The table is bounded;
//! when full, addresses no cell uses any more are dropped, and links that
//! still do not fit print as plain text.

use std::collections::HashMap;
use std::sync::Arc;

use super::{State, Terminal};
use crate::cell::{Cell, Flags, LinkId};
use crate::selection::{Lines, Point, Span, after, before};

/// Longest address, in bytes (OSC 8) or cells (plain text).
const MAX_ADDRESS: usize = 2048;
/// Most different addresses kept.
const MAX_LINKS: usize = 4096;

/// Whether `address` may be opened: http, https or mailto, of printable
/// chars that are valid in a URL.
pub fn is_openable(address: &str) -> bool {
    let has = |scheme: &str| {
        address
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && address.len() > scheme.len()
    };
    // Some mail programs attach local files named in the address.
    let mail = has("mailto:") && !address.to_ascii_lowercase().contains("attach");
    (has("http://") || has("https://") || mail)
        && address.len() <= MAX_ADDRESS
        && address.chars().all(is_url_char)
}

/// Whether `ch` can be part of a URL. Letters beyond ASCII are, as
/// browsers show them unescaped.
fn is_url_char(ch: char) -> bool {
    match ch {
        '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' => false,
        _ => ch.is_ascii_graphic() || (!ch.is_ascii() && ch.is_alphanumeric()),
    }
}

/// A link on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub address: String,
    /// The cells it covers.
    pub span: Span,
}

/// The addresses cells link to.
#[derive(Debug, Default)]
pub(super) struct Links {
    addresses: HashMap<LinkId, Arc<str>>,
    ids: HashMap<Arc<str>, LinkId>,
    /// The id tried next.
    next: LinkId,
    /// New links refused before the table is swept again, so that a full
    /// one does not cost a sweep per link.
    refuse: usize,
}

impl State {
    /// OSC 8: text printed from now on links to `uri`, or to nothing when
    /// it is empty or not [`is_openable`].
    pub(super) fn set_link(&mut self, uri: &[u8]) {
        self.link = None;
        let Some(address) = std::str::from_utf8(uri).ok().filter(|a| is_openable(a)) else {
            return;
        };
        if let Some(&id) = self.links.ids.get(address) {
            self.link = Some(id);
            return;
        }
        if self.links.addresses.len() >= MAX_LINKS {
            if self.links.refuse > 0 {
                self.links.refuse -= 1;
                return;
            }
            self.sweep_links();
            if self.links.addresses.len() > MAX_LINKS * 3 / 4 {
                self.links.refuse = MAX_LINKS / 4;
            }
            if self.links.addresses.len() >= MAX_LINKS {
                return;
            }
        }
        let links = &mut self.links;
        while links.addresses.contains_key(&links.next) {
            links.next = links.next.wrapping_add(1);
        }
        let address: Arc<str> = address.into();
        links.addresses.insert(links.next, address.clone());
        links.ids.insert(address, links.next);
        self.link = Some(links.next);
    }

    /// Forgets the addresses no cell links to.
    fn sweep_links(&mut self) {
        let mut used = std::collections::HashSet::new();
        let history = (0..self.scrollback.len()).map(|i| self.scrollback.line(i));
        let screens = std::iter::once(&self.screen).chain(self.dormant.as_deref());
        let rows = screens
            .flat_map(|screen| (0..screen.grid.size().rows()).map(|row| screen.grid.row(row)));
        for cell in history.chain(rows).flatten() {
            used.extend(cell.link());
        }
        self.links.addresses.retain(|id, _| used.contains(id));
        self.links.ids.retain(|_, id| used.contains(id));
    }

    /// The OSC 8 link of the cell at `point`, over every cell around it
    /// with the same address. It goes on in the next line when it reaches
    /// the edge of the grid, as programs that wrap text themselves do.
    fn osc_link(&self, point: Point) -> Option<Link> {
        let link = |p: Point| self.line(p.line)?.get(usize::from(p.col))?.link();
        let id = link(point)?;
        let address = self.links.addresses.get(&id)?.to_string();
        let last_col = self.cols() - 1;
        let same = |p: &Point| link(*p) == Some(id);
        let prev = |p: Point| match p.col {
            0 => Some(Point::new(p.line.checked_sub(1)?, last_col)),
            col => Some(Point::new(p.line, col - 1)),
        };
        let next = |p: Point| match p.col {
            col if col >= last_col => Some(Point::new(p.line + 1, 0)),
            col => Some(Point::new(p.line, col + 1)),
        };
        let walk = |step: &dyn Fn(Point) -> Option<Point>| {
            std::iter::successors(Some(point), |&p| step(p).filter(same))
                .take(MAX_ADDRESS)
                .last()
                .unwrap_or(point)
        };
        Some(Link {
            address,
            span: Span {
                start: walk(&prev),
                end: walk(&next),
                block: false,
            },
        })
    }

    /// The plain http or https URL whose text covers `point`. Punctuation
    /// that ends a sentence or closes a bracket around it is left out.
    fn url_at(&self, point: Point) -> Option<Link> {
        let cell = |p: Point| self.line(p.line)?.get(usize::from(p.col)).copied();
        let filler =
            |c: &Cell| c.flags.contains(Flags::WIDE_SPACER) || c.flags.contains(Flags::WIDE_LEADER);
        let part = |p: &Point| cell(*p).is_some_and(|c| filler(&c) || is_url_char(c.ch));
        if !part(&point) {
            return None;
        }
        let start = std::iter::successors(Some(point), |&p| before(self, p).filter(part))
            .take(MAX_ADDRESS)
            .last()?;
        let text: Vec<(char, Point)> =
            std::iter::successors(Some(start), |&p| after(self, p).filter(part))
                .take(2 * MAX_ADDRESS)
                .filter_map(|p| cell(p).filter(|c| !filler(c)).map(|c| (c.ch, p)))
                .collect();
        let starts_with = |at: usize, scheme: &str| {
            text.len() > at + scheme.len()
                && scheme
                    .chars()
                    .zip(&text[at..])
                    .all(|(want, (ch, _))| ch.eq_ignore_ascii_case(&want))
        };
        let first = (0..text.len())
            .find(|&at| starts_with(at, "http://") || starts_with(at, "https://"))?;
        let mut url = &text[first..];
        while let Some(((last, _), rest)) = url.split_last() {
            let count = |wanted: char| url.iter().filter(|(ch, _)| *ch == wanted).count();
            let trim = match last {
                '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' => true,
                ')' => count(')') > count('('),
                ']' => count(']') > count('['),
                _ => false,
            };
            if !trim {
                break;
            }
            url = rest;
        }
        let address: String = url.iter().map(|(ch, _)| ch).collect();
        let (start, mut end) = (url.first()?.1, url.last()?.1);
        if cell(end).is_some_and(|c| c.flags.contains(Flags::WIDE)) {
            end.col += 1;
        }
        let host = address.split_once("://").map_or("", |(_, host)| host);
        let named = host.starts_with(|c: char| c.is_alphanumeric() || c == '[');
        ((start..=end).contains(&point) && named && is_openable(&address)).then_some(Link {
            address,
            span: Span {
                start,
                end,
                block: false,
            },
        })
    }
}

impl Terminal {
    /// The link at viewport cell `col`, `row`: an OSC 8 one, or a URL in
    /// the text.
    pub fn link_at(&self, col: u16, row: u16) -> Option<Link> {
        let point = self.point_at(col, row);
        self.state
            .osc_link(point)
            .or_else(|| self.state.url_at(point))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn osc8(address: &str, text: &str) -> String {
        format!("\x1b]8;;{address}\x1b\\{text}\x1b]8;;\x1b\\")
    }

    fn address(t: &Terminal, col: u16, row: u16) -> Option<String> {
        t.link_at(col, row).map(|link| link.address)
    }

    fn ends(link: &Link) -> [(u64, u16); 2] {
        let Span { start, end, .. } = link.span;
        [(start.line, start.col), (end.line, end.col)]
    }

    #[test]
    fn osc_8_links_the_text_printed_until_it_ends() {
        let mut t = term(20, 2);
        t.advance(format!("a {} b", osc8("https://x.org/a;b?c", "here")).as_bytes());
        let link = t.link_at(3, 0).unwrap();
        assert_eq!(link.address, "https://x.org/a;b?c");
        assert_eq!(ends(&link), [(0, 2), (0, 5)]);
        assert_eq!(t.link_at(1, 0), None);
        assert_eq!(t.link_at(6, 0), None);
    }

    #[test]
    fn colors_and_cursor_moves_do_not_end_a_link_but_a_reset_does() {
        let mut t = term(20, 2);
        t.advance(b"\x1b]8;id=1;https://x.org\x07a\x1b[0mb\x1b7\x1b[2;1Hc\x1b8d");
        for (col, row) in [(0, 0), (1, 0), (2, 0), (0, 1)] {
            assert!(t.link_at(col, row).is_some(), "{col} {row}");
        }
        assert_eq!(t.link_at(3, 0), None, "blank cells are not linked");
        t.advance(b"\x1bcx");
        assert_eq!(t.link_at(0, 0), None);
    }

    #[test]
    fn only_web_and_mail_addresses_link() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ssh://host",
            "https://",
            "https://a b",
            "https://a\"b",
            "mailto:a@b.c?attach=/etc/passwd",
            "\\\\host\\share",
            "-https://x.org",
        ] {
            assert!(!is_openable(bad), "{bad}");
            let mut t = term(9, 1);
            t.advance(osc8(bad, "x").as_bytes());
            assert_eq!(t.link_at(0, 0), None, "{bad}");
        }
        for good in ["http://x", "HTTPS://x.org/ñ", "mailto:a@b.c"] {
            assert!(is_openable(good), "{good}");
        }
        assert!(!is_openable(&format!("https://{}", "a".repeat(2048))));
    }

    #[test]
    fn a_link_goes_on_over_the_edge_and_into_the_history() {
        let mut t = term(4, 2);
        // The program breaks the line itself.
        t.advance(b"ab\x1b]8;;https://x.org\x07cd\r\nef\x1b]8;;\x07g");
        assert_eq!(ends(&t.link_at(3, 0).unwrap()), [(0, 2), (1, 1)]);
        t.advance(b"\r\n\n\n");
        t.scroll_display(9);
        assert_eq!(ends(&t.link_at(0, 1).unwrap()), [(0, 2), (1, 1)]);
        t.resize(crate::TermSize::new(8, 2).unwrap());
        t.scroll_display(9);
        assert_eq!(address(&t, 2, 0).as_deref(), Some("https://x.org"));
    }

    #[test]
    fn linked_text_keeps_its_marks_and_width() {
        let mut t = term(9, 1);
        t.advance(osc8("https://x.org", "日x\u{0301}").as_bytes());
        assert_eq!(ends(&t.link_at(1, 0).unwrap()), [(0, 0), (0, 2)]);
        t.select_all();
        assert_eq!(t.selection_text().as_deref(), Some("日x\u{0301}"));
    }

    #[test]
    fn urls_in_the_text_are_links_without_what_surrounds_them() {
        for (text, url) in [
            ("see https://x.org/a.", "https://x.org/a"),
            ("(https://x.org/a_(b))", "https://x.org/a_(b)"),
            ("[t](http://x.org),", "http://x.org"),
            ("'https://x.org',", "https://x.org"),
            ("<https://x.org/?a=1&b=2#c>", "https://x.org/?a=1&b=2#c"),
            ("https://x.org/a/", "https://x.org/a/"),
            ("url=https://x.org/日本", "https://x.org/日本"),
        ] {
            let mut t = term(40, 1);
            t.advance(text.as_bytes());
            let col = text.find("http").unwrap() as u16;
            assert_eq!(address(&t, col, 0).as_deref(), Some(url), "{text}");
            assert_eq!(address(&t, col + 9, 0).as_deref(), Some(url), "{text}");
        }
        let mut t = term(40, 1);
        t.advance(b"(https://x.org) http:// https://. x");
        assert!(t.link_at(1, 0).is_some());
        for col in [0, 14, 15, 17, 25, 34, 39] {
            assert_eq!(t.link_at(col, 0), None, "{col}");
        }
    }

    #[test]
    fn a_url_runs_through_a_soft_wrap_but_not_a_line_end() {
        let mut t = term(10, 3);
        t.advance(b"https://x.org/a\r\nb");
        let link = t.link_at(2, 1).unwrap();
        assert_eq!(link.address, "https://x.org/a");
        assert_eq!(ends(&link), [(0, 0), (1, 4)]);
        assert_eq!(t.link_at(0, 2), None);
    }

    #[test]
    fn the_table_is_bounded_and_drops_addresses_nobody_uses() {
        let mut t = term(4, 1);
        t.set_scrollback_limit(0);
        for n in 0..3 * MAX_LINKS {
            t.advance(format!("\r{}", osc8(&format!("https://x/{n}"), "x")).as_bytes());
            assert!(t.state.links.addresses.len() <= MAX_LINKS);
            assert_eq!(t.state.links.addresses.len(), t.state.links.ids.len());
            assert_eq!(address(&t, 0, 0), Some(format!("https://x/{n}")));
        }
    }

    #[test]
    fn a_table_full_of_links_in_use_prints_the_rest_as_text() {
        let mut t = term(1, 1);
        for n in 0..MAX_LINKS + 9 {
            t.advance(osc8(&format!("https://x/{n}"), "x").as_bytes());
        }
        assert_eq!(t.link_at(0, 0), None);
        assert_eq!(t.state.links.addresses.len(), MAX_LINKS);
        t.scroll_display(9);
        let shown = address(&t, 0, 0);
        assert_eq!(shown, Some(format!("https://x/{}", MAX_LINKS - 1)));
    }
}
