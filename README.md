# nxgterm

Fast, configurable, cross-platform terminal emulator written in Rust.

## Platforms

Linux (Arch, Debian, Ubuntu, Fedora), macOS, and Windows 10 / Windows Server 2016 or newer.

## Install

One command installs the latest release, checking its SHA-256 against the
release's `SHA256SUMS` first:

```sh
# Linux, macOS (no sudo)
curl -fsSL https://raw.githubusercontent.com/NexuraGrid/nxgterm/main/install.sh | sh
```

```powershell
# Windows PowerShell 5.1 or PowerShell 7
irm https://raw.githubusercontent.com/NexuraGrid/nxgterm/main/install.ps1 | iex
```

- Linux: the portable tarball goes to `~/.local/share/nxgterm`, with an
  `nxgterm` symlink in `~/.local/bin` and a desktop entry and icon in
  `~/.local/share`.
- macOS: `nxgterm.app` goes to `/Applications` (or `~/Applications` when that
  is not writable), with an `nxgterm` symlink in `~/.local/bin`.
- Windows: the MSI is downloaded and run with `msiexec /passive` (it asks for
  elevation). Set `$env:NXGTERM_PORTABLE = "1"` first to install the portable
  zip in `%LOCALAPPDATA%\Programs\nxgterm` instead, with a user `PATH` entry
  and a Start Menu shortcut, no Administrator needed.

| Variable | Effect |
|---|---|
| `NXGTERM_VERSION` | install this version (e.g. `0.10.1`) instead of the latest |
| `NXGTERM_INSTALL_URL` | directory holding `SHA256SUMS` and the assets, instead of the GitHub Release |
| `NXGTERM_INSTALL_DIR` | Linux install directory (default `~/.local/share/nxgterm`) |
| `NXGTERM_BIN_DIR` | where `install.sh` puts the symlink (default `~/.local/bin`) |
| `NXGTERM_PORTABLE` | `1`: portable install on Windows |

