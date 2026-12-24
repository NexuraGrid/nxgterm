//! Configuration: the TOML file, its imports, its defaults, the built-in
//! themes and theme files, and the key bindings.
//!
//! Pure: no window, GPU or OS APIs. Every key is optional; a missing file
//! or section means the defaults, and unknown keys are errors so typos do
//! not go unnoticed. See [`DEFAULT_CONFIG_TOML`] for the documented format.

pub mod color;
pub mod keybindings;
pub mod load;
pub mod path;
pub mod theme;
pub mod working_dir;

use std::fmt;
use std::io;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};

pub use color::Rgb;
pub use keybindings::{Bindings, KeybindingsConfig};
pub use load::Loaded;
pub use path::{Platform, config_path, has_env_override};
pub use theme::{Colors, THEMES, Theme, ThemeName};
pub use working_dir::WorkingDirectory;

/// Smallest and largest font size accepted, in points at scale 1.0.
pub const MIN_FONT_SIZE: f32 = 6.0;
pub const MAX_FONT_SIZE: f32 = 72.0;
/// Font size used when none is configured.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;

/// A documented sample config that parses to [`Config::default`]; printed
/// by `nxgterm --print-config`.
pub const DEFAULT_CONFIG_TOML: &str = r##"# nxgterm configuration.
#
# Location: $XDG_CONFIG_HOME/nxgterm/nxgterm.toml or ~/.config/nxgterm/nxgterm.toml
# (Linux and macOS), %APPDATA%\nxgterm\nxgterm.toml (Windows). Override it with
# NXGTERM_CONFIG=<path> or `nxgterm --config <path>`.
#
# Every key is optional; the values below are the defaults. Unknown keys are
# reported as errors. Changes are applied live when the file is saved, except
# [shell], [renderer], the window size, the window decorations and lowering
# the opacity from 1.0, which apply on the next start.

# Other config files merged first, in order; this file's own values win over
# theirs. Paths are relative to this file's directory; "~" is the home
# directory. Imported files can import others. A missing file is an error.
# import = ["fonts.toml", "~/dotfiles/nxgterm-colors.toml"]

[font]
# Font family, or a list of families tried in order: the first installed one
# is used. When unset or none is installed, the system monospace font is used.
# family = "JetBrains Mono"
# family = ["JetBrainsMono Nerd Font", "Fira Code"]
# Families searched, in order, for characters the font above lacks, such as
# the Nerd Font icons printed by eza or yazi. After this list, installed
# "Symbols Nerd Font Mono", "Symbols Nerd Font", any other Nerd Font,
# "Noto Sans Symbols 2", "Noto Sans Symbols", "DejaVu Sans",
# "Segoe UI Symbol", "Apple Symbols" and "Segoe UI Emoji" are tried.
# Emoji are drawn in color with the first installed of the families here
# with "emoji" in their name, "Noto Color Emoji", "Segoe UI Emoji",
# "Apple Color Emoji", "Twemoji" and "Twitter Color Emoji".
# fallback = ["Symbols Nerd Font Mono"]
# Size in points at 100% display scale (clamped to 6-72).
size = 14.0
# Draw box drawing, block element, sextant and powerline characters
# built in, so they fill the cell exactly and join up across cells,
# instead of taking them from the fonts above.
builtin_box_drawing = true

[window]
# Space around the grid, in pixels at 100% display scale.
padding = 8
# Initial size in character cells.
columns = 100
rows = 30
# Tab bar above the grid: auto (only with two or more tabs), always or never.
tab_bar = "auto"
# Window decorations: "integrated" (nxgterm draws the title bar: drag it to
# move the window and double-click it to maximize; on Windows and Linux it
# shows the icon, the window title and minimize, maximize and close buttons,
# with the tab bar below it, and the window edges resize it; on macOS the tab
# bar is the title bar, with the native window buttons on its left) or
# "native" (the system title bar, with the tab bar below it).
decorations = "integrated"
# Opacity of the default background, from 0.0 (invisible) to 1.0 (opaque).
# Text, the cursor, colored backgrounds, the selection, the tab bar and
# images stay opaque. Below 1.0 the window is created transparent; it needs
# the GPU renderer and a surface that supports it (macOS, Wayland, X11 with a
# compositor; not Windows yet), otherwise the background stays opaque.
opacity = 1.0
# Ask the system to blur what is behind a translucent background (macOS,
# KDE Plasma on Wayland, Windows 11 Acrylic).
blur = false

[window.title_bar]
# The title bar drawn with decorations = "integrated" on Windows and Linux
# (macOS keeps its native window buttons). Changes apply live.
# Window buttons: "circles" (small colored circles that show their symbol
# under the pointer) or "windows" (flat, full-height Windows-style buttons).
button_style = "circles"
# Height in pixels at 100% display scale; never shorter than the font.
height = 34
# Show the window title (the focused pane's title), centered.
show_title = true
# Show the application icon on the left.
show_icon = true
# Colors as "#rrggbb" (or "#rgb"). Unset, they follow the theme: the
# background a little lighter (or darker) than the terminal's, the theme
# foreground, and ANSI yellow, green and red for the buttons.
# background = "#24273a"
# foreground = "#cdd6f4"
# minimize = "#f9e2af"
# maximize = "#a6e3a1"
# close = "#f38ba8"

[colors]
# Built-in theme: catppuccin-mocha, nxg-dark, nxg-light, tokyo-night,
# gruvbox-dark, dracula, nord, one-dark. Or a theme file: theme = "my-theme"
# reads themes/my-theme.toml next to this file (it wins over a built-in theme
# of the same name). A theme file holds the overrides below, at its top level
# or under [colors]; the colors it leaves out come from catppuccin-mocha.
theme = "catppuccin-mocha"
# Optional overrides on top of the theme, as "#rrggbb" (or "#rgb"):
# foreground = "#c0caf5"
# background = "#1a1b26"
# cursor = "#c0caf5"
# The 16 ANSI colors: black, red, green, yellow, blue, magenta, cyan, white,
# then their bright variants.
# ansi = [
#   "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
#   "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
# ]
# Selected text. Unset, selected cells are drawn with their colors swapped.
# selection_foreground = "#c0caf5"
# selection_background = "#33467c"

