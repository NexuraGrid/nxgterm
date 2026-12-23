//! Window, event loop and the glue between pty, terminal and renderer.

use std::env;
use std::error::Error;
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use nxg_config::{
    Backend, Bindings, ButtonStyle, Config, CopyOnSelect, Decorations, FontConfig, TabBar,
    TitleBarConfig,
};
use nxg_core::fallback::{self, Init};
use nxg_core::mouse::{MouseAction, MouseButton, MouseEvent};
use nxg_core::ports::{ChildProcess, Clipboard, ClipboardKind, PtyControl, RenderError, Renderer};
use nxg_core::selection::Span;
use nxg_core::{CellPixels, Link, ReportedColors, TermSize, Terminal, WinSize};
use nxg_pty::ShellCommand;
use nxg_render::paint::dim;
use nxg_render::{
    CellSize, CpuWindowRenderer, Font, FontError, FontFaces, GpuRenderer, Header, Layout, Mask,
    Overlay, Palette, PaneView, Shape, Style, WindowRenderer,
};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::bindings::Action;
use crate::clipboard::HAS_PRIMARY;
use crate::command_palette::{self, CommandPalette, Outcome};
use crate::crash::{self, Recoveries, Recovery};
use crate::ime::{Composition, Preedit};
use crate::inbox::{Consumer, Producer, Push};
use crate::input::{self, Dropped, Input};
use crate::mouse::{Capture, Clicks, Drag, Pointer, ViewportScroll, Wheel, WheelAction};
use crate::panes::{Axis, DividerPath, PaneId, SplitError};
use crate::search::{self, Search};
use crate::sync::Holds;
use crate::tab::{self, Exit, PaneCommand, PaneIds, Tab, Under};
use crate::tabs::{TabId, Tabs};
use crate::throttle::Throttle;
use crate::title_bar::{self, Button, ButtonColors, Chrome, Rect, Region};
use crate::watch::ConfigWatcher;
use crate::wayland_drop::DropTarget;
use crate::{
    appearance, bindings, choice, clipboard, dividers, elevation, icon, inbox, keys, mouse,
    open_url, reload, tab_bar,
};

/// Events posted to the event loop from background threads.
#[derive(Debug)]
pub enum UserEvent {
    /// Output from the child of a pane is waiting in its inbox.
    Output(PaneId),
    /// The child of a pane exited or its output stream closed.
    Exited(PaneId),
    /// The config file changed on disk.
    ConfigChanged,
    /// Files dropped on the window where winit does not report them
    /// (Wayland).
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    DroppedPaths(Vec<PathBuf>),
}

/// One pane: a child process on its own pty and the terminal it draws.
struct Pane {
    terminal: Terminal,
    /// Resizes the pty; input goes through `input`.
    pty: Box<dyn PtyControl>,
    /// Keys, pastes and replies for the child, written by a thread of
    /// their own so a child that stops reading freezes no tab.
    input: Input,
    /// The program name: the label while the child sets no title of its
    /// own (see [`Pane::label`]).
    title: String,
    /// Sizes the pty has not been told yet while a divider is dragged.
    resize: Throttle<WinSize>,
    /// The output of the child, filled by its reader thread.
    inbox: Consumer,
    /// Parser panics of this pane, to stop one that keeps panicking.
    recoveries: Recoveries,
    /// The pane panicked too often and was stopped: its output is drained
    /// unparsed (so the reader never blocks) and input is dropped, so
    /// nothing is typed blind; the user closes it.
    stopped: bool,
    /// Input was dropped (full queue) and the notice shown; reset once
    /// input fits again, so a held key shows it only once.
    input_dropped: bool,
}

/// Everything that exists once the window is up.
struct Session {
    /// Takes dropped files on Wayland; first, so it goes before the window.
    _drop_target: Option<DropTarget>,
    window: Arc<Window>,
    renderer: Box<dyn WindowRenderer>,
    /// Font files of the configured family, rasterized at any size.
    faces: FontFaces,
    /// Current font size in points; differs from the config when zoomed.
    font_size: f32,
    /// Window scale factor the style was built for.
    scale: f64,
    /// The window was created transparent (background opacity below 1.0 at
    /// start); X11 cannot change it later.
    transparent: bool,
    /// Padding of the current style, in physical pixels.
    padding: u32,
    /// Every tab has its own panes, each with its own shell; only the
    /// active tab is drawn and its focused pane gets input, the others
    /// keep reading their output.
    tabs: Tabs<Tab<Pane>>,
    /// Pane ids, unique across every tab.
    pane_ids: PaneIds,
    /// When the tab bar shows; the grid is one row shorter while it does.
    tab_bar: TabBar,
    /// The window has no system title bar (`window.decorations =
    /// "integrated"` at start). Except on macOS it draws its own title bar
    /// band, with the window buttons, and resizes from its edges; on macOS
    /// the tab bar is the title bar and always shows. Either moves the
    /// window.
    integrated: bool,
    /// How the integrated title bar looks.
    title_bar: TitleBarConfig,
    /// The current style's font, to write the window title on the title
    /// bar band.
    font: Font,
    /// The last title drawn on the band, with its mask.
    title_mask: Option<(String, Arc<Mask>)>,
    /// The title last given to the OS window.
    window_title: String,
    /// The icon's shapes for the last place it was drawn at.
    icon_shapes: Option<(Rect, Vec<Shape>)>,
    /// The pointer in window pixels.
    cursor: (f64, f64),
    /// The window edge under the pointer, shown with a resize cursor.
    resize_hover: Option<ResizeDirection>,
    /// The bar button under the pointer, drawn highlighted.
    bar_hover: Option<Region>,
    /// The bar button pressed with the left button: it acts when released
    /// over it.
    bar_pressed: Option<Region>,
    /// The last left press on the empty bar, for double clicks.
    bar_drag_press: Option<Instant>,
    /// Consecutive skipped frames; bounds retries so a surface that keeps
    /// failing (e.g. occluded) does not spin the event loop.
    frame_retries: FrameRetries,
    /// The window button masks, drawn once per size.
    button_masks: title_bar::Masks,
    /// Wheel movement not yet worth a whole line.
    wheel: Wheel,
    /// What the pressed button holds the pointer for, and the cell last
    /// reported.
    pointer: Pointer,
    /// The way of the divider under the pointer, shown with a resize
    /// cursor.
    divider_hover: Option<Axis>,
    /// The tab bar column under the pointer, while it is over the bar.
    bar_pointer: Option<u16>,
    /// The command palette, while it is open: it takes the keys and the
    /// clicks, and is drawn over the grid.
    palette: Option<CommandPalette>,
    /// The open search: it takes the keys while its pane has the focus.
    search: Option<Search>,
    /// The modifiers held, to show links while Ctrl (Cmd) is.
    link_mods: ModifiersState,
    /// The pointer is in the window.
    pointer_inside: bool,
    /// The link under the pointer while the modifiers to open it are held:
    /// drawn underlined, with its address.
    link: Option<(PaneId, Link)>,
    /// Left-button presses, for double and triple clicks.
    clicks: Clicks,
    /// The redraws held while apps on screen are mid-frame (mode 2026),
    /// per pane.
    holds: Holds<PaneId>,
    /// Panes with output left after a drain's budget, parsed further in
    /// `about_to_wait` (see there).
    backlog: Vec<PaneId>,
    /// The text an input method is composing, drawn at the cursor of the
    /// focused pane; keys go to the IME meanwhile.
    preedit: Composition<PaneId>,
    /// The cursor cell last given to the IME (window pixels: x, y, width,
    /// height), to place its candidate window.
    ime_area: Option<(u32, u32, u32, u32)>,
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    config: Config,
    /// Config file to reload on change; `None` when no location is known.
    config_path: Option<PathBuf>,
    /// Watches the config files; told about new imports and theme files on
    /// reload.
    watcher: Option<ConfigWatcher>,
    session: Option<Session>,
    /// Key bindings from the config, resolved for this platform;
    /// [`Bindings::shortcuts`] lists every action with its shortcut.
    bindings: Bindings,
    modifiers: ModifiersState,
    /// The system clipboard, kept for the whole run (X11 and Wayland
    /// serve copied text from it).
    clipboard: Box<dyn Clipboard>,
    /// Where every new shell starts, resolved once at startup; `None` lets
    /// the pty backend choose.
    start_dir: Option<PathBuf>,
    error: Option<Box<dyn Error>>,
}

/// Cmd instead of Ctrl for the default zoom bindings, and in shortcut
/// labels.
const MACOS: bool = cfg!(target_os = "macos");

impl App {
    pub fn new(
        proxy: EventLoopProxy<UserEvent>,
        config: Config,
        config_path: Option<PathBuf>,
        watcher: Option<ConfigWatcher>,
        start_dir: Option<PathBuf>,
    ) -> Self {
        let bindings = config.keybindings.resolve(MACOS);
        Self {
            proxy,
            config,
            config_path,
            watcher,
            session: None,
            bindings,
            modifiers: ModifiersState::empty(),
            clipboard: clipboard::system(),
            start_dir,
            error: None,
        }
    }

    /// The fatal error that stopped the event loop, if any.
    pub fn take_error(&mut self) -> Option<Box<dyn Error>> {
        self.error.take()
    }

