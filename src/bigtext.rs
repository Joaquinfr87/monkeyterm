//! Kitty text sizing protocol (OSC 66) support for the typing passage and
//! result statistics.
//!
//! Ratatui works on a fixed cell grid, so scaled text cannot be represented as
//! a normal `Span` (the escape sequence would corrupt width accounting).  The
//! approach here is:
//!
//! 1. Compute a scaled layout (`layout_words`, `layout_code`, `layout_stats`).
//! 2. Mark the reserved cells as `skip` in the ratatui buffer so the normal
//!    renderer does not overwrite them.
//! 3. After `Terminal::draw`, write the scaled text straight to the backend
//!    with one OSC 66 sequence per character.
//!
//! Terminals that do not implement OSC 66 swallow the sequence (including the
//! text), so rendering is gated behind `detect()`.

use std::io::{self, Write};

use crossterm::{
    cursor, queue,
    style::{
        Attribute, Color as CColor, Print, ResetColor, SetAttribute, SetBackgroundColor,
        SetForegroundColor,
    },
};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use unicode_width::UnicodeWidthChar;

use crate::theme::Theme;
use crate::typing::{CharState, TypingTest, Word};

#[derive(Debug, Clone, PartialEq)]
pub struct BigChar {
    /// A base character plus any zero-width combining marks attached to it.
    pub text: String,
    /// Width in base cells (before multiplying by the render scale).
    pub width: u16,
    pub fg: Color,
    pub bg: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BigLine {
    pub x: u16,
    pub y: u16,
    pub chars: Vec<BigChar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BigRender {
    /// Terminal-cell rectangle that must be cleared before drawing.
    pub area: Rect,
    pub lines: Vec<BigLine>,
    /// Caret position in terminal cells, if any.
    pub cursor: Option<(u16, u16)>,
    /// Integer magnification used for this render.
    pub scale: u16,
}

/// Detect whether the current terminal draws OSC 66 sized text.
///
/// `MONKEYTERM_BIG_TEXT=0` / `=1` forces the result (useful for debugging).
pub fn detect<W: Write>(out: &mut W) -> bool {
    if let Ok(force) = std::env::var("MONKEYTERM_BIG_TEXT") {
        match force.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "off" | "no" => return false,
            "1" | "true" | "on" | "yes" => return true,
            _ => {}
        }
    }

    // Multiplexers parse the stream themselves and do not forward OSC 66.
    if std::env::var_os("TMUX").is_some() || std::env::var_os("STY").is_some() {
        return false;
    }

    let kitty = std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var("TERM")
            .map(|term| term.contains("kitty"))
            .unwrap_or(false);
    if !kitty {
        return false;
    }

    // Prefer the CPR probe; fall back to the environment heuristic if the
    // terminal does not answer cursor position queries.
    probe(out).unwrap_or(true)
}

fn probe<W: Write>(out: &mut W) -> io::Result<bool> {
    queue!(out, cursor::MoveTo(0, 0))?;
    out.flush()?;

    let (x0, _) = cursor::position()?;

    // A space explicitly sized to two cells.
    queue!(out, Print("\x1b]66;w=2; \x1b\\"))?;
    out.flush()?;
    let (x1, _) = cursor::position()?;

    // A space scaled 2x (two cells wide and two rows tall).
    queue!(out, Print("\x1b]66;s=2; \x1b\\"))?;
    out.flush()?;
    let (x2, _) = cursor::position()?;

    // Remove probe artifacts; the caller also clears the terminal.
    let _ = queue!(out, cursor::MoveTo(0, 0), Print("\x1b[0J"));
    let _ = out.flush();

    Ok(x1 >= x0.saturating_add(2) && x2 >= x1.saturating_add(2))
}

/// Mark a rectangle as skipped so ratatui leaves it for the OSC 66 pass.
pub fn mark_skip(buf: &mut Buffer, area: Rect) {
    let buf_area = *buf.area();
    let x_end = area.x.saturating_add(area.width).min(buf_area.width);
    let y_end = area.y.saturating_add(area.height).min(buf_area.height);
    for y in area.y.min(buf_area.height)..y_end {
        for x in area.x.min(buf_area.width)..x_end {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_char(' ');
                cell.set_skip(true);
            }
        }
    }
}

