# Tools Profile Specification

## Purpose

An optional installer, separate from the terminal binary, that sets up a
terminal workflow: Yazi, zoxide, ngmux, Bruno CLI (`bru`) and curl, plus
shell integration and Yazi's Catppuccin Mocha flavor. `profile/install.sh` targets Linux and macOS (POSIX sh);
`profile/install.ps1` targets Windows PowerShell 5.1 and PowerShell 7. Both
ship in every package and can be run from their raw GitHub URL.

Sources: `profile/install.sh`, `profile/install.ps1`, `.github/workflows/ci.yml`
(`profile` job), `README.md`.

## Requirements

### Requirement: Separation from the terminal

nxgterm MUST NOT bundle, download or run any of these tools itself. The
scripts MUST be installed as plain files (`/usr/share/nxgterm/profile/`,
`profile\` next to `nxgterm.exe`, `nxgterm.app/Contents/Resources/profile/`)
and only run when the user invokes them.

#### Scenario: Fresh install
- GIVEN nxgterm installed from any package
- WHEN it is launched
- THEN no tool is installed until the user runs the profile script

### Requirement: Options

Both scripts MUST support, with equivalent semantics:

| install.sh | install.ps1 | Effect |
|---|---|---|
| `--dry-run` | `-DryRun` | print every action; change nothing |
| `-y`, `--yes` | `-Yes` | answer yes to every question |
| `--only <list>` | `-Only <list>` | only these tools (comma separated) |
| `--skip <list>` | `-Skip <list>` | skip these tools |
| `--no-shell-init` | `-NoShellInit` | leave startup files alone |
| `--uninstall-shell-init` | `-UninstallShellInit` | remove the managed block and exit |
| `-h`, `--help` / `--version` | `-Help` / `-Version` | print and exit |

Tool names SHALL be `curl`, `zoxide`, `yazi`, `yazi-theme`, `ngmux`,
`bruno`, with `bru` accepted as an alias of `bruno`. `yazi-theme` MUST be
selected whenever `yazi` is, unless it is skipped; naming it in the only-list
selects it on its own. An unknown tool or option MUST abort with a
non-zero exit before any change.

#### Scenario: Unknown tool
- GIVEN `sh install.sh --only nope`
- WHEN it runs
- THEN it exits non-zero without installing anything

### Requirement: Tool sources

Tools MUST be installed in this order: curl, zoxide, yazi, yazi-theme,
ngmux, bruno.

| Tool | Arch | Debian/Ubuntu | Fedora | macOS | Windows |
|---|---|---|---|---|---|
| curl | pacman | apt | dnf | preinstalled / brew | built-in `curl.exe`; winget `cURL.cURL` / scoop `curl` |
| zoxide | pacman | apt | dnf | brew | winget `ajeetdsouza.zoxide` / scoop `zoxide` |
| Yazi | pacman | GitHub release | GitHub release | brew | winget `sxyazi.yazi` / scoop `yazi` |
| ngmux | official `install.sh` | same | same | same | official `install.ps1` |
| Bruno CLI | `npm install -g @usebruno/cli` everywhere | | | | |
| Node.js (for bru) | `nodejs-lts npm` | `nodejs npm` | `nodejs nodejs-npm` | `node` | winget `OpenJS.NodeJS.LTS` / scoop `nodejs-lts` |

On Windows, winget MUST be preferred and scoop used only without winget.
zoxide and Yazi MUST fall back to their latest GitHub release (musl on
Linux) when no package manager provides them or the package install fails.
Release binaries MUST go to `~/.local/bin` (or `NXGTERM_PROFILE_BIN_DIR`) on
Unix and `%LOCALAPPDATA%\Programs\nxgterm-profile\bin` on Windows, where that
default directory MUST be added to the user `PATH`.

#### Scenario: Windows Server 2016 without winget
- GIVEN no winget and no scoop
- WHEN `install.ps1 -Yes` runs
- THEN zoxide and Yazi are installed from verified GitHub release zips

### Requirement: Yazi file type detection on Windows

Yazi detects MIME types with `file`, which Windows does not ship.
`install.ps1` MUST make it available whenever Yazi is selected, even when
Yazi was already installed: when neither `YAZI_FILE_ONE` points to an
existing file nor `file.exe` is on `PATH`, it MUST locate `usr\bin\file.exe`
in a Git for Windows installation and set the user environment variable
`YAZI_FILE_ONE` to it. When Git is missing it MUST offer to install it
(winget `Git.Git` / scoop `git`), and report `file` as skipped with a manual
hint when no package manager is available or the user declines.

#### Scenario: Git installed, file.exe not on PATH
- GIVEN Git for Windows in `C:\Program Files\Git` and no `YAZI_FILE_ONE`
- WHEN `install.ps1 -Only yazi` runs
- THEN `YAZI_FILE_ONE` is set to `C:\Program Files\Git\usr\bin\file.exe`
  for the user and the summary lists `file` as installed

### Requirement: Yazi Catppuccin Mocha flavor

`yazi-theme` MUST install the official `catppuccin-mocha` flavor from
`yazi-rs/flavors` without git: its `flavor.toml`, `tmtheme.xml`, `LICENSE`
and `LICENSE-tmtheme` MUST be downloaded from a pinned commit and each
checked against a SHA-256 kept in the script before anything is written to
`<config>/flavors/catppuccin-mocha.yazi`, where `<config>` is Yazi's config
directory (`YAZI_CONFIG_HOME` when absolute; else `$XDG_CONFIG_HOME/yazi` or
`~/.config/yazi` on Unix and `%AppData%\yazi\config` on Windows). A flavor
directory that already has `flavor.toml` MUST be left untouched. Only when
`<config>/theme.toml` does not exist MUST it be created with
`[flavor]` / `dark = "catppuccin-mocha"`; an existing one MUST NOT be
modified: it is reported `already present` when it names
`"catppuccin-mocha"` and otherwise `skipped` with a hint showing the two
lines to add. A failed or mismatched download MUST mark `yazi-theme` failed
and leave `theme.toml` alone. In dry-run nothing is downloaded or written.

#### Scenario: Existing Yazi theme
- GIVEN a `theme.toml` with the user's own styles
- WHEN `install.sh --only yazi` runs
- THEN the flavor is installed, `theme.toml` is unchanged, and the summary
  shows `yazi-theme` as `skipped` with `[flavor] dark = "catppuccin-mocha"`

#### Scenario: No Yazi configuration yet
- GIVEN no Yazi config directory
- WHEN `install.ps1 -Only yazi` runs
- THEN `%AppData%\yazi\config\theme.toml` enables `catppuccin-mocha` and a
  second run reports `yazi-theme` as `already present`

### Requirement: Checksum verification

Every GitHub release asset MUST be verified against the SHA-256 digest
GitHub publishes for that asset before it is extracted. An asset without a
published digest MUST be refused, and a mismatch MUST fail the tool without
installing anything. Binaries MUST be installed atomically
(`<name>.new` then rename) on Unix.

#### Scenario: Tampered download
- GIVEN a downloaded Yazi zip whose hash differs from the published digest
- WHEN the script verifies it
- THEN it reports "checksum mismatch" and Yazi is marked failed

### Requirement: Consent for privileged or remote actions

Without `--yes`, the scripts MUST ask before using sudo (once per run),
before installing Node.js or Git, and before running the downloaded ngmux
installer (after showing its size and SHA-256). On Unix, questions MUST be
read from `/dev/tty` so `curl ... | sh` can still ask; with no terminal the
answer MUST be "no" with a hint to use `--yes`. In dry-run, questions are
only printed.

#### Scenario: Piped without a TTY
- GIVEN `curl ... | sh` in a non-interactive CI job without `--yes`
- WHEN sudo is needed
- THEN the step is skipped with a warning to rerun with `--yes`

### Requirement: Idempotency

A tool found on `PATH` or in the bin directory MUST be reported as
`already present` and left untouched. Re-running the script MUST NOT
duplicate shell integration and MUST report unchanged files as up to date.

#### Scenario: Second run
- GIVEN every tool installed by a previous run
- WHEN the script runs again
- THEN every tool shows `already present` and each startup file shows `up to date`

### Requirement: Shell integration

Unless disabled, when zoxide or Yazi is selected the scripts MUST write a
block delimited by `# >>> nxgterm profile >>>` and `# <<< nxgterm profile <<<`
containing `zoxide init`, Yazi's `y` wrapper (changes directory when Yazi
exits) and, on Linux and macOS, the bin directory on `PATH` and a `yazi`
wrapper. Only when the shell starts inside ngmux (`NGMUX` set) in nxgterm, and
ngmux gives the pane a size in pixels (0.12.0 or newer; older servers garble
placeholder images), it MUST run Yazi with `TERM_PROGRAM=ghostty`, without changing the variable of
the shell; a `yazi` function of the user MUST be kept, and `y`
MUST skip it, since it may call `y`. Targets SHALL be
`~/.bashrc` and `${ZDOTDIR:-~}/.zshrc` (when present or the login shell),
`~/.config/fish/conf.d/nxgterm-profile.fish` (when fish exists), and the
PowerShell profiles `Documents\WindowsPowerShell\profile.ps1` and, when
PowerShell 7 exists, `Documents\PowerShell\profile.ps1`. An existing block
MUST be replaced in place; content outside it MUST be preserved, as must
file permissions and symlinks. Uninstall MUST remove only the block (and the
fish file when it becomes empty).

