//! Mouse input: what the wheel, buttons and pointer motion do, as pure
//! functions of the terminal modes so the event loop only forwards.

use std::time::{Duration, Instant};

use nxg_core::mouse::{self, MouseAction, MouseButton, MouseEvent, MouseMods, MouseTracking};
use nxg_core::selection::{Point, SelectionKind};
use nxg_core::{Modes, TermSize};
use nxg_render::{CellSize, Layout};
use winit::dpi::PhysicalPosition;
use winit::event::MouseScrollDelta;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

use crate::bindings::Action;
use crate::panes::{Axis, DividerPath, PaneId};

/// Lines one wheel notch scrolls.
pub const LINES_PER_NOTCH: u32 = 3;

/// What a wheel movement of some lines does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WheelAction {
    /// The application tracks the mouse: send `count` wheel events.
    Report { button: MouseButton, count: u32 },
    /// Alternate scroll: send these arrow keys to the application.
    Keys(Vec<u8>),
    /// Move the viewport this many lines back (negative: forward).
    Scroll(i32),
}

/// Decides what `lines` of wheel movement (positive: up, away from the
/// user) do. Mouse reporting comes first unless Shift is held; then the
/// alternate screen gets arrow keys if alternate scroll (1007) is on;
/// otherwise the main screen scrolls its history.
pub fn wheel_action(modes: Modes, shift: bool, lines: i32) -> Option<WheelAction> {
    if lines == 0 {
        return None;
    }
    let up = lines > 0;
    let count = lines.unsigned_abs();
    if modes.mouse_tracking != MouseTracking::Off && !shift {
        let button = if up {
            MouseButton::WheelUp
        } else {
            MouseButton::WheelDown
        };
        // One event per notch, as a mouse wheel sends; a partial notch
        // from a touchpad still counts as one.
        let count = count.div_ceil(LINES_PER_NOTCH);
        return Some(WheelAction::Report { button, count });
    }
    if modes.alt_screen {
        if !modes.alternate_scroll {
            return None;
        }
        let arrow: &[u8] = match (up, modes.app_cursor_keys) {
            (true, true) => b"\x1bOA",
            (true, false) => b"\x1b[A",
            (false, true) => b"\x1bOB",
            (false, false) => b"\x1b[B",
        };
        return Some(WheelAction::Keys(arrow.repeat(count as usize)));
    }
    Some(WheelAction::Scroll(lines))
}

/// Turns wheel deltas into whole lines, carrying fractions (touchpad
/// pixels, fractional notches) over to the next event.
#[derive(Debug, Default)]
pub struct Wheel {
    pending: f64,
}

impl Wheel {
    /// Whole lines for `delta`; pixels are counted in rows of
    /// `cell_height`.
    pub fn lines(&mut self, delta: MouseScrollDelta, cell_height: u32) -> i32 {
        self.pending += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y) * f64::from(LINES_PER_NOTCH),
            MouseScrollDelta::PixelDelta(PhysicalPosition { y, .. }) => {
                y / f64::from(cell_height.max(1))
            }
        };
        let whole = self.pending.trunc();
        self.pending -= whole;
        whole as i32
    }
}

/// A viewport movement requested from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportScroll {
    /// Lines back into the history (negative: forward).
    Lines(i32),
    Top,
    Bottom,
}

/// The viewport movement for a scroll `action`, by a page of `rows` or
/// to the oldest line or the live screen. `None` for other actions, and on
/// the alternate screen, which has no history: there the key belongs to
/// the application.
pub fn viewport_scroll(action: Action, modes: Modes, rows: u16) -> Option<ViewportScroll> {
    if modes.alt_screen {
        return None;
    }
    let page = i32::from(rows);
    match action {
        Action::ScrollPageUp => Some(ViewportScroll::Lines(page)),
        Action::ScrollPageDown => Some(ViewportScroll::Lines(-page)),
        Action::ScrollToTop => Some(ViewportScroll::Top),
        Action::ScrollToBottom => Some(ViewportScroll::Bottom),
        _ => None,
    }
}