/// Paint a prepared `BigRender` directly to the terminal backend.
pub fn paint<W: Write>(out: &mut W, render: &BigRender, theme: &Theme) -> io::Result<()> {
    let area = render.area;
    let scale = render.scale.max(1);
    if area.width == 0 || area.height == 0 {
        return Ok(());
    }

    // Start from a clean background: ratatui skipped these cells.
    let blank = " ".repeat(area.width as usize);
    queue!(
        out,
        SetForegroundColor(ccolor(theme.bg)),
        SetBackgroundColor(ccolor(theme.bg))
    )?;
    let y_end = area.y.saturating_add(area.height);
    for y in area.y..y_end {
        queue!(out, cursor::MoveTo(area.x, y), Print(blank.as_str()))?;
    }

    let limit = area.x.saturating_add(area.width);
    let mut cursor_drawn = false;

    for line in &render.lines {
        if line.y < area.y || line.y >= y_end {
            continue;
        }
        let mut x = line.x;
        if x >= limit {
            continue;
        }

        queue!(out, cursor::MoveTo(x, line.y))?;
        for c in &line.chars {
            if c.width == 0 {
                continue;
            }
            let w = c.width.saturating_mul(scale);
            if x.saturating_add(w) > limit {
                break;
            }

            let is_cursor = render.cursor == Some((x, line.y));
            let (fg, bg) = if is_cursor {
                cursor_drawn = true;
                if c.text == "\u{21b5}" {
                    // The caret sits on the enter key: keep the symbol visible.
                    (c.fg, theme.caret)
                } else {
                    (theme.bg, theme.caret)
                }
            } else {
                (c.fg, c.bg)
            };

            queue!(
                out,
                SetForegroundColor(ccolor(fg)),
                SetBackgroundColor(ccolor(bg)),
                Print(osc66(&c.text, c.width, scale))
            )?;
            x = x.saturating_add(w);
        }
    }

    // Cursor at the end of a word/line: draw a scaled space with the caret
    // background instead of a glyph.
    if let Some((cx, cy)) = render.cursor {
        if !cursor_drawn
            && cx < limit
            && cx.saturating_add(scale) <= limit
            && cy >= area.y
            && cy < y_end
        {
            queue!(
                out,
                cursor::MoveTo(cx, cy),
                SetForegroundColor(ccolor(theme.bg)),
                SetBackgroundColor(ccolor(theme.caret)),
                Print(osc66(" ", 1, scale))
            )?;
        }
    }

    queue!(out, ResetColor, SetAttribute(Attribute::Reset))?;
    out.flush()
}

/// Lay out word-mode text at the requested scale. Returns `None` when the area
/// is too small.
pub fn layout_words(test: &TypingTest, area: Rect, theme: &Theme, scale: u16) -> Option<BigRender> {
    let scale = scale.max(1);
    let max_units = area.width / scale;
    let visible_lines = (area.height / scale) as usize;
    if max_units == 0 || visible_lines == 0 {
        return None;
    }

    let mut lines: Vec<Vec<BigChar>> = Vec::new();
    let mut current: Vec<BigChar> = Vec::new();
    let mut current_units: u16 = 0;
    let mut cursor_line: Option<usize> = None;
    let mut cursor_col: u16 = 0;

    for (idx, word) in test.words.iter().enumerate() {
        let (chars, word_cursor_units) = word_chars(word, theme);
        let word_width: u16 = chars.iter().map(|c| c.width).sum();
        let needed = if current_units > 0 {
            word_width.saturating_add(1)
        } else {
            word_width
        };

        if current_units > 0 && current_units.saturating_add(needed) > max_units {
            lines.push(std::mem::take(&mut current));
            current_units = 0;
        }

        if current_units > 0 {
            current.push(BigChar {
                text: " ".to_string(),
                width: 1,
                fg: theme.text_dim,
                bg: theme.bg,
            });
            current_units = current_units.saturating_add(1);
        }

        if idx == test.current_word && cursor_line.is_none() {
            cursor_line = Some(lines.len());
            cursor_col = current_units.saturating_add(word_cursor_units);
        }

        current_units = current_units.saturating_add(word_width);
        current.extend(chars);
    }

    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        return None;
    }

    let scroll = cursor_line
        .map(|line| line.saturating_sub(visible_lines.saturating_sub(1)))
        .unwrap_or(0);

    let visible: Vec<Vec<BigChar>> = lines.into_iter().skip(scroll).take(visible_lines).collect();

    let big_lines = visible
        .into_iter()
        .enumerate()
        .map(|(i, chars)| BigLine {
            x: area.x,
            y: area.y + (i as u16) * scale,
            chars,
        })
        .collect();

    let cursor = cursor_line.map(|line| {
        (
            area.x + cursor_col.saturating_mul(scale),
            area.y + ((line - scroll) as u16) * scale,
        )
    });

    Some(BigRender {
        area,
        lines: big_lines,
        cursor,
        scale,
    })
}