    fn start(&self, event_loop: &ActiveEventLoop) -> Result<Session, Box<dyn Error>> {
        let config = &self.config;
        let transparent = config.window.translucent();
        let blur = appearance::blur(transparent, config.window.blur);
        let integrated = config.window.decorations == Decorations::Integrated;
        // A DirectComposition swapchain (translucent DX12 windows) shows
        // white until its first present: show the window after one frame.
        let show_after_first_frame = cfg!(windows) && transparent;
        let attributes = Window::default_attributes()
            .with_title(elevation::window_title("nxgterm", elevation::is_elevated()))
            .with_visible(!show_after_first_frame)
            .with_window_icon(icon::window_icon())
            .with_theme(Some(appearance::window_theme(&config.colors.resolve())))
            .with_transparent(transparent)
            .with_blur(blur)
            // macOS keeps its frame and window buttons, under the content.
            .with_decorations(!integrated || MACOS);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes
                .with_system_backdrop(appearance::backdrop(blur))
                .with_undecorated_shadow(integrated)
        };
        #[cfg(target_os = "macos")]
        let attributes = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attributes
                .with_titlebar_transparent(integrated)
                .with_fullsize_content_view(integrated)
                .with_title_hidden(integrated)
        };
        let window = Arc::new(event_loop.create_window(attributes)?);
        // Composed input (CJK, dead keys through an IME) arrives as
        // `WindowEvent::Ime`.
        window.set_ime_allowed(true);
        let scale = window.scale_factor();
        let faces = load_faces(&config.font)?;
        let style = build_style(&faces, config, config.font.size, scale)?;

        let initial = TermSize::new(config.window.columns.get(), config.window.rows.get())?;
        // The integrated title bar is part of the window: add its band, or
        // the tab bar row it is on macOS.
        let band = band_height(integrated, &config.window.title_bar, &style, scale);
        let tab_row = title_bar::tab_row(band > 0, integrated, config.window.tab_bar, 1);
        let (width, height) =
            title_bar::grid_layout(style.layout(), band, tab_row).window_size(initial);
        // May be ignored (tiling window managers) or applied later through
        // a `Resized` event; the grid follows the actual size either way.
        let _ = window.request_inner_size(PhysicalSize::new(width, height));

        let padding = style.padding;
        let font = style.font.clone();
        let mut renderer = select_renderer(&window, &style, config.renderer.backend, transparent)?;
        let pixels = window.inner_size();
        renderer.resize(pixels.width, pixels.height);
        report_opacity(config, transparent, renderer.as_ref());
        let mut session = Session {
            _drop_target: DropTarget::attach(&window, self.proxy.clone()),
            window,
            renderer,
            faces,
            font_size: config.font.size,
            scale,
            transparent,
            padding,
            tabs: Tabs::new(),
            pane_ids: PaneIds::default(),
            tab_bar: config.window.tab_bar,
            integrated,
            title_bar: config.window.title_bar,
            font,
            title_mask: None,
            window_title: "nxgterm".into(),
            icon_shapes: None,
            cursor: (0.0, 0.0),
            resize_hover: None,
            bar_hover: None,
            bar_pressed: None,
            bar_drag_press: None,
            frame_retries: FrameRetries::default(),
            button_masks: title_bar::Masks::default(),
            wheel: Wheel::default(),
            pointer: Pointer::default(),
            divider_hover: None,
            bar_pointer: None,
            palette: None,
            search: None,
            link_mods: ModifiersState::empty(),
            pointer_inside: false,
            link: None,
            clicks: Clicks::default(),
            holds: Holds::default(),
            backlog: Vec::new(),
            preedit: Composition::default(),
            ime_area: None,
        };
        session.open_tab(config, self.start_dir.as_deref(), &self.proxy)?;
        if show_after_first_frame {
            // Hidden windows get no redraw requests, so draw here.
            let drawn = session.redraw(config);
            session.window.set_visible(true);
            drawn?;
        }
        Ok(session)
    }

    /// Opens a tab running the configured shell next to the active one.
    fn new_tab(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let dir = session.new_pane_dir(self.start_dir.as_deref());
        match session.open_tab(&self.config, dir.as_deref(), &self.proxy) {
            Ok(_) => session.window.request_redraw(),
            Err(error) => eprintln!("nxgterm: cannot open a tab: {error}"),
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: Box<dyn Error>) {
        self.error = Some(error);
        event_loop.exit();
    }

    /// Opens the command palette, or closes it when it is open.
    fn toggle_palette(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.palette = match session.palette {
            Some(_) => None,
            None => Some(CommandPalette::new(self.bindings.shortcuts())),
        };
        // A drag in progress ends here: the palette takes the mouse.
        session.pointer.reset();
        session.window.request_redraw();
    }

    /// Applies what the palette asked for after a key or a click.
    fn palette_done(&mut self, outcome: Outcome) {
        let Some(session) = &mut self.session else {
            return;
        };
        match outcome {
            Outcome::Ignore => {}
            Outcome::Redraw => session.window.request_redraw(),
            Outcome::Close => {
                session.palette = None;
                session.window.request_redraw();
            }
            Outcome::Run(action) => {
                session.palette = None;
                session.window.request_redraw();
                self.perform(action);
            }
        }
    }

    /// Handles a key press while the palette is open: nothing reaches the
    /// pty. Its own binding closes it.
    fn palette_key(&mut self, event: &KeyEvent) {
        let action = bindings::resolve(&self.bindings, &event.logical_key, self.modifiers);
        if action == Some(Action::CommandPalette) {
            self.toggle_palette();
            return;
        }
        let input =
            command_palette::input(&event.logical_key, event.text.as_deref(), self.modifiers);
        let Some(input) = input else {
            return;
        };
        let Some(session) = &mut self.session else {
            return;
        };
        let rows = session.palette_rect().map_or(0, |rect| rect.list_rows());
        let Some(palette) = &mut session.palette else {
            return;
        };
        let outcome = palette.handle(input, rows);
        self.palette_done(outcome);
    }

    /// Handles a mouse event while the palette is open, so it does not
    /// reach the terminal: the wheel moves the selection, a left click on
    /// a row runs it and one outside the box closes it. `None` when the
    /// palette is closed or the event is not a mouse event.
    fn palette_mouse(&mut self, event: &WindowEvent) -> Option<Outcome> {
        let session = self.session.as_mut()?;
        session.palette.as_ref()?;
        let rect = session.palette_rect()?;
        let outcome = match *event {
            WindowEvent::MouseWheel { delta, .. } => {
                let cell = layout(session.renderer.as_ref(), session.padding).cell;
                let lines = session.wheel.lines(delta, cell.height);
                let palette = session.palette.as_mut()?;
                // Positive lines scroll back: up the list.
                palette.scroll_by(-lines, rect.list_rows())
            }
            WindowEvent::CursorMoved { position, .. } => {
                session.track_pointer(position.x, position.y);
                Outcome::Ignore
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: winit::event::MouseButton::Left,
                ..
            } => {
                let (col, row) = session.grid_cell();
                let palette = session.palette.as_mut()?;
                if session.bar_pointer.is_some() {
                    Outcome::Close
                } else {
                    palette.click(rect, col, row)
                }
            }
            WindowEvent::MouseInput { .. } => Outcome::Ignore,
            _ => return None,
        };
        Some(outcome)
    }

    /// Handles what the integrated title bar does with the mouse, before
    /// the palette, the selection or the terminal see it: a left press on a
    /// window edge resizes, one on the empty bar moves the window (twice
    /// quickly: maximizes or restores), and the window and new-tab buttons
    /// act when released over. A right press on the empty bar opens the
    /// window menu (Windows only). Returns whether the event was used up;
    /// pointer motion never is.
    fn chrome_mouse(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) -> bool {
        let Some(session) = &mut self.session else {
            return false;
        };
        if !session.integrated {
            return false;
        }
        let (x, y) = session.cursor;
        let pressed = match *event {
            WindowEvent::CursorMoved { position, .. } => {
                session.hover(position.x, position.y);
                return false;
            }
            WindowEvent::CursorLeft { .. } => {
                session.unhover();
                return false;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: winit::event::MouseButton::Right,
                ..
            } if session.bar_region_at(x, y) == Some(Region::Drag) => {
                session.window.show_window_menu(PhysicalPosition::new(x, y));
                return true;
            }
            WindowEvent::MouseInput {
                state,
                button: winit::event::MouseButton::Left,
                ..
            } => state == ElementState::Pressed,
            _ => return false,
        };
        if pressed {
            if let Some(direction) = session.resize_edge_at(x, y) {
                // Fails only where unsupported; then nothing happens.
                let _ = session.window.drag_resize_window(direction);
                return true;
            }
            return match session.bar_region_at(x, y) {
                Some(Region::Drag) => {
                    session.drag_bar(Instant::now());
                    true
                }
                Some(region @ (Region::NewTab | Region::Button(_))) => {
                    session.bar_pressed = Some(region);
                    true
                }
                Some(Region::Tab(_)) | None => false,
            };
        }
        let Some(region) = session.bar_pressed.take() else {
            return false;
        };
        if session.bar_region_at(x, y) != Some(region) {
            return true; // Released elsewhere: cancelled.
        }
        let window = &session.window;
        match region {
            Region::NewTab => {
                session.palette = None;
                self.new_tab();
            }
            Region::Button(Button::Minimize) => window.set_minimized(true),
            Region::Button(Button::Maximize) => window.set_maximized(!window.is_maximized()),
            Region::Button(Button::Close) => event_loop.exit(),
            Region::Tab(_) | Region::Drag => {}
        }
        true
    }

    /// Handles a key press: a bound action, or bytes for the pty.
    fn key_pressed(&mut self, event: &KeyEvent) {
        if let Some(session) = &mut self.session {
            let focused = session.focused_id();
            if session.preedit.takes_keys(focused) {
                return; // The input method is composing: the key is its own.
            }
        }
        if self.session.as_ref().is_some_and(|s| s.palette.is_some()) {
            self.palette_key(event);
            return;
        }
        let action = bindings::resolve(&self.bindings, &event.logical_key, self.modifiers);
        if self.session.as_mut().is_some_and(Session::searching) {
            self.search_key(event, action);
            return;
        }
        if let Some(action) = action {
            if self.perform(action) {
                return;
            }
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(pane) = tab::focused_mut(&mut session.tabs) else {
            return;
        };
        let modes = pane.terminal.modes();
        let bytes = keys::encode(
            &event.logical_key,
            event.text.as_deref(),
            event.text_with_all_modifiers(),
            self.modifiers,
            modes,
        );
        if let Some(bytes) = bytes {
            // Typing shows what is being typed into.
            session.scroll_viewport(ViewportScroll::Bottom);
            session.send(&bytes);
        }
    }

    /// Opens a search of the focused pane, or closes the open one.
    fn toggle_search(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let open = session.searching();
        let focused = session.focused_id().zip(tab::focused(&session.tabs));
        session.search = focused
            .filter(|_| !open)
            .map(|(id, pane)| Search::new(id, &pane.terminal));
        session.window.request_redraw();
    }

    /// Handles a key press while a search is open: nothing reaches the
    /// pty. Bound actions still run, except that pasting goes to the query.
    fn search_key(&mut self, event: &KeyEvent, action: Option<Action>) {
        match action {
            Some(Action::Paste) => match self.clipboard.get_text(ClipboardKind::Clipboard) {
                Ok(text) => {
                    let line = text.lines().next().unwrap_or_default();
                    self.search_input(command_palette::Input::Text(line.to_owned()));
                }
                Err(error) => eprintln!("nxgterm: {error}"),
            },
            Some(action) => {
                self.perform(action);
            }
            None => {
                let text = event.text.as_deref();
                let input = command_palette::input(&event.logical_key, text, self.modifiers);
                if let Some(input) = input {
                    self.search_input(input);
                }
            }
        }
    }

    /// Gives `input` to the open search and shows what it found.
    fn search_input(&mut self, input: command_palette::Input) {
        let shift = self.modifiers.shift_key();
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(search) = &mut session.search else {
            return;
        };
        let Some(pane) = tab::pane_mut(&mut session.tabs, search.pane) else {
            return;
        };
        match search.handle(input, shift, &mut pane.terminal) {
            search::Outcome::Close => session.search = None,
            search::Outcome::Redraw => {}
            search::Outcome::Ignore => return,
        }
        session.window.request_redraw();
    }

    /// Handles input method events: the preedit is drawn at the cursor and
    /// committed text is typed into the focused pane (or the palette).
    fn ime(&mut self, ime: Ime) {
        let Some(session) = &mut self.session else {
            return;
        };
        match ime {
            Ime::Enabled => {}
            Ime::Preedit(text, caret) => {
                let preedit = Preedit::new(&text, caret.map(|(start, _)| start));
                let composing = preedit.is_some();
                session.preedit.update(session.focused_id(), preedit);
                if composing && !session.searching() {
                    session.scroll_viewport(ViewportScroll::Bottom);
                }
                session.window.request_redraw();
            }
            Ime::Commit(text) => {
                session.preedit.clear();
                session.window.request_redraw();
                if session.palette.is_some() {
                    let key = Key::Character(text.as_str().into());
                    let input = command_palette::input(&key, Some(&text), ModifiersState::empty());
                    let rows = session.palette_rect().map_or(0, |rect| rect.list_rows());
                    if let (Some(input), Some(palette)) = (input, &mut session.palette) {
                        let outcome = palette.handle(input, rows);
                        self.palette_done(outcome);
                    }
                    return;
                }
                if session.searching() {
                    self.search_input(command_palette::Input::Text(text));
                    return;
                }
                session.scroll_viewport(ViewportScroll::Bottom);
                session.send(text.as_bytes());
            }
            Ime::Disabled => {
                session.preedit.clear();
                session.window.request_redraw();
            }
        }
    }

    /// Runs `action`. Returns `false` when it does not apply right now and
    /// the key should go to the pty instead (scrolling on the alternate
    /// screen, which has no history).
    fn perform(&mut self, action: Action) -> bool {
        match action {
            Action::ReloadConfig => {
                self.reload_config();
                return true;
            }
            Action::NewTab => {
                self.new_tab();
                return true;
            }
            Action::CommandPalette => {
                self.toggle_palette();
                return true;
            }
            Action::Search => {
                self.toggle_search();
                return true;
            }
            Action::Copy => {
                self.copy();
                return true;
            }
            Action::Paste => {
                self.paste(ClipboardKind::Clipboard);
                return true;
            }
            Action::SelectAll => {
                self.select_all();
                return true;
            }
            Action::CopyScrollback => {
                self.copy_scrollback();
                return true;
            }
            _ => {}
        }
        if let Some(command) = tab::command(action) {
            self.pane_command(command);
            return true;
        }
        let config = &self.config;
        let Some(session) = &mut self.session else {
            return true;
        };
        if let Some(size) = appearance::zoom(action, session.font_size, config.font.size) {
            session.font_size = size;
            session.restyle(config);
            return true;
        }
        let tabs = &mut session.tabs;
        match action {
            Action::CloseTab => {
                let index = tabs.active_index();
                session.close_tab(index);
                return true;
            }
            Action::NextTab => tabs.next(),
            Action::PreviousTab => tabs.previous(),
            Action::GotoTab(n) => tabs.goto(n),
            _ => {}
        }
        if matches!(
            action,
            Action::NextTab | Action::PreviousTab | Action::GotoTab(_)
        ) {
            session.tab_switched();
            return true;
        }
        let Some(pane) = tab::focused(&session.tabs) else {
            return true;
        };
        let modes = pane.terminal.modes();
        let rows = pane.terminal.size().rows();
        if let Some(scroll) = mouse::viewport_scroll(action, modes, rows) {
            session.scroll_viewport(scroll);
            return true;
        }
        match action {
            Action::ScrollPageUp
            | Action::ScrollPageDown
            | Action::ScrollToTop
            | Action::ScrollToBottom => false,
            // Handled above.
            Action::Copy
            | Action::Paste
            | Action::SelectAll
            | Action::CopyScrollback
            | Action::CommandPalette
            | Action::Search
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ResetZoom
            | Action::ReloadConfig
            | Action::NewTab
            | Action::CloseTab
            | Action::NextTab
            | Action::PreviousTab
            | Action::GotoTab(_)
            // Handled above (`tab::command`).
            | Action::SplitRight
            | Action::SplitDown
            | Action::FocusPaneLeft
            | Action::FocusPaneRight
            | Action::FocusPaneUp
            | Action::FocusPaneDown
            | Action::ResizePaneLeft
            | Action::ResizePaneRight
            | Action::ResizePaneUp
            | Action::ResizePaneDown
            | Action::ClosePane
            | Action::ZoomPane
            | Action::EqualizePanes => true,
        }
    }

    /// Runs a pane action on the active tab.
    fn pane_command(&mut self, command: PaneCommand) {
        let Some(session) = &mut self.session else {
            return;
        };
        let area = session.content_size();
        match command {
            PaneCommand::Split(axis) => {
                let dir = session.new_pane_dir(self.start_dir.as_deref());
                session.split(axis, &self.config, dir.as_deref(), &self.proxy)
            }
            PaneCommand::Focus(dir) => {
                if tab::focus_active(&mut session.tabs, dir, area) {
                    session.panes_changed();
                }
            }
            PaneCommand::Resize(dir) => {
                if tab::resize_active(&mut session.tabs, dir, area) {
                    session.panes_changed();
                }
            }
            PaneCommand::Close => {
                if tab::close_focused(&mut session.tabs) != Exit::Stale {
                    session.tab_switched();
                }
            }
            PaneCommand::Zoom => {
                if tab::zoom_active(&mut session.tabs) {
                    session.panes_changed();
                }
            }
            PaneCommand::Equalize => {
                if tab::equalize_active(&mut session.tabs, area) {
                    session.panes_changed();
                }
            }
        }
    }

    /// The selected text of the focused pane.
    fn selected_text(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        tab::focused(&session.tabs)?.terminal.selection_text()
    }

    /// Copies the selection to the clipboard; nothing without one.
    fn copy(&mut self) {
        if let Some(text) = self.selected_text() {
            if let Err(error) = self.clipboard.set_text(ClipboardKind::Clipboard, text) {
                eprintln!("nxgterm: {error}");
            }
        }
    }

    /// Copies the whole history and screen of the focused pane to the
    /// clipboard, leaving its selection alone.
    fn copy_scrollback(&mut self) {
        let text = self
            .session
            .as_ref()
            .and_then(|session| tab::focused(&session.tabs))
            .and_then(|pane| pane.terminal.all_text());
        if let Some(text) = text {
            if let Err(error) = self.clipboard.set_text(ClipboardKind::Clipboard, text) {
                eprintln!("nxgterm: {error}");
            }
        }
    }

    /// Pastes the text of the clipboard `kind` into the focused pane.
    fn paste(&mut self, kind: ClipboardKind) {
        let text = match self.clipboard.get_text(kind) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("nxgterm: {error}");
                return;
            }
        };
        if let Some(session) = &mut self.session {
            session.paste(&text);
        }
    }

    /// Selects everything in the focused pane, history included.
    fn select_all(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(pane) = tab::focused_mut(&mut session.tabs) else {
            return;
        };
        pane.terminal.select_all();
        copy_on_select(self.clipboard.as_mut(), &self.config, &pane.terminal);
        session.window.request_redraw();
    }

    /// Reloads the config file, applying what can change live, and
    /// watches the imports and theme file it now names. An invalid file
    /// keeps the previous config.
    fn reload_config(&mut self) {
        let Some(path) = &self.config_path else {
            return;
        };
        let new = match Config::load_with_files(path) {
            Ok(Some(loaded)) => {
                if let Some(watcher) = &mut self.watcher {
                    watcher.add(&loaded.files);
                }
                loaded.config
            }
            Ok(None) => Config::default(),
            Err(error) => {
                eprintln!("nxgterm: {error}; keeping the previous config");
                return;
            }
        };
        let changes = reload::diff(&self.config, &new);
        if changes == reload::Changes::default() {
            return;
        }
        for what in &changes.on_restart {
            eprintln!("nxgterm: {what} changes apply on restart");
        }
        if changes.keybindings {
            self.bindings = new.keybindings.resolve(MACOS);
        }
        if let Some(session) = &mut self.session {
            if changes.font_faces {
                match load_faces(&new.font) {
                    Ok(faces) => session.faces = faces,
                    Err(error) => eprintln!("nxgterm: {error}; keeping the previous font"),
                }
            }
            if changes.font_size {
                session.font_size = new.font.size;
            }
            if changes.restyle {
                session.tab_bar = new.window.tab_bar;
                session.title_bar = new.window.title_bar;
                session.restyle(&new);
            }
            if self.config.colors != new.colors {
                let theme = appearance::window_theme(&new.colors.resolve());
                session.window.set_theme(Some(theme));
                let colors = reported_colors(&appearance::palette(&new.colors.resolve()));
                for tab in session.tabs.iter_mut() {
                    tab.each_mut(|pane| pane.terminal.set_reported_colors(colors));
                }
            }
            if self.config.window.opacity != new.window.opacity {
                report_opacity(&new, session.transparent, session.renderer.as_ref());
            }
            if changes.blur {
                let blur = appearance::blur(session.transparent, new.window.blur);
                appearance::apply_blur(&session.window, blur);
            }
            if changes.panes {
                session.window.request_redraw();
            }
            if changes.images {
                let allowed = new.images.file_transmission;
                for tab in session.tabs.iter_mut() {
                    tab.each_mut(|pane| pane.terminal.set_image_files(allowed));
                }
            }
            if changes.scrollback {
                for tab in session.tabs.iter_mut() {
                    tab.each_mut(|pane| pane.terminal.set_scrollback_limit(new.scrollback.lines));
                }
                session.window.request_redraw();
            }
        }
        eprintln!("nxgterm: config reloaded");
        self.config = new;
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }
        match self.start(event_loop) {
            Ok(session) => self.session = Some(session),
            Err(error) => self.fail(event_loop, error),
        }
    }

    /// Tears the window down while the event loop still owns the display
    /// connection. `run_app` consumes the event loop, so anything left in
    /// `self` outlives the Wayland display: wgpu's EGL then marshals on a
    /// dead `wl_display` and the process segfaults on exit.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut session) = self.session.take() {
            // The surface goes before the window it presents to.
            drop(std::mem::replace(&mut session.renderer, Box::new(Detached)));
            drop(session);
        }
    }

    /// Parses one more budget of the output a flood left (see below),
    /// sends the pty sizes that waited out their interval, draws a frame
    /// held too long by synchronized output, and sleeps until the next of
    /// them is due.
    ///
    /// The rest of a flood is parsed here, not by re-posting
    /// [`UserEvent::Output`]: on Windows the proxy posts a thread message,
    /// and Win32 hands out posted messages before input and `WM_PAINT`, so
    /// a re-post loop could starve keys and redraws. This runs once the
    /// queued events were handled; while bytes remain the loop polls, so
    /// every round handles new input and redraws, then one budget.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.poll_backlog(self.clipboard.as_mut(), self.config.scrollback.lines);
        let now = Instant::now();
        session.poll_resizes(now);
        session.poll_holds(now);
        event_loop.set_control_flow(control_flow(
            !session.backlog.is_empty(),
            [session.next_resize(), session.holds.deadline()],
        ));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Output(id) => {
                if let Some(session) = &mut self.session {
                    let scrollback = self.config.scrollback.lines;
                    // The rest of a flood goes to the backlog, parsed one
                    // budget per loop round after the queued keys and
                    // redraws, so Ctrl+C gets through.
                    let clipboard = self.clipboard.as_mut();
                    if session.output(id, clipboard, scrollback, inbox::BUDGET) {
                        defer(&mut session.backlog, id);
                    }
                }
            }
            UserEvent::Exited(id) => {
                if let Some(session) = &mut self.session {
                    let scrollback = self.config.scrollback.lines;
                    session.output(id, self.clipboard.as_mut(), scrollback, EXIT_BUDGET);
                    session.exited(id);
                    if session.tabs.is_empty() {
                        event_loop.exit();
                    }
                }
            }
            UserEvent::ConfigChanged => self.reload_config(),
            UserEvent::DroppedPaths(paths) => {
                if let Some(session) = &mut self.session {
                    session.drop_paths(paths.iter().map(PathBuf::as_path));
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let WindowEvent::KeyboardInput { event, .. } = &event {
            if event.state == ElementState::Pressed {
                self.key_pressed(event);
            }
            // The last tab may have been closed by a key.
            if self.session.as_ref().is_some_and(|s| s.tabs.is_empty()) {
                event_loop.exit();
            }
            return;
        }
        if let WindowEvent::Ime(ime) = event {
            self.ime(ime);
            return;
        }
        if self.chrome_mouse(event_loop, &event) {
            return;
        }
        if let Some(outcome) = self.palette_mouse(&event) {
            self.palette_done(outcome);
            // The palette may have closed the last tab.
            if self.session.as_ref().is_some_and(|s| s.tabs.is_empty()) {
                event_loop.exit();
            }
            return;
        }
        let config = &self.config;
        let Some(session) = &mut self.session else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(pixels) => {
                session.renderer.resize(pixels.width, pixels.height);
                session.sync_grid_size();
                // Retries spent on an occluded or minimized window must not
                // leave the frame of the new size undrawn.
                session.frame_retries.reset();
                session.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Re-rasterize at the new pixel size; the `Resized` event
                // that follows adjusts the surface.
                session.scale = scale_factor;
                session.restyle(config);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                session.link_mods = self.modifiers;
                session.update_link();
            }
            WindowEvent::CursorLeft { .. } => {
                session.pointer_inside = false;
                session.update_link();
            }
            // One event per file (X11, Windows, macOS).
            WindowEvent::DroppedFile(path) => session.drop_paths([path.as_path()]),
            WindowEvent::MouseWheel { delta, .. } => {
                let cell = layout(session.renderer.as_ref(), session.padding).cell;
                let lines = session.wheel.lines(delta, cell.height);
                // The pane under the pointer scrolls, focused or not.
                let Under::Pane(id) = session.under() else {
                    return;
                };
                let (col, row) = session.cell_in(id).unwrap_or_default();
                let Some(pane) = tab::pane_mut(&mut session.tabs, id) else {
                    return;
                };
                let modes = pane.terminal.modes();
                match mouse::wheel_action(modes, self.modifiers.shift_key(), lines) {
                    Some(WheelAction::Report { button, count }) => {
                        let event = MouseEvent {
                            button,
                            action: MouseAction::Press,
                            col,
                            row,
                            mods: mouse::mouse_mods(self.modifiers),
                        };
                        if let Some(bytes) = nxg_core::mouse::encode(event, modes.mouse_encoding) {
                            pane.send(&bytes.repeat(count as usize));
                        }
                    }
                    Some(WheelAction::Keys(bytes)) => {
                        pane.send(&bytes);
                    }
                    Some(WheelAction::Scroll(lines)) => {
                        session.scroll_pane(id, ViewportScroll::Lines(lines));
                    }
                    None => {}
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                session.track_pointer(position.x, position.y);
                if session.pointer.capture.is_some() {
                    session.move_captured(self.modifiers, Instant::now());
                } else {
                    session.hover_grid(self.modifiers);
                }
                session.pointer_inside = true;
                session.update_link();
            }
            WindowEvent::Focused(focused) => {
                if let Some(pane) = tab::focused_mut(&mut session.tabs) {
                    pane.focus_changed(focused);
                }
                if !focused {
                    // A composition cannot outlive focus: it would eat keys.
                    session.preedit.clear();
                    session.flush_resizes();
                    session.pointer.reset();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = mouse::button(button) else {
                    return;
                };
                let action = mouse::action(state);
                let mods = self.modifiers;
                if action == MouseAction::Release {
                    // A release with nothing captured follows a press the
                    // terminal never saw, such as the click that closed the
                    // command palette.
                    let ended = session.pointer.capture.take_if(|c| c.ends_with(button));
                    match ended {
                        Some(Capture::Selection { pane, drag }) => {
                            let pane = tab::pane_mut(&mut session.tabs, pane);
                            if let (true, Some(pane)) = (drag.started, pane) {
                                copy_on_select(self.clipboard.as_mut(), config, &pane.terminal);
                            }
                        }
                        Some(Capture::Divider(_)) => session.flush_resizes(),
                        Some(Capture::Report { pane, .. }) => {
                            session.report_button(pane, button, action, mods);
                        }
                        None => {}
                    }
                    return;
                }
                if let Some(col) = session.bar_pointer {
                    if button == MouseButton::Left {
                        session.click_bar(col);
                    }
                    return;
                }
                let id = match session.under() {
                    Under::Divider(path, _) => {
                        if button == MouseButton::Left {
                            session.pointer.capture = Some(Capture::Divider(path));
                        }
                        return;
                    }
                    Under::Pane(id) => id,
                    Under::Nothing => return,
                };
                // Any press focuses the pane it lands on and is delivered to it.
                if tab::focus_pane(&mut session.tabs, id) {
                    session.window.request_redraw();
                }
                session.update_link();
                if let (MouseButton::Left, Some((_, link))) = (button, &session.link) {
                    if let Err(error) = open_url::open(&link.address) {
                        eprintln!("nxgterm: cannot open {}: {error}", link.address);
                    }
                    return;
                }
                let shift = mods.shift_key();
                let selects = tab::pane_mut(&mut session.tabs, id)
                    .is_some_and(|pane| mouse::selects(pane.terminal.modes(), shift));
                if selects {
                    match button {
                        MouseButton::Left => {
                            session.start_drag(id, Instant::now(), mods.alt_key());
                            return;
                        }
                        MouseButton::Middle if HAS_PRIMARY => {
                            let text = self.clipboard.get_text(ClipboardKind::Primary);
                            match text {
                                Ok(text) => session.paste(&text),
                                Err(error) => eprintln!("nxgterm: {error}"),
                            }
                            return;
                        }
                        _ => {}
                    }
                }
                session.pointer.capture = Some(Capture::Report { pane: id, button });
                session.report_button(id, button, action, mods);
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = session.redraw(config) {
                    self.fail(event_loop, error);
                }
            }
            _ => {}
        }
    }
}

const MAX_FRAME_RETRIES: u8 = 3;

/// Redraws asked again for frames the surface was not ready for (see
/// [`MAX_FRAME_RETRIES`]); a drawn frame or a resize starts over.
#[derive(Debug, Default)]
struct FrameRetries(u8);

impl FrameRetries {
    /// Whether to ask for one more redraw after a skipped frame.
    fn retry(&mut self) -> bool {
        let retry = self.0 < MAX_FRAME_RETRIES;
        self.0 += u8::from(retry);
        retry
    }

    fn reset(&mut self) {
        self.0 = 0;
    }
}

/// How far a hovered Windows-style button's background moves from the
/// title bar background toward its foreground.
const WINDOWS_HOVER: f32 = 0.15;

/// What [`Pane::parse`] did with the pending output.
#[derive(Debug, PartialEq, Eq)]
struct Parsed {
    /// Bytes went through the parser.
    advanced: bool,
    /// Bytes remain past the budget.
    more: bool,
}

/// The budget when a child exits: its final output, however long, is
/// parsed before the pane goes.
const EXIT_BUDGET: usize = usize::MAX;

impl Pane {
    /// What the tab bar and the title bar show for the pane: the title
    /// the child set (OSC 0/2), else the program name.
    fn label(&self) -> &str {
        self.terminal.title().unwrap_or(&self.title)
    }

    /// Parses up to `budget` pending bytes in one go and answers the
    /// queries in them. A parser panic resets only this pane (see
    /// [`advance_guarded`]), whose fresh terminal keeps the `scrollback`
    /// limit; one that keeps panicking stops it. A stopped pane drains its
    /// bytes unparsed, so the reader never blocks.
    fn parse(&mut self, scrollback: usize, budget: usize, now: Instant) -> Parsed {
        let (bytes, more) = self.inbox.drain(budget);
        if bytes.is_empty() || self.stopped {
            self.inbox.trim();
            return Parsed {
                advanced: false,
                more,
            };
        }
        let outcome = advance_guarded(
            &mut self.terminal,
            scrollback,
            &mut self.recoveries,
            now,
            |terminal| terminal.advance(bytes),
        );
        self.inbox.trim();
        if outcome == Guarded::Stopped {
            self.stopped = true;
        }
        let responses = self.terminal.take_responses();
        if !responses.is_empty() {
            self.send(&responses);
        }
        Parsed {
            advanced: true,
            more,
        }
    }

    /// The window gained (`focused`) or lost the focus while this pane had
    /// it: tells the child when it asked for focus events (mode 1004).
    fn focus_changed(&mut self, focused: bool) {
        if self.terminal.modes().focus_events {
            self.send(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    /// Queues input for the child, unless the pane was stopped. Never
    /// blocks (see [`Input`]): input that does not fit in the full queue
    /// is dropped with a notice in the pane. Returns whether the notice
    /// was written (the pane needs a redraw).
    fn send(&mut self, bytes: &[u8]) -> bool {
        if self.stopped {
            return false;
        }
        match self.input.send(bytes) {
            Ok(()) => {
                self.input_dropped = false;
                false
            }
            Err(Dropped) => {
                let first = !self.input_dropped;
                if first {
                    self.input_dropped = true;
                    self.terminal.notice(&input::dropped_notice(bytes.len()));
                }
                first
            }
        }
    }
}

impl Session {
    /// Where a new tab or split starts: the directory the focused pane's
    /// shell reported (OSC 7) when it exists here, else `start`.
    fn new_pane_dir(&self, start: Option<&Path>) -> Option<PathBuf> {
        let reported = self
            .tabs
            .active()
            .and_then(|tab| tab.focused().terminal.working_dir());
        pane_dir(reported, start)
    }

    /// Writes input for the child of the focused pane.
    fn send(&mut self, bytes: &[u8]) {
        if let Some(pane) = tab::focused_mut(&mut self.tabs) {
            if pane.send(bytes) {
                self.window.request_redraw();
            }
        }
    }

    /// Spawns the configured shell in a new tab next to the active one,
    /// sized to the grid and started in `cwd`, and activates it.
    fn open_tab(
        &mut self,
        config: &Config,
        cwd: Option<&Path>,
        proxy: &EventLoopProxy<UserEvent>,
    ) -> Result<TabId, Box<dyn Error>> {
        let pixels = self.window.inner_size();
        // The bar may appear with this tab.
        let layout = self.grid_layout_for(self.tabs.len() + 1);
        let win_size = WinSize {
            cells: layout.grid_size(pixels.width, pixels.height),
            cell: Some(CellPixels::new(layout.cell.width, layout.cell.height)),
        };
        let pane = self.pane_ids.next();
        let id = self.tabs.add_with(|_| {
            spawn_pane(pane, config, cwd, win_size, proxy).map(|spawned| Tab::new(pane, spawned))
        })?;
        self.tab_switched();
        Ok(id)
    }

    /// Closes the tab at `index`, ending its child. With no tab left the
    /// caller exits.
    fn close_tab(&mut self, index: usize) {
        if self.tabs.close(index).is_some() {
            self.tab_switched();
        }
    }

    /// Feeds up to `budget` pending bytes of the pane `id` (ignored once it
    /// is closed) in one go (see [`Pane::parse`]), setting the clipboard
    /// they ask for (OSC 52, on screen or not); the window redraws only if
    /// the pane is on screen, and not while its app is mid-frame
    /// (synchronized output). A stopped pane drains its bytes unparsed and
    /// draws nothing. Returns whether bytes remain: the caller then adds the
    /// pane to the backlog, as the reader posts no wakeup until the inbox
    /// runs empty.
    fn output(
        &mut self,
        id: PaneId,
        clipboard: &mut dyn Clipboard,
        scrollback: usize,
        budget: usize,
    ) -> bool {
        let visible = tab::shows(&self.tabs, id);
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return false;
        };
        let now = Instant::now();
        // Output shows the live screen again, except while searching the
        // history: there the view stays on what was found.
        let searched = self.search.as_ref().is_some_and(|s| s.pane == id);
        let held = (searched && pane.terminal.display_offset() > 0)
            .then(|| pane.terminal.point_at(0, 0).line);
        let Parsed { advanced, more } = pane.parse(scrollback, budget, now);
        if let Some(top) = held {
            pane.terminal.scroll_display_to(top);
        }
        if !advanced {
            return more;
        }
        set_clipboard(
            clipboard,
            pane.terminal.take_clipboard_requests(),
            HAS_PRIMARY,
        );
        let frame_ended = pane.terminal.take_frame_ended();
        let redraw = if visible {
            let synchronized = pane.terminal.synchronized();
            self.holds.output(id, synchronized, frame_ended, now)
        } else {
            self.holds.release(id);
            // A new title shows on the tab bar even for a pane off screen.
            pane.terminal.take_title_changed()
        };
        if redraw {
            self.window.request_redraw();
        }
        more
    }

    /// Parses one more [`inbox::BUDGET`] of each pane in the backlog,
    /// keeping those with bytes still left.
    fn poll_backlog(&mut self, clipboard: &mut dyn Clipboard, scrollback: usize) {
        for id in std::mem::take(&mut self.backlog) {
            if self.output(id, clipboard, scrollback, inbox::BUDGET) {
                defer(&mut self.backlog, id);
            }
        }
    }

    /// Draws the panes whose app held a frame past [`crate::sync::TIMEOUT`]
    /// and ends synchronized output on their terminal, so an app that never
    /// ends its frame is not held back again.
    fn poll_holds(&mut self, now: Instant) {
        let expired = self.holds.expired(now);
        if expired.is_empty() {
            return;
        }
        for id in expired {
            if let Some(pane) = tab::pane_mut(&mut self.tabs, id) {
                pane.terminal.end_synchronized();
            }
        }
        self.window.request_redraw();
    }

    /// The child of pane `id` ended: the pane leaves its tab, which closes
    /// with its last pane. With no tab left the caller exits.
    fn exited(&mut self, id: PaneId) {
        self.holds.release(id);
        self.backlog.retain(|&pane| pane != id);
        if tab::exit(&mut self.tabs, id) != Exit::Stale {
            self.tab_switched();
        }
    }

    /// Pastes dropped files into the focused pane and focuses the window.
    fn drop_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        self.paste(&dropped_text(paths));
        self.window.focus_window();
    }

    /// Sends pasted `text` to the focused pane, bracketed when the
    /// application asked for it, and shows the live screen.
    fn paste(&mut self, text: &str) {
        let Some(pane) = tab::focused(&self.tabs) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let bytes = nxg_core::paste::encode(text, pane.terminal.modes().bracketed_paste);
        self.scroll_viewport(ViewportScroll::Bottom);
        // Written on the UI thread: the reader thread keeps draining the
        // child's output meanwhile, so a large paste cannot deadlock.
        self.send(&bytes);
    }

    /// A left press in pane `id`: a single click clears the selection and
    /// may start a new one, a double or triple click selects the word or
    /// line under the pointer. The pane keeps the pointer until release.
    fn start_drag(&mut self, id: PaneId, now: Instant, alt: bool) {
        let Some((col, row)) = self.cell_in(id) else {
            return;
        };
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return;
        };
        let anchor = pane.terminal.point_at(col, row);
        let clicks = self.clicks.press(now, anchor);
        let kind = mouse::selection_kind(clicks, alt);
        let started = clicks > 1;
        if started {
            pane.terminal.start_selection(kind, anchor);
        } else {
            pane.terminal.clear_selection();
        }
        let drag = Drag {
            kind,
            anchor,
            started,
        };
        self.pointer.capture = Some(Capture::Selection { pane: id, drag });
        self.window.request_redraw();
    }

    /// The pointer moved while pane `id` holds a selection: extends it to
    /// the cell under the pointer (clamped to the pane), scrolling the
    /// history a line when the pointer is above or below the pane.
    fn drag_to(&mut self, id: PaneId) {
        let Some((layout, size)) = self.pane_frame(id) else {
            return;
        };
        let (x, y) = self.cursor;
        let (col, row) = mouse::cell_at(layout, size, x, y);
        let Some(Capture::Selection { drag, .. }) = &mut self.pointer.capture else {
            return;
        };
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return;
        };
        let terminal = &mut pane.terminal;
        let scroll = mouse::drag_scroll(layout, terminal.size(), y);
        let before = terminal.display_offset();
        if scroll != 0 {
            terminal.scroll_display(scroll);
        }
        let scrolled = terminal.display_offset() != before;
        let at = terminal.point_at(col, row);
        let previous = terminal.selection().map(|selection| selection.head());
        if !drag.started && at != drag.anchor {
            terminal.start_selection(drag.kind, drag.anchor);
            drag.started = true;
        }
        if drag.started {
            terminal.extend_selection(at);
        }
        let extended = terminal.selection().map(|selection| selection.head()) != previous;
        if scrolled || extended {
            self.window.request_redraw();
        }
    }

    /// The pointer moved with a button captured: the captured pane or
    /// divider follows it, whatever lies under it.
    fn move_captured(&mut self, mods: ModifiersState, now: Instant) {
        match self.pointer.capture.clone() {
            Some(Capture::Divider(path)) => self.drag_divider(&path, now),
            Some(Capture::Selection { pane, .. }) => self.drag_to(pane),
            Some(Capture::Report { pane, button }) => self.report_motion(pane, Some(button), mods),
            None => {}
        }
    }

    /// The pointer moved with no button down: a resize cursor over a
    /// divider, motion reports for the pane under it (not on the tab bar,
    /// which is no part of a terminal).
    fn hover_grid(&mut self, mods: ModifiersState) {
        let under = if self.bar_pointer.is_some() {
            Under::Nothing
        } else {
            self.under()
        };
        match under {
            Under::Divider(_, axis) => self.set_divider_hover(Some(axis)),
            Under::Pane(id) => {
                self.set_divider_hover(None);
                self.report_motion(id, None, mods);
            }
            Under::Nothing => self.set_divider_hover(None),
        }
    }

    /// Finds the link under the pointer again, after it moved, the
    /// modifiers changed or the text under it did.
    fn update_link(&mut self) {
        let link = self.link_under();
        if link == self.link {
            return;
        }
        if link.is_some() != self.link.is_some() {
            self.window.set_cursor(match &link {
                Some(_) => CursorIcon::Pointer,
                None => self
                    .resize_hover
                    .map(CursorIcon::from)
                    .or(self.divider_hover.map(mouse::divider_icon))
                    .unwrap_or_default(),
            });
        }
        self.link = link;
        self.window.request_redraw();
    }

    /// The link a left press would open now.
    fn link_under(&self) -> Option<(PaneId, Link)> {
        let busy = self.palette.is_some()
            || self.pointer.capture.is_some()
            || self.bar_pointer.is_some()
            || self.resize_hover.is_some()
            // The composed text takes the place of the address label.
            || self.preedit.preedit(self.focused_id()).is_some();
        if busy || !self.pointer_inside {
            return None;
        }
        let Under::Pane(id) = self.under() else {
            return None;
        };
        let (col, row) = self.cell_in(id)?;
        let terminal = &self.tabs.active()?.panes.get(id)?.terminal;
        mouse::picks_links(terminal.modes(), self.link_mods, MACOS)
            .then(|| terminal.link_at(col, row))
            .flatten()
            .map(|link| (id, link))
    }

    /// Shows the resize cursor of a divider along `axis`, or the default.
    fn set_divider_hover(&mut self, axis: Option<Axis>) {
        if axis != self.divider_hover {
            self.divider_hover = axis;
            self.window
                .set_cursor(axis.map_or(CursorIcon::Default, mouse::divider_icon));
        }
    }

    /// Tells pane `id`, if its application asked for it, that the pointer
    /// moved to another cell (with `held` down).
    fn report_motion(&mut self, id: PaneId, held: Option<MouseButton>, mods: ModifiersState) {
        let Some((col, row)) = self.cell_in(id) else {
            return;
        };
        if self.pointer.over == Some((id, (col, row))) {
            return;
        }
        self.pointer.over = Some((id, (col, row)));
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return;
        };
        let event = MouseEvent {
            button: held.unwrap_or(MouseButton::None),
            action: MouseAction::Motion,
            col,
            row,
            mods: mouse::mouse_mods(mods),
        };
        let reported = mouse::button_report(
            pane.terminal.modes(),
            mods.shift_key(),
            event,
            held.is_some(),
        );
        if let Some(bytes) = reported {
            pane.send(&bytes);
        }
    }

    /// Tells pane `id`, if its application asked for it, about a button
    /// press or release at the pointer.
    fn report_button(
        &mut self,
        id: PaneId,
        button: MouseButton,
        action: MouseAction,
        mods: ModifiersState,
    ) {
        let Some((col, row)) = self.cell_in(id) else {
            return;
        };
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return;
        };
        let event = MouseEvent {
            button,
            action,
            col,
            row,
            mods: mouse::mouse_mods(mods),
        };
        let reported = mouse::button_report(pane.terminal.modes(), mods.shift_key(), event, false);
        if let Some(bytes) = reported {
            pane.send(&bytes);
        }
    }

    /// The divider under the captured pointer follows it; the terminals
    /// resize at once, the ptys at most every 30 ms.
    fn drag_divider(&mut self, divider: &DividerPath, now: Instant) {
        let (x, y) = self.cursor;
        let (layout, area) = (self.grid_layout(), self.content_size());
        if tab::drag_divider(&mut self.tabs, layout, area, divider, x, y) {
            self.sync_grid_size_at(Some(now));
            self.window.request_redraw();
        }
    }

    /// Tells every pty the size it is still waiting for.
    fn flush_resizes(&mut self) {
        for tab in self.tabs.iter_mut() {
            tab.each_mut(Pane::flush_resize);
        }
    }

    /// Tells the ptys whose waiting size is due at `now`.
    fn poll_resizes(&mut self, now: Instant) {
        for tab in self.tabs.iter_mut() {
            tab.each_mut(|pane| pane.poll_resize(now));
        }
    }

    /// When the next waiting pty size is due.
    fn next_resize(&self) -> Option<Instant> {
        let panes = self.tabs.iter().flat_map(|tab| tab.panes.iter());
        panes.filter_map(|(_, pane)| pane.resize.deadline()).min()
    }

    /// Splits the focused pane of the active tab along `axis`, running the
    /// configured shell in the new pane at its final size. A pane that is
    /// too small, or a shell that does not start, leaves the layout as it
    /// was.
    fn split(
        &mut self,
        axis: Axis,
        config: &Config,
        cwd: Option<&Path>,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let area = self.content_size();
        let layout = self.grid_layout();
        let cell = CellPixels::new(layout.cell.width, layout.cell.height);
        let id = self.pane_ids.next();
        let split = tab::split_active(&mut self.tabs, axis, id, area, |rect| {
            let cells = TermSize::new(rect.cols, rect.rows)?;
            let win_size = WinSize {
                cells,
                cell: Some(cell),
            };
            spawn_pane(id, config, cwd, win_size, proxy)
        });
        match split {
            Some(Ok(())) => self.panes_changed(),
            Some(Err(SplitError::TooSmall)) => eprintln!("nxgterm: pane too small to split"),
            Some(Err(SplitError::Make(error))) => eprintln!("nxgterm: cannot split: {error}"),
            None => {}
        }
    }

    /// After the layout of the active tab changed (split, focus, resize,
    /// zoom, equalize): forgets what the pointer held, which belonged to the
    /// old layout, refits the panes and redraws.
    fn panes_changed(&mut self) {
        self.pointer.reset();
        self.set_divider_hover(None);
        self.sync_grid_size();
        self.window.request_redraw();
    }

    /// After the active tab or the number of tabs changed: forgets the
    /// held button (and the pointer on a bar that went away), refits the
    /// grid and redraws.
    fn tab_switched(&mut self) {
        // The panes on screen changed; the redraw below shows them.
        self.holds.clear();
        self.pointer.reset();
        self.set_divider_hover(None);
        if !self.bar_visible(self.tabs.len()) {
            self.bar_pointer = None;
        }
        self.sync_grid_size();
        self.window.request_redraw();
    }

    /// Whether a search is open. One whose pane lost the focus (or closed)
    /// ends here.
    fn searching(&mut self) -> bool {
        let focused = self.focused_id();
        self.search.take_if(|s| Some(s.pane) != focused);
        self.search.is_some()
    }

    /// The focused pane of the active tab.
    fn focused_id(&self) -> Option<PaneId> {
        self.tabs.active().map(|tab| tab.panes.focused().0)
    }

    /// Moves the scrollback viewport of the focused pane, redrawing when it
    /// changed.
    fn scroll_viewport(&mut self, scroll: ViewportScroll) {
        if let Some(id) = self.focused_id() {
            self.scroll_pane(id, scroll);
        }
    }

    /// [`Session::scroll_viewport`] for pane `id`.
    fn scroll_pane(&mut self, id: PaneId, scroll: ViewportScroll) {
        let Some(pane) = tab::pane_mut(&mut self.tabs, id) else {
            return;
        };
        let terminal = &mut pane.terminal;
        let before = terminal.display_offset();
        match scroll {
            ViewportScroll::Lines(lines) => terminal.scroll_display(lines),
            ViewportScroll::Top => terminal.scroll_display(i32::MAX),
            ViewportScroll::Bottom => terminal.scroll_display_to_bottom(),
        }
        if terminal.display_offset() != before {
            self.window.request_redraw();
        }
    }

    /// Where the grid sits in the window, below the title bar band and the
    /// tab bar if they show.
    fn grid_layout(&self) -> Layout {
        self.grid_layout_for(self.tabs.len())
    }

    /// Height in pixels of the integrated title bar band: 0 without one
    /// (native decorations, or macOS, where the tab bar is the title bar).
    fn band(&self) -> u32 {
        let cell = self.renderer.cell_size().1;
        if self.integrated && !MACOS {
            title_bar::band_height(self.title_bar.height, self.scale, cell)
        } else {
            0
        }
    }

    /// Whether the tab bar shows with `tabs` tabs open (see
    /// [`title_bar::tab_row`]).
    fn bar_visible(&self, tabs: usize) -> bool {
        title_bar::tab_row(self.band() > 0, self.integrated, self.tab_bar, tabs)
    }

    /// [`Session::grid_layout`] with `tabs` tabs open.
    fn grid_layout_for(&self, tabs: usize) -> Layout {
        let base = layout(self.renderer.as_ref(), self.padding);
        title_bar::grid_layout(base, self.band(), self.bar_visible(tabs))
    }

    /// Where the tab bar sits: below the title bar band, if any.
    fn bar_layout(&self) -> Layout {
        title_bar::grid_layout(
            layout(self.renderer.as_ref(), self.padding),
            self.band(),
            false,
        )
    }

    /// Follows the pointer at window pixel `x`, `y`: remembers it and
    /// whether it is over the tab bar.
    fn track_pointer(&mut self, x: f64, y: f64) {
        self.cursor = (x, y);
        self.bar_pointer = self.bar_column_at(x, y);
    }

    /// The cell of the content area under the pointer, clamped to it.
    fn grid_cell(&self) -> (u16, u16) {
        let (x, y) = self.cursor;
        mouse::cell_at(self.grid_layout(), self.content_size(), x, y)
    }

    /// What the active tab shows under the pointer.
    fn under(&self) -> Under {
        let (x, y) = self.cursor;
        let (layout, area) = (self.grid_layout(), self.content_size());
        self.tabs
            .active()
            .map_or(Under::Nothing, |tab| tab::under(tab, layout, area, x, y))
    }

    /// Where pane `id` of the active tab sits and how big it is.
    fn pane_frame(&self, id: PaneId) -> Option<(Layout, TermSize)> {
        let tab = self.tabs.active()?;
        tab::frame(tab, self.grid_layout(), self.content_size(), id)
    }

    /// The cell of pane `id` under the pointer, clamped to the pane.
    fn cell_in(&self, id: PaneId) -> Option<(u16, u16)> {
        let (layout, size) = self.pane_frame(id)?;
        let (x, y) = self.cursor;
        Some(mouse::cell_at(layout, size, x, y))
    }

    /// Where the open palette sits on the content area.
    fn palette_rect(&self) -> Option<command_palette::Rect> {
        Some(self.palette.as_ref()?.rect(self.content_size()))
    }

    /// The area the panes of a tab share: what the window leaves below the
    /// tab bar. The title bar and the palette are sized from it.
    fn content_size(&self) -> TermSize {
        let pixels = self.window.inner_size();
        self.grid_layout().grid_size(pixels.width, pixels.height)
    }

    /// What the tab bar holds besides the labels: with integrated
    /// decorations a new-tab button and, on macOS, where it is the title
    /// bar, an inset for the window buttons.
    fn chrome(&self) -> Chrome {
        if !self.integrated {
            return Chrome::NATIVE;
        }
        let inset = if MACOS {
            let cell = layout(self.renderer.as_ref(), self.padding).cell;
            title_bar::macos_inset(self.scale, self.padding, cell.width)
        } else {
            0
        };
        Chrome {
            inset,
            new_tab: true,
            buttons: None,
        }
    }

    /// The minimize, maximize and close buttons on the title bar band in
    /// window pixels, in the configured style; none without a band.
    fn window_buttons(&self) -> Option<[(Button, Rect); 3]> {
        let band = self.band();
        if band == 0 {
            return None;
        }
        let width = self.window.inner_size().width;
        let style = self.title_bar.button_style;
        Some(title_bar::buttons(style, width, band, self.scale))
    }

    /// The tab bar laid out `cols` columns wide.
    fn bar(&self, cols: u16) -> title_bar::Bar {
        let titles: Vec<&str> = self.tabs.iter().map(|tab| tab.focused().label()).collect();
        title_bar::layout(&titles, self.tabs.active_index(), cols, self.chrome())
    }

    /// What is on the title bar band or the tab bar at window pixel `x`,
    /// `y`, if they show there.
    fn bar_region_at(&self, x: f64, y: f64) -> Option<Region> {
        let band = self
            .window_buttons()
            .and_then(|buttons| title_bar::band_region(&buttons, self.band(), x, y));
        if band.is_some() {
            return band;
        }
        let col = self.bar_column_at(x, y)?;
        Some(self.bar(self.content_size().cols()).region_at(col))
    }

    /// The window edge a press at pixel `x`, `y` resizes: only for the
    /// integrated title bar outside macOS (which keeps its own frame), and
    /// not while maximized or fullscreen.
    fn resize_edge_at(&self, x: f64, y: f64) -> Option<ResizeDirection> {
        if !self.integrated || MACOS {
            return None;
        }
        let window = &self.window;
        if window.is_maximized() || window.fullscreen().is_some() {
            return None;
        }
        let size = window.inner_size();
        let border = title_bar::resize_border(self.scale);
        title_bar::resize_edge(x, y, f64::from(size.width), f64::from(size.height), border)
    }

    /// Follows the pointer at pixel `x`, `y` for the integrated title bar:
    /// a resize cursor over the window edges, a highlight on the button
    /// under it.
    fn hover(&mut self, x: f64, y: f64) {
        self.cursor = (x, y);
        let edge = self.resize_edge_at(x, y);
        if edge != self.resize_hover {
            self.resize_hover = edge;
            let icon = edge.map_or(CursorIcon::Default, CursorIcon::from);
            self.window.set_cursor(icon);
        }
        let button = match edge {
            Some(_) => None,
            None => self
                .bar_region_at(x, y)
                .filter(|region| matches!(region, Region::NewTab | Region::Button(_))),
        };
        if button != self.bar_hover {
            self.bar_hover = button;
            self.window.request_redraw();
        }
    }

    /// The pointer left the window: no edge or button is hovered.
    fn unhover(&mut self) {
        self.set_divider_hover(None);
        if self.resize_hover.take().is_some() {
            self.window.set_cursor(CursorIcon::Default);
        }
        if self.bar_hover.take().is_some() {
            self.window.request_redraw();
        }
    }

    /// A left press on the empty title bar: moves the window, or toggles
    /// maximized when it is the second press of a double click.
    fn drag_bar(&mut self, now: Instant) {
        if title_bar::double_click(self.bar_drag_press, now) {
            self.bar_drag_press = None;
            self.window.set_maximized(!self.window.is_maximized());
        } else {
            self.bar_drag_press = Some(now);
            // Fails only where unsupported; then nothing happens.
            let _ = self.window.drag_window();
        }
    }

    /// The tab bar column at window pixel `x`, `y`, if the bar shows there.
    fn bar_column_at(&self, x: f64, y: f64) -> Option<u16> {
        if !self.bar_visible(self.tabs.len()) {
            return None;
        }
        let cols = self.content_size().cols();
        tab_bar::column_at(self.bar_layout(), cols, x, y)
    }

    /// Activates the tab whose label is at bar column `col`.
    fn click_bar(&mut self, col: u16) {
        let bar = self.bar(self.content_size().cols());
        if let Region::Tab(index) = bar.region_at(col) {
            if index != self.tabs.active_index() && self.tabs.select(index) {
                self.tab_switched();
            }
        }
    }

    fn redraw(&mut self, config: &Config) -> Result<(), Box<dyn Error>> {
        self.sync_window_title();
        self.searching(); // Drops a search whose pane lost the focus.
        self.update_link(); // The text under the pointer may have changed.
        let band = self.band_shapes(config);
        let Some(tab) = self.tabs.active() else {
            return Ok(());
        };
        let content = self.content_size();
        let bar = self
            .bar_visible(self.tabs.len())
            .then(|| title_bar::render(&self.bar(content.cols()), self.bar_hover));
        let palette = self.palette.as_ref().map(|palette| {
            let rect = palette.rect(content);
            let theme = appearance::palette(&config.colors.resolve());
            let surface = command_palette::surface(theme.background, theme.foreground);
            (palette.render(rect, surface), rect)
        });
        let views: Vec<PaneView<'_>> = tab::placements(tab, content)
            .into_iter()
            .filter_map(|placed| {
                let pane = tab.panes.get(placed.id)?;
                Some(PaneView {
                    id: placed.id.raw(),
                    terminal: &pane.terminal,
                    col: placed.rect.col,
                    row: placed.rect.row,
                    focused: placed.focused,
                    dim: tab::dim_of(placed.focused, config.panes.inactive_dim),
                })
            })
            .collect();
        // Dividers first, so the window buttons stay on top.
        let theme = appearance::palette(&config.colors.resolve());
        let (width, color) = dividers::style(&config.panes, theme.foreground, theme.background);
        let mut shapes = dividers::shapes(
            &tab.panes.dividers((content.cols(), content.rows())),
            self.grid_layout(),
            width,
            color,
        );
        // The search bar goes at the top right of its pane, and a line
        // under every match in view.
        let searched = self
            .search
            .as_ref()
            .filter(|_| palette.is_none())
            .and_then(|search| {
                let placed = tab::placements(tab, content);
                let rect = placed.into_iter().find(|p| p.id == search.pane)?.rect;
                let terminal = &tab.panes.get(search.pane)?.terminal;
                let cols = Search::bar_cols(rect.cols);
                let surface = command_palette::surface(theme.background, theme.foreground);
                let covered = rect.cols - cols;
                let at = self.grid_layout().at(rect.col, rect.row);
                for span in terminal.search_viewport(search.query()) {
                    shapes.extend(underlines(
                        terminal,
                        &span,
                        at,
                        theme.ansi[3],
                        |col, row| row == 0 && col >= covered,
                    ));
                }
                Some((search.bar(cols, surface), rect.col + covered, rect.row))
            });
        // The link under the pointer, and where it goes: its text may say
        // something else.
        let link = self.link.as_ref().and_then(|(id, link)| {
            let placed = tab::placements(tab, content);
            let rect = placed.into_iter().find(|p| p.id == *id)?.rect;
            let terminal = &tab.panes.get(*id)?.terminal;
            let surface = command_palette::surface(theme.background, theme.foreground);
            let label = link_label(&link.address, rect.cols, surface);
            // At the bottom, or the top when the link is down there.
            let last = rect.rows.saturating_sub(1);
            let bottom = terminal.point_at(0, last).line;
            let at_top = link.span.lines().contains(&bottom);
            let label_row = if at_top { 0 } else { last };
            let at = self.grid_layout().at(rect.col, rect.row);
            let covered = |col, row| row == label_row && col < label.size().cols();
            let color = theme.foreground;
            shapes.extend(underlines(terminal, &link.span, at, color, covered));
            Some((label, rect.col, rect.row + label_row))
        });
        shapes.extend(band);
        // The IME's preedit and candidate window go at the focused cursor.
        let focused_cursor = tab::placements(tab, content)
            .into_iter()
            .find(|placed| placed.focused)
            .and_then(|placed| {
                let cursor = tab.panes.get(placed.id)?.terminal.cursor();
                Some((placed.rect.col + cursor.col, placed.rect.row + cursor.row))
            });
        let preedit = self
            .preedit
            .preedit(Some(tab.panes.focused().0))
            .zip(focused_cursor)
            .map(|(preedit, (col, row))| {
                let col = crate::ime::column(col, preedit.width(), content.cols());
                Overlay {
                    terminal: preedit.terminal(),
                    col,
                    row,
                }
            });
        let overlay = palette
            .as_ref()
            .map(|(terminal, rect)| Overlay {
                terminal,
                col: rect.col,
                row: rect.row,
            })
            .or(preedit)
            .or(link
                .as_ref()
                .or(searched.as_ref())
                .map(|(terminal, col, row)| Overlay {
                    terminal,
                    col: *col,
                    row: *row,
                }));
        if let Some((col, row)) = focused_cursor {
            let layout = self.grid_layout();
            let (x, y) = layout.origin(u32::from(col), u32::from(row));
            let area = (x, y, layout.cell.width, layout.cell.height);
            if self.ime_area != Some(area) {
                self.ime_area = Some(area);
                self.window.set_ime_cursor_area(
                    PhysicalPosition::new(x, y),
                    PhysicalSize::new(area.2, area.3),
                );
            }
        }
        let header = Header {
            top: self.band(),
            rows: bar.as_ref(),
        };
        match self.renderer.draw_layers(header, &views, overlay, &shapes) {
            Ok(()) => {
                self.frame_retries.reset();
                Ok(())
            }
            Err(RenderError::Transient(_)) => {
                // Retry a few times, then wait for the next event to redraw.
                if self.frame_retries.retry() {
                    self.window.request_redraw();
                }
                Ok(())
            }
            Err(error) if self.renderer.name() != "cpu" => {
                eprintln!(
                    "nxgterm: {} renderer failed: {error}; falling back to cpu",
                    self.renderer.name()
                );
                self.fall_back_to_cpu(config)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Gives the OS window (taskbar, window switcher) the label of the
    /// focused pane, when it changed, marked when running as Administrator.
    fn sync_window_title(&mut self) {
        let Some(tab) = self.tabs.active() else {
            return;
        };
        let label = tab.focused().label();
        if label != self.window_title {
            self.window_title = label.to_owned();
            self.window
                .set_title(&elevation::window_title(label, elevation::is_elevated()));
        }
    }

    /// The title bar band as shapes, drawn over everything: its
    /// background, the icon, the centered window title and the window
    /// buttons. None without a band.
    fn band_shapes(&mut self, config: &Config) -> Vec<Shape> {
        let Some(buttons) = self.window_buttons() else {
            return Vec::new();
        };
        let band = self.band();
        let width = self.window.inner_size().width;
        let theme = appearance::palette(&config.colors.resolve());
        let colors = appearance::title_bar_colors(&self.title_bar, &theme);
        let mut shapes = vec![Shape::Rect {
            x: 0,
            y: 0,
            width,
            height: band,
            color: colors.background,
        }];
        let icon = self
            .title_bar
            .show_icon
            .then(|| title_bar::icon_rect(band, self.scale));
        if let Some(rect) = icon {
            if self.icon_shapes.as_ref().is_none_or(|(at, _)| *at != rect) {
                self.icon_shapes = Some((rect, icon::shapes(rect.x, rect.y, rect.width)));
            }
            shapes.extend(self.icon_shapes.iter().flat_map(|(_, icon)| icon.clone()));
        }
        if self.title_bar.show_title {
            let title = self.tabs.active().map(|tab| {
                elevation::window_title(tab.focused().label(), elevation::is_elevated())
                    .into_owned()
            });
            let (left, right) = title_bar::title_room(icon, &buttons, self.scale);
            let cell = self.font.cell_size();
            let placed = title
                .and_then(|title| title_bar::place_title(&title, cell.width, width, left, right));
            if let Some((text, x)) = placed {
                if self
                    .title_mask
                    .as_ref()
                    .is_none_or(|(drawn, _)| *drawn != text)
                {
                    let mask = nxg_render::shape::text_mask(&mut self.font, &text);
                    self.title_mask = Some((text, Arc::new(mask)));
                }
                if let Some((_, mask)) = &self.title_mask {
                    shapes.push(Shape::Mask {
                        x: x as i32,
                        y: (band.saturating_sub(cell.height) / 2) as i32,
                        mask: Arc::clone(mask),
                        color: colors.foreground,
                    });
                }
            }
        }
        let hover = match self.bar_hover {
            Some(Region::Button(button)) => Some(button),
            _ => None,
        };
        let maximized = self.window.is_maximized();
        shapes.extend(match self.title_bar.button_style {
            ButtonStyle::Circles => title_bar::circle_shapes(
                &mut self.button_masks,
                &buttons,
                hover,
                maximized,
                self.scale,
                &colors,
            ),
            ButtonStyle::Windows => {
                let colors = ButtonColors {
                    glyph: colors.foreground,
                    hover: dim(colors.background, colors.foreground, WINDOWS_HOVER),
                };
                title_bar::button_shapes(
                    &mut self.button_masks,
                    &buttons,
                    hover,
                    maximized,
                    self.scale,
                    colors,
                )
            }
        });
        shapes
    }

    /// Replaces a failed renderer with the CPU one and redraws.
    fn fall_back_to_cpu(&mut self, config: &Config) -> Result<(), Box<dyn Error>> {
        // Release the failed renderer's surface before attaching a new one:
        // some platforms do not allow two presenters on one window.
        drop(std::mem::replace(&mut self.renderer, Box::new(Detached)));
        let style = self.style(config)?;
        self.padding = style.padding;
        self.set_font(style.font.clone());
        self.renderer = cpu_renderer(self.window.clone(), style, self.transparent)?;
        let pixels = self.window.inner_size();
        self.renderer.resize(pixels.width, pixels.height);
        eprintln!("nxgterm: renderer cpu");
        report_opacity(config, self.transparent, self.renderer.as_ref());
        self.sync_grid_size();
        self.window.request_redraw();
        Ok(())
    }

    /// Takes the font of a new style for the title, which is drawn again.
    fn set_font(&mut self, font: Font) {
        self.font = font;
        self.title_mask = None;
        self.icon_shapes = None;
    }

    /// The style for the current font size, scale and `config`.
    fn style(&self, config: &Config) -> Result<Style, FontError> {
        build_style(&self.faces, config, self.font_size, self.scale)
    }

    /// Rebuilds the renderer style (font size, scale, colors or padding
    /// changed) and refits the grid to the window.
    fn restyle(&mut self, config: &Config) {
        match self.style(config) {
            Ok(style) => {
                self.padding = style.padding;
                self.set_font(style.font.clone());
                self.renderer.set_style(style);
                self.sync_grid_size();
                self.window.request_redraw();
            }
            Err(error) => eprintln!("nxgterm: cannot apply font: {error}"),
        }
    }

    /// Resizes the terminals and ptys of every pane to the rect its tab
    /// gives it in what fits the window with the active renderer's cell
    /// size and the padding, and tells them the cell size in pixels
    /// (images and size reports depend on it).
    fn sync_grid_size(&mut self) {
        self.sync_grid_size_at(None);
    }

    /// [`Session::sync_grid_size`]; with `dragging` the ptys hear of the
    /// new sizes at most every 30 ms (see [`Pane::fit_at`]).
    fn sync_grid_size_at(&mut self, dragging: Option<Instant>) {
        let content = self.content_size();
        let layout = self.grid_layout();
        let cell = CellPixels::new(layout.cell.width, layout.cell.height);
        for tab in self.tabs.iter_mut() {
            for placed in tab::placements(tab, content) {
                let size = TermSize::new(placed.rect.cols, placed.rect.rows);
                if let (Ok(size), Some(pane)) = (size, tab.panes.get_mut(placed.id)) {
                    pane.fit_at(size, cell, dragging);
                }
            }
        }
    }
}

impl Pane {
    /// Resizes the terminal and the pty to `size` cells of `cell` pixels.
    /// With `dragging` the terminal still follows at once but the pty hears
    /// of it at most every 30 ms (see [`Pane::poll_resize`] and
    /// [`Pane::flush_resize`]).
    fn fit_at(&mut self, size: TermSize, cell: CellPixels, dragging: Option<Instant>) {
        if size == self.terminal.size() && cell == self.terminal.cell_pixels() {
            return;
        }
        if size != self.terminal.size() {
            self.terminal.resize(size);
        }
        self.terminal.set_cell_pixels(cell.width, cell.height);
        let win_size = WinSize {
            cells: size,
            cell: Some(cell),
        };
        let now = match dragging {
            Some(now) => self.resize.push(win_size, now),
            None => {
                self.resize.clear();
                Some(win_size)
            }
        };
        if let Some(win_size) = now {
            self.tell_pty(win_size);
        }
    }

    /// Sends the size that waited out its interval.
    fn poll_resize(&mut self, now: Instant) {
        if let Some(win_size) = self.resize.poll(now) {
            self.tell_pty(win_size);
        }
    }

    /// Sends the size that is still waiting (the drag ended).
    fn flush_resize(&mut self) {
        if let Some(win_size) = self.resize.flush() {
            self.tell_pty(win_size);
        }
    }

    fn tell_pty(&mut self, win_size: WinSize) {
        if let Err(error) = self.pty.resize(win_size) {
            eprintln!("nxgterm: pty resize failed: {error}");
        }
    }
}

/// Starts the configured shell (or the platform default) on a new pty of
/// `win_size` for pane `id`, in `cwd`, with threads that post its output
/// and exit.
fn spawn_pane(
    id: PaneId,
    config: &Config,
    cwd: Option<&Path>,
    win_size: WinSize,
    proxy: &EventLoopProxy<UserEvent>,
) -> Result<Pane, Box<dyn Error>> {
    let shell = config.shell.program.clone().map(|program| ShellCommand {
        program,
        args: config.shell.args.clone(),
    });
    let backends = nxg_pty::backends_from_env(env::var(nxg_pty::ENV_VAR).ok().as_deref());
    let pty = nxg_pty::spawn_shell_with(win_size, shell.as_ref(), cwd, backends).map_err(
        |error| -> Box<dyn Error> {
            match config.shell.spawn_hint() {
                Some(hint) => format!("{error}\n{hint}").into(),
                None => error.into(),
            }
        },
    )?;
    for attempt in &pty.skipped {
        eprintln!("nxgterm: skipped {}: {}", attempt.name, attempt.error);
    }
    eprintln!("nxgterm: pty {}", pty.name);
    // Windows: whether the bundled ConPTY (which passes images through) is used.
    if let Some(host) =
        nxg_pty::conpty_host().filter(|_| pty.name == nxg_pty::Backend::Native.name())
    {
        eprintln!("nxgterm: conpty {host}");
    }
    let mut pty = pty.backend;
    let failed = move |error: std::io::Error| {
        // Once per pane: the writer thread ends on the first failure.
        let message = format!("pane {}: writing input failed: {error}", id.raw());
        eprintln!("nxgterm: {message}");
        crash::note("input error", &message);
    };
    let input = Input::spawn(
        format!("pty-writer-{}", id.raw()),
        pty.control.writer()?,
        failed,
    )?;
    let (producer, inbox) = inbox::channel(inbox::CAP);
    spawn_reader(id, pty.reader, producer, proxy.clone());
    spawn_waiter(id, pty.child, proxy.clone());

    let mut terminal = Terminal::new(win_size.cells);
    if let Some(cell) = win_size.cell {
        terminal.set_cell_pixels(cell.width, cell.height);
    }
    terminal.set_scrollback_limit(config.scrollback.lines);
    terminal.set_image_files(config.images.file_transmission);
    let palette = appearance::palette(&config.colors.resolve());
    terminal.set_reported_colors(reported_colors(&palette));
    let shell_env = env::var("SHELL").ok();
    Ok(Pane {
        terminal,
        pty: pty.control,
        input,
        title: tab_bar::title(
            config.shell.program.as_deref(),
            shell_env.as_deref(),
            cfg!(windows),
        ),
        resize: Throttle::default(),
        inbox,
        recoveries: Recoveries::default(),
        stopped: false,
        input_dropped: false,
    })
}

/// Adds pane `id` to the `backlog` of panes with output left, once.
fn defer(backlog: &mut Vec<PaneId>, id: PaneId) {
    if !backlog.contains(&id) {
        backlog.push(id);
    }
}

/// How the event loop waits: it polls while a pane has output left
/// (`backlogged`), else sleeps until the earliest `due` time, if any.
fn control_flow(backlogged: bool, due: impl IntoIterator<Item = Option<Instant>>) -> ControlFlow {
    if backlogged {
        return ControlFlow::Poll;
    }
    match due.into_iter().flatten().min() {
        Some(due) => ControlFlow::WaitUntil(due),
        None => ControlFlow::Wait,
    }
}

/// How [`advance_guarded`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guarded {
    Fine,
    /// It panicked; the terminal was reset.
    Reset,
    /// It panicked once too often (see [`Recoveries`]); the terminal only
    /// shows that the pane was stopped.
    Stopped,
}

/// Runs `feed` on `terminal`. A panic in it (logged by the crash hook, with
/// a backtrace only for the first panic of the pane) leaves the terminal in
/// an unknown state, so it is replaced by a fresh one of the same size and
/// cell pixels with the `scrollback` limit, showing a notice; the other
/// panes and tabs live on. Panics are noted in `recoveries` at `now`; past
/// their limit the notice says the pane was stopped, and the caller stops
/// feeding it.
fn advance_guarded(
    terminal: &mut Terminal,
    scrollback: usize,
    recoveries: &mut Recoveries,
    now: Instant,
    feed: impl FnOnce(&mut Terminal),
) -> Guarded {
    let brief = recoveries.brief();
    let panicked = crash::with_brief_reports(brief, || {
        panic::catch_unwind(AssertUnwindSafe(|| feed(terminal))).is_err()
    });
    if !panicked {
        return Guarded::Fine;
    }
    let (outcome, notice) = match recoveries.record(now) {
        Recovery::Reset => (Guarded::Reset, crash::recovered_notice()),
        Recovery::Stop => (Guarded::Stopped, crash::stopped_notice()),
    };
    let cell = terminal.cell_pixels();
    let mut fresh = Terminal::new(terminal.size());
    fresh.set_cell_pixels(cell.width, cell.height);
    fresh.set_scrollback_limit(scrollback);
    fresh.set_reported_colors(terminal.reported_colors());
    fresh.set_image_files(terminal.image_files());
    fresh.advance(notice.as_bytes());
    *terminal = fresh;
    outcome
}

/// What OSC 10/11/12 report for `palette`: its default foreground,
/// background and cursor.
fn reported_colors(palette: &Palette) -> ReportedColors {
    let rgb = |color: u32| [(color >> 16) as u8, (color >> 8) as u8, color as u8];
    ReportedColors {
        foreground: rgb(palette.foreground),
        background: rgb(palette.background),
        cursor: rgb(palette.cursor),
    }
}

/// The `reported` directory (OSC 7) when it exists on this machine (a
/// Linux path reported from inside WSL does not on Windows), else
/// `fallback`.
fn pane_dir(reported: Option<&str>, fallback: Option<&Path>) -> Option<PathBuf> {
    reported
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(|| fallback.map(Path::to_path_buf))
}

/// Writes the clipboard `requests` of an application (OSC 52), skipping
/// PRIMARY where the system has none (`has_primary`); failures only warn.
fn set_clipboard(
    clipboard: &mut dyn Clipboard,
    requests: Vec<(ClipboardKind, String)>,
    has_primary: bool,
) {
    for (kind, text) in requests {
        if kind == ClipboardKind::Primary && !has_primary {
            continue;
        }
        if let Err(error) = clipboard.set_text(kind, text) {
            eprintln!("nxgterm: {error}");
        }
    }
}

/// Copies the selection of `terminal` to the selections the config names
/// (see [`copy_on_select_kinds`]); failures only warn.
fn copy_on_select(clipboard: &mut dyn Clipboard, config: &Config, terminal: &Terminal) {
    let target = config.selection.copy_on_select;
    let mut kinds = copy_on_select_kinds(target, HAS_PRIMARY).peekable();
    if kinds.peek().is_none() {
        return;
    }
    let Some(text) = terminal.selection_text() else {
        return;
    };
    for kind in kinds {
        if let Err(error) = clipboard.set_text(kind, text.clone()) {
            eprintln!("nxgterm: {error}");
        }
    }
}

/// The selections `target` copies to; PRIMARY only where the system has
/// one (`has_primary`).
fn copy_on_select_kinds(
    target: CopyOnSelect,
    has_primary: bool,
) -> impl Iterator<Item = ClipboardKind> {
    let primary = (has_primary && target.primary()).then_some(ClipboardKind::Primary);
    let clipboard = target.clipboard().then_some(ClipboardKind::Clipboard);
    primary.into_iter().chain(clipboard)
}

/// Height in pixels of the title bar band for a window with `integrated`
/// decorations drawn with `style` at `scale`: 0 on macOS and with native
/// decorations.
fn band_height(integrated: bool, title_bar: &TitleBarConfig, style: &Style, scale: f64) -> u32 {
    if integrated && !MACOS {
        title_bar::band_height(title_bar.height, scale, style.font.cell_size().height)
    } else {
        0
    }
}

/// The address of a link as a one-row terminal on the color `surface`, at
/// most `cols` wide. One that does not fit is cut at its end; when not even
/// the host (or mail recipient) fits, only its end shows, which says whose it
/// is.
fn link_label(address: &str, cols: u16, surface: (u8, u8, u8)) -> Terminal {
    let cols = cols.max(1);
    let room = usize::from(cols.saturating_sub(2));
    let count = address.chars().count();
    // The address is ASCII up to the end of the host.
    let host = nxg_core::terminal::destination(address).unwrap_or(address);
    let host_end = host.as_ptr() as usize - address.as_ptr() as usize + host.len();
    // `width_of` measures up to 256 cells.
    let fits = count <= 256 && usize::from(crate::ime::width_of(address)) <= room;
    let text = if fits {
        address.to_owned()
    } else if host_end < room {
        let mut text = String::new();
        let mut used = 1; // The ellipsis.
        for ch in address.chars() {
            used += usize::from(crate::ime::width_of(&ch.to_string()));
            if used > room {
                break;
            }
            text.push(ch);
        }
        text + "…"
    } else {
        let tail = host.chars().rev().take(room.saturating_sub(1));
        let tail: Vec<char> = tail.collect();
        std::iter::once('…').chain(tail.into_iter().rev()).collect()
    };
    let width = crate::ime::width_of(&text).saturating_add(2).min(cols);
    let mut label = Terminal::new(TermSize::new(width, 1).expect("at least one cell"));
    let (r, g, b) = surface;
    let blank = " ".repeat(usize::from(width));
    label.advance(format!("\x1b[?25l\x1b[?7l\x1b[48;2;{r};{g};{b}m{blank}\r {text}").as_bytes());
    label
}

/// Lines under the cells of `span` that show in the viewport of `terminal`,
/// drawn at `layout`; cells (`col`, `row`) that are `covered` are left out.
fn underlines(
    terminal: &Terminal,
    span: &Span,
    layout: Layout,
    color: u32,
    covered: impl Fn(u16, u16) -> bool,
) -> Vec<Shape> {
    let size = terminal.size();
    let (width, height) = (layout.cell.width, layout.cell.height);
    let thick = (height / 10).max(1);
    let mut shapes = Vec::new();
    for row in 0..size.rows() {
        let line = terminal.point_at(0, row).line;
        let cols = span.cols_on(line, size.cols()).unwrap_or(0..0);
        let cols = cols.start..cols.clone().find(|&c| covered(c, row)).unwrap_or(cols.end);
        if cols.is_empty() {
            continue;
        }
        let (x, y) = layout.origin(u32::from(cols.start), u32::from(row));
        shapes.push(Shape::Rect {
            x: x as i32,
            y: (y + height - thick) as i32,
            width: u32::from(cols.end - cols.start) * width,
            height: thick,
            color,
        });
    }
    shapes
}

/// The renderer's cells inset by `padding` pixels. Takes the subtrait\n/// object directly: upcasting to `&dyn Renderer` needs Rust 1.86.
fn layout(renderer: &dyn WindowRenderer, padding: u32) -> Layout {
    let (width, height) = renderer.cell_size();
    Layout {
        cell: CellSize { width, height },
        padding,
        left: 0,
        top: 0,
    }
}

/// Font files for the configured family and fallbacks, reporting the
/// ones that are not installed and the fallback faces in use.
fn load_faces(font: &FontConfig) -> Result<FontFaces, FontError> {
    let faces = FontFaces::system(&font.family, &font.fallback)?;
    let requested = faces.requested_family();
    let skipped: Vec<&str> = font
        .family
        .iter()
        .map(String::as_str)
        .take_while(|&family| Some(family) != requested)
        .collect();
    if !skipped.is_empty() {
        eprintln!(
            "nxgterm: font family `{}` not found; using `{}`",
            skipped.join("`, `"),
            faces.family()
        );
    }
    let found = faces.fallback_families();
    for family in &font.fallback {
        let used = faces.is_family(family) || found.iter().any(|f| f.eq_ignore_ascii_case(family));
        if !used {
            eprintln!("nxgterm: fallback font family `{family}` not found");
        }
    }
    if !found.is_empty() {
        eprintln!("nxgterm: fallback fonts {}", found.join(", "));
    }
    Ok(faces)
}

/// Font at `font_size` points, colors and padding from `config`, all at
/// the window `scale`.
fn build_style(
    faces: &FontFaces,
    config: &Config,
    font_size: f32,
    scale: f64,
) -> Result<Style, FontError> {
    Ok(Style {
        font: faces
            .font(appearance::font_px(font_size, scale))?
            .with_builtin_glyphs(config.font.builtin_box_drawing),
        palette: appearance::palette(&config.colors.resolve()),
        padding: appearance::padding_px(config.window.padding, scale),
        background_opacity: config.window.opacity,
    })
}

/// Says on stderr why the configured background opacity does not show,
/// if it does not (see [`appearance::opacity_notice`]).
fn report_opacity(config: &Config, transparent: bool, renderer: &dyn WindowRenderer) {
    let notice = appearance::opacity_notice(
        config.window.opacity,
        transparent,
        renderer.name(),
        renderer.translucent(),
    );
    if let Some(notice) = notice {
        eprintln!("nxgterm: {notice}");
    }
}

/// Picks the first renderer that starts, in the order given by
/// `NXGTERM_RENDERER` or the configured backend, and logs the choice.
/// `transparent` tells that the window was created transparent.
fn select_renderer(
    window: &Arc<Window>,
    style: &Style,
    backend: Backend,
    transparent: bool,
) -> Result<Box<dyn WindowRenderer>, Box<dyn Error>> {
    let order = choice::renderer_order(env::var(choice::ENV_VAR).ok().as_deref(), backend);
    let candidates = order
        .iter()
        .map(|&name| {
            let (window, style) = (window.clone(), style.clone());
            let init: Init<'_, Box<dyn WindowRenderer>, Box<dyn Error>> = match name {
                "gpu" => Box::new(move || gpu_renderer(window, style)),
                _ => Box::new(move || cpu_renderer(window, style, transparent)),
            };
            (name, init)
        })
        .collect();
    match fallback::first_available(candidates) {
        Ok(selected) => {
            for attempt in &selected.skipped {
                eprintln!("nxgterm: skipped {}: {}", attempt.name, attempt.error);
            }
            eprintln!("nxgterm: renderer {}", selected.name);
            Ok(selected.backend)
        }
        Err(attempts) => {
            let reasons: Vec<String> = attempts
                .iter()
                .map(|attempt| format!("{}: {}", attempt.name, attempt.error))
                .collect();
            Err(format!("no renderer available ({})", reasons.join("; ")).into())
        }
    }
}

