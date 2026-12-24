//! Time to paint one frame on the CPU, without showing it. Needs a system monospace font.
//! Run with `cargo bench -p nxg-render [-- <part of a name>]`.

#[path = "../../../benches/measure.rs"]
mod measure;

use std::hint::black_box;

use measure::measure;
use nxg_core::{TermSize, Terminal};
use nxg_render::damage::Damage;
use nxg_render::{CpuRenderer, Font, Frame, Header, Palette, PaneView, Style};

const PX: f32 = 16.0;

/// A screen full of colored text, or a prompt on an empty one.
fn screen(size: TermSize, full: bool) -> Terminal {
    let mut terminal = Terminal::new(size);
    if full {
        let mut n = 0;
        for row in 1..=size.rows() {
            terminal.advance(format!("\x1b[{row};1H").as_bytes());
            for _ in 0..size.cols() / 8 {
                n += 1;
                terminal.advance(format!("\x1b[3{}mword{:03} ", n % 8, n % 1000).as_bytes());
            }
        }
    }
    terminal.advance(b"\x1b[0m\x1b[1;1H$ ");
    terminal
}

fn main() {
    let font = Font::system(PX).expect("a system monospace font");
    let style = Style {
        font,
        palette: Palette::default(),
        padding: 4,
        background_opacity: 1.0,
    };
    for (label, width, height) in [("1080p", 1920u32, 1080u32), ("4K", 3840, 2160)] {
        let size = style.layout().grid_size(width, height);
        let mut pixels = vec![0u32; (width * height) as usize];
        measure(&format!("cpu/{label} clear only"), None, || {
            let mut frame = Frame::new(&mut pixels, width, height).expect("big enough");
            frame.clear(black_box(0x1e1e2e));
        });
        for (what, full) in [("prompt", false), ("full screen of text", true)] {
            let terminal = screen(size, full);
            let mut renderer = CpuRenderer::new(style.clone());
            measure(&format!("cpu/{label} {what}"), None, || {
                let mut frame = Frame::new(&mut pixels, width, height).expect("big enough");
                renderer.render(black_box(&terminal), &mut frame);
            });
        }
        // What the window does: repaint only what changed.
        let mut terminal = screen(size, true);
        let mut renderer = CpuRenderer::new(style.clone());
        let mut damage = Damage::default();
        let mut typed = 0u32;
        measure(&format!("cpu/{label} one letter typed"), None, || {
            typed += 1;
            terminal.advance(if typed.is_multiple_of(20) {
                b"\r"
            } else {
                b"x"
            });
            let header = Header::default();
            let panes = [PaneView::single(&terminal)];
            let layout = renderer.layout();
            let bands = damage.next(1, (width, height), layout, header, &panes, None, &[]);
            let mut frame = Frame::new(&mut pixels, width, height).expect("big enough");
            renderer.render_bands(header, &panes, None, &[], bands.as_deref(), &mut frame);
        });
    }
}