Running the script again reinstalls. After that, [`nxgterm update`](#update)
keeps it up to date.

> **Upgrading from an older manual install?** Earlier versions placed a real
> `nxgterm` binary in `~/.local/bin`, and `install.sh` refuses to replace a
> real file with its symlink. If the install fails or `nxgterm` still starts
> the old version, remove the old binary and run the script again:
>
> ```sh
> rm ~/.local/bin/nxgterm
> curl -fsSL https://raw.githubusercontent.com/NexuraGrid/nxgterm/main/install.sh | sh
> ```

Packages are attached to each [GitHub Release](https://github.com/NexuraGrid/nxgterm/releases)
together with a `SHA256SUMS` file. Replace `<v>` with the version.

| OS | Install |
|---|---|
| Arch Linux (AUR) | `yay -S nxgterm-bin` (release binary) or `yay -S nxgterm` (build from source) |
| Debian 12+, Ubuntu 22.04+ | `sudo apt install ./nxgterm_<v>-1_amd64.deb` (or `_arm64.deb`) |
| Fedora | `sudo dnf install ./nxgterm-<v>-1.x86_64.rpm` (or `.aarch64.rpm`) |
| Other Linux | extract `nxgterm-<v>-x86_64-linux.tar.gz` and put `nxgterm` on your `PATH` |
| Windows (winget) | `winget install NexuraGrid.nxgterm` |
| Windows (MSI) | run `nxgterm-<v>-x86_64.msi`: Program Files, Start Menu shortcut, optional `PATH` entry |
| Windows (portable) | extract `nxgterm-<v>-x86_64-windows.zip` anywhere |
| macOS (Homebrew) | `brew install --cask nexuragrid/tap/nxgterm` |
| macOS (manual) | open `nxgterm-<v>-universal-macos.dmg` and drag `nxgterm.app` to Applications |

The macOS app is universal (Apple silicon and Intel) but not notarized yet.
If macOS says it cannot be opened, run
`xattr -dr com.apple.quarantine /Applications/nxgterm.app` once.

From source (Rust 1.87 or newer):

```sh
cargo install --locked --git https://github.com/NexuraGrid/nxgterm nxgterm
```

Building needs no system libraries: X11, Wayland, xkbcommon and the GPU
drivers are loaded at runtime. Maintainers: see [`packaging/`](packaging/README.md).

### Update

```sh
nxgterm update --check   # print the current and latest versions
nxgterm update           # install the latest release
nxgterm update --force   # reinstall even when already up to date
```

`nxgterm update` reads the latest release's `SHA256SUMS`, picks the asset for
how this copy was installed and verifies its SHA-256 against that file before
using it: a download whose checksum does not match, or that is not listed, is
refused and nothing is installed.

| Installed with | What `nxgterm update` does |
|---|---|
| Portable tarball (Linux) or zip (Windows) | Replaces the files next to `nxgterm` that the release ships (the binary, `conpty.dll`, `x64\OpenConsole.exe`, `profile/`, ...). On Windows the running files are renamed to `*.old` and removed the next time nxgterm starts. A directory you cannot write needs `sudo` / an Administrator prompt. |
| MSI (Program Files) | Downloads the `.msi` and starts `msiexec /i <msi> /passive /norestart`; close open nxgterm windows if the installer asks. |
| `.deb` / `.rpm` | Downloads the package and runs `sudo apt install <file>` / `sudo dnf install <file>` (or `sudo rpm -U`). |
| macOS app bundle | Replaces the whole `nxgterm.app` with the one from the universal tarball. |
| AUR, Homebrew, `cargo install` | Changes nothing and prints the command to use (e.g. `yay -Syu nxgterm-bin`, `brew upgrade nxgterm`). |

`--check` and up-to-date runs exit with status 0; only errors (no network, a
checksum mismatch, a failed install) exit non-zero. `HTTPS_PROXY` /
`HTTP_PROXY` / `NO_PROXY` are honoured. `NXGTERM_UPDATE_URL` points the
command at another directory holding `SHA256SUMS` and the assets (for
testing or a mirror).

## Tools profile

nxgterm does not bundle any tools. An optional, separate installer sets up a
terminal workflow: [Yazi](https://github.com/sxyazi/yazi) (file manager),
[zoxide](https://github.com/ajeetdsouza/zoxide) (smarter `cd`),
[ngmux](https://github.com/NexuraGrid/ng_mux) (terminal multiplexer),
[Bruno CLI](https://www.usebruno.com/) (`bru`, API client) and curl, and
gives Yazi the Catppuccin Mocha flavor so it matches nxgterm's default theme.

```sh
# Linux, macOS
curl -fsSL https://raw.githubusercontent.com/NexuraGrid/nxgterm/main/profile/install.sh | sh -s -- --yes
```

```powershell
# Windows PowerShell 5.1 or PowerShell 7
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/NexuraGrid/nxgterm/main/profile/install.ps1))) -Yes
```

Without `--yes` / `-Yes` it asks before using sudo, installing Node.js or
running the ngmux installer (plain `irm ... | iex` works too, interactively).
The scripts also ship with every package: `/usr/share/nxgterm/profile/`,
`profile\` next to `nxgterm.exe`, and `nxgterm.app/Contents/Resources/profile/`.

| Option (`install.sh` / `install.ps1`) | Effect |
|---|---|
| `--dry-run` / `-DryRun` | Print what would be done; change nothing |
| `--yes` / `-Yes` | Do not ask |
| `--only yazi,zoxide` / `-Only yazi,zoxide` | Only these tools (`curl`, `zoxide`, `yazi`, `yazi-theme`, `ngmux`, `bruno`) |
| `--skip bruno` / `-Skip bruno` | Skip these tools (`--skip yazi-theme` keeps your Yazi theme setup as is) |
| `--no-shell-init` / `-NoShellInit` | Leave shell startup files alone |
| `--uninstall-shell-init` / `-UninstallShellInit` | Remove the shell integration and exit |

How each tool is installed:

| Tool | Arch | Debian, Ubuntu | Fedora | macOS | Windows |
|---|---|---|---|---|---|
| Yazi | `pacman` | release binary | release binary | `brew` | winget `sxyazi.yazi` / scoop `yazi` |
| Yazi theme (`yazi-theme`) | pinned flavor download | same | same | same | same |
| zoxide | `pacman` | `apt` | `dnf` | `brew` | winget `ajeetdsouza.zoxide` / scoop `zoxide` |
| ngmux | official `install.sh` | official `install.sh` | official `install.sh` | official `install.sh` | official `install.ps1` |
| Bruno CLI | `npm` (`@usebruno/cli`) | `npm` | `npm` | `npm` | `npm` |
| Node.js LTS (for `bru`) | `nodejs-lts`, `npm` | `nodejs`, `npm` | `nodejs`, `nodejs-npm` | `node` | winget `OpenJS.NodeJS.LTS` / scoop `nodejs-lts` |
| curl | `pacman` | `apt` | `dnf` | preinstalled | built in (`curl.exe`); winget `cURL.cURL` / scoop `curl` |

Release binaries (Yazi on Debian/Ubuntu/Fedora; zoxide and Yazi wherever no
package manager is available, such as Windows Server 2016) come from the
projects' latest GitHub release, are checked against the SHA-256 digest GitHub
publishes for the asset, and go to `~/.local/bin`
(`%LOCALAPPDATA%\Programs\nxgterm-profile\bin` on Windows). Re-running is
safe: installed tools are detected and skipped.

The shell integration adds `zoxide init`, Yazi's `y` wrapper (changes
directory when Yazi exits) and, on Linux and macOS, `~/.local/bin` on `PATH`
and a `yazi` wrapper that makes its images show
[inside ngmux](#yazi-inside-ngmux), to `~/.bashrc`, `~/.zshrc`,
`~/.config/fish/conf.d/nxgterm-profile.fish` and the PowerShell profiles,
between `# >>> nxgterm profile >>>` and `# <<< nxgterm profile <<<` markers.

`yazi-theme` is selected whenever `yazi` is. It downloads the official
[`catppuccin-mocha`](https://github.com/yazi-rs/flavors/tree/main/catppuccin-mocha.yazi)
flavor (MIT) from a pinned `yazi-rs/flavors` commit, checks every file against
a SHA-256 kept in the script, and puts it in Yazi's config directory
(`$YAZI_CONFIG_HOME`, else `~/.config/yazi` or `%AppData%\yazi\config`) under
`flavors/catppuccin-mocha.yazi`. A plain download is used instead of
`ya pkg add` so it needs no git (Windows Server 2016) and works when piped.
Then, only if there is no `theme.toml`, it creates one with:

```toml
[flavor]
dark = "catppuccin-mocha"
```

An existing `theme.toml` is never changed: the summary shows `skipped` and
the two lines to add yourself. To let `ya pkg` manage the flavor later,
delete `flavors/catppuccin-mocha.yazi` and run
`ya pkg add yazi-rs/flavors:catppuccin-mocha`.

On Windows, Yazi detects file types with `file.exe`, which Windows does not
ship. `install.ps1` points the user variable `YAZI_FILE_ONE` at the copy in
Git for Windows (`<Git>\usr\bin\file.exe`), installing Git first if it is
missing. Without it, Yazi previews fail with "Cannot find `file`". Open a
new terminal afterwards so the variable takes effect.

## Architecture

Hexagonal: a platform-agnostic core defines ports, and adapters implement them per platform.

| Crate | Role |
|---|---|
| `nxg-core` | Terminal state (VT parser, grid), ports (`PtySession`, `Renderer`), runtime backend fallback |
| `nxg-pty` | PTY adapters: Unix pty, ConPTY, winpty (Server 2016) |
| `nxg-render` | `Renderer` adapters: wgpu GPU (glyph atlas, instanced quads) and CPU (softbuffer); fonts via fontdb + fontdue |
| `nxg-config` | Configuration, themes, fonts, key bindings |
| `nxgterm` | Application binary wiring everything together |

Backends are chosen at runtime with `nxg_core::fallback::first_available`, so the
terminal always starts: ConPTY falls back to winpty, GPU falls back to CPU.

The GPU renderer skips software adapters (WARP, llvmpipe), where the CPU
renderer is lighter, and is replaced by the CPU renderer at runtime if the
device is lost. Set `NXGTERM_RENDERER=gpu` or `cpu` to force one; the
choice and any skipped renderer are printed to stderr.

### PTY backends

| Backend | Platforms |
|---|---|
| `native` | Unix pty; ConPTY on Windows 10 1809+ / Server 2019+ (via `portable-pty`) |
| `winpty` | Windows without ConPTY, e.g. Windows Server 2016 (x86_64 only) |

On Windows the native backend first checks that `kernel32.dll` exports
`CreatePseudoConsole`; when it does not, nxgterm falls back to winpty. Set
`NXGTERM_PTY=native` or `winpty` to force one (`auto` is the default). The
chosen backend and any skipped one are printed to stderr, e.g.
`nxgterm: skipped native: ConPTY is unavailable ...` then `nxgterm: pty winpty`.

winpty 0.4.3 (`winpty.dll` and `winpty-agent.exe`, x64, MIT license) is
embedded in the Windows executable and unpacked to
`%LOCALAPPDATA%\nxgterm\winpty\<version>-<hash>\` the first time it is used.
Provenance, hashes and license: [`crates/nxg-pty/winpty`](crates/nxg-pty/winpty/README.md).

The Windows zip and MSI also ship Microsoft's standalone ConPTY
(`conpty.dll` beside `nxgterm.exe`, `x64\OpenConsole.exe`, MIT license in
`LICENSE-conpty`), which the native backend prefers over the one built into
Windows. With `nxgterm: pty native`, stderr also shows
`nxgterm: conpty bundled ...` or `nxgterm: conpty inbox ...`.
Provenance and hashes: [`packaging/windows/conpty`](packaging/windows/conpty/README.md).

## Configuration

nxgterm reads a TOML file at:

| OS | Location |
|---|---|
| Linux, macOS | `$XDG_CONFIG_HOME/nxgterm/nxgterm.toml`, or `~/.config/nxgterm/nxgterm.toml` |
| Windows | `%APPDATA%\nxgterm\nxgterm.toml` |

On the first run nxgterm writes the documented defaults there (every key
commented or set to its default), so there is a file to edit. An existing
file is never overwritten, and a location that cannot be written only
prints a warning. `nxgterm --print-config` prints the same documented
defaults.

`nxgterm --config <path>` or `NXGTERM_CONFIG=<path>` uses another file
(`--config` wins); such a file is never generated.

Shells start in the directory picked by `[shell] working_directory`, or by
`nxgterm --working-directory <VALUE>`, which wins over it (a relative path
there is relative to the current directory):

| Value | Shells start in |
| --- | --- |
| `auto` (default) | The directory nxgterm was started from, so `nxgterm` run from a shell opens there. When that is `/`, the nxgterm install directory or the Windows/System32 directory (where desktop launchers and the Start Menu start programs), or it is missing, the home directory. |
| `inherit` | Always the directory nxgterm was started from. |
| `home` | The home directory. |
| a path | That directory; `~` is the home directory. |

A directory that does not exist falls back to the home directory with a
warning. Launchers that start programs in another directory (some run them
from wherever they were started) still pass it on with `auto`; use
`working_directory = "home"` there.

Every key is optional:

```toml
import = ["fonts.toml"]     # other files merged first; see Imports below

[font]
family = "JetBrains Mono"   # or a list, e.g. ["JetBrainsMono Nerd Font", "Fira Code"]:
                            # the first installed one wins, else the system monospace font
fallback = ["Symbols Nerd Font Mono"]  # for glyphs the family lacks, e.g. icons
                            # and color emoji, if it has "emoji" in its name
size = 14.0                 # points at 100% scale, clamped to 6-72
builtin_box_drawing = true  # draw box/block/sextant/powerline chars to fill the cell

[window]
padding = 8                 # pixels around the grid at 100% scale
columns = 100               # initial size in cells
rows = 30
tab_bar = "auto"            # auto (2+ tabs) | always | never
decorations = "integrated"  # integrated (nxgterm draws the title bar) | native
opacity = 1.0               # default background opacity, 0.0-1.0
blur = false                # blur behind a translucent background

[window.title_bar]          # the integrated title bar on Windows and Linux
button_style = "circles"    # circles | windows (flat, full-height buttons)
height = 34                 # pixels at 100% scale, never shorter than the font
show_title = true           # the focused pane's title, centered
show_icon = true            # the application icon, on the left
# Unset colors follow the theme: background a little toward the foreground,
# the foreground, and ANSI yellow, green and red for the buttons.
# background = "#24273a"
# foreground = "#cdd6f4"
# minimize = "#f9e2af"
# maximize = "#a6e3a1"
# close = "#f38ba8"

[colors]
theme = "catppuccin-mocha"  # a built-in theme, or themes/<name>.toml (see below)
# Optional overrides on top of the theme:
# foreground = "#c0caf5"
# background = "#1a1b26"
# cursor = "#c0caf5"
# ansi = ["#15161e", ...]   # exactly 16 colors: normal 0-7, bright 8-15
# selection_foreground = "#c0caf5"  # unset: the theme's, or inverted cells
# selection_background = "#33467c"

[shell]
program = "pwsh.exe"        # default: $SHELL on Unix; pwsh, powershell, cmd on Windows
args = ["-NoLogo"]
working_directory = "auto"  # auto | inherit | home | an absolute or ~ path

[renderer]
backend = "auto"            # auto | gpu | cpu

[scrollback]
lines = 10000               # history kept on the main screen; 0 disables it

[images]
file_transmission = true    # let programs show images by naming a file

[selection]
copy_on_select = "primary"  # "primary" (Linux only), "clipboard", "both" or "off"

[keybindings]
"ctrl+shift+r" = "reload_config"  # "chord" = "action", added to the defaults
"ctrl+tab" = "none"               # free a default chord for the shell
```

Shell arguments: `[shell] args` are passed to `[shell] program`, so set both,
e.g. `program = "pwsh.exe"` with `args = ["-NoLogo"]` to hide the PowerShell
banner. Without `program`, `args` are ignored (the default shell differs per
machine and may not accept them) and nxgterm logs a warning. Arguments go in
`args`, not in `program`: `program = "powershell -NoLogo"` runs a program
named `powershell -NoLogo`, and when it cannot start, the error shows the
same setting split into `program` and `args`.

Built-in themes: `catppuccin-mocha` (default), `nxg-dark` (xterm colors),
`nxg-light`, `tokyo-night`, `gruvbox-dark`, `dracula`, `nord`, `one-dark`.

Theme files: `theme = "my-theme"` reads `themes/my-theme.toml` in the
directory of `nxgterm.toml` (e.g. `~/.config/nxgterm/themes/my-theme.toml`)
before looking for a built-in theme of that name. A theme file holds the same
keys as the `[colors]` overrides, at its top level or under `[colors]`; the
ones it leaves out come from `catppuccin-mocha`, and `[colors]` overrides in
the config still apply on top:

```toml
# ~/.config/nxgterm/themes/my-theme.toml
foreground = "#d8dee9"
background = "#1d2128"
cursor = "#88c0d0"
ansi = [
  "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
  "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
]
selection_background = "#434c5e"
```

An unknown name is an error listing the built-in themes and the theme files
found.

Imports: `import = ["fonts.toml", "colors.toml"]` at the top of a config file
merges those files first, in order, then the file's own values override
theirs, as with Alacritty's `general.import`. Tables merge key by key (so an
imported `[keybindings]` adds to the main file's); any other value, lists
included, is replaced by the later one. Paths are relative to the importing
file's directory, `~` is the home directory, and absolute paths work too.
Imported files can import others (up to 8 levels); a cycle or a missing file
is an error naming the file, like any other config error.

```toml
# ~/.config/nxgterm/nxgterm.toml
import = ["fonts.toml", "~/dotfiles/nxgterm/colors.toml"]

[font]
size = 13.0   # wins over fonts.toml
```

`opacity` below 1.0 makes the default background translucent, like
Alacritty and WezTerm: the padding and cells with the theme background let
the desktop show through, while text, the cursor, colored cells, the
selection, the tab bar, the command palette and images stay opaque. It needs
the GPU renderer and a surface that can blend: it works on macOS, on Wayland
and on X11 with a compositor (Vulkan), and on Windows with the DX12 backend
(the default there), which then presents through DirectComposition. On
Windows the backends are tried in the order DX12, Vulkan, OpenGL, one at a
time, so Vulkan or OpenGL is used only when DX12 has no usable adapter
(`WGPU_BACKEND` picks one instead). With the OpenGL backend, usually with
Vulkan on Windows, and with the CPU renderer the background stays opaque and
a line on stderr says so. `blur = true` blurs what is behind the window on
macOS, KDE Plasma (Wayland) and Windows 11 (Acrylic).

The file is reloaded when saved, and so are its imports and its theme file
(a directory that does not exist yet, such as a new `themes` directory, is
watched from the next reload). Font, colors, padding, the tab bar, the title
bar (`[window.title_bar]`), opacity, blur, the scrollback limit and key bindings apply at once; `[shell]`, `[renderer]`, the initial
`columns`/`rows`, `decorations` and lowering `opacity` from 1.0 (the window is created
transparent only then) apply on the next start. An invalid file is reported on stderr (with the line and the reason,
unknown keys included) and the previous settings stay in effect; at startup
the defaults are used instead.

### Key bindings

| Keys | Action |
|---|---|
| `Ctrl+=` / `Ctrl++` (`Cmd` on macOS) | `zoom_in`: increase font size |
| `Ctrl+-` (`Cmd` on macOS) | `zoom_out`: decrease font size |
| `Ctrl+0` (`Cmd` on macOS) | `reset_zoom`: back to the configured size |
| `Shift+PageUp` / `Shift+PageDown` | `scroll_page_up` / `scroll_page_down` |
| `Shift+Home` / `Shift+End` | `scroll_to_top` / `scroll_to_bottom` |
| `Ctrl+Shift+T` / `Ctrl+Shift+W` | `new_tab` / `close_tab` |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | `next_tab` / `previous_tab` |
| `Alt+1` ... `Alt+9` | `goto_tab_1` ... `goto_tab_9` |
| `Ctrl+Shift+O` / `Ctrl+Shift+E` | `split_right` / `split_down` |
| `Ctrl+Alt+Arrows` (`Cmd+Alt` on macOS) | `focus_pane_left` ... `focus_pane_down` |
| `Ctrl+Shift+Alt+Arrows` (`Cmd+Shift+Alt` on macOS) | `resize_pane_left` ... `resize_pane_down` |
| `Ctrl+Shift+X` / `Ctrl+Shift+Enter` | `close_pane` / `zoom_pane` |
| `Ctrl+Shift+P` | `command_palette`: list and run every action |
| `Ctrl+Shift+C` (`Cmd+C` on macOS) | `copy`: the selection to the clipboard |
| `Ctrl+Shift+V` (`Cmd+V` on macOS), `Shift+Insert` | `paste`: the clipboard into the shell |
| `Ctrl+Shift+A` (`Cmd+A` on macOS) | `select_all`: the whole history and screen |
| `Ctrl+Shift+F` (`Cmd+F` on macOS) | `search`: find text in the history |
| (unbound) | `copy_scrollback`: the whole history and screen to the clipboard, keeping the selection |
| (unbound) | `reload_config`, `equalize_panes` |

Bound keys are handled by the terminal and never reach the shell (the
scrolling keys still do in full-screen programs, which have no history).
Change them in `[keybindings]` with `"chord" = "action"`: a chord
is modifiers (`ctrl`, `alt`, `shift`, `super`/`cmd`) and one key joined
with `+` in any order and case, where the key is a character, `f1`-`f24`,
`tab`, `enter`, `escape`, `space`, `backspace`, `delete`, `insert`, `home`,
`end`, `pageup`, `pagedown`, `up`, `down`, `left`, `right`, `plus`, `minus`
or `equal`. Map a default chord to `"none"` to unbind it. Invalid chords and
unknown actions are reported like any other config error.

### Search

`Ctrl+Shift+F` (`Cmd+F` on macOS) opens a search bar at the top right of the
focused pane. Typing goes to the nearest match above and shows its position
(`3/17`); the other matches in view are underlined. Case is ignored unless
the text has an uppercase letter, and matches run through wrapped lines.

| Key | Action |
|---|---|
| `Enter`, `Up` | Older match |
| `Shift+Enter`, `Down` | Newer match |
| `Escape`, `Ctrl+Shift+F` | Close, staying where the search went |

The match is a normal selection, so `Ctrl+Shift+C` copies it, also after
closing. `Ctrl+Shift+V` pastes into the search. Once something is found,
new output does not move the view while the search is open. In full-screen programs (the alternate
screen) only the screen is searched.

### Selection, copy and paste

| Input | Action |
|---|---|
| Left drag | Select characters; dragging above or below the grid scrolls the history |
| `Alt` + left drag | Select a block (rectangle) |
| Double click / triple click | Select a word / a whole line (wrapped lines included) |
| Single click | Clear the selection |
| Middle click | Paste the PRIMARY selection (Linux) |

Selected text stays selected while the view scrolls and output moves it into
the history; output that changes a selected line, a resize or switching
screens clears it. Copied text has trailing blanks trimmed and lines that
wrapped automatically joined. `Ctrl+C` stays an interrupt for the shell, and
copy without a selection does nothing. `copy_scrollback` copies everything
the pane holds, history included, without changing the selection.

`selection.copy_on_select` picks where every finished selection is copied:
`"primary"` (the default, also `true`) for the PRIMARY selection on Linux
(X11 and Wayland; nothing on other systems), `"clipboard"` for the
clipboard, `"both"`, or `"off"` (also `false`).
Words stop at spaces and ``()[]{}<>'"`,;:│``, so paths select whole.

Programs can copy too, with OSC 52 (`ESC ] 52 ; c ; <base64> BEL`), as tmux,
ngmux, Neovim and programs over SSH do: `c` or an empty target sets the
clipboard, `p` or `s` the PRIMARY selection (where there is one). Only
writes are honored, up to 1 MiB of text; reading the clipboard (`?`) is
refused, and an empty payload leaves the clipboard alone.

Pasted text has its line breaks sent as Enter (`\r`) and other control
characters, escape included, removed. Programs that enable bracketed paste
(mode 2004) receive it between `ESC [200~` and `ESC [201~`, so a pasted
command does not run by itself. When a program uses the mouse, hold `Shift`
to select or middle-click paste instead.

Files dropped on the window (X11, Wayland, Windows, macOS) paste their
paths into the focused pane, escaped for the shell (quoted on Windows) and
followed by a space, so shells and agents such as Claude Code take them as
arguments.

### Links

Hold `Ctrl` (`Cmd` on macOS) over a link to underline it and see its address,
and click to open it in the browser or mail program. Both kinds work:

- URLs in the text (`http://` and `https://`), also across wrapped lines and
  without the punctuation around them.
- OSC 8 hyperlinks, whose text may differ from the address, as printed by
  `ls --hyperlink`, `gh` or `cargo`.

Only http, https and mailto addresses open; other OSC 8 links, such as
`file:` ones, are plain text, since any output can print them. So are web
addresses with a user name or a host that is not plain ASCII, which can pass
for another site. While a
program uses the mouse (Neovim, ngmux, tmux), add `Shift`: `Ctrl+Shift+click`.

### Command palette

`Ctrl+Shift+P` opens a box over the terminal listing every action with its
current shortcut (from the defaults and `[keybindings]`), so it doubles as
an index of the key bindings. Type to filter by title, category or action
name (fuzzy, case-insensitive); `Up`/`Down` (or `Ctrl+P`/`Ctrl+N`),
`PageUp`/`PageDown`, `Home`/`End` and the mouse wheel move the selection;
`Enter` or a click runs it. `Escape`, `Ctrl+Shift+P` again or a click
outside the box closes it. While it is open, keys and the mouse do not
reach the shell; its output keeps showing underneath.

### Tabs

`Ctrl+Shift+T` opens a tab next to the current one. Every tab runs the
configured `[shell]` (or the default shell) on its own pty, with its own
history and modes; background tabs keep running. A new tab or split starts
in the directory the focused pane's shell last reported with OSC 7 (fish
and most prompt tools send it; bash and zsh need a prompt hook), when that
directory exists on this machine; otherwise, and always inside WSL on
Windows, it starts in the [working directory](#configuration) chosen at
startup.
A tab closes when its program exits or with `Ctrl+Shift+W`, and nxgterm
exits with the last one. `Alt+N` goes to tab N (`Alt+9` past the last tab
goes to the last).

With two or more tabs (see `window.tab_bar`) a bar takes the top row,
labelled ` N: title `, the current tab highlighted; click a label to
switch to it. A label is the title the focused pane's program set (OSC 0 or
OSC 2, e.g. `~: ngmux - ngmux`), or the program name until it sets one or
after it sets an empty one. The OS window title (taskbar, window switcher)
follows the focused pane's title too.

With `window.decorations = "integrated"` (the default) nxgterm draws its own
title bar, as WezTerm does. On Windows and Linux it is a slim band, a little
lighter (or darker) than the terminal background, with the application icon
on the left, the window title (the focused pane's title, as on its tab)
centered and cut with `…` when it would reach the icon or the buttons, and
minimize, maximize/restore and close buttons on the right. By default they
are small yellow, green and red circles that show their symbol while the
pointer is over one of them; `button_style = "windows"` draws flat buttons as
tall as the band and at least 46 pixels wide (at 100% scale) instead, close
turning red under the pointer. Height, icon, title and colors are set in
`[window.title_bar]` and apply on reload. With one tab the band shows just the
title; with two or more (or `tab_bar = "always"`) the tab bar shows below it,
with a `+` button after the last tab that opens a new one (`tab_bar =
"never"` hides it). Drag the empty band (or the empty tab bar) to move the
window and double-click it to maximize or restore. The window keeps a drop
shadow on Windows, and the outer 5 pixels (at 100% scale) of the window
resize it, except while maximized; right-clicking the empty band opens the
window menu on Windows. On macOS the tab bar is the title bar instead: it
always shows, with the native window buttons at its left, and the system
resizes the window. Without the system title bar
some desktop features are gone: the Windows 11 snap layouts shown when
hovering the maximize button (dragging to a screen edge still snaps, and
Win+arrow keys work) and, on Linux, the window manager's title bar menu.

### Split panes

A tab can be split into panes, each running its own shell on its own pty.
`Ctrl+Shift+O` splits the focused pane to the right and `Ctrl+Shift+E`
splits it down; splits nest freely. The new pane starts in the directory
nxgterm was started in, like a new tab. Panes are separated by a one-cell
divider drawn as a thin line.

Click a pane or use `Ctrl+Alt+Arrows` to focus it; keys, paste, copy and the
command palette go to the focused pane. Panes without focus show a hollow
cursor and fade toward the background (`panes.inactive_dim`). Drag a divider
or use `Ctrl+Shift+Alt+Arrows` to resize; `equalize_panes` resets every split
to equal halves. `Ctrl+Shift+Enter` zooms the focused pane to fill the tab
and back, while the others keep running. A pane closes when its program
exits or with `Ctrl+Shift+X`, and its space goes to its neighbour; closing
the last pane closes the tab.

On KDE and GNOME `Ctrl+Alt+Arrows` may switch workspaces; rebind the
`focus_pane_*` actions in `[keybindings]` if they do. The `[panes]` section
sets the divider color and width and the dim amount, and reloads live.

### Scrolling and the mouse

| Input | Action |
|---|---|
| Mouse wheel | Scroll the history, 3 lines per notch |
| `Shift+PageUp` / `Shift+PageDown` | Scroll the history by a page |
| `Shift+Home` / `Shift+End` | Jump to the oldest line / back to the bottom |

New output or typing returns to the bottom. In full-screen programs (the
alternate screen) the wheel sends arrow keys instead, unless the program
turns that off (mode 1007). Programs that ask for mouse reports (modes
1000, 1002, 1003; SGR 1006 or urxvt 1015 encoding) receive clicks, motion
and the wheel; hold `Shift` to scroll the terminal instead.

### Environment

| Variable | Effect |
|---|---|
| `NXGTERM_CONFIG` | Config file path |
| `NXGTERM_RENDERER` | `auto`, `gpu` or `cpu`; overrides `[renderer] backend` |
| `NXGTERM_PTY` | `auto`, `native` or `winpty`; forces a PTY backend |

## Images

nxgterm shows inline images from programs such as Yazi, `kitten icat`,
`chafa`, `timg` and `img2sixel`:

- Kitty graphics protocol: transmit, display, place, delete and query;
  PNG, RGB and RGBA data, sent directly (chunked, optionally zlib
  compressed), from a file or from a temporary file. Images also
  show through Unicode placeholders, for multiplexers that pass the image
  data on to the terminal, such as ngmux 0.12.0 or newer (see
  [Yazi inside ngmux](#yazi-inside-ngmux)).
  Animation is not supported.
  Anything printed in the terminal can name a file, so files must be PNG
  (raw pixels only from temporary files made for it), the reply is the same
  for every failure, and on Windows only paths on a drive are opened. Turn
  it off with `[images] file_transmission = false`.
- Sixel, with sixel scrolling (DECSDM) and the VT340 palette.

Child processes see `TERM_PROGRAM=nxgterm` and the pixel size of the
window (`TIOCGWINSZ`, `CSI 14/16/18 t`). Decoded images are capped at
256 MiB; the oldest are evicted first.

On Windows, images need the ConPTY bundled in the zip and MSI
(`conpty.dll` and `x64\OpenConsole.exe` next to `nxgterm.exe`). The ConPTY
built into Windows drops Kitty graphics and Sixel output and answers the
terminal queries itself, so programs such as Yazi fall back to text. A bare
`nxgterm.exe` built with cargo uses the inbox ConPTY; copy both files next to
it (see [`packaging/windows/conpty`](packaging/windows/conpty/README.md)).
winpty (Windows Server 2016) does not pass images through either.

### Yazi inside ngmux

Yazi shows images in nxgterm with no setup. Inside ngmux it does not
recognize the terminal yet, so on Linux and macOS the
[tools profile](#tools-profile) adds a `yazi` wrapper that tells it to use
Kitty graphics. nxgterm and ngmux update separately, so check each part:

1. nxgterm 0.19.0 or newer: `nxgterm update`.
2. ngmux 0.12.0 or newer: `ngmux update`. The old server keeps running until
   `ngmux kill-server`, which **closes every session**: save your work first.
3. The wrapper, in the profile of nxgterm 0.19.1 or newer. Updating nxgterm does
   not touch your shell files: run the profile installer again with
   `--only yazi` and open a new shell.

With an older ngmux server Yazi runs as usual, without images: before each
start the wrapper checks that the pane has a size in pixels, which servers
report since 0.12.0. It reads that with `perl`; without `perl` there are no
images either.

Without the wrapper, run `TERM_PROGRAM=ghostty yazi`, only with a server
0.12.0 or newer: older ones garble Yazi's whole screen. To remove the wrapper,
run the installer with `--uninstall-shell-init`, which removes the rest of the
nxgterm block too.

## Roadmap

1. Workspace skeleton and CI ✅
2. Window + PTY + text (CPU renderer) ✅
3. GPU renderer with automatic fallback ✅
4. Configuration, themes, fonts ✅
5. Images: Kitty graphics protocol and Sixel ✅
6. winpty fallback for Windows Server 2016 ✅
7. Packages (AUR, deb, rpm, winget, Homebrew) and the tools profile
   (Yazi, zoxide, ngmux, Bruno CLI, curl) ✅
8. 0.2.0: scrollback, mouse wheel and mouse reporting, font fallback for
   icons, configurable key bindings, tabs, command palette ✅
9. 0.3.0: text selection, copy and paste, bracketed paste ✅
10. 0.4.0: inline images on Windows through a bundled ConPTY ✅
11. 0.5.0: Catppuccin Mocha default theme, title bar matching the theme,
    window icon ✅
12. 0.6.0: integrated title bar with tabs (default), window opacity and
    blur, Catppuccin Mocha flavor for Yazi ✅
13. 0.7.0: split panes, font family lists, vector title bar buttons, theme
    files and config imports ✅
14. 0.8.0: wide characters (emoji, CJK), combining marks, Windows and macOS
    symbol font fallbacks ✅
15. 0.9.0: drag and drop of file paths, copy scrollback and copy-on-select
    targets, built-in box and block glyphs, WezTerm-style title bar, OSC
    window titles ✅
16. 0.9.1: drag and drop on Wayland ✅
17. 0.9.2: OSC 52 clipboard writes (copy from ngmux, tmux, nvim) ✅
18. 0.10.0: Open as Administrator on Windows (`--elevate`, jump list task, title marker) ✅
19. 0.10.1: Fix the Windows startup crash from 0.10.0, and add a startup smoke test to CI and releases ✅
20. 0.11.0: `nxgterm update`, one-line install scripts, and shells that start in the launch directory or home ✅
21. 0.12.0: synchronized output, crash log, bounded pty output, lower memory use (one GPU backend, lazy fonts), xterm key encoding and IME ✅
22. 0.13.0: resize keeps content in scrollback and reflows wrapped lines; bounded pty input ✅
23. 0.14.0: underline styles, strikethrough, dim; cursor shapes; focus events; OSC 10/11/12 color queries and OSC 7 directory ✅
24. 0.15.0: a warning for `[shell] args` set without `[shell] program` ✅
25. 0.16.0: a hint showing `[shell] program` split into `program` and `args` when a program written with its arguments cannot start ✅
26. 0.17.0: search in the history, clickable links, safer image files (released in 0.19.0) ✅
27. 0.18.0: faster scrolling and partial repaint on the CPU renderer (released in 0.19.0) ✅
28. 0.19.0: images inside ngmux, italic text, color emoji ✅
29. 0.19.1: the tools profile makes Yazi show images inside ngmux ✅
30. 0.19.2: command line output from WSL keeps its lines aligned on Windows ✅

Planned work is tracked in
[`openspec/RECOMMENDATIONS.md`](openspec/RECOMMENDATIONS.md).

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
```

[benches/README.md](benches/README.md) tells how to measure performance, with
past results.