fn gpu_renderer(
    window: Arc<Window>,
    style: Style,
) -> Result<Box<dyn WindowRenderer>, Box<dyn Error>> {
    let pixels = window.inner_size();
    // A driver or wgpu panic during setup must not take the terminal down.
    let renderer = panic::catch_unwind(AssertUnwindSafe(|| {
        GpuRenderer::new(window, pixels.width, pixels.height, style)
    }))
    .map_err(|_| "panicked during initialization")??;
    eprintln!("nxgterm: gpu adapter {}", renderer.adapter());
    Ok(Box::new(renderer))
}

fn cpu_renderer(
    window: Arc<Window>,
    style: Style,
    transparent: bool,
) -> Result<Box<dyn WindowRenderer>, Box<dyn Error>> {
    Ok(Box::new(CpuWindowRenderer::new(
        window,
        style,
        transparent,
    )?))
}

/// Placeholder that holds no surface, used only while swapping renderers.
struct Detached;

impl Renderer for Detached {
    fn name(&self) -> &'static str {
        "none"
    }

    fn cell_size(&self) -> (u32, u32) {
        (1, 1)
    }

    fn resize(&mut self, _width: u32, _height: u32) {}

    fn draw(&mut self, _terminal: &Terminal) -> Result<(), RenderError> {
        Err(RenderError::Fatal("no renderer attached".into()))
    }
}

