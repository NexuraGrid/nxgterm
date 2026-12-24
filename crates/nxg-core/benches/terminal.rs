//! Parsing throughput and history search.
//! Run with `cargo bench -p nxg-core [-- <part of a name>]`.

#[path = "../../../benches/measure.rs"]
mod measure;

use std::hint::black_box;

use measure::measure;
use nxg_core::{TermSize, Terminal};

const COLS: u16 = 200;
const ROWS: u16 = 60;

fn terminal(scrollback: usize) -> Terminal {
    let mut terminal = Terminal::new(TermSize::new(COLS, ROWS).expect("not empty"));
    terminal.set_scrollback_limit(scrollback);
    terminal
}

/// About 4 MiB of lines made by `line`.
fn stream(line: impl Fn(usize) -> String) -> Vec<u8> {
    let mut out = Vec::new();
    let mut n = 0;
    while out.len() < 4 << 20 {
        out.extend_from_slice(line(n).as_bytes());
        n += 1;
    }
    out
}

fn main() {
    let logs = |n| format!("2026-12-23 12:00:00 INFO worker {n} handled the request in 12 ms\r\n");
    let colors = |n: usize| {
        let word = |i: usize| format!("\x1b[1;3{}mword{i}\x1b[0m ", (n + i) % 8);
        (0..12).map(word).collect::<String>() + "\r\n"
    };
    let wide = |n| format!("{n} 日本語のテキスト ñandú → ✓ e\u{301} fin\r\n");
    let screen = |n: usize| {
        format!(
            "\x1b[{};{}H\x1b[48;5;{}m#",
            n % 60 + 1,
            n * 7 % 200 + 1,
            n % 256
        )
    };
    let long = |_| "x".repeat(4096);
    let streams: [(&str, Vec<u8>); 5] = [
        ("parse/log lines", stream(logs)),
        ("parse/colored words", stream(colors)),
        ("parse/wide and combining", stream(wide)),
        ("parse/cursor jumps", stream(screen)),
        ("parse/one long line", stream(long)),
    ];
    for (name, bytes) in &streams {
        let mut terminal = terminal(10_000);
        measure(name, Some(bytes.len()), || {
            // As much as the app parses per event loop round.
            for chunk in bytes.chunks(1 << 20) {
                terminal.advance(black_box(chunk));
            }
        });
    }
    for lines in [10_000, 100_000] {
        let mut terminal = terminal(lines);
        for n in 0..lines + 100 {
            terminal.advance(logs(n).as_bytes());
        }
        for query in ["request", "nowhere"] {
            measure(&format!("search/{lines} lines, {query}"), None, || {
                black_box(terminal.search(black_box(query)));
            });
        }
    }
    let mut terminal = terminal(10_000);
    terminal.advance("x".repeat(10_000 * usize::from(COLS)).as_bytes());
    measure("search/view inside a 10000-row line", None, || {
        black_box(terminal.search_viewport(black_box("needle")));
    });
}