/// Lay out code-mode text at the requested scale. Long lines are clipped, like
/// the normal view.
pub fn layout_code(test: &TypingTest, area: Rect, theme: &Theme, scale: u16) -> Option<BigRender> {
    if test.code_lines.is_empty() {
        return None;
    }

    let mut scale = scale.max(1);
    let mut visible_lines = (area.height / scale) as usize;
    // Keep the current line and the next one visible. If the requested scale
    // cannot fit two lines, use the largest scale that can.
    if visible_lines < 2 && area.height >= 2 {
        scale = (area.height / 2).max(1);
        visible_lines = (area.height / scale) as usize;
    }
    if area.width < scale || visible_lines == 0 {
        return None;
    }

    let mut lines: Vec<Vec<BigChar>> = Vec::with_capacity(test.code_lines.len());
    for (line_idx, code_line) in test.code_lines.iter().enumerate() {
        let mut chars: Vec<BigChar> = Vec::new();

        let indent = code_line.indent.replace('\t', "    ");
        for ch in indent.chars() {
            push_char(&mut chars, ch, raw_width(ch), theme.sub, theme.bg);
        }

        let (content, _) = word_chars(&code_line.content, theme);
        chars.extend(content);

        if line_idx + 1 < test.code_lines.len() {
            push_char(&mut chars, '\u{21b5}', 1, theme.sub, theme.bg);
        }

        lines.push(chars);
    }

    let cursor_line = test.current_line.min(lines.len().saturating_sub(1));
    let code_line = &test.code_lines[cursor_line];
    let indent_units: u16 = code_line
        .indent
        .replace('\t', "    ")
        .chars()
        .map(raw_width)
        .sum();
    let (_, content_cursor) = word_chars(&code_line.content, theme);
    let cursor_col = indent_units.saturating_add(content_cursor);

    let scroll = cursor_line
        .saturating_sub(visible_lines.saturating_sub(2))
        .min(lines.len().saturating_sub(visible_lines));
    let visible: Vec<Vec<BigChar>> = lines.into_iter().skip(scroll).take(visible_lines).collect();

    let big_lines = visible
        .into_iter()
        .enumerate()
        .map(|(i, chars)| BigLine {
            x: area.x,
            y: area.y + (i as u16) * scale,
            chars,
        })
        .collect();

    Some(BigRender {
        area,
        lines: big_lines,
        cursor: Some((
            area.x + cursor_col.saturating_mul(scale),
            area.y + ((cursor_line - scroll) as u16) * scale,
        )),
        scale,
    })
}