impl WindowRenderer for Detached {
    fn set_style(&mut self, _style: Style) {}

    fn translucent(&self) -> bool {
        false
    }

    fn draw_layers(
        &mut self,
        _header: Header<'_>,
        _panes: &[PaneView<'_>],
        _overlay: Option<Overlay<'_>>,
        _shapes: &[Shape],
    ) -> Result<(), RenderError> {
        Err(RenderError::Fatal("no renderer attached".into()))
    }
}

/// Drains the output of pane `id` into its inbox on a background thread
/// until EOF or error, posting a wakeup only when the inbox had none
/// pending. It waits while the inbox is full and stops once the pane is
/// dropped.
fn spawn_reader(
    id: PaneId,
    mut reader: Box<dyn Read + Send>,
    inbox: Producer,
    proxy: EventLoopProxy<UserEvent>,
) {
    thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => match inbox.push(&buf[..n]) {
                    Push::Wake => {
                        if proxy.send_event(UserEvent::Output(id)).is_err() {
                            return; // Event loop is gone.
                        }
                    }
                    Push::Queued => {}
                    Push::Closed => return, // Pane is gone.
                },
            }
        }
        // The pane parses all of its pending output before it closes.
        let _ = proxy.send_event(UserEvent::Exited(id));
    });
}