/// The cell under window position (`x`, `y`), clamped to the grid.
pub fn cell_at(layout: Layout, size: TermSize, x: f64, y: f64) -> (u16, u16) {
    let CellSize { width, height } = layout.cell;
    let index = |pos: f64, origin: u32, cell: u32, count: u16| {
        let i = ((pos - f64::from(origin)) / f64::from(cell.max(1))).floor();
        i.clamp(0.0, f64::from(count - 1)) as u16
    };
    let (left, top) = layout.origin(0, 0);
    (
        index(x, left, width, size.cols()),
        index(y, top, height, size.rows()),
    )
}

/// A selection in the making: started by a left press, extended while the
/// pointer moves, finished on release. A single click selects nothing
/// until the pointer leaves the cell it pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drag {
    pub kind: SelectionKind,
    pub anchor: Point,
    pub started: bool,
}

/// What a pressed button holds the pointer for: until release, motion goes
/// to that pane (or divider) alone, whatever lies under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capture {
    /// A selection being dragged in `pane`.
    Selection { pane: PaneId, drag: Drag },
    /// A button the application in `pane` is told about.
    Report { pane: PaneId, button: MouseButton },
    /// A divider being moved; no shell hears of it.
    Divider(DividerPath),
}

impl Capture {
    /// Whether releasing `button` ends it: a selection or a divider drag
    /// ends with the left button, a report with any (the application sees
    /// every release).
    pub fn ends_with(&self, button: MouseButton) -> bool {
        match self {
            Self::Report { .. } => true,
            Self::Selection { .. } | Self::Divider(_) => button == MouseButton::Left,
        }
    }
}

/// The pointer state of a session.
#[derive(Debug, Default)]
pub struct Pointer {
    pub capture: Option<Capture>,
    /// The pane and cell last reported, so motion within a cell is not.
    pub over: Option<(PaneId, (u16, u16))>,
}

impl Pointer {
    /// Forgets everything: the layout it was about changed (close, zoom,
    /// equalize, split, tab switch, focus loss).
    pub fn reset(&mut self) {
        self.capture = None;
        self.over = None;
    }
}

/// The cursor over a divider that runs along `axis`.
pub fn divider_icon(axis: Axis) -> CursorIcon {
    match axis {
        Axis::Right => CursorIcon::ColResize,
        Axis::Down => CursorIcon::RowResize,
    }
}

/// Longest gap between the clicks of a double or triple click.
pub const MULTI_CLICK: Duration = Duration::from_millis(400);

/// Counts quick clicks on one cell: 1, 2, 3, then 1 again.
#[derive(Debug, Default)]
pub struct Clicks {
    last: Option<(Instant, Point)>,
    count: u8,
}

impl Clicks {
    /// Registers a press at `at` (absolute, so a scroll between clicks
    /// breaks the series) and returns its count.
    pub fn press(&mut self, now: Instant, at: Point) -> u8 {
        let repeat = self.last.is_some_and(|(then, cell)| {
            cell == at && now.saturating_duration_since(then) <= MULTI_CLICK
        });
        self.count = if repeat && self.count < 3 {
            self.count + 1
        } else {
            1
        };
        self.last = Some((now, at));
        self.count
    }
}

/// The selection a click series makes: cells (a block with Alt), words,
/// then lines.
pub fn selection_kind(clicks: u8, alt: bool) -> SelectionKind {
    match clicks {
        2 => SelectionKind::Word,
        3 => SelectionKind::Line,
        _ if alt => SelectionKind::Block,
        _ => SelectionKind::Simple,
    }
}

/// Whether the left button selects text: always, unless the application
/// tracks the mouse, where Shift takes it back as in xterm.
pub fn selects(modes: Modes, shift: bool) -> bool {
    modes.mouse_tracking == MouseTracking::Off || shift
}

/// Whether the pointer picks links with `mods` held: Ctrl (Cmd on macOS),
/// plus Shift where [`selects`] needs it. Alt is for block selections.
pub fn picks_links(modes: Modes, mods: ModifiersState, macos: bool) -> bool {
    let held = if macos {
        mods.super_key()
    } else {
        mods.control_key()
    };
    held && !mods.alt_key() && selects(modes, mods.shift_key())
}