/// Lay out the main result values, centered in their columns.
pub fn layout_stats(
    area: Rect,
    columns: &[Rect],
    values: &[String],
    theme: &Theme,
    scale: u16,
) -> Option<BigRender> {
    let scale = scale.max(1);
    if area.height < scale || area.width == 0 || values.len() > columns.len() {
        return None;
    }

    let mut lines = Vec::with_capacity(values.len());
    for (i, value) in values.iter().enumerate() {
        let column = columns[i];
        let chars: Vec<BigChar> = value
            .chars()
            .map(|ch| BigChar {
                text: ch.to_string(),
                width: raw_width(ch).max(1),
                fg: theme.main_color,
                bg: theme.bg,
            })
            .collect();
        let units: u16 = chars.iter().map(|c| c.width).sum();
        let base_width = column.width / scale;
        let offset = base_width.saturating_sub(units) / 2;

        lines.push(BigLine {
            x: column.x + offset.saturating_mul(scale),
            y: area.y,
            chars,
        });
    }

    Some(BigRender {
        area: Rect::new(area.x, area.y, area.width, scale),
        lines,
        cursor: None,
        scale,
    })
}

fn word_chars(word: &Word, theme: &Theme) -> (Vec<BigChar>, u16) {
    let mut out: Vec<BigChar> = Vec::new();
    let mut cursor_units: u16 = 0;
    let total = word.target.len().max(word.typed.len());

    for i in 0..total {
        let (ch, fg, bg) = if i < word.typed.len() {
            if i < word.target.len() {
                match word.states.get(i).copied().unwrap_or(CharState::Pending) {
                    CharState::Correct => (word.target[i], theme.correct, theme.bg),
                    CharState::Incorrect => (word.typed[i], theme.incorrect, theme.error_bg),
                    _ => (word.target[i], theme.text_dim, theme.bg),
                }
            } else {
                (word.typed[i], theme.extra, theme.error_bg)
            }
        } else {
            (word.target[i], theme.text_dim, theme.bg)
        };

        let width = raw_width(ch);
        if i < word.typed.len() {
            cursor_units = cursor_units.saturating_add(width);
        }
        push_char(&mut out, ch, width, fg, bg);
    }

    (out, cursor_units)
}

fn push_char(out: &mut Vec<BigChar>, ch: char, width: u16, fg: Color, bg: Color) {
    if width == 0 {
        if let Some(last) = out.last_mut() {
            last.text.push(ch);
            return;
        }
        // A leading combining mark has nothing to attach to.
        out.push(BigChar {
            text: ch.to_string(),
            width: 1,
            fg,
            bg,
        });
        return;
    }

    out.push(BigChar {
        text: ch.to_string(),
        width,
        fg,
        bg,
    });
}

fn raw_width(ch: char) -> u16 {
    UnicodeWidthChar::width(ch).unwrap_or(1) as u16
}

fn osc66(text: &str, width: u16, scale: u16) -> String {
    let safe: String = text
        .chars()
        .map(|c| if c == '\x1b' || c == '\x07' { ' ' } else { c })
        .collect();
    format!(
        "\x1b]66;s={}:w={};{}\x1b\\",
        scale.max(1),
        width.max(1),
        safe
    )
}

