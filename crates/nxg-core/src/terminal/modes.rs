//! Private (DEC) modes: `CSI ? Pm h` / `CSI ? Pm l`.

use super::{State, Terminal};
use crate::mouse::{MouseEncoding, MouseTracking};

/// The terminal modes the embedding application needs to read. A plain value,
/// so the key encoder stays a pure function of it. The default is the
/// power-on state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: arrows and Home/End are sent as `ESC O x` instead of `ESC [ x`.
    pub app_cursor_keys: bool,
    /// Whether the alternate screen is showing.
    pub alt_screen: bool,
    /// Which mouse events the application wants (1000/1002/1003).
    pub mouse_tracking: MouseTracking,
    /// How they are encoded (1006 SGR, 1015 urxvt, else X10).
    pub mouse_encoding: MouseEncoding,
    /// 1007: on the alternate screen the wheel sends arrow keys. On by
    /// default, so pagers scroll without opting in; apps can turn it off.
    pub alternate_scroll: bool,
    /// 2004: pasted text is wrapped in `ESC [ 200 ~` ... `ESC [ 201 ~`.
    pub bracketed_paste: bool,
    /// 1004: the window gaining and losing focus is sent as `ESC [ I` and
    /// `ESC [ O`.
    pub focus_events: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            app_cursor_keys: false,
            alt_screen: false,
            mouse_tracking: MouseTracking::Off,
            mouse_encoding: MouseEncoding::X10,
            alternate_scroll: true,
            bracketed_paste: false,
            focus_events: false,
        }
    }
}

/// Mouse modes as set; global like DECCKM, not swapped with the screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MouseModes {
    pub tracking: MouseTracking,
    pub sgr: bool,
    pub urxvt: bool,
    pub alternate_scroll: bool,
}

impl Default for MouseModes {
    fn default() -> Self {
        Self {
            tracking: MouseTracking::Off,
            sgr: false,
            urxvt: false,
            alternate_scroll: true,
        }
    }
}

impl MouseModes {
    /// SGR wins when both extended encodings are set, as in xterm.
    fn encoding(self) -> MouseEncoding {
        if self.sgr {
            MouseEncoding::Sgr
        } else if self.urxvt {
            MouseEncoding::Urxvt
        } else {
            MouseEncoding::X10
        }
    }
}

impl Terminal {
    pub fn modes(&self) -> Modes {
        Modes {
            app_cursor_keys: self.state.app_cursor_keys,
            // Derived, not stored twice: the screens are the source of truth.
            alt_screen: self.state.alt_active,
            mouse_tracking: self.state.mouse.tracking,
            mouse_encoding: self.state.mouse.encoding(),
            alternate_scroll: self.state.mouse.alternate_scroll,
            bracketed_paste: self.state.bracketed_paste,
            focus_events: self.state.focus_events,
        }
    }

    /// Whether the app is in the middle of a synchronized update (2026):
    /// the window should hold its redraws until this turns off.
    pub fn synchronized(&self) -> bool {
        self.state.synchronized
    }

    /// Whether a synchronized frame ended since the last call, even when
    /// the app began the next one in the same batch: the window then draws
    /// the frame that ended instead of holding on.
    pub fn take_frame_ended(&mut self) -> bool {
        std::mem::take(&mut self.state.frame_ended)
    }

    /// Ends synchronized output for an app that never did (the window gave
    /// up waiting, like Ghostty does), so it is no longer held back. Not
    /// reported by [`Self::take_frame_ended`]: the caller draws already.
    pub fn end_synchronized(&mut self) {
        self.state.synchronized = false;
    }
}

