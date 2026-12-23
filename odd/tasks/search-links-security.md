# Feature: 0.17 security, search and links

Branch: `feat/search-links-security`. Delivery: ask-on-risk, nothing is pushed without the user.
Checks: `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo fmt --all --check`.

## Specs

- S1 Security. User words: "seguridad". Proposed to and accepted by the user as RECOMMENDATIONS #4: "una ruta `\\servidor\archivo` llega a `canonicalize()` sin filtro", "la respuesta revela si el archivo existe".
  - On Windows only drive paths reach the filesystem; UNC and device paths are refused first.
  - Every failed file transmission gets the same reply.
  - Assumption: a setting turns file transmission off; it stays on by default, as today.
- S2 Search. User words: "búsqueda". Accepted proposal: "Buscar en el historial: guardás 10.000 líneas y no hay forma de buscar en ellas."
  - Assumptions: `Ctrl+Shift+F` (`Cmd+F` on macOS), plain text, ignoring case unless the query has an uppercase letter.
- S3 Links. User words: "links". Accepted proposal: "Links clickeables (OSC 8 y URLs) con `Ctrl+click`."
  - Assumptions: only http, https and mailto open; `Cmd+click` on macOS; Shift is added while a program uses the mouse, as for selecting.

## Tasks

- T1 [S1] Harden kitty file transmission (inline) — done — commit: 1108a8c
- T2 [S2] Search the history (inline) — done — commit: c6be5bb
- T3 [S3] OSC 8 and plain URL links (inline) — done — commit: 5774656
- T4 [S1, S2, S3] Independent verification (item 2: security) — done

## Log

- L1 (user, verbatim, 2026-12-23): "Ok vamos primero con : - 0.17: seguridad, búsqueda y links."
- L2 (evidence, 2026-12-23): RED seen for S1 (`EBADPNG` for an existing file); full suite and clippy green after each task. Search of a full 10,000-line history at 200 columns: median 32 ms (release), from 71 ms before trimming padding.
- L3 (decision): the link id lives in the last `Marks` slot, so `Cell` stays at 20 bytes; a linked cell keeps one combining mark.
- L4 (assessment): `gentle-ai review assess` over main..5774656: high, review due (item 2).
- L5 (evidence): real app driven in an isolated virtual KWin (X11, CPU renderer): Ctrl+click opened exactly the URL and the OSC 8 address, not the `file:` one nor without Ctrl; search showed 200/200, 40 times Enter went to 160/200, and keys reached the shell after closing.
- L6 (verifier, first pass): S2 pass; S1 fail (raw formats told that a file exists, and its size); S3 fail (userinfo and long hosts hid the real host, `%61ttach` passed the mailto filter, vte cut addresses with many `;`). Fixed in one batch: raw pixels only from marked temp files, ASCII hosts without user name, mailto fields allowlist, cut addresses refused, label keeps the end of the host.
- L7 (known, not changed): on Windows an OSC 7 path like `//server/share` can still become the directory of a new pane; it predates this change.
- L8 (verifier, recheck of fc65e59): file replies, web hosts, cut addresses and the link flood closed; the 37 search differences were all an error of the test oracle. Left open: a mailto label could hide the recipient, and mail domains accepted lookalike letters. Fixed with tests (also zero-padded ports and encoded separators in the recipient); this last fix was checked by the author's tests only.
- L9 (known): in a flood of distinct links, up to 4,096 new ones may print as plain text.
- L10 (native review of main..33b0721): approved, no blockers. Fixed from its advice: output no longer scrolls a match on the live screen away (RED then GREEN). Left as follow-ups: search runs in full on every key and redraw (slow with very large scrollback or one huge wrapped line), file image failures leave no local diagnostic, the input method text hides the search bar, small cleanups in `search.rs` and `searching()`.