[shell]
# Program to run instead of the platform default ($SHELL on Unix; PowerShell 7,
# then Windows PowerShell, then cmd.exe on Windows), and its arguments. args
# apply only with program, since the default shell may not accept them.
# program = "pwsh.exe"
# args = ["-NoLogo"]
# Where shells start: "auto" (the directory nxgterm was started from, or the
# home directory when started from a launcher or shortcut, that is from "/",
# the nxgterm install directory or the Windows directory), "inherit" (always
# the directory nxgterm was started from), "home", or a directory: absolute or
# starting with "~". `nxgterm --working-directory <VALUE>` overrides it.
working_directory = "auto"

[renderer]
# auto (GPU, falling back to CPU), gpu or cpu. NXGTERM_RENDERER overrides it.
backend = "auto"

[scrollback]
# Lines kept after they scroll off the top of the screen; 0 disables it.
lines = 10000

[images]
# Let programs show images by naming a file (kitty graphics t=f and t=t)
# instead of sending the pixels. Anything printed in the terminal can then
# make nxgterm open a file; the most it learns is whether a path is a PNG.
# Turn it off if you show untrusted output; images sent directly keep working.
file_transmission = true

[selection]
# Select with the left button: drag for characters, double-click for a word,
# triple-click for a line, Alt+drag for a block. While a program uses the
# mouse, hold Shift to select. Middle-click pastes the PRIMARY selection
# (Linux).
# Where selected text is copied as soon as it is made (or select_all runs):
# "primary" (or true) for the PRIMARY selection (Linux X11 and Wayland;
# nothing on other systems), "clipboard" for the clipboard, "both", or
# "off" (or false).
copy_on_select = "primary"

[panes]
# Split panes (see the split_* and focus_pane_* actions below). Color of the
# lines between panes, as "#rrggbb" (or "#rgb"). Unset, the foreground faded
# into the background.
# divider_color = "#414868"
# Thickness of those lines in pixels (at most one cell).
divider_width = 1
# How far panes without focus fade toward the background, from 0.0 (not at
# all) to 1.0 (hidden). Images are not dimmed.
inactive_dim = 0.25

[keybindings]
# Shortcuts handled by the terminal instead of being sent to the shell, as
# "chord" = "action". Entries are added to the defaults below; map a default
# chord to "none" to free it for the shell.
#
# A chord is modifiers and one key joined with "+", in any order and case.
# Modifiers: ctrl, alt, shift, super (cmd on macOS). Keys: a character,
# f1-f24, tab, enter, escape, space, backspace, delete, insert, home, end,
# pageup, pagedown, up, down, left, right, plus, minus, equal.
#
# Actions: zoom_in, zoom_out, reset_zoom, scroll_page_up, scroll_page_down,
# scroll_to_top, scroll_to_bottom, search, new_tab, close_tab, next_tab, previous_tab,
# goto_tab_1 to goto_tab_9, split_right, split_down, focus_pane_left,
# focus_pane_right, focus_pane_up, focus_pane_down, resize_pane_left,
# resize_pane_right, resize_pane_up, resize_pane_down, close_pane, zoom_pane,
# equalize_panes (unbound by default), command_palette, copy, paste,
# select_all, copy_scrollback (unbound by default: the whole history and
# screen to the clipboard, keeping the selection), reload_config (unbound by
# default), none. Scrolling keys reach the application on the alternate
# screen (full-screen programs). Copy does nothing without a selection;
# ctrl+c stays an interrupt for the shell.
#
# The defaults (on macOS the zoom chords use cmd instead of ctrl, copy and
# paste are cmd+c and cmd+v, and the pane focus and resize chords use cmd
# instead of ctrl, because ctrl+arrows belong to Mission Control; select_all
# is cmd+a and search is cmd+f). On Linux
# desktops (KDE, GNOME) ctrl+alt+arrows may switch workspaces: rebind the
# focus_pane_* chords or free them with "none":
# "ctrl+equal" = "zoom_in"
# "ctrl+plus" = "zoom_in"
# "ctrl+minus" = "zoom_out"
# "ctrl+0" = "reset_zoom"
# "shift+pageup" = "scroll_page_up"
# "shift+pagedown" = "scroll_page_down"
# "shift+home" = "scroll_to_top"
# "shift+end" = "scroll_to_bottom"
# "ctrl+shift+t" = "new_tab"
# "ctrl+shift+w" = "close_tab"
# "ctrl+tab" = "next_tab"
# "ctrl+shift+tab" = "previous_tab"
# "alt+1" = "goto_tab_1"
# "alt+2" = "goto_tab_2"
# "alt+3" = "goto_tab_3"
# "alt+4" = "goto_tab_4"
# "alt+5" = "goto_tab_5"
# "alt+6" = "goto_tab_6"
# "alt+7" = "goto_tab_7"
# "alt+8" = "goto_tab_8"
# "alt+9" = "goto_tab_9"
# "ctrl+shift+o" = "split_right"
# "ctrl+shift+e" = "split_down"
# "ctrl+alt+left" = "focus_pane_left"
# "ctrl+alt+right" = "focus_pane_right"
# "ctrl+alt+up" = "focus_pane_up"
# "ctrl+alt+down" = "focus_pane_down"
# "ctrl+alt+shift+left" = "resize_pane_left"
# "ctrl+alt+shift+right" = "resize_pane_right"
# "ctrl+alt+shift+up" = "resize_pane_up"
# "ctrl+alt+shift+down" = "resize_pane_down"
# "ctrl+shift+x" = "close_pane"
# "ctrl+shift+enter" = "zoom_pane"
# "ctrl+shift+p" = "command_palette"
# "ctrl+shift+c" = "copy"
# "ctrl+shift+v" = "paste"
# "shift+insert" = "paste"
# "ctrl+shift+a" = "select_all"
# "ctrl+shift+f" = "search"
#
# Examples:
# "ctrl+shift+r" = "reload_config"
# "ctrl+tab" = "none"
"##;

/// The whole configuration file.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Files merged under this one, as written; [`Config::load`] applies
    /// them and leaves this empty.
    pub import: Vec<String>,
    pub font: FontConfig,
    pub window: WindowConfig,
    pub colors: ColorsConfig,
    pub shell: ShellConfig,
    pub renderer: RendererConfig,
    pub scrollback: ScrollbackConfig,
    pub images: ImagesConfig,
    pub selection: SelectionConfig,
    pub panes: PanesConfig,
    pub keybindings: KeybindingsConfig,
}