fn ccolor(color: Color) -> CColor {
    match color {
        Color::Reset => CColor::Reset,
        Color::Black => CColor::Black,
        Color::Red => CColor::DarkRed,
        Color::Green => CColor::DarkGreen,
        Color::Yellow => CColor::DarkYellow,
        Color::Blue => CColor::DarkBlue,
        Color::Magenta => CColor::DarkMagenta,
        Color::Cyan => CColor::DarkCyan,
        Color::Gray => CColor::Grey,
        Color::DarkGray => CColor::DarkGrey,
        Color::LightRed => CColor::Red,
        Color::LightGreen => CColor::Green,
        Color::LightYellow => CColor::Yellow,
        Color::LightBlue => CColor::Blue,
        Color::LightMagenta => CColor::Magenta,
        Color::LightCyan => CColor::Cyan,
        Color::White => CColor::White,
        Color::Rgb(r, g, b) => CColor::Rgb { r, g, b },
        Color::Indexed(i) => CColor::AnsiValue(i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_words_at_scale() {
        let test = TypingTest::new(vec!["hello".to_string(), "world".to_string()], None, None);
        let render = layout_words(&test, Rect::new(0, 0, 10, 10), &Theme::default(), 2).unwrap();
        assert_eq!(render.lines.len(), 2);
        assert_eq!(render.cursor, Some((0, 0)));
    }

    #[test]
    fn cursor_advances_with_typed_chars() {
        let mut test = TypingTest::new(vec!["hi".to_string()], None, None);
        test.type_char('h');
        let render = layout_words(&test, Rect::new(0, 0, 20, 6), &Theme::default(), 2).unwrap();
        assert_eq!(render.cursor, Some((2, 0)));
    }

    #[test]
    fn wide_chars_use_two_units() {
        let test = TypingTest::new(vec!["你好".to_string()], None, None);
        let render = layout_words(&test, Rect::new(0, 0, 20, 6), &Theme::default(), 2).unwrap();
        let widths: Vec<u16> = render.lines[0].chars.iter().map(|c| c.width).collect();
        assert_eq!(widths, vec![2, 2]);
    }

    #[test]
    fn code_layout_tracks_indent() {
        let test = TypingTest::new_code(vec!["fn main() {".to_string(), "    x".to_string()], None);
        let render = layout_code(&test, Rect::new(0, 0, 40, 10), &Theme::default(), 2).unwrap();
        assert_eq!(render.lines.len(), 2);
        assert_eq!(render.cursor, Some((0, 0)));
    }

    #[test]
    fn code_layout_keeps_next_line_visible() {
        let mut test = TypingTest::new_code(
            ["a", "b", "c", "d", "e", "f"]
                .iter()
                .map(|line| line.to_string())
                .collect(),
            None,
        );
        test.current_line = 4;

        let render = layout_code(&test, Rect::new(0, 0, 40, 10), &Theme::default(), 2).unwrap();
        assert_eq!(render.lines.len(), 5);
        assert_eq!(render.lines[3].chars[0].text, "e");
        assert_eq!(render.lines[4].chars[0].text, "f");
        assert_eq!(render.cursor, Some((0, 6)));
    }

    #[test]
    fn code_layout_shrinks_to_show_two_lines() {
        let mut test = TypingTest::new_code(
            ["a", "b", "c", "d", "e", "f"]
                .iter()
                .map(|line| line.to_string())
                .collect(),
            None,
        );
        test.current_line = 4;

        let render = layout_code(&test, Rect::new(0, 0, 40, 6), &Theme::default(), 4).unwrap();
        assert_eq!(render.scale, 3);
        assert_eq!(render.lines.len(), 2);
        assert_eq!(render.lines[0].chars[0].text, "e");
        assert_eq!(render.lines[1].chars[0].text, "f");
        assert_eq!(render.cursor, Some((0, 0)));
    }

    #[test]
    fn stats_are_centered_in_columns() {
        let cols = [
            Rect::new(0, 0, 20, 6),
            Rect::new(20, 0, 20, 6),
            Rect::new(40, 0, 20, 6),
            Rect::new(60, 0, 20, 6),
        ];
        let values = vec![
            "100".to_string(),
            "90".to_string(),
            "98.5%".to_string(),
            "80%".to_string(),
        ];
        let render =
            layout_stats(Rect::new(0, 0, 80, 6), &cols, &values, &Theme::default(), 2).unwrap();
        assert_eq!(render.lines.len(), 4);
        assert_eq!(render.lines[0].x, 6);
    }

    #[test]
    fn larger_scale_increases_line_spacing() {
        let test = TypingTest::new(vec!["a".to_string(), "b".to_string()], None, None);
        let render = layout_words(&test, Rect::new(0, 0, 6, 12), &Theme::default(), 3).unwrap();
        assert_eq!(render.scale, 3);
        assert_eq!(render.lines[1].y, 3);
        assert_eq!(render.lines[1].x, 0);
    }

    #[test]
    fn osc_uses_render_scale() {
        assert!(osc66("a", 1, 3).contains("s=3:w=1"));
        assert!(osc66("a", 1, 4).contains("s=4:w=1"));
    }
}
