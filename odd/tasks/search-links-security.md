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

- T1 [S1] Harden kitty file transmission (inline) — in progress — commit: pending
- T2 [S2] Search the history (inline) — pending — commit: pending
- T3 [S3] OSC 8 and plain URL links (inline) — pending — commit: pending
- T4 [S1, S2, S3] Independent verification (item 2: security) — pending

## Log

- L1 (user, verbatim, 2026-12-23): "Ok vamos primero con : - 0.17: seguridad, búsqueda y links."
