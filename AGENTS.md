# AGENTS.md

monkeyterm: TUI typing test (monkeytype clone) in Rust, using `ratatui` 0.29 + `crossterm` 0.28.

## Commands

- `cargo run --release` — run the TUI. Needs a real interactive terminal; debug builds render poorly/choppy.
- `cargo test` — run all tests (inline in modules under `src/`; there is no `tests/` dir).
- `cargo test <name>` — run one test, e.g. `cargo test test_embedded_languages_load`.
- `cargo build` / `cargo install --path .`

No CI, no `rustfmt.toml`/`clippy.toml`, no lint/pre-commit config. Do not invent check steps beyond `cargo test`/`cargo build`.

## Architecture

- `src/main.rs` — terminal setup, event loop, and **all key handling**, dispatched by `Screen` (`handle_menu_input`, `handle_typing_input`, `handle_results_input`).
- `src/app.rs` — `App` state, `Screen`/`MenuRow`, `start_test()` mode dispatch, search, config persistence wiring. The `MenuRow::Markdown` row is only a shortcut for the `code markdown_*` languages; it is not a `TestMode`.
- `src/typing.rs` — `TypingTest`/`Word` state machine; WPM, raw WPM, accuracy, consistency, char stats.
- `src/ui.rs` — all rendering only; it must not mutate state.
- `src/bigtext.rs` — optional scaled test/results rendering through kitty's OSC 66 text-sizing protocol (1x–4x, set from the menu). `ui::draw` returns an `Option<BigRender>`; `main` paints it after `terminal.draw`. Honors `MONKEYTERM_BIG_TEXT=0/1`; disabled under tmux/screen. Herdr/Ghostty parse OSC 66 but do not render it, so scaled text requires kitty.
- `src/words.rs` — word/punctuation/number generation, code snippets, quotes, remote language fetch.
- `src/config.rs` — `TestConfig` + mode enums. `src/persist.rs` — JSON at `~/.config/monkeyterm/config.json`. `src/theme.rs` — theme loading/search.

To add a key binding: handler in `main.rs` + an `App`/`TypingTest` method, then render in `ui.rs` if needed.

## Codegen and data (`build.rs`)

- `build.rs` scans `data/languages/` and `data/code/` and generates `languages_generated.rs` in `OUT_DIR`. **Never edit generated output.**
- Only languages in `EMBEDDED_LANGUAGES` (`build.rs`) are compiled in with `include_str!`. All others are fetched from monkeytype GitHub at runtime and cached in `~/.cache/monkeyterm/languages/`.
- Adding `data/languages/<name>.txt` automatically adds it to the language list; add the name to `EMBEDDED_LANGUAGES` only if it must work offline.
- `data/code/*.txt` is auto-bundled; separate snippets with a line containing only `---`. They appear in the UI as `code <name>`.
- Markdown lives in `data/code/markdown_en.txt` and `markdown_es.txt`; the **markdown** menu row is a shortcut that sets `config.language` to `code markdown_en` / `code markdown_es`. Those snippets keep blank lines (other code languages drop them), so use `***` instead of a `---` line inside Markdown content. The Spanish file is ASCII-only (no accents, `ñ`, or inverted punctuation) for English keyboards. Code-mode layout keeps the current and next line visible and may reduce the effective scale on short areas.
- `data/themes.json` — adding an entry is enough; no code change required.
- `Cargo.toml` excludes the large `*_Nk.txt` wordlists from the published package (they remain in the repo).

## Gotchas

- `.gitignore` is whitelist-style (`*` followed by `!` entries). New root-level files/dirs are silently ignored unless whitelisted; `AGENTS.md` has an explicit exception.
- The TUI has no headless or snapshot tests; verify visual/behavioral changes by running `cargo run --release`.
- Scaled (OSC 66) cells are marked `skip` in the ratatui buffer and painted directly to the backend. `main` calls `terminal.clear()` on screen/resize transitions because ratatui cannot erase those glyphs itself.
- Default theme is `serika_dark`; saved theme/language are validated against the catalog at startup (`App::new`).