/// Lines to scroll the viewport while a selection is dragged to window
/// height `y`: one back above the grid, one forward below it.
pub fn drag_scroll(layout: Layout, size: TermSize, y: f64) -> i32 {
    let (_, top) = layout.origin(0, 0);
    let (_, bottom) = layout.origin(0, u32::from(size.rows()));
    if y < f64::from(top) {
        1
    } else if y >= f64::from(bottom) {
        -1
    } else {
        0
    }
}

/// The bytes to send for a button or motion event, if the application
/// asked for it. Shift is kept for the terminal, as in xterm.
pub fn button_report(
    modes: Modes,
    shift: bool,
    event: MouseEvent,
    button_held: bool,
) -> Option<Vec<u8>> {
    if shift || !modes.mouse_tracking.reports(event.action, button_held) {
        return None;
    }
    mouse::encode(event, modes.mouse_encoding)
}

pub fn mouse_mods(mods: ModifiersState) -> MouseMods {
    MouseMods {
        shift: mods.shift_key(),
        alt: mods.alt_key(),
        ctrl: mods.control_key(),
    }
}

/// The reportable button for a winit one; others are not reported.
pub fn button(button: winit::event::MouseButton) -> Option<MouseButton> {
    match button {
        winit::event::MouseButton::Left => Some(MouseButton::Left),
        winit::event::MouseButton::Middle => Some(MouseButton::Middle),
        winit::event::MouseButton::Right => Some(MouseButton::Right),
        _ => None,
    }
}

