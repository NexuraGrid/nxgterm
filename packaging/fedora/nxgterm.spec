# Fedora / COPR spec. Builds from the release source tarball with cargo.
# COPR: enable "Enable internet access during builds" in the project
# settings, because the crates are fetched from crates.io (they are not
# packaged as Fedora rust-* packages).

# The release profile strips the binary, so there is no debuginfo to split.
%global debug_package %{nil}

Name:           nxgterm
Version:        0.19.2
Release:        1%{?dist}
Summary:        Fast, configurable, cross-platform terminal emulator

License:        MIT OR Apache-2.0
URL:            https://github.com/NexuraGrid/nxgterm
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}-source.tar.gz

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.87
BuildRequires:  rust >= 1.87
BuildRequires:  gcc
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib

# X11, Wayland and the GPU drivers are loaded at runtime (dlopen), so the
# automatic dependency generator does not see them.
Requires:       hicolor-icon-theme
Requires:       libxkbcommon
Recommends:     libxkbcommon-x11
Recommends:     libwayland-client
Recommends:     libwayland-cursor
Recommends:     libwayland-egl
Recommends:     libX11-xcb
Recommends:     libXcursor
Recommends:     libXi
Recommends:     libXrandr
Recommends:     vulkan-loader
Recommends:     mesa-libEGL

%description
nxgterm is a terminal emulator with a GPU renderer that falls back to the
CPU automatically, TOML configuration with live reload and themes, and
inline images through the Kitty graphics protocol and Sixel. The optional
tools profile installer is shipped in %{_datadir}/%{name}/profile.

%prep
%autosetup -n %{name}-%{version}

%build
cargo build --release --locked -p nxgterm

%install
install -Dpm 0755 target/release/nxgterm %{buildroot}%{_bindir}/nxgterm
install -Dpm 0644 assets/linux/nxgterm.desktop %{buildroot}%{_datadir}/applications/nxgterm.desktop
install -Dpm 0644 assets/linux/io.github.nexuragrid.nxgterm.metainfo.xml \
    %{buildroot}%{_metainfodir}/io.github.nexuragrid.nxgterm.metainfo.xml
install -Dpm 0644 assets/nxgterm.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/nxgterm.svg
for size in 16 24 32 48 64 128 256 512; do
    install -Dpm 0644 assets/icons/nxgterm-$size.png \
        %{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps/nxgterm.png
done
install -Dpm 0755 profile/install.sh %{buildroot}%{_datadir}/%{name}/profile/install.sh
install -Dpm 0644 profile/install.ps1 %{buildroot}%{_datadir}/%{name}/profile/install.ps1

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/nxgterm.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/io.github.nexuragrid.nxgterm.metainfo.xml
cargo test --release --locked --workspace

%files
%license LICENSE-MIT LICENSE-APACHE
%doc README.md
%{_bindir}/nxgterm
%{_datadir}/applications/nxgterm.desktop
%{_metainfodir}/io.github.nexuragrid.nxgterm.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/nxgterm.svg
%{_datadir}/icons/hicolor/*/apps/nxgterm.png
%{_datadir}/%{name}/

%changelog
* Thu Dec 24 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.19.2-1
- Command line output from WSL keeps its lines aligned on Windows

* Thu Dec 24 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.19.1-1
- The tools profile makes Yazi show images inside ngmux

* Wed Dec 23 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.19.0-1
- Show images through Unicode placeholders, as inside ngmux 0.12.0
- Draw italic text and color emoji
- Search in the history and open links with Ctrl+click
- Limit which files terminal output can load as images
- Faster scrolling and partial repaint on the CPU renderer

* Sat Oct 24 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.16.0-1
- Show [shell] program split into program and args when it cannot start

* Sat Oct 24 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.15.0-1
- Warn when [shell] args are set without [shell] program

* Tue Oct 20 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.14.0-1
- Draw underline styles, strikethrough, overline, dim and hidden text
- Cursor shapes (DECSCUSR), focus events, DA2, XTVERSION, insert mode
- Answer OSC 10/11/12 color queries; new tabs start in the OSC 7 directory
- Resize follow-ups: images follow their cells, redraw after a resize

* Tue Oct 20 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.13.0-1
- Keep content on resize and reflow wrapped lines
- Bound pending pty input; fix stale IME preedit and AltGr off Windows

* Tue Oct 20 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.12.0-1
- Synchronized output, crash log and bounded pty output
- Lower memory use: one GPU backend, shared and lazy fonts
- xterm key encoding, IME and off-thread pty writes

* Wed Oct 14 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.11.0-1
- Add nxgterm update and one-line install scripts
- Start shells in the launch directory or home

* Wed Oct 14 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.10.1-1
- Fix the Windows startup crash from 0.10.0

* Wed Oct 14 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.10.0-1
- Open nxgterm as Administrator on Windows (--elevate, jump list task, title marker)

* Tue Oct 13 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.9.2-1
- Copy to the clipboard on OSC 52 writes

* Tue Oct 13 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.9.1-1
- Drag and drop of files on Wayland

* Tue Oct 13 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.9.0-1
- Drag and drop of file paths; copy scrollback and copy-on-select targets;
  built-in box, block, sextant and powerline glyphs; WezTerm-style
  configurable title bar; window titles from OSC 0/2

* Fri Oct 09 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.8.0-1
- Wide characters (emoji, CJK) span two cells; combining marks are kept,
  copied and drawn; built-in Windows and macOS symbol font fallbacks

* Fri Oct 09 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.7.0-1
- Split panes with keyboard and mouse focus, resize and zoom; font family
  lists; vector title bar buttons; theme files and config imports

* Thu Oct 08 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.6.0-1
- Integrated title bar with tabs by default, window opacity and blur,
  wgpu 30 (MSRV 1.87), Catppuccin Mocha flavor for Yazi in the profile

* Thu Oct 08 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.5.0-1
- Catppuccin Mocha default theme, title bar matching the theme, wider
  padding, window icon; winpty license in the Windows packages

* Thu Oct 08 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.4.0-1
- Windows: bundle Microsoft's ConPTY so inline images work, and point
  Yazi at Git's file.exe in the tools profile

* Wed Oct 07 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.3.0-1
- Text selection with the mouse, copy and paste through the system
  clipboard, bracketed paste, fix for a segfault on exit

* Wed Oct 07 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.2.0-1
- Scrollback, mouse wheel and mouse reporting, tabs, command palette,
  configurable key bindings, font fallback for icons, sixel fix for yazi

* Wed Oct 07 2026 NexuraGrid <https://github.com/NexuraGrid> - 0.1.0-1
- Initial package