/// Reports the exit of the child of pane `id`; needed where the reader
/// never sees EOF (ConPTY).
fn spawn_waiter(id: PaneId, mut child: Box<dyn ChildProcess>, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let _ = child.wait();
        let _ = proxy.send_event(UserEvent::Exited(id));
    });
}

/// The text pasted for dropped files: each path quoted and followed by a
/// space, so agents (Claude Code...) and shells receive it.
fn dropped_text<'a>(paths: impl IntoIterator<Item = &'a Path>) -> String {
    paths
        .into_iter()
        .map(|path| nxg_core::paste::dropped_path(&path.to_string_lossy(), cfg!(windows)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use nxg_core::ports::ClipboardError;

    use super::*;

    /// A pty that records the sizes it was resized to and the bytes written.
    struct FakePty {
        resizes: Arc<Mutex<Vec<WinSize>>>,
        written: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for FakePty {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl PtyControl for FakePty {
        fn resize(&mut self, size: WinSize) -> io::Result<()> {
            self.resizes.lock().unwrap().push(size);
            Ok(())
        }

        fn writer(&mut self) -> io::Result<Box<dyn Write + Send>> {
            Ok(Box::new(FakePty {
                resizes: self.resizes.clone(),
                written: self.written.clone(),
            }))
        }
    }

    type Resizes = Arc<Mutex<Vec<WinSize>>>;
    type Written = Arc<Mutex<Vec<u8>>>;

    fn size(cols: u16, rows: u16) -> TermSize {
        TermSize::new(cols, rows).unwrap()
    }

    fn pane(cols: u16, rows: u16) -> (Pane, Resizes, Written) {
        let resizes = Resizes::default();
        let written = Written::default();
        let mut pty = FakePty {
            resizes: resizes.clone(),
            written: written.clone(),
        };
        let input = Input::spawn("test".into(), pty.writer().unwrap(), drop).unwrap();
        let pane = Pane {
            terminal: Terminal::new(size(cols, rows)),
            pty: Box::new(pty),
            input,
            title: "sh".into(),
            resize: Throttle::default(),
            inbox: inbox::channel(inbox::CAP).1,
            recoveries: Recoveries::default(),
            stopped: false,
            input_dropped: false,
        };
        (pane, resizes, written)
    }

    #[test]
    fn a_link_label_always_shows_the_end_of_the_host() {
        let text = |address: &str, cols| {
            let label = link_label(address, cols, (1, 2, 3));
            assert!(label.size().cols() <= cols);
            screen_text(&label, 1)
        };
        let short = "https://x.org/abc";
        assert_eq!(text(short, 80), " https://x.org/abc ");
        assert_eq!(text(short, 19), " https://x.org/abc ");
        assert_eq!(text(short, 18), " https://x.org/a… ");
        assert_eq!(text(short, 12), " …x.org ");
        let long = format!(
            "https://accounts.google.com.{}.evil.example/x",
            "a".repeat(80)
        );
        assert!(text(&long, 80).ends_with("aaa.evil.example "));
        let path = format!("https://x.org/{}", "a".repeat(900));
        assert_eq!(text(&path, 300).trim_end().chars().last(), Some('…'));
        assert!(text(&path, 300).starts_with(" https://x.org/aaa"));
        let mail = format!("mailto:boss@evil.example?body={}good.com", "a".repeat(80));
        assert!(text(&mail, 80).starts_with(" mailto:boss@evil.example?body=aaa"));
        assert_eq!(text(&mail, 15), " …evil.example ");
        for cols in 1..30 {
            text(short, cols);
            text("mailto:a@b.c", cols);
        }
    }

    #[test]
    fn matches_are_underlined_where_they_show_and_not_covered() {
        let mut terminal = Terminal::new(size(4, 2));
        terminal.advance(b"zabcde"); // zabc|de
        let layout = Layout {
            cell: CellSize {
                width: 10,
                height: 20,
            },
            padding: 0,
            left: 0,
            top: 0,
        };
        let span = terminal.search("abcd")[0];
        let rects = |covered: fn(u16, u16) -> bool| -> Vec<_> {
            underlines(&terminal, &span, layout, 7, covered)
                .into_iter()
                .map(|shape| match shape {
                    Shape::Rect {
                        x,
                        y,
                        width,
                        height,
                        color: 7,
                    } => (x, y, width, height),
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(rects(|_, _| false), [(10, 18, 30, 2), (0, 38, 10, 2)]);
        let bar = |col, row| row == 0 && col >= 3;
        assert_eq!(rects(bar), [(10, 18, 20, 2), (0, 38, 10, 2)]);
        assert_eq!(rects(|_, row| row == 0), [(0, 38, 10, 2)]);
    }

    #[test]
    fn frame_retries_are_bounded_and_start_over_after_a_resize() {
        let mut retries = FrameRetries::default();
        for _ in 0..MAX_FRAME_RETRIES {
            assert!(retries.retry());
        }
        assert!(!retries.retry(), "a surface that keeps failing stops");
        retries.reset(); // The window was resized.
        assert!(retries.retry(), "the resize's frame is retried again");
    }

    #[test]
    fn dropped_paths_are_pasted_escaped_and_space_separated() {
        let paths = [Path::new("/home/me/My Files/a.txt"), Path::new("/tmp/b")];
        let expected = if cfg!(windows) {
            "\"/home/me/My Files/a.txt\" /tmp/b "
        } else {
            "/home/me/My\\ Files/a.txt /tmp/b "
        };
        assert_eq!(dropped_text(paths), expected);
        assert_eq!(dropped_text([]), "");
    }

    #[test]
    fn the_label_prefers_the_title_the_child_set() {
        let (mut pane, _, _) = pane(10, 2);
        assert_eq!(pane.label(), "sh", "the program name until one is set");
        pane.terminal.advance(b"\x1b]2;~: ngmux - ngmux\x07");
        assert_eq!(pane.label(), "~: ngmux - ngmux");
        pane.terminal.advance(b"\x1b]2;\x07");
        assert_eq!(pane.label(), "sh", "an empty title falls back");
    }

    #[test]
    fn copy_on_select_skips_primary_where_there_is_none() {
        use nxg_config::CopyOnSelect::{Both, Clipboard, Off, Primary};
        let kinds =
            |target, has_primary| copy_on_select_kinds(target, has_primary).collect::<Vec<_>>();
        assert_eq!(kinds(Off, true), []);
        assert_eq!(kinds(Primary, true), [ClipboardKind::Primary]);
        assert_eq!(
            kinds(Primary, false),
            [],
            "true stays a no-op without PRIMARY"
        );
        assert_eq!(kinds(Clipboard, false), [ClipboardKind::Clipboard]);
        assert_eq!(
            kinds(Both, true),
            [ClipboardKind::Primary, ClipboardKind::Clipboard]
        );
        assert_eq!(kinds(Both, false), [ClipboardKind::Clipboard]);
    }

    /// Records writes; reads always fail.
    #[derive(Default)]
    struct RecordingClipboard(Vec<(ClipboardKind, String)>);

    impl Clipboard for RecordingClipboard {
        fn get_text(&mut self, _: ClipboardKind) -> Result<String, ClipboardError> {
            Err(ClipboardError("write only".into()))
        }

        fn set_text(&mut self, kind: ClipboardKind, text: String) -> Result<(), ClipboardError> {
            self.0.push((kind, text));
            Ok(())
        }
    }

    #[test]
    fn osc52_output_sets_the_clipboard_and_skips_missing_primary() {
        let (mut pane, _, _) = pane(80, 24);
        pane.terminal.advance(b"\x1b]52;pc;aGk=\x07");
        let requests = pane.terminal.take_clipboard_requests();
        let mut clipboard = RecordingClipboard::default();
        set_clipboard(&mut clipboard, requests.clone(), true);
        assert_eq!(
            clipboard.0,
            [
                (ClipboardKind::Clipboard, "hi".to_string()),
                (ClipboardKind::Primary, "hi".to_string()),
            ]
        );
        let mut clipboard = RecordingClipboard::default();
        set_clipboard(&mut clipboard, requests, false);
        assert_eq!(clipboard.0, [(ClipboardKind::Clipboard, "hi".to_string())]);
    }

    #[test]
    fn a_parser_panic_resets_only_the_terminal_and_says_so() {
        let mut terminal = Terminal::new(size(60, 3));
        terminal.set_cell_pixels(9, 18);
        let colors = reported_colors(&Palette::default());
        terminal.set_reported_colors(colors);
        terminal.set_image_files(false);
        terminal.advance(b"old\x1b[?1049h\x1b[?2026h");
        let mut recoveries = Recoveries::default();
        let now = Instant::now();
        let outcome = advance_guarded(&mut terminal, 5, &mut recoveries, now, |terminal| {
            terminal.advance(b"\x1b[1mhalf");
            panic!("parser bug");
        });
        assert_eq!(outcome, Guarded::Reset);
        assert_eq!(terminal.size(), size(60, 3));
        assert_eq!(terminal.cell_pixels(), CellPixels::new(9, 18));
        assert_eq!(
            terminal.reported_colors(),
            colors,
            "the window's colors stay"
        );
        assert!(!terminal.image_files(), "the user's setting stays");
        assert!(!terminal.synchronized(), "a fresh terminal holds no frame");
        let screen = screen_text(&terminal, 3);
        assert!(
            screen.contains("recovered from an internal error"),
            "{screen:?}"
        );
        assert!(!screen.contains("old") && !screen.contains("half"));
        let outcome = advance_guarded(&mut terminal, 5, &mut recoveries, now, |terminal| {
            terminal.advance(&b"line\r\n".repeat(20));
        });
        assert_eq!(outcome, Guarded::Fine);
        assert_eq!(terminal.scrollback_len(), 5, "keeps the scrollback limit");
    }

    #[test]
    fn a_pane_that_keeps_panicking_is_stopped() {
        let mut terminal = Terminal::new(size(60, 3));
        let mut recoveries = Recoveries::default();
        let now = Instant::now();
        let mut panic_once = || {
            advance_guarded(&mut terminal, 5, &mut recoveries, now, |_| {
                panic!("parser bug");
            })
        };
        assert_eq!(panic_once(), Guarded::Reset);
        assert_eq!(panic_once(), Guarded::Reset);
        assert_eq!(panic_once(), Guarded::Stopped);
        let screen = screen_text(&terminal, 3);
        assert!(screen.contains("stopped"), "{screen:?}");
    }

    #[test]
    fn a_stopped_pane_drops_input() {
        let (mut pane, _, written) = pane(20, 2);
        pane.stopped = true;
        pane.send(b"rm -rf\r");
        flush_input(&mut pane);
        assert!(written.lock().unwrap().is_empty(), "no blind input");
    }

    /// A pane whose inbox is fed by the returned producer.
    fn fed_pane(cols: u16, rows: u16) -> (Pane, Producer) {
        let (mut pane, _, _) = pane(cols, rows);
        let (producer, inbox) = inbox::channel(inbox::CAP);
        pane.inbox = inbox;
        (pane, producer)
    }

    #[test]
    fn the_exit_drain_parses_all_pending_output() {
        let (mut pane, producer) = fed_pane(20, 2);
        producer.push(&vec![b'x'; 3 * inbox::BUDGET]);
        producer.push(b"\r\nEND");
        let parsed = pane.parse(5, EXIT_BUDGET, Instant::now());
        assert_eq!(
            parsed,
            Parsed {
                advanced: true,
                more: false
            }
        );
        assert!(screen_text(&pane.terminal, 2).contains("END"), "the tail");
    }

    #[test]
    fn a_budget_leaves_the_rest_of_a_flood_pending() {
        let (mut pane, producer) = fed_pane(20, 2);
        producer.push(&vec![b'x'; 3 * inbox::BUDGET]);
        let parsed = pane.parse(5, inbox::BUDGET, Instant::now());
        assert_eq!(
            parsed,
            Parsed {
                advanced: true,
                more: true
            }
        );
    }

    #[test]
    fn a_stopped_pane_drains_its_output_unparsed() {
        let (mut pane, producer) = fed_pane(20, 2);
        pane.stopped = true;
        producer.push(b"hello");
        let parsed = pane.parse(5, inbox::BUDGET, Instant::now());
        assert_eq!(
            parsed,
            Parsed {
                advanced: false,
                more: false
            }
        );
        assert!(!screen_text(&pane.terminal, 2).contains("hello"));
        assert_eq!(pane.inbox.drain(usize::MAX), (&[][..], false), "drained");
    }

    fn screen_text(terminal: &Terminal, rows: u16) -> String {
        (0..rows)
            .flat_map(|row| terminal.row(row).iter().map(|cell| cell.ch))
            .collect()
    }

    /// What [`Session::output`] does with a parsed chunk, for one pane.
    fn held(holds: &mut Holds<PaneId>, id: PaneId, terminal: &mut Terminal, now: Instant) -> bool {
        let ended = terminal.take_frame_ended();
        !holds.output(id, terminal.synchronized(), ended, now)
    }

    #[test]
    fn a_chunk_that_ends_a_frame_and_begins_the_next_still_draws() {
        let mut ids = PaneIds::default();
        let (a, b) = (ids.next(), ids.next());
        let mut holds = Holds::default();
        let (mut ta, mut tb) = (Terminal::new(size(20, 2)), Terminal::new(size(20, 2)));
        let now = Instant::now();
        ta.advance(b"\x1b[?2026hhalf");
        assert!(held(&mut holds, a, &mut ta, now));
        tb.advance(b"plain");
        assert!(!held(&mut holds, b, &mut tb, now), "pane b draws");
        assert_eq!(
            holds.deadline(),
            Some(now + crate::sync::TIMEOUT),
            "a still held"
        );
        ta.advance(b"\x1b[?2026l\x1b[?2026hnext");
        assert!(!held(&mut holds, a, &mut ta, now), "the ended frame draws");
        ta.advance(b"more");
        assert!(held(&mut holds, a, &mut ta, now), "the next one holds");
        assert_eq!(holds.expired(now + crate::sync::TIMEOUT), [a]);
        ta.end_synchronized();
        ta.advance(b"after");
        assert!(!held(&mut holds, a, &mut ta, now), "no longer held");
    }

    #[test]
    fn a_backlog_polls_and_otherwise_the_loop_sleeps_until_due() {
        let soon = Instant::now();
        let later = soon + std::time::Duration::from_secs(1);
        assert_eq!(control_flow(false, [None, None]), ControlFlow::Wait);
        assert_eq!(
            control_flow(false, [Some(later), Some(soon)]),
            ControlFlow::WaitUntil(soon)
        );
        assert_eq!(control_flow(true, [Some(soon), None]), ControlFlow::Poll);
    }

    #[test]
    fn a_backlog_lists_each_pane_once() {
        let mut ids = PaneIds::default();
        let (a, b) = (ids.next(), ids.next());
        let mut backlog = Vec::new();
        defer(&mut backlog, a);
        defer(&mut backlog, b);
        defer(&mut backlog, a);
        assert_eq!(backlog, [a, b]);
    }

    #[test]
    fn fit_resizes_the_terminal_and_the_pty() {
        let (mut pane, resizes, _) = pane(80, 24);
        let cell = CellPixels::new(9, 18);
        pane.fit_at(size(100, 30), cell, None);
        assert_eq!(pane.terminal.size(), size(100, 30));
        assert_eq!(pane.terminal.cell_pixels(), cell);
        let expected = WinSize {
            cells: size(100, 30),
            cell: Some(cell),
        };
        assert_eq!(*resizes.lock().unwrap(), vec![expected]);
    }

    #[test]
    fn fit_to_the_same_size_and_cell_is_a_no_op() {
        let (mut pane, resizes, _) = pane(80, 24);
        let cell = CellPixels::new(9, 18);
        pane.fit_at(size(100, 30), cell, None);
        pane.fit_at(size(100, 30), cell, None);
        assert_eq!(resizes.lock().unwrap().len(), 1);
    }

    #[test]
    fn fit_tells_the_pty_when_only_the_cell_size_changed() {
        let (mut pane, resizes, _) = pane(80, 24);
        pane.fit_at(size(80, 24), CellPixels::new(7, 14), None);
        pane.fit_at(size(80, 24), CellPixels::new(9, 18), None);
        let resizes = resizes.lock().unwrap();
        assert_eq!(resizes.len(), 2);
        assert_eq!(resizes[1].cells, size(80, 24));
        assert_eq!(resizes[1].cell, Some(CellPixels::new(9, 18)));
    }

    #[test]
    fn a_drag_resizes_the_terminal_at_once_and_the_pty_every_30_ms() {
        let (mut pane, resizes, _) = pane(80, 24);
        let cell = CellPixels::new(9, 18);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        pane.fit_at(size(81, 24), cell, Some(t0));
        pane.fit_at(size(82, 24), cell, Some(at(5)));
        pane.fit_at(size(83, 24), cell, Some(at(10)));
        assert_eq!(pane.terminal.size(), size(83, 24), "the grid follows");
        assert_eq!(resizes.lock().unwrap().len(), 1, "the shell hears once");
        pane.poll_resize(at(20));
        assert_eq!(resizes.lock().unwrap().len(), 1, "too early");
        pane.poll_resize(at(30));
        let sent = resizes.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].cells, size(83, 24), "only the last size");
    }

    #[test]
    fn flush_delivers_the_last_size_on_release_and_a_direct_fit_supersedes() {
        let (mut pane, resizes, _) = pane(80, 24);
        let cell = CellPixels::new(9, 18);
        let t0 = Instant::now();
        pane.fit_at(size(81, 24), cell, Some(t0));
        pane.fit_at(size(82, 24), cell, Some(t0));
        pane.flush_resize();
        assert_eq!(resizes.lock().unwrap().last().unwrap().cells, size(82, 24));
        pane.fit_at(size(83, 24), cell, Some(t0));
        pane.fit_at(size(90, 24), cell, None);
        pane.flush_resize();
        let sent = resizes.lock().unwrap().clone();
        assert_eq!(sent.last().unwrap().cells, size(90, 24));
        assert_eq!(sent.len(), 3, "the superseded size is never sent");
    }

    /// Waits until everything `pane` queued for its child was written.
    fn flush_input(pane: &mut Pane) {
        let sink = Input::spawn("sink".into(), Box::new(io::sink()), drop).unwrap();
        std::mem::replace(&mut pane.input, sink).close();
    }

    #[test]
    fn focus_changes_are_sent_only_to_apps_that_asked() {
        let (mut quiet, _, written) = pane(80, 24);
        quiet.focus_changed(true);
        quiet.focus_changed(false);
        flush_input(&mut quiet);
        assert!(written.lock().unwrap().is_empty(), "mode 1004 is off");
        let (mut pane, _, written) = pane(80, 24);
        pane.terminal.advance(b"\x1b[?1004h");
        pane.focus_changed(false);
        pane.focus_changed(true);
        flush_input(&mut pane);
        assert_eq!(*written.lock().unwrap(), b"\x1b[O\x1b[I");
    }

    #[test]
    fn reported_colors_come_from_the_palette() {
        let palette = Palette {
            foreground: 0x00cd_d6f4,
            background: 0x001e_1e2e,
            cursor: 0x00f5_e0dc,
            ..Palette::default()
        };
        assert_eq!(
            reported_colors(&palette),
            ReportedColors {
                foreground: [0xcd, 0xd6, 0xf4],
                background: [0x1e, 0x1e, 0x2e],
                cursor: [0xf5, 0xe0, 0xdc],
            }
        );
    }

    #[test]
    fn new_panes_start_where_the_shell_said_it_is_when_that_exists_here() {
        let here = env::temp_dir();
        let fallback = Path::new("/fallback");
        let reported = here.to_str().unwrap();
        assert_eq!(pane_dir(Some(reported), Some(fallback)), Some(here.clone()));
        assert_eq!(
            pane_dir(Some("/no/such/dir/nxgterm"), Some(fallback)),
            Some(fallback.to_path_buf()),
            "e.g. a Linux path from inside WSL"
        );
        assert_eq!(pane_dir(None, Some(fallback)), Some(fallback.to_path_buf()));
        assert_eq!(pane_dir(None, None), None);
    }

    #[test]
    fn send_writes_to_the_pty() {
        let (mut pane, _, written) = pane(80, 24);
        pane.send(b"ls\r");
        flush_input(&mut pane);
        assert_eq!(*written.lock().unwrap(), b"ls\r");
    }

    #[test]
    fn input_that_does_not_fit_shows_one_notice() {
        let (mut pane, _, written) = pane(80, 24);
        let (_open, gate) = std::sync::mpsc::channel::<()>();
        let blocked = Box::new(Blocked(gate));
        let full = Input::spawn_bounded("full".into(), blocked, 4, drop).unwrap();
        let input = std::mem::replace(&mut pane.input, full);
        assert!(!pane.send(b"1234"), "fits");
        assert!(pane.send(b"paste"), "dropped: the notice is drawn");
        assert!(!pane.send(b"x"), "only one notice while it stays full");
        let text: String = pane.terminal.row(1).iter().map(|cell| cell.ch).collect();
        assert!(text.contains("1 KiB of input dropped"), "{text:?}");
        pane.input = input;
        assert!(!pane.send(b"ls\r"), "keys go through again");
        assert!(!pane.input_dropped);
        flush_input(&mut pane);
        assert_eq!(*written.lock().unwrap(), b"ls\r");
    }

    /// A child that never reads: every write waits on a channel.
    struct Blocked(std::sync::mpsc::Receiver<()>);

    impl io::Write for Blocked {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.recv().map_err(|_| io::ErrorKind::BrokenPipe)?;
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn terminal_replies_are_written_after_earlier_input() {
        let (mut pane, _, written) = pane(80, 24);
        pane.send(b"typed");
        pane.terminal.advance(b"\x1b[6n");
        let replies = pane.terminal.take_responses();
        pane.send(&replies);
        flush_input(&mut pane);
        assert_eq!(*written.lock().unwrap(), b"typed\x1b[1;1R");
    }
}
