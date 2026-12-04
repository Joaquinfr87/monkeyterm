# monkeyterm

A monkeytype-inspired typing test for the terminal, written in Rust.

## Install

```bash
cargo install monkeyterm
```

Or build from source:

```bash
git clone https://github.com/nathom/monkeyterm
cd monkeyterm
cargo install --path .
```

## Usage

### Menu

Navigate with arrow keys or `hjkl`. Press `enter` to start a test, `q` to quit.

Press `/` on the language or theme rows to search.

### Test modes

- **time** - type for 15, 30, 60, or 120 seconds
- **words** - type 10, 25, 50, or 100 words
- **quote** - type a random quote
- **zen** - no timer, no word limit

### Larger text

In kitty (0.40+), the test passage and the main results stats render at 2x using kitty's text-sizing protocol, while the menu stays at normal size. Use the **text size** menu row to pick 1x (normal rendering), 2x, 3x or 4x; the choice is saved to the config file.

Detection is automatic; it is turned off inside tmux/screen or on terminals that do not support the protocol. Force it with `MONKEYTERM_BIG_TEXT=1` or disable it with `MONKEYTERM_BIG_TEXT=0`. Note that Herdr and Ghostty currently parse OSC 66 but do not draw it; run monkeyterm directly in kitty for scaled text.

### Languages

345 languages from monkeytype. Common ones are bundled, others are fetched on first use.

8 programming languages with real snippets from [Rosetta Code](https://rosettacode.org): Rust, Python, JavaScript, TypeScript, Go, C, C++, Java. Indentation is auto-inserted.

Markdown practice is available in the **markdown** menu row (`off`, `english`, `spanish`). It is a shortcut that selects the `code markdown_en` or `code markdown_es` language, so it uses code mode: type each line and press `enter` to advance. Blank lines are preserved; snippets use `***` for horizontal rules because `---` is the snippet separator. The Spanish snippets are ASCII-only (no accents, `ñ`, or inverted punctuation) so they can be typed on an English keyboard. Code mode always keeps the current line and the next line visible; if the selected text size cannot fit both, it uses the largest size that can.

### Themes

187 themes from monkeytype (dracula, catppuccin, nord, serika_dark, etc). Settings persist across sessions.

### Keybindings

| Key | Action |
|---|---|
| `tab` | restart test |
| `esc` | back to menu |
| `enter` | next line (code mode) |
| `ctrl+backspace` / `opt+backspace` | delete word |
| `ctrl+c` | quit |

### Results

After each test: WPM, raw WPM, accuracy, consistency, WPM graph over time, and character breakdown (correct/incorrect/extra/missed).