#### Scenario: Yazi in a current ngmux
- GIVEN nxgterm, and a pane of an ngmux 0.12.0 server
- WHEN the user runs `yazi`
- THEN Yazi runs with `TERM_PROGRAM=ghostty`

#### Scenario: Yazi in an old ngmux server
- GIVEN a pane without a size in pixels, or no `perl` to read it
- WHEN the user runs `yazi`
- THEN Yazi runs with the environment unchanged

#### Scenario: Uninstall keeps user content
- GIVEN a `.bashrc` with user lines and the managed block
- WHEN `install.sh --uninstall-shell-init` runs
- THEN only the block is removed

### Requirement: Safe execution under `irm | iex`

`install.ps1` MUST run its body in a child scope so functions, strict mode
and `$ErrorActionPreference` do not leak into the user's session, and MUST
NOT call `exit` unless run as a file (only `$LASTEXITCODE` is set), so the
user's PowerShell window stays open.

#### Scenario: Interactive one-liner
- GIVEN `irm .../install.ps1 | iex` in PowerShell 5.1
- WHEN a tool fails
- THEN the window stays open and `$LASTEXITCODE` is non-zero

### Requirement: Summary and exit status

Each run MUST end with a table of tool, status (`installed`, `would install`,
`already present`, `skipped`, `failed`) and detail, warn when the bin
directory is not on `PATH`, and exit non-zero when any tool failed.

#### Scenario: Partial failure
- GIVEN npm is unreachable
- WHEN the script runs
- THEN the summary marks `bruno` failed, the others succeed, and the exit code is 1

### Requirement: CI coverage

CI MUST run shellcheck on `install.sh` (as POSIX sh) and
`update-manifests.sh`, PSScriptAnalyzer at Warning/Error on `install.ps1`,
and dry runs on Linux, macOS, PowerShell 7 and Windows PowerShell 5.1
(including the scriptblock form and `--only` with the `bru` alias).

#### Scenario: Lint regression
- GIVEN a change that introduces a PSScriptAnalyzer warning
- WHEN CI runs
- THEN the `Tools profile (windows-latest)` job fails