impl State {
    pub fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.app_cursor_keys = on,
            6 => self.set_origin_mode(on),
            7 => {
                self.autowrap = on;
                // A wrap that was waiting would otherwise fire after the mode
                // that allowed it is gone.
                self.screen.wrap_pending &= on;
            }
            25 => self.cursor_visible = on,
            // DECSDM: set disables sixel scrolling.
            80 => self.sixel_scrolling = !on,
            47 | 1047 if on => self.enter_alt(false),
            47 => self.leave_alt(true),
            1047 => self.leave_alt(false),
            1048 if on => self.save_cursor(),
            1048 => self.restore_cursor(),
            1049 if on => {
                // Only the first entry saves; a repeat would overwrite the
                // main cursor with a position from the alternate screen.
                if !self.alt_active {
                    self.save_cursor();
                }
                self.enter_alt(true);
            }
            1049 if self.alt_active => {
                self.leave_alt(false);
                self.restore_cursor();
            }
            1000 | 1002 | 1003 if on => {
                self.mouse.tracking = match mode {
                    1000 => MouseTracking::Click,
                    1002 => MouseTracking::Drag,
                    _ => MouseTracking::Motion,
                };
            }
            // xterm keeps one tracking setting: resetting any of them ends it.
            1000 | 1002 | 1003 => self.mouse.tracking = MouseTracking::Off,
            1006 => self.mouse.sgr = on,
            1007 => self.mouse.alternate_scroll = on,
            1015 => self.mouse.urxvt = on,
            1004 => self.focus_events = on,
            2004 => self.bracketed_paste = on,
            2026 if on => self.synchronized = true,
            2026 => self.end_sync(),
            _ => {}
        }
    }

    /// Ends synchronized output, noting a frame that was open.
    pub(super) fn end_sync(&mut self) {
        self.frame_ended |= std::mem::take(&mut self.synchronized);
    }

    /// Whether private `mode` is set; `None` for a mode not supported.
    fn private_mode(&self, mode: u16) -> Option<bool> {
        Some(match mode {
            1 => self.app_cursor_keys,
            6 => self.screen.origin,
            7 => self.autowrap,
            25 => self.cursor_visible,
            80 => !self.sixel_scrolling,
            47 | 1047 | 1049 => self.alt_active,
            // Save/restore cursor holds no state to report.
            1048 => false,
            1000 => self.mouse.tracking == MouseTracking::Click,
            1002 => self.mouse.tracking == MouseTracking::Drag,
            1003 => self.mouse.tracking == MouseTracking::Motion,
            1006 => self.mouse.sgr,
            1007 => self.mouse.alternate_scroll,
            1015 => self.mouse.urxvt,
            1004 => self.focus_events,
            2004 => self.bracketed_paste,
            2026 => self.synchronized,
            _ => return None,
        })
    }

    /// DECRQM reply `CSI ? Ps ; Pm $ y`: Pm is 1 set, 2 reset, 0 unknown.
    pub(super) fn report_private_mode(&mut self, mode: u16) {
        let state = match self.private_mode(mode) {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        };
        let reply = format!("\x1b[?{mode};{state}$y");
        self.responses.extend_from_slice(reply.as_bytes());
    }

    /// SM/RM for ANSI `mode`; only IRM (4) is supported.
    pub(super) fn set_ansi_mode(&mut self, mode: u16, on: bool) {
        if mode == 4 {
            self.insert_mode = on;
        }
    }

    /// DECRQM reply for ANSI `mode`: `CSI Ps ; Pm $ y`.
    pub(super) fn report_ansi_mode(&mut self, mode: u16) {
        let state = match mode {
            4 if self.insert_mode => 1,
            4 => 2,
            _ => 0,
        };
        let reply = format!("\x1b[{mode};{state}$y");
        self.responses.extend_from_slice(reply.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::Modes;
    use crate::TermSize;
    use crate::grid::Region;
    use crate::mouse::{MouseEncoding, MouseTracking};

    #[test]
    fn unknown_private_modes_change_nothing() {
        let mut t = term(5, 2);
        t.advance(b"ab\x1b[?9999h\x1b[?9999lc");
        assert_eq!(text(&t, 0), "abc");
        assert!(!t.state.alt_active);
    }

    #[test]
    fn quitting_a_full_screen_app_restores_the_shell() {
        let mut t = term(10, 4);
        t.advance(b"$ ls\r\nabc");
        t.advance(b"\x1b[?1049hhello");
        assert_eq!(text(&t, 0), "", "the alternate screen starts blank");
        assert_eq!(text(&t, 1), "   hello");
        t.advance(b"\x1b[?1049l");
        assert_eq!(text(&t, 0), "$ ls");
        assert_eq!(text(&t, 1), "abc");
        assert_eq!(pos(&t), (3, 1));
    }

    #[test]
    fn reentering_the_alternate_screen_is_a_no_op() {
        let mut t = term(10, 4);
        t.advance(b"abc\x1b[?1049h\x1b[2;1HX\x1b[?1049h");
        assert_eq!(text(&t, 1), "X", "content survives the second h");
        t.advance(b"\x1b[?1049l");
        assert_eq!(
            pos(&t),
            (3, 0),
            "the save was not redone from the alt cursor"
        );
    }

    #[test]
    fn leaving_while_on_main_does_not_restore_a_stale_save() {
        let mut t = term(10, 4);
        t.advance(b"\x1b[3;3H\x1b7\x1b[1;1H\x1b[?1049l");
        assert_eq!(pos(&t), (0, 0));
    }

    #[test]
    fn mode_47_keeps_the_alternate_content() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?47hX\x1b[?47l");
        assert_eq!(text(&t, 0), "");
        t.advance(b"\x1b[?47h");
        assert_eq!(text(&t, 0), "X");
    }

    #[test]
    fn mode_1047_clears_the_alternate_screen_on_leave() {
        let mut t = term(5, 2);
        t.advance(b"main\x1b[?1047h\x1b[HX\x1b[?1047l");
        assert_eq!(text(&t, 0), "main");
        t.advance(b"\x1b[?1047h");
        assert_eq!(text(&t, 0), "");
    }

    #[test]
    fn mode_1049_always_enters_a_blank_alternate_screen() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1049hX\x1b[?1049l\x1b[?1049h");
        assert_eq!(text(&t, 0), "");
    }

    #[test]
    fn modes_47_and_1047_carry_the_cursor_across_the_switch() {
        for mode in ["47", "1047"] {
            let mut t = term(10, 5);
            t.advance(format!("ab\x1b[?{mode}h").as_bytes());
            assert_eq!(pos(&t), (2, 0), "{mode}: position follows into alt");
            t.advance(format!("\x1b[4;5H\x1b[?{mode}l").as_bytes());
            assert_eq!(pos(&t), (4, 3), "{mode}: and back to main");
        }
    }

    #[test]
    fn modes_47_and_1047_carry_the_pending_wrap() {
        let mut t = term(3, 2);
        t.advance(b"abc\x1b[?47hd");
        assert_eq!(
            text(&t, 1),
            "d",
            "the alt screen wrapped on the first print"
        );
        assert_eq!(text(&t, 0), "");
    }

    #[test]
    fn mode_1048_saves_and_restores_the_cursor() {
        let mut t = term(10, 5);
        t.advance(b"\x1b[2;3H\x1b[?1048h\x1b[1;1H");
        t.advance(b"\x1b[?1048l");
        assert_eq!(pos(&t), (2, 1));
    }

    #[test]
    fn saved_cursors_are_per_screen() {
        let mut t = term(10, 8);
        t.advance(b"\x1b[3;3H\x1b7\x1b[?1049h\x1b[6;6H\x1b7\x1b[1;1H\x1b8");
        assert_eq!(pos(&t), (5, 5));
        t.advance(b"\x1b[?1049l");
        assert_eq!(pos(&t), (2, 2));
    }

    #[test]
    fn the_alternate_screen_has_its_own_empty_save_slot() {
        let mut t = term(10, 8);
        t.advance(b"\x1b[3;3H\x1b7\x1b[?47h\x1b[6;6H\x1b8");
        assert_eq!(pos(&t), (0, 0), "main's save is not visible from alt");
        t.advance(b"\x1b[?47l\x1b8");
        assert_eq!(pos(&t), (2, 2));
    }

    #[test]
    fn cursor_visibility_is_shared_between_screens() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1049h\x1b[?25l\x1b[?1049l");
        assert!(!t.cursor().visible);
    }

    #[test]
    fn the_arriving_alternate_screen_starts_with_full_region_and_origin_off() {
        let mut t = term(5, 4);
        t.advance(b"\x1b[?47h");
        t.state.screen.origin = true;
        t.state.screen.region = Region { top: 1, bottom: 2 };
        t.advance(b"\x1b[?47l");
        t.state.screen.origin = true;
        t.advance(b"\x1b[?47h");
        assert!(!t.state.screen.origin);
        assert!(t.state.screen.region.is_full(4));
        t.advance(b"\x1b[?47l");
        assert!(t.state.screen.origin, "main's origin is back");
    }

    #[test]
    fn resize_applies_to_the_active_and_the_dormant_screen() {
        let mut t = term(10, 5);
        t.advance(b"hello\x1b[5;10H\x1b[?1049h\x1b[5;10H");
        let small = TermSize::new(3, 2).unwrap();
        t.resize(small);
        assert_eq!(t.state.screen.grid.size(), small);
        assert_eq!(t.state.dormant.as_ref().unwrap().grid.size(), small);
        assert_eq!(pos(&t), (2, 1));
        t.advance(b"\x1b[?1049l");
        // Main kept its cursor row on screen; "hello" (rewrapped) and the
        // rows down to the cursor (col 9: three rows of three) went into
        // history.
        assert_eq!(text(&t, 0), "");
        assert_eq!(t.scrollback_len(), 7);
        assert_eq!(pos(&t), (0, 1), "the saved cursor was moved too");
    }

    #[test]
    fn main_placements_hide_in_the_alternate_screen_and_return() {
        let mut t = sized(10, 5);
        t.advance(&kitty_rgba(1, 10, 20, ""));
        assert_eq!(t.images().placements().len(), 1);
        t.advance(b"\x1b[?1049h");
        assert!(t.images().placements().is_empty());
        t.advance(b"\x1b[?1049l");
        assert_eq!(t.images().placements().len(), 1);
        assert_eq!(t.images().placements()[0].row, 0);
    }

    #[test]
    fn placements_made_on_the_alternate_screen_are_dropped_on_leave() {
        let mut t = sized(10, 5);
        t.advance(&kitty_rgba(1, 10, 20, ""));
        t.advance(b"\x1b[?1049h");
        t.advance(&kitty_rgba(2, 10, 20, ""));
        assert_eq!(t.images().placements().len(), 1);
        t.advance(b"\x1b[?1049l");
        let ids: Vec<u32> = t
            .images()
            .placements()
            .iter()
            .filter_map(|p| t.images().image(p.image).map(|i| i.id))
            .collect();
        assert_eq!(ids, [1]);
    }

    #[test]
    fn deleting_an_image_in_the_alternate_screen_leaves_no_stashed_placement() {
        let mut t = sized(10, 5);
        t.advance(&kitty_rgba(5, 10, 20, ""));
        t.advance(b"\x1b[?1049h\x1b_Ga=d,d=I,i=5\x1b\\\x1b[?1049l");
        assert!(t.images().placements().is_empty());
        assert!(t.images().by_id(5).is_none());
    }

    #[test]
    fn a_vim_style_session_leaves_the_shell_untouched() {
        let mut t = term(20, 5);
        t.advance(b"$ vim file\r\n$ ");
        t.advance(b"\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H~\r\n~\r\n~\x1b[1;1H\x1b[?25h");
        assert_eq!(text(&t, 0), "~");
        t.advance(b"\x1b[?1049l");
        assert_eq!(text(&t, 0), "$ vim file");
        assert_eq!(text(&t, 1), "$");
        assert_eq!(pos(&t), (2, 1));
        assert!(t.cursor().visible);
    }

    #[test]
    fn autowrap_off_overwrites_the_last_column() {
        let mut t = term(3, 2);
        t.advance(b"\x1b[?7labcd");
        assert_eq!(text(&t, 0), "abd");
        assert_eq!(text(&t, 1), "");
        assert_eq!(pos(&t), (2, 0));
        t.advance(b"\x1b[?7h\r\x1b[Kabcd");
        assert_eq!(text(&t, 0), "abc", "wrapping is back");
        assert_eq!(text(&t, 1), "d");
        assert_eq!(pos(&t), (1, 1));
    }

    #[test]
    fn disabling_autowrap_cancels_a_pending_wrap() {
        let mut t = term(3, 2);
        t.advance(b"abc\x1b[?7ld");
        assert_eq!(text(&t, 0), "abd");
        assert_eq!(pos(&t), (2, 0));
        assert!(!t.state.screen.wrap_pending);
    }

    #[test]
    fn autowrap_is_global_and_not_swapped_with_the_screens() {
        let mut t = term(3, 3);
        t.advance(b"\x1b[?7l\x1b[?1049habcd");
        assert_eq!(text(&t, 0), "abd", "still off inside the alternate screen");
        t.advance(b"\x1b[?7h\x1b[?1049l\x1b[2;1Habcd");
        assert_eq!(text(&t, 1), "abc", "turned on inside, it stays on in main");
        assert_eq!(text(&t, 2), "d");
        assert_eq!(pos(&t), (1, 2));
    }

    #[test]
    fn modes_start_with_the_defaults() {
        let t = term(5, 2);
        assert_eq!(
            t.modes(),
            Modes {
                app_cursor_keys: false,
                alt_screen: false,
                mouse_tracking: MouseTracking::Off,
                mouse_encoding: MouseEncoding::X10,
                alternate_scroll: true,
                bracketed_paste: false,
                focus_events: false,
            }
        );
        assert_eq!(t.modes(), Modes::default());
    }

    #[test]
    fn decckm_follows_set_and_reset() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1h");
        assert!(t.modes().app_cursor_keys);
        t.advance(b"\x1b[?1l");
        assert!(!t.modes().app_cursor_keys);
        // Combined with another mode in one sequence.
        t.advance(b"\x1b[?1;25h");
        assert!(t.modes().app_cursor_keys);
    }

    #[test]
    fn decckm_is_global_across_the_screens() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1h\x1b[?1049h");
        assert!(
            t.modes().app_cursor_keys,
            "kept when entering the alt screen"
        );
        t.advance(b"\x1b[?1l\x1b[?1049l");
        assert!(!t.modes().app_cursor_keys, "turned off inside, off in main");
    }

    #[test]
    fn alt_screen_is_derived_from_the_active_screen() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1049h");
        assert!(t.modes().alt_screen);
        t.advance(b"\x1b[?1049l");
        assert!(!t.modes().alt_screen);
        t.advance(b"\x1b[?47h");
        assert!(t.modes().alt_screen, "any switch counts, not only 1049");
    }

    #[test]
    fn keypad_mode_escapes_leave_the_modes_unchanged() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1h\x1b=");
        let expected = Modes {
            app_cursor_keys: true,
            ..Modes::default()
        };
        assert_eq!(t.modes(), expected);
        t.advance(b"\x1b>");
        assert_eq!(t.modes(), expected);
    }

    #[test]
    fn ris_clears_cursor_key_mode_and_leaves_the_alt_screen() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1h\x1b[?1049h\x1bc");
        assert_eq!(t.modes(), Modes::default());
    }

    #[test]
    fn mouse_tracking_modes_select_what_is_reported() {
        let mut t = term(5, 2);
        for (mode, tracking) in [
            (1000, MouseTracking::Click),
            (1002, MouseTracking::Drag),
            (1003, MouseTracking::Motion),
        ] {
            t.advance(format!("\x1b[?{mode}h").as_bytes());
            assert_eq!(t.modes().mouse_tracking, tracking);
        }
    }

    #[test]
    fn resetting_any_tracking_mode_turns_reporting_off_like_xterm() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1002h\x1b[?1000l");
        assert_eq!(t.modes().mouse_tracking, MouseTracking::Off);
    }

    #[test]
    fn sgr_encoding_wins_over_urxvt_and_both_fall_back_to_x10() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1015h");
        assert_eq!(t.modes().mouse_encoding, MouseEncoding::Urxvt);
        t.advance(b"\x1b[?1006h");
        assert_eq!(t.modes().mouse_encoding, MouseEncoding::Sgr);
        t.advance(b"\x1b[?1006l");
        assert_eq!(t.modes().mouse_encoding, MouseEncoding::Urxvt);
        t.advance(b"\x1b[?1015l");
        assert_eq!(t.modes().mouse_encoding, MouseEncoding::X10);
    }

    #[test]
    fn alternate_scroll_starts_on_and_can_be_turned_off() {
        let mut t = term(5, 2);
        assert!(t.modes().alternate_scroll);
        t.advance(b"\x1b[?1007l");
        assert!(!t.modes().alternate_scroll);
        t.advance(b"\x1b[?1007h");
        assert!(t.modes().alternate_scroll);
    }

    #[test]
    fn mouse_modes_are_global_across_the_screens() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1049h\x1b[?1000;1006h\x1b[?1049l");
        assert_eq!(t.modes().mouse_tracking, MouseTracking::Click);
        assert_eq!(t.modes().mouse_encoding, MouseEncoding::Sgr);
    }

    #[test]
    fn bracketed_paste_follows_set_and_reset_and_is_global() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2004h");
        assert!(t.modes().bracketed_paste);
        t.advance(b"\x1b[?1049h");
        assert!(t.modes().bracketed_paste, "kept on the alternate screen");
        t.advance(b"\x1b[?2004l\x1b[?1049l");
        assert!(!t.modes().bracketed_paste);
        t.advance(b"\x1b[?2004h\x1bc");
        assert!(!t.modes().bracketed_paste, "RIS turns it off");
    }

    #[test]
    fn ris_does_not_turn_image_files_back_on() {
        let mut t = term(5, 2);
        assert!(t.image_files());
        t.set_image_files(false);
        t.advance(b"\x1bc");
        assert!(!t.image_files());
    }

    #[test]
    fn ris_resets_the_mouse_modes() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?1003;1006;1015h\x1b[?1007l\x1bc");
        assert_eq!(t.modes(), Modes::default());
    }

    #[test]
    fn synchronized_output_follows_set_and_reset() {
        let mut t = term(5, 2);
        assert!(!t.synchronized());
        t.advance(b"\x1b[?2026h");
        assert!(t.synchronized());
        t.advance(b"\x1b[?2026l");
        assert!(!t.synchronized());
    }

    #[test]
    fn ris_ends_synchronized_output() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026h\x1bc");
        assert!(!t.synchronized());
    }

    #[test]
    fn screen_switches_end_synchronized_output() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026h\x1b[?1049h");
        assert!(!t.synchronized(), "entering the alternate screen");
        t.advance(b"\x1b[?2026h\x1b[?1049l");
        assert!(!t.synchronized(), "leaving it");
    }

    #[test]
    fn a_frame_ended_and_begun_again_in_one_batch_is_reported() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026hone\x1b[?2026l\x1b[?2026htw");
        assert!(t.synchronized(), "the next frame is under way");
        assert!(t.take_frame_ended(), "but one ended meanwhile");
        assert!(!t.take_frame_ended(), "taken once");
    }

    #[test]
    fn only_a_frame_that_was_open_ends() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026l");
        assert!(!t.take_frame_ended(), "the mode was not set");
        t.advance(b"\x1b[?2026h");
        assert!(!t.take_frame_ended(), "still open");
        t.advance(b"\x1bc");
        assert!(t.take_frame_ended(), "RIS ends it");
        t.advance(b"\x1b[?2026h\x1b[?1049h");
        assert!(t.take_frame_ended(), "a screen switch ends it");
    }

    #[test]
    fn ending_synchronized_output_from_outside_clears_the_mode() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026h");
        t.end_synchronized();
        assert!(!t.synchronized());
        assert!(!t.take_frame_ended(), "the caller draws it already");
        t.advance(b"\x1b[?2026$p");
        assert_eq!(t.take_responses(), b"\x1b[?2026;2$y");
    }

    #[test]
    fn decrqm_reports_synchronized_output() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?2026$p");
        assert_eq!(t.take_responses(), b"\x1b[?2026;2$y");
        t.advance(b"\x1b[?2026h\x1b[?2026$p");
        assert_eq!(t.take_responses(), b"\x1b[?2026;1$y");
    }

    #[test]
    fn decrqm_reports_supported_modes() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?25$p\x1b[?2004$p\x1b[?1002h\x1b[?1002$p\x1b[?1000$p");
        assert_eq!(
            t.take_responses(),
            b"\x1b[?25;1$y\x1b[?2004;2$y\x1b[?1002;1$y\x1b[?1000;2$y"
        );
        t.advance(b"\x1b[?1049h\x1b[?1049$p\x1b[?47$p\x1b[?80$p");
        assert_eq!(
            t.take_responses(),
            b"\x1b[?1049;1$y\x1b[?47;1$y\x1b[?80;2$y"
        );
    }

    #[test]
    fn decrqm_reports_unknown_modes_as_not_recognized() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[?9999$p");
        assert_eq!(t.take_responses(), b"\x1b[?9999;0$y");
    }

    #[test]
    fn ansi_mode_requests_are_not_answered_as_private() {
        let mut t = term(5, 2);
        t.advance(b"\x1b[2026$p");
        assert_eq!(t.take_responses(), b"\x1b[2026;0$y", "ANSI form, unknown");
    }
}