/// `[font]`
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontConfig {
    /// Preferred families, in order: the first installed one is used.
    /// Empty (or none installed) means the system monospace font. A
    /// single name or a list; blank names are dropped.
    #[serde(deserialize_with = "one_or_more_names")]
    pub family: Vec<String>,
    /// Families searched, in order, for glyphs the primary font lacks
    /// (e.g. Nerd Font icons); blank names are dropped.
    #[serde(deserialize_with = "names")]
    pub fallback: Vec<String>,
    /// Points at scale 1.0, already clamped with [`clamp_font_size`].
    #[serde(deserialize_with = "font_size")]
    pub size: f32,
    /// Draw box drawing, block, sextant and powerline chars built in to
    /// fill the cell exactly instead of taking them from the fonts.
    pub builtin_box_drawing: bool,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: Vec::new(),
            fallback: Vec::new(),
            size: DEFAULT_FONT_SIZE,
            builtin_box_drawing: true,
        }
    }
}

/// `[window]`
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    /// Pixels around the grid at scale 1.0.
    pub padding: u16,
    /// Initial grid size in cells.
    pub columns: NonZeroU16,
    pub rows: NonZeroU16,
    /// When the tab bar is shown.
    pub tab_bar: TabBar,
    /// The system title bar, or the tab bar as the title bar.
    pub decorations: Decorations,
    /// Opacity of the default background, already clamped with
    /// [`clamp_opacity`]; 1.0 keeps the window opaque.
    #[serde(deserialize_with = "opacity")]
    pub opacity: f32,
    /// Ask the system to blur what is behind a translucent background.
    pub blur: bool,
    /// `[window.title_bar]`: the integrated title bar.
    pub title_bar: TitleBarConfig,
}

impl WindowConfig {
    /// Whether the default background is drawn translucent.
    pub fn translucent(&self) -> bool {
        self.opacity < 1.0
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            padding: 8,
            columns: NonZeroU16::new(100).expect("non-zero"),
            rows: NonZeroU16::new(30).expect("non-zero"),
            tab_bar: TabBar::Auto,
            decorations: Decorations::Integrated,
            opacity: 1.0,
            blur: false,
            title_bar: TitleBarConfig::default(),
        }
    }
}

/// `[window.title_bar]`: the title bar drawn with integrated decorations on
/// Windows and Linux. Unset colors follow the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TitleBarConfig {
    pub button_style: ButtonStyle,
    /// Height in pixels at scale 1.0; the renderer keeps it at least as
    /// tall as the font.
    pub height: u16,
    /// Show the window title, centered.
    pub show_title: bool,
    /// Show the application icon on the left.
    pub show_icon: bool,
    pub background: Option<Rgb>,
    pub foreground: Option<Rgb>,
    pub minimize: Option<Rgb>,
    pub maximize: Option<Rgb>,
    pub close: Option<Rgb>,
}

impl Default for TitleBarConfig {
    fn default() -> Self {
        Self {
            button_style: ButtonStyle::Circles,
            height: 34,
            show_title: true,
            show_icon: true,
            background: None,
            foreground: None,
            minimize: None,
            maximize: None,
            close: None,
        }
    }
}

/// How the minimize, maximize and close buttons of the integrated title
/// bar look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonStyle {
    /// Small colored circles, their symbols shown under the pointer.
    #[default]
    Circles,
    /// Flat buttons as tall as the bar, as on Windows.
    Windows,
}

/// `[colors]`: a built-in theme or theme file plus optional overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorsConfig {
    pub theme: ThemeName,
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
    pub cursor: Option<Rgb>,
    pub ansi: Option<[Rgb; 16]>,
    pub selection_foreground: Option<Rgb>,
    pub selection_background: Option<Rgb>,
}

impl ColorsConfig {
    /// The theme's colors with the overrides applied.
    pub fn resolve(&self) -> Colors {
        let theme = self.theme.colors();
        Colors {
            foreground: self.foreground.unwrap_or(theme.foreground),
            background: self.background.unwrap_or(theme.background),
            cursor: self.cursor.unwrap_or(theme.cursor),
            ansi: self.ansi.unwrap_or(theme.ansi),
            selection_foreground: self.selection_foreground.or(theme.selection_foreground),
            selection_background: self.selection_background.or(theme.selection_background),
        }
    }
}

/// `[shell]`
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShellConfig {
    /// Program to run; `None` keeps the platform default.
    #[serde(deserialize_with = "non_empty")]
    pub program: Option<String>,
    /// Arguments, used only with `program`.
    pub args: Vec<String>,
    /// Where shells start; see [`WorkingDirectory::resolve`].
    #[serde(deserialize_with = "working_dir::deserialize")]
    pub working_directory: WorkingDirectory,
}

impl ShellConfig {
    /// Why part of `[shell]` is ignored, to log: `args` without `program`,
    /// since the default shell differs per machine and may reject them.
    pub fn warning(&self) -> Option<&'static str> {
        (self.program.is_none() && !self.args.is_empty()).then_some(
            "[shell] args are ignored without [shell] program; set program to the shell they are for",
        )
    }

    /// What to add to the error when `program` cannot be started and was
    /// written with its arguments in one string, which runs as a single
    /// program name: the same setting split into `program` and `args`.
    /// It is never split for real, since paths can contain spaces.
    pub fn spawn_hint(&self) -> Option<String> {
        let program = self.program.as_deref()?;
        let mut words = program.split_whitespace();
        let (name, args) = (words.next()?, words.collect::<Vec<_>>());
        if !self.args.is_empty() || args.is_empty() {
            return None;
        }
        let args = args
            .iter()
            .map(|arg| format!("{arg:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "[shell] program {program:?} could not be started; if it includes arguments, \
             put them in args: program = {name:?}, args = [{args}]"
        ))
    }
}

/// `[renderer]`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RendererConfig {
    pub backend: Backend,
}

/// `[scrollback]`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScrollbackConfig {
    /// History lines kept; 0 disables the scrollback.
    pub lines: usize,
}

impl Default for ScrollbackConfig {
    fn default() -> Self {
        Self { lines: 10_000 }
    }
}

/// `[images]`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImagesConfig {
    /// Whether programs may have images read from files.
    pub file_transmission: bool,
}

impl Default for ImagesConfig {
    fn default() -> Self {
        Self {
            file_transmission: true,
        }
    }
}

/// `[panes]`
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanesConfig {
    /// Color of the lines between panes; `None` fades the foreground into
    /// the background.
    pub divider_color: Option<Rgb>,
    /// Thickness of those lines in pixels (the renderer clamps it to the
    /// cell).
    pub divider_width: NonZeroU16,
    /// How far panes without focus fade toward the background, 0.0 to 1.0,
    /// already clamped with [`clamp_dim`].
    #[serde(deserialize_with = "inactive_dim")]
    pub inactive_dim: f32,
}