/// Press or release.
pub fn action(state: winit::event::ElementState) -> MouseAction {
    match state {
        winit::event::ElementState::Pressed => MouseAction::Press,
        winit::event::ElementState::Released => MouseAction::Release,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nxg_core::mouse::{MouseEncoding, MouseTracking};

    fn main() -> Modes {
        Modes::default()
    }

    fn alt() -> Modes {
        Modes {
            alt_screen: true,
            ..Modes::default()
        }
    }

    fn reporting() -> Modes {
        Modes {
            mouse_tracking: MouseTracking::Click,
            mouse_encoding: MouseEncoding::Sgr,
            ..Modes::default()
        }
    }

    #[test]
    fn the_main_screen_wheel_scrolls_the_viewport() {
        assert_eq!(wheel_action(main(), false, 3), Some(WheelAction::Scroll(3)));
        assert_eq!(
            wheel_action(main(), false, -6),
            Some(WheelAction::Scroll(-6))
        );
        assert_eq!(wheel_action(main(), false, 0), None);
    }

    #[test]
    fn mouse_reporting_gets_one_wheel_event_per_notch() {
        let up = wheel_action(reporting(), false, 3);
        assert_eq!(
            up,
            Some(WheelAction::Report {
                button: MouseButton::WheelUp,
                count: 1
            })
        );
        let down = wheel_action(reporting(), false, -4);
        assert_eq!(
            down,
            Some(WheelAction::Report {
                button: MouseButton::WheelDown,
                count: 2
            }),
            "a partial notch still reports"
        );
    }

    #[test]
    fn shift_bypasses_mouse_reporting() {
        assert_eq!(
            wheel_action(reporting(), true, 3),
            Some(WheelAction::Scroll(3))
        );
    }

    #[test]
    fn the_alternate_screen_wheel_sends_arrows_per_line() {
        let up = wheel_action(alt(), false, 3);
        assert_eq!(up, Some(WheelAction::Keys(b"\x1b[A\x1b[A\x1b[A".to_vec())));
        let app = Modes {
            app_cursor_keys: true,
            ..alt()
        };
        let down = wheel_action(app, false, -2);
        assert_eq!(down, Some(WheelAction::Keys(b"\x1bOB\x1bOB".to_vec())));
    }

    #[test]
    fn the_alternate_screen_without_alternate_scroll_ignores_the_wheel() {
        let modes = Modes {
            alternate_scroll: false,
            ..alt()
        };
        assert_eq!(wheel_action(modes, false, 3), None);
    }

    #[test]
    fn reporting_wins_over_alternate_scroll() {
        let modes = Modes {
            alt_screen: true,
            ..reporting()
        };
        assert!(matches!(
            wheel_action(modes, false, 3),
            Some(WheelAction::Report { .. })
        ));
    }

    #[test]
    fn line_deltas_are_three_lines_per_notch() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.lines(MouseScrollDelta::LineDelta(0.0, 1.0), 20), 3);
        assert_eq!(wheel.lines(MouseScrollDelta::LineDelta(0.0, -2.0), 20), -6);
    }

    #[test]
    fn pixel_deltas_accumulate_into_whole_lines() {
        let mut wheel = Wheel::default();
        let px = |y| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, y));
        assert_eq!(wheel.lines(px(15.0), 20), 0);
        assert_eq!(wheel.lines(px(15.0), 20), 1, "30 px is one 20 px line");
        assert_eq!(wheel.lines(px(-50.0), 20), -2, "the 10 px left count");
    }

    #[test]
    fn scroll_actions_move_the_main_screen_viewport() {
        let scroll = |action| viewport_scroll(action, main(), 24);
        assert_eq!(
            scroll(Action::ScrollPageUp),
            Some(ViewportScroll::Lines(24))
        );
        assert_eq!(
            scroll(Action::ScrollPageDown),
            Some(ViewportScroll::Lines(-24))
        );
        assert_eq!(scroll(Action::ScrollToTop), Some(ViewportScroll::Top));
        assert_eq!(scroll(Action::ScrollToBottom), Some(ViewportScroll::Bottom));
        assert_eq!(scroll(Action::ZoomIn), None, "not a scroll action");
        let on_alt = viewport_scroll(Action::ScrollPageUp, alt(), 24);
        assert_eq!(on_alt, None, "the alternate screen has no history");
    }

    #[test]
    fn pointer_positions_map_to_clamped_cells() {
        let layout = Layout {
            cell: CellSize {
                width: 10,
                height: 20,
            },
            padding: 5,
            left: 0,
            top: 0,
        };
        let size = TermSize::new(4, 3).unwrap();
        assert_eq!(cell_at(layout, size, 5.0, 5.0), (0, 0));
        assert_eq!(cell_at(layout, size, 24.9, 45.0), (1, 2));
        assert_eq!(cell_at(layout, size, -3.0, 999.0), (0, 2), "clamped");
        assert_eq!(cell_at(layout, size, 999.0, 0.0), (3, 0));
        // Below a one-row tab bar the grid starts a row lower.
        let below = layout.below(1);
        assert_eq!(cell_at(below, size, 5.0, 25.0), (0, 0));
        assert_eq!(cell_at(below, size, 5.0, 45.0), (0, 1));
    }

    fn click(action: MouseAction) -> MouseEvent {
        MouseEvent {
            button: MouseButton::Left,
            action,
            col: 1,
            row: 2,
            mods: MouseMods::default(),
        }
    }

    #[test]
    fn links_need_ctrl_and_shift_too_while_the_program_has_the_mouse() {
        let (ctrl, shift) = (ModifiersState::CONTROL, ModifiersState::SHIFT);
        assert!(picks_links(main(), ctrl, false));
        assert!(!picks_links(main(), ModifiersState::empty(), false));
        assert!(!picks_links(main(), ctrl | ModifiersState::ALT, false));
        assert!(!picks_links(reporting(), ctrl, false));
        assert!(picks_links(reporting(), ctrl | shift, false));
        assert!(picks_links(main(), ModifiersState::SUPER, true));
        assert!(!picks_links(main(), ctrl, true));
    }

    #[test]
    fn button_reports_follow_the_tracking_mode() {
        let press = click(MouseAction::Press);
        assert_eq!(
            button_report(reporting(), false, press, true).unwrap(),
            b"\x1b[<0;2;3M"
        );
        assert_eq!(
            button_report(main(), false, press, true),
            None,
            "no tracking"
        );
        assert_eq!(
            button_report(reporting(), true, press, true),
            None,
            "shift is kept for the terminal"
        );
        let drag = click(MouseAction::Motion);
        assert_eq!(
            button_report(reporting(), false, drag, true),
            None,
            "1000 ignores motion"
        );
        let drag_mode = Modes {
            mouse_tracking: MouseTracking::Drag,
            ..reporting()
        };
        assert_eq!(
            button_report(drag_mode, false, drag, true).unwrap(),
            b"\x1b[<32;2;3M"
        );
    }

    fn at(line: u64, col: u16) -> Point {
        Point::new(line, col)
    }

    #[test]
    fn quick_clicks_on_one_cell_count_up_to_three_and_start_over() {
        let mut clicks = Clicks::default();
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        assert_eq!(clicks.press(ms(0), at(5, 2)), 1);
        assert_eq!(clicks.press(ms(200), at(5, 2)), 2);
        assert_eq!(clicks.press(ms(400), at(5, 2)), 3);
        assert_eq!(clicks.press(ms(500), at(5, 2)), 1, "a fourth starts over");
    }

    #[test]
    fn slow_clicks_or_clicks_elsewhere_count_as_new() {
        let mut clicks = Clicks::default();
        let t0 = Instant::now();
        assert_eq!(clicks.press(t0, at(5, 2)), 1);
        let late = t0 + MULTI_CLICK + Duration::from_millis(1);
        assert_eq!(clicks.press(late, at(5, 2)), 1, "too slow");
        let soon = late + Duration::from_millis(100);
        assert_eq!(clicks.press(soon, at(5, 3)), 1, "another cell");
        let soon = soon + Duration::from_millis(100);
        assert_eq!(clicks.press(soon, at(6, 3)), 1, "another line");
    }

    #[test]
    fn click_counts_pick_the_selection_kind() {
        assert_eq!(selection_kind(1, false), SelectionKind::Simple);
        assert_eq!(selection_kind(1, true), SelectionKind::Block);
        assert_eq!(selection_kind(2, false), SelectionKind::Word);
        assert_eq!(selection_kind(3, true), SelectionKind::Line);
    }

    #[test]
    fn the_mouse_selects_unless_the_application_tracks_it_without_shift() {
        assert!(selects(main(), false));
        assert!(selects(main(), true));
        assert!(!selects(reporting(), false));
        assert!(selects(reporting(), true), "shift overrides reporting");
    }

    #[test]
    fn dragging_past_the_grid_scrolls_a_line_toward_the_pointer() {
        let layout = Layout {
            cell: CellSize {
                width: 10,
                height: 20,
            },
            padding: 5,
            left: 0,
            top: 0,
        }
        .below(1);
        let size = TermSize::new(4, 3).unwrap();
        // The grid spans y 25..85.
        assert_eq!(drag_scroll(layout, size, 24.0), 1, "above: back");
        assert_eq!(drag_scroll(layout, size, 25.0), 0);
        assert_eq!(drag_scroll(layout, size, 84.9), 0);
        assert_eq!(drag_scroll(layout, size, 85.0), -1, "below: forward");
    }

    #[test]
    fn modifiers_translate_to_mouse_modifiers() {
        let mods = ModifiersState::SHIFT | ModifiersState::CONTROL;
        assert_eq!(
            mouse_mods(mods),
            MouseMods {
                shift: true,
                alt: false,
                ctrl: true
            }
        );
    }

    #[test]
    fn a_capture_ends_with_the_release_of_the_button_that_made_it() {
        let pane = PaneId::new(1);
        let drag = Drag {
            kind: SelectionKind::Simple,
            anchor: Point::new(0, 0),
            started: false,
        };
        let selection = Capture::Selection { pane, drag };
        assert!(selection.ends_with(MouseButton::Left));
        assert!(!selection.ends_with(MouseButton::Right), "not its button");
        let divider = Capture::Divider(vec![true]);
        assert!(divider.ends_with(MouseButton::Left));
        assert!(!divider.ends_with(MouseButton::Middle));
        let report = Capture::Report {
            pane,
            button: MouseButton::Right,
        };
        assert!(report.ends_with(MouseButton::Right));
        assert!(
            report.ends_with(MouseButton::Left),
            "the application sees every release"
        );
    }

    #[test]
    fn a_reset_forgets_the_capture_and_the_cell_reported_last() {
        let pane = PaneId::new(1);
        let mut pointer = Pointer {
            capture: Some(Capture::Divider(vec![])),
            over: Some((pane, (3, 4))),
        };
        pointer.reset();
        assert_eq!(pointer.capture, None);
        assert_eq!(pointer.over, None);
    }

    #[test]
    fn dividers_get_a_resize_cursor_across_their_axis() {
        assert_eq!(divider_icon(Axis::Right), CursorIcon::ColResize);
        assert_eq!(divider_icon(Axis::Down), CursorIcon::RowResize);
    }
}