impl Default for PanesConfig {
    fn default() -> Self {
        Self {
            divider_color: None,
            divider_width: NonZeroU16::MIN,
            inactive_dim: 0.25,
        }
    }
}

/// `[selection]`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectionConfig {
    /// Where selected text is copied as soon as it is made.
    pub copy_on_select: CopyOnSelect,
}

/// Where a finished selection is copied: `true` is [`Self::Primary`] and
/// `false` is [`Self::Off`], as before the targets existed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CopyOnSelect {
    Off,
    /// The PRIMARY selection (Linux X11 and Wayland; nothing elsewhere).
    #[default]
    Primary,
    Clipboard,
    Both,
}

impl CopyOnSelect {
    /// Whether the PRIMARY selection receives the text.
    pub fn primary(self) -> bool {
        matches!(self, Self::Primary | Self::Both)
    }

    /// Whether the clipboard receives the text.
    pub fn clipboard(self) -> bool {
        matches!(self, Self::Clipboard | Self::Both)
    }
}

impl<'de> Deserialize<'de> for CopyOnSelect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            untagged,
            expecting = "true, false, \"primary\", \"clipboard\", \"both\" or \"off\""
        )]
        enum Raw {
            Bool(bool),
            Name(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(true) => Ok(Self::Primary),
            Raw::Bool(false) => Ok(Self::Off),
            Raw::Name(name) => match name.trim().to_ascii_lowercase().as_str() {
                "primary" => Ok(Self::Primary),
                "clipboard" => Ok(Self::Clipboard),
                "both" => Ok(Self::Both),
                "off" => Ok(Self::Off),
                _ => Err(serde::de::Error::custom(format!(
                    "invalid copy_on_select `{name}`, expected \"primary\", \"clipboard\", \"both\" or \"off\""
                ))),
            },
        }
    }
}

impl KeybindingsConfig {
    /// The effective bindings: these entries over the defaults. `macos`
    /// selects Cmd instead of Ctrl for the default zoom chords.
    pub fn resolve(&self, macos: bool) -> Bindings {
        Bindings::new(self, macos)
    }
}

/// Which renderer to use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// GPU, falling back to CPU.
    #[default]
    Auto,
    Gpu,
    Cpu,
}

/// When the tab bar is shown, one cell row high above the grid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabBar {
    /// Only with two or more tabs.
    #[default]
    Auto,
    Always,
    Never,
}

impl TabBar {
    /// Whether the bar shows with `tabs` tabs open.
    pub fn visible(self, tabs: usize) -> bool {
        match self {
            Self::Auto => tabs > 1,
            Self::Always => true,
            Self::Never => false,
        }
    }
}

/// How the window is framed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decorations {
    /// The system title bar and borders.
    Native,
    /// No system title bar: the tab bar takes its place.
    #[default]
    Integrated,
}

/// Clamps a font size to [`MIN_FONT_SIZE`]..=[`MAX_FONT_SIZE`]; a
/// non-finite size becomes [`DEFAULT_FONT_SIZE`].
pub fn clamp_font_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    } else {
        DEFAULT_FONT_SIZE
    }
}

/// Clamps a background opacity to 0.0..=1.0; `None` when it is not a
/// finite number.
pub fn clamp_opacity(opacity: f64) -> Option<f32> {
    opacity.is_finite().then(|| opacity.clamp(0.0, 1.0) as f32)
}

/// Why a config file could not be used.
#[derive(Debug)]
pub enum ConfigError {
    /// The file exists but could not be read.
    Io { path: PathBuf, source: io::Error },
    /// The file is not valid TOML or does not match the schema. `message`
    /// carries the line, column and offending snippet.
    Parse { path: PathBuf, message: String },
    /// An `import` of the file at `path` cannot be used: unreadable, a
    /// cycle or nested too deep.
    Import {
        path: PathBuf,
        import: PathBuf,
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Parse { path, message } => {
                write!(
                    f,
                    "invalid config {}: {}",
                    path.display(),
                    message.trim_end()
                )
            }
            Self::Import {
                path,
                import,
                reason,
            } => write!(
                f,
                "invalid config {}: cannot import {}: {reason}",
                path.display(),
                import.display()
            ),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { .. } | Self::Import { .. } => None,
        }
    }
}

impl Config {
    /// Parses `text`, the contents of the main config file at `path`: its
    /// imports are read relative to it and its theme files from the
    /// `themes` directory next to it (see [`load::load`]).
    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        Self::parse_with_files(text, path).map(|loaded| loaded.config)
    }

    /// [`Config::parse`], with the files the config was built from.
    pub fn parse_with_files(text: &str, path: &Path) -> Result<Loaded, ConfigError> {
        let home = path::home_dir(Platform::current(), |name| std::env::var_os(name));
        load::load(text, path, home.as_deref())
    }

    /// Reads and parses the file at `path`. A missing file yields
    /// `Ok(None)` so callers can fall back to the defaults.
    pub fn load(path: &Path) -> Result<Option<Self>, ConfigError> {
        Ok(Self::load_with_files(path)?.map(|loaded| loaded.config))
    }

    /// [`Config::load`], with the files the config was built from.
    pub fn load_with_files(path: &Path) -> Result<Option<Loaded>, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse_with_files(&text, path).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }
}

/// Writes [`DEFAULT_CONFIG_TOML`] to `path`, creating its directories,
/// unless a file is already there. Returns whether it was written; an
/// existing file is never touched.
pub fn write_default(path: &Path) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // `create_new` fails instead of truncating a file created meanwhile.
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error),
    };
    if let Err(error) = io::Write::write_all(&mut file, DEFAULT_CONFIG_TOML.as_bytes()) {
        // Do not leave a truncated file that would load as a broken config.
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(true)
}

/// Treats an empty or blank string as absent.
fn non_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value.filter(|s| !s.trim().is_empty()))
}

/// A name or a list of names; trims each one and drops the blank ones.
fn one_or_more_names<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, expecting = "a string or an array of strings")]
    enum OneOrMore {
        One(String),
        More(Vec<String>),
    }
    let names = match OneOrMore::deserialize(deserializer)? {
        OneOrMore::One(name) => vec![name],
        OneOrMore::More(names) => names,
    };
    Ok(trimmed(names))
}

/// Trims each name and drops the blank ones.
fn names<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Ok(trimmed(Vec::<String>::deserialize(deserializer)?))
}

fn trimmed(names: Vec<String>) -> Vec<String> {
    names
        .into_iter()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// An integer or a float, as TOML has both.
#[derive(Deserialize)]
#[serde(untagged)]
enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    fn get(self) -> f64 {
        match self {
            Self::Int(n) => n as f64,
            Self::Float(n) => n,
        }
    }
}

/// Accepts integers or floats, clamps them and rejects `nan` and `inf`.
fn opacity<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let value = Number::deserialize(deserializer)?.get();
    clamp_opacity(value).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "invalid opacity `{value}`, expected a number from 0.0 to 1.0"
        ))
    })
}

/// Clamps the dimming of inactive panes to 0.0..=1.0; `None` when it is
/// not a finite number.
pub fn clamp_dim(dim: f64) -> Option<f32> {
    dim.is_finite().then(|| dim.clamp(0.0, 1.0) as f32)
}

/// Accepts integers or floats, clamps them and rejects `nan` and `inf`.
fn inactive_dim<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let value = Number::deserialize(deserializer)?.get();
    clamp_dim(value).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "invalid inactive_dim `{value}`, expected a number from 0.0 to 1.0"
        ))
    })
}

/// Accepts integers or floats and clamps them.
fn font_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let size = Number::deserialize(deserializer)?.get() as f32;
    Ok(clamp_font_size(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse(text, Path::new("/cfg/nxgterm.toml"))
    }

    fn parse_error(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn empty_file_means_defaults() {
        assert_eq!(parse("").unwrap(), Config::default());
    }

    #[test]
    fn documented_sample_parses_to_the_defaults() {
        assert_eq!(parse(DEFAULT_CONFIG_TOML).unwrap(), Config::default());
    }

    #[test]
    fn keybindings_section_merges_over_the_defaults() {
        let config =
            parse("[keybindings]\n\"ctrl+alt+n\" = \"new_tab\"\n\"ctrl+0\" = \"none\"\n").unwrap();
        let bindings = config.keybindings.resolve(false);
        let chord = |text: &str| text.parse::<keybindings::Chord>().unwrap();
        assert_eq!(
            bindings.action(&chord("ctrl+alt+n")),
            Some(keybindings::Action::NewTab)
        );
        assert_eq!(bindings.action(&chord("ctrl+0")), None);
        assert_eq!(
            Config::default().keybindings.resolve(true),
            Bindings::defaults(true)
        );
    }

    #[test]
    fn keybinding_errors_carry_path_and_reason() {
        let error = parse_error("[keybindings]\n\"ctrl+t\" = \"cut\"\n");
        assert!(error.contains("/cfg/nxgterm.toml"), "{error}");
        assert!(error.contains("unknown action `cut`"), "{error}");
        let error = parse_error("[keybindings]\n\"ctrl+bogus\" = \"new_tab\"\n");
        assert!(error.contains("unknown key `bogus`"), "{error}");
    }

    #[test]
    fn documented_sample_lists_every_default_binding() {
        for (chord, action) in Bindings::defaults(false).entries() {
            let line = format!("# \"{chord}\" = \"{action}\"");
            assert!(DEFAULT_CONFIG_TOML.contains(&line), "missing {line}");
        }
        for action in keybindings::Action::ALL {
            assert!(
                DEFAULT_CONFIG_TOML.contains(action.name()),
                "{} is not documented",
                action.name()
            );
        }
    }

    #[test]
    fn defaults_match_the_documentation() {
        let config = Config::default();
        assert!(config.font.family.is_empty());
        assert!(config.font.fallback.is_empty());
        assert_eq!(config.font.size, 14.0);
        assert_eq!(config.window.padding, 8);
        assert_eq!(
            (config.window.columns.get(), config.window.rows.get()),
            (100, 30)
        );
        assert_eq!(config.colors.theme.name(), "catppuccin-mocha");
        assert_eq!(config.shell, ShellConfig::default());
        assert_eq!(config.renderer.backend, Backend::Auto);
        assert_eq!(config.scrollback.lines, 10_000);
        assert_eq!(config.window.tab_bar, TabBar::Auto);
        assert_eq!(config.window.decorations, Decorations::Integrated);
        assert_eq!(config.window.opacity, 1.0);
        assert!(!config.window.translucent());
        assert!(!config.window.blur);
        assert_eq!(config.selection.copy_on_select, CopyOnSelect::Primary);
        assert_eq!(
            config.colors.resolve().selection_background,
            Some(Rgb::hex(0x585b70))
        );
    }

    #[test]
    fn tab_bar_takes_auto_always_or_never() {
        let tab_bar = |value: &str| {
            parse(&format!("[window]\ntab_bar = \"{value}\"\n")).map(|c| c.window.tab_bar)
        };
        assert_eq!(tab_bar("auto").unwrap(), TabBar::Auto);
        assert_eq!(tab_bar("always").unwrap(), TabBar::Always);
        assert_eq!(tab_bar("never").unwrap(), TabBar::Never);
        assert!(tab_bar("sometimes").is_err());
    }

    #[test]
    fn decorations_take_native_or_integrated() {
        let decorations = |value: &str| {
            parse(&format!("[window]\ndecorations = \"{value}\"\n")).map(|c| c.window.decorations)
        };
        assert_eq!(decorations("native").unwrap(), Decorations::Native);
        assert_eq!(decorations("integrated").unwrap(), Decorations::Integrated);
        assert!(decorations("none").is_err());
    }

    #[test]
    fn the_title_bar_defaults_to_circles_with_title_and_icon() {
        let title_bar = Config::default().window.title_bar;
        assert_eq!(title_bar.button_style, ButtonStyle::Circles);
        assert_eq!(title_bar.height, 34);
        assert!(title_bar.show_title && title_bar.show_icon);
        assert_eq!(
            (
                title_bar.background,
                title_bar.foreground,
                title_bar.minimize,
                title_bar.maximize,
                title_bar.close
            ),
            (None, None, None, None, None),
            "colors follow the theme"
        );
        assert_eq!(
            parse("[window.title_bar]\n").unwrap().window.title_bar,
            title_bar
        );
    }

    #[test]
    fn the_title_bar_table_sits_under_window() {
        let config = parse(
            "[window.title_bar]\nbutton_style = \"windows\"\nheight = 40\nshow_title = false\n\
             show_icon = false\nbackground = \"#101010\"\nforeground = \"#eee\"\n\
             minimize = \"#ffbd2e\"\nmaximize = \"#28c940\"\nclose = \"#ff5f57\"\n",
        )
        .unwrap();
        let title_bar = config.window.title_bar;
        assert_eq!(title_bar.button_style, ButtonStyle::Windows);
        assert_eq!(title_bar.height, 40);
        assert!(!title_bar.show_title && !title_bar.show_icon);
        assert_eq!(title_bar.background, Some(Rgb::hex(0x101010)));
        assert_eq!(title_bar.foreground, Some(Rgb::hex(0xeeeeee)));
        assert_eq!(title_bar.minimize, Some(Rgb::hex(0xffbd2e)));
        assert_eq!(title_bar.maximize, Some(Rgb::hex(0x28c940)));
        assert_eq!(title_bar.close, Some(Rgb::hex(0xff5f57)));
        // The other window keys are untouched.
        assert_eq!(config.window.padding, 8);
    }

    #[test]
    fn bad_title_bar_values_are_reported() {
        let error = parse_error("[window.title_bar]\nbutton_style = \"squares\"\n");
        assert!(
            error.contains("squares") || error.contains("variant"),
            "{error}"
        );
        assert!(parse("[window.title_bar]\nheight = -1\n").is_err());
        assert!(parse("[window.title_bar]\nclose = \"red\"\n").is_err());
        assert!(parse("[window.title_bar]\nshow_title = \"yes\"\n").is_err());
        assert!(
            parse("[window.title_bar]\ncolor = \"#fff\"\n").is_err(),
            "unknown key"
        );
    }

    #[test]
    fn the_sample_documents_the_title_bar() {
        for key in [
            "[window.title_bar]",
            "button_style = \"circles\"",
            "height = 34",
            "show_title = true",
            "show_icon = true",
            "# background =",
            "# foreground =",
            "# minimize =",
            "# maximize =",
            "# close =",
        ] {
            assert!(DEFAULT_CONFIG_TOML.contains(key), "{key} is not documented");
        }
    }

    #[test]
    fn opacity_takes_integers_or_floats_and_is_clamped() {
        let window = |text: &str| parse(&format!("[window]\n{text}\n")).map(|c| c.window);
        let translucent = window("opacity = 0.85\nblur = true").unwrap();
        assert_eq!(translucent.opacity, 0.85);
        assert!(translucent.translucent() && translucent.blur);
        assert_eq!(window("opacity = 0").unwrap().opacity, 0.0);
        assert_eq!(window("opacity = 1").unwrap().opacity, 1.0);
        assert_eq!(window("opacity = 1.5").unwrap().opacity, 1.0);
        assert_eq!(window("opacity = -0.2").unwrap().opacity, 0.0);
        assert!(!window("opacity = 2").unwrap().translucent());
    }

    #[test]
    fn non_finite_opacity_is_rejected() {
        for value in ["nan", "inf", "-inf"] {
            let error = parse_error(&format!("[window]\nopacity = {value}\n"));
            assert!(error.contains("invalid opacity"), "{error}");
            assert!(error.contains("line 2"), "{error}");
        }
        assert!(parse("[window]\nopacity = \"half\"").is_err());
        assert!(parse("[window]\nblur = \"yes\"").is_err());
    }

    #[test]
    fn clamp_opacity_handles_bounds_and_non_finite() {
        assert_eq!(clamp_opacity(0.5), Some(0.5));
        assert_eq!(clamp_opacity(-1.0), Some(0.0));
        assert_eq!(clamp_opacity(7.0), Some(1.0));
        assert_eq!(clamp_opacity(f64::NAN), None);
        assert_eq!(clamp_opacity(f64::NEG_INFINITY), None);
    }

    #[test]
    fn tab_bar_shows_by_tab_count() {
        assert!(!TabBar::Auto.visible(1));
        assert!(TabBar::Auto.visible(2));
        assert!(TabBar::Always.visible(1));
        assert!(!TabBar::Never.visible(5));
    }

    #[test]
    fn font_fallback_keeps_order_and_drops_blank_names() {
        let config = parse(
            "[font]\nfallback = [\" Symbols Nerd Font Mono \", \"\", \"Noto Sans Symbols 2\"]",
        )
        .unwrap();
        assert_eq!(
            config.font.fallback,
            ["Symbols Nerd Font Mono", "Noto Sans Symbols 2"]
        );
    }

    #[test]
    fn parses_every_section() {
        let config = parse(
            r##"
            [font]
            family = "JetBrains Mono"
            size = 12
            [window]
            padding = 0
            columns = 80
            rows = 24
            [colors]
            theme = "dracula"
            background = "#000000"
            [shell]
            program = "pwsh.exe"
            args = ["-NoLogo"]
            [renderer]
            backend = "cpu"
            [images]
            file_transmission = false
            [scrollback]
            lines = 0
            [selection]
            copy_on_select = false
            "##,
        )
        .unwrap();
        assert_eq!(config.font.family, ["JetBrains Mono"]);
        assert_eq!(config.font.size, 12.0);
        assert_eq!(config.window.padding, 0);
        assert_eq!(
            (config.window.columns.get(), config.window.rows.get()),
            (80, 24)
        );
        assert_eq!(config.colors.theme.name(), "dracula");
        assert_eq!(config.colors.background, Some(Rgb::hex(0)));
        assert_eq!(config.shell.program.as_deref(), Some("pwsh.exe"));
        assert_eq!(config.shell.args, ["-NoLogo"]);
        assert_eq!(config.renderer.backend, Backend::Cpu);
        assert_eq!(config.scrollback.lines, 0);
        assert!(!config.images.file_transmission);
        assert_eq!(config.selection.copy_on_select, CopyOnSelect::Off);
    }

    #[test]
    fn copy_on_select_takes_a_bool_or_a_target() {
        let text = |value: &str| format!("[selection]\ncopy_on_select = {value}\n");
        let copy_on_select = |value: &str| parse(&text(value)).unwrap().selection.copy_on_select;
        assert_eq!(copy_on_select("true"), CopyOnSelect::Primary);
        assert_eq!(copy_on_select("false"), CopyOnSelect::Off);
        assert_eq!(copy_on_select("\"primary\""), CopyOnSelect::Primary);
        assert_eq!(copy_on_select("\"clipboard\""), CopyOnSelect::Clipboard);
        assert_eq!(copy_on_select("\"Both\""), CopyOnSelect::Both);
        assert_eq!(copy_on_select("\"off\""), CopyOnSelect::Off);
        let error = parse_error(&text("\"secondary\""));
        assert!(error.contains("secondary"), "{error}");
        assert!(parse(&text("1")).is_err());
    }

    #[test]
    fn copy_on_select_targets_name_their_selections() {
        let targets = |c: CopyOnSelect| (c.primary(), c.clipboard());
        assert_eq!(targets(CopyOnSelect::Off), (false, false));
        assert_eq!(targets(CopyOnSelect::Primary), (true, false));
        assert_eq!(targets(CopyOnSelect::Clipboard), (false, true));
        assert_eq!(targets(CopyOnSelect::Both), (true, true));
    }

    #[test]
    fn partial_sections_keep_other_defaults() {
        let config = parse("[window]\npadding = 10\n").unwrap();
        assert_eq!(config.window.padding, 10);
        assert_eq!(config.window.columns.get(), 100);
        assert_eq!(config.font, FontConfig::default());
    }

    #[test]
    fn working_directory_takes_a_keyword_or_a_home_or_absolute_path() {
        let text = |value: &str| format!("[shell]\nworking_directory = {value:?}\n");
        let working_directory = |value: &str| parse(&text(value)).unwrap().shell.working_directory;
        assert_eq!(
            Config::default().shell.working_directory,
            WorkingDirectory::Auto
        );
        assert_eq!(working_directory("auto"), WorkingDirectory::Auto);
        assert_eq!(working_directory(" "), WorkingDirectory::Auto);
        assert_eq!(working_directory("inherit"), WorkingDirectory::Inherit);
        assert_eq!(working_directory("home"), WorkingDirectory::Home);
        assert_eq!(
            working_directory("~/src"),
            WorkingDirectory::Path("~/src".into())
        );
        let absolute = std::env::temp_dir();
        assert_eq!(
            working_directory(absolute.to_str().unwrap()),
            WorkingDirectory::Path(absolute)
        );
        let error = parse_error(&text("projects/x"));
        assert!(error.contains("projects/x"), "{error}");
        assert!(parse("[shell]\nworking_directory = 1\n").is_err());
    }

    #[test]
    fn blank_strings_mean_unset() {
        let config = parse("[font]\nfamily = \"  \"\n[shell]\nprogram = \"\"\n").unwrap();
        assert!(config.font.family.is_empty());
        assert_eq!(config.shell.program, None);
    }

    #[test]
    fn shell_args_without_a_program_warn() {
        let shell = |text: &str| parse(text).unwrap().shell;
        let warning = shell("[shell]\nargs = [\"-NoLogo\"]\n").warning().unwrap();
        assert!(warning.contains("program"), "{warning}");
        assert_eq!(
            shell("[shell]\nprogram = \"pwsh.exe\"\nargs = [\"-NoLogo\"]\n").warning(),
            None
        );
        assert_eq!(shell("[shell]\nprogram = \"pwsh.exe\"\n").warning(), None);
        assert_eq!(Config::default().shell.warning(), None);
    }

    #[test]
    fn a_program_with_its_arguments_in_one_string_gets_a_hint() {
        let shell = |text: &str| parse(text).unwrap().shell;
        assert_eq!(
            shell("[shell]\nprogram = \"powershell -NoLogo\"\n")
                .spawn_hint()
                .as_deref(),
            Some(
                "[shell] program \"powershell -NoLogo\" could not be started; if it \
                 includes arguments, put them in args: program = \"powershell\", \
                 args = [\"-NoLogo\"]"
            )
        );
        assert_eq!(
            shell("[shell]\nprogram = \"pwsh -NoLogo -NoProfile\"\n")
                .spawn_hint()
                .unwrap()
                .rsplit_once(": ")
                .unwrap()
                .1,
            "program = \"pwsh\", args = [\"-NoLogo\", \"-NoProfile\"]"
        );
        // Already split, or a single name: nothing to hint.
        assert_eq!(
            shell("[shell]\nprogram = \"pwsh.exe\"\nargs = [\"-NoLogo\"]\n").spawn_hint(),
            None
        );
        assert_eq!(
            shell("[shell]\nprogram = \"pwsh.exe\"\n").spawn_hint(),
            None
        );
        assert_eq!(Config::default().shell.spawn_hint(), None);
    }

    #[test]
    fn font_family_takes_a_name_or_a_list() {
        let family =
            |value: &str| parse(&format!("[font]\nfamily = {value}\n")).map(|c| c.font.family);
        assert_eq!(family("\" Iosevka \"").unwrap(), ["Iosevka"]);
        assert_eq!(
            family(r#"["JetBrainsMono Nerd Font", "Fira Code"]"#).unwrap(),
            ["JetBrainsMono Nerd Font", "Fira Code"]
        );
        assert!(family("[]").unwrap().is_empty());
        assert_eq!(family(r#"["", "  ", " Hack "]"#).unwrap(), ["Hack"]);
        let error = family("12").unwrap_err().to_string();
        assert!(error.contains("a string or an array of strings"), "{error}");
    }

    #[test]
    fn font_size_is_clamped() {
        assert_eq!(parse("[font]\nsize = 2").unwrap().font.size, MIN_FONT_SIZE);
        assert_eq!(
            parse("[font]\nsize = 500.5").unwrap().font.size,
            MAX_FONT_SIZE
        );
        assert_eq!(parse("[font]\nsize = 13.5").unwrap().font.size, 13.5);
    }

    #[test]
    fn clamp_font_size_handles_bounds_and_non_finite() {
        assert_eq!(clamp_font_size(5.9), MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(72.1), MAX_FONT_SIZE);
        assert_eq!(clamp_font_size(20.0), 20.0);
        assert_eq!(clamp_font_size(f32::NAN), DEFAULT_FONT_SIZE);
        assert_eq!(clamp_font_size(f32::INFINITY), DEFAULT_FONT_SIZE);
    }

    #[test]
    fn theme_alone_resolves_to_its_colors() {
        let config = parse("[colors]\ntheme = \"nord\"").unwrap();
        assert_eq!(config.colors.resolve(), theme::find("nord").unwrap().colors);
    }

    #[test]
    fn overrides_apply_on_top_of_the_theme() {
        let ansi: Vec<String> = (0..16).map(|i| format!("\"#0000{i:02x}\"")).collect();
        let text = format!(
            "[colors]\ntheme = \"nord\"\nforeground = \"#010203\"\ncursor = \"#fff\"\nansi = [{}]",
            ansi.join(", ")
        );
        let colors = parse(&text).unwrap().colors.resolve();
        let nord = theme::find("nord").unwrap().colors;
        assert_eq!(colors.foreground, Rgb::new(1, 2, 3));
        assert_eq!(colors.background, nord.background, "not overridden");
        assert_eq!(colors.cursor, Rgb::new(255, 255, 255));
        assert_eq!(colors.ansi[0], Rgb::hex(0));
        assert_eq!(colors.ansi[15], Rgb::hex(0x0f));
    }

    #[test]
    fn selection_colors_come_from_the_theme_unless_configured() {
        let colors = parse("[colors]\nselection_background = \"#334455\"")
            .unwrap()
            .colors
            .resolve();
        assert_eq!(colors.selection_background, Some(Rgb::hex(0x334455)));
        assert_eq!(colors.selection_foreground, Some(Rgb::hex(0xcdd6f4)));
        let swapped = parse("[colors]\ntheme = \"nxg-dark\"")
            .unwrap()
            .colors
            .resolve();
        assert_eq!(swapped.selection_foreground, None);
        assert_eq!(swapped.selection_background, None);
    }

    #[test]
    fn errors_carry_path_line_and_reason() {
        let error = parse_error("[colors]\ntheme = \"solarized\"\n");
        assert!(error.contains("/cfg/nxgterm.toml"), "{error}");
        assert!(error.contains("line 2"), "{error}");
        assert!(error.contains("unknown theme `solarized`"), "{error}");
        assert!(error.contains("available: catppuccin-mocha"), "{error}");
    }

    #[test]
    fn panes_section_defaults_and_keys() {
        let defaults = Config::default().panes;
        assert_eq!(defaults.divider_color, None);
        assert_eq!(defaults.divider_width.get(), 1);
        assert_eq!(defaults.inactive_dim, 0.25);
        let panes =
            parse("[panes]\ndivider_color = \"#f80\"\ndivider_width = 3\ninactive_dim = 0.5\n")
                .unwrap()
                .panes;
        assert_eq!(panes.divider_color, Some(Rgb::hex(0xff8800)));
        assert_eq!(panes.divider_width.get(), 3);
        assert_eq!(panes.inactive_dim, 0.5);
        // Every key is optional.
        assert_eq!(parse("[panes]\n").unwrap().panes, defaults);
    }

    #[test]
    fn inactive_dim_is_clamped_and_must_be_finite() {
        let dim = |value: &str| parse(&format!("[panes]\ninactive_dim = {value}\n"));
        assert_eq!(dim("2").unwrap().panes.inactive_dim, 1.0);
        assert_eq!(dim("-0.5").unwrap().panes.inactive_dim, 0.0);
        assert_eq!(dim("0").unwrap().panes.inactive_dim, 0.0);
        for value in ["nan", "inf", "-inf"] {
            let error = dim(value).unwrap_err().to_string();
            assert!(error.contains("invalid inactive_dim"), "{error}");
        }
    }

    #[test]
    fn built_in_box_drawing_is_on_by_default_and_documented() {
        assert!(Config::default().font.builtin_box_drawing);
        let config = parse("[font]\nbuiltin_box_drawing = false\n").unwrap();
        assert!(!config.font.builtin_box_drawing);
        assert!(DEFAULT_CONFIG_TOML.contains("builtin_box_drawing = true"));
    }

    #[test]
    fn panes_section_rejects_bad_values_and_unknown_keys() {
        let error = parse_error("[panes]\ngap = 1\n");
        assert!(error.contains("gap") && error.contains("line 2"), "{error}");
        assert!(parse("[panes]\ndivider_width = 0\n").is_err(), "non-zero");
        assert!(parse("[panes]\ndivider_width = -1\n").is_err());
        let error = parse_error("[panes]\ndivider_color = \"red\"\n");
        assert!(error.contains("invalid color `red`"), "{error}");
    }

    #[test]
    fn documented_sample_lists_the_panes_keys() {
        for key in ["[panes]", "divider_color", "divider_width", "inactive_dim"] {
            assert!(DEFAULT_CONFIG_TOML.contains(key), "{key} is not documented");
        }
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let error = parse_error("[font]\nfamilly = \"x\"\n");
        assert!(
            error.contains("familly") && error.contains("line 2"),
            "{error}"
        );
        let error = parse_error("[fonts]\n");
        assert!(error.contains("fonts"), "{error}");
        let error = parse_error("[scrollback]\nline = 5\n");
        assert!(error.contains("line"), "{error}");
    }

    #[test]
    fn invalid_values_are_rejected() {
        let error = parse_error("[scrollback]\nlines = -1\n");
        assert!(
            error.contains("scrollback") || error.contains("line 2"),
            "{error}"
        );
        let error = parse_error("[colors]\nforeground = \"blue\"\n");
        assert!(error.contains("invalid color `blue`"), "{error}");
        assert!(parse("[colors]\nansi = [\"#000000\"]").is_err(), "needs 16");
        assert!(parse("[window]\ncolumns = 0").is_err());
        assert!(parse("[window]\npadding = -1").is_err());
        assert!(parse("[renderer]\nbackend = \"vulkan\"").is_err());
        assert!(parse("[font\n").is_err(), "syntax error");
    }

    #[test]
    fn load_reads_files_and_reports_missing_ones() {
        let dir = std::env::temp_dir().join(format!("nxg-config-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nxgterm.toml");

        assert!(Config::load(&file).unwrap().is_none(), "missing file");

        std::fs::write(&file, "[window]\npadding = 9\n").unwrap();
        assert_eq!(Config::load(&file).unwrap().unwrap().window.padding, 9);

        std::fs::write(&file, "[window]\npadding = \"x\"\n").unwrap();
        let error = Config::load(&file).unwrap_err().to_string();
        assert!(error.contains(&file.display().to_string()), "{error}");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nxg-config-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn write_default_creates_the_file_and_its_directories() {
        let dir = scratch_dir("write-default");
        let file = dir.join("nested").join("nxgterm.toml");

        assert!(write_default(&file).unwrap(), "created");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, DEFAULT_CONFIG_TOML);
        assert_eq!(Config::load(&file).unwrap(), Some(Config::default()));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_default_never_overwrites() {
        let dir = scratch_dir("no-overwrite");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nxgterm.toml");
        std::fs::write(&file, "[window]\npadding = 9\n").unwrap();

        assert!(!write_default(&file).unwrap(), "already there");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "[window]\npadding = 9\n");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_default_reports_unwritable_locations() {
        let dir = scratch_dir("unwritable");
        std::fs::create_dir_all(&dir).unwrap();
        // A regular file where the parent directory should be.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "").unwrap();

        assert!(write_default(&blocker.join("nxgterm.toml")).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
