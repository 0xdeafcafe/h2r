use super::backend::{CursorShape, View};
use crate::theme;
use dear_imgui_rs::{StyleColor, Ui};
use vt100::Color;

pub(super) fn draw(
    ui: &Ui,
    screen: &View<'_>,
    origin: [f32; 2],
    cell_size: [f32; 2],
    focused: bool,
) {
    let list = ui.get_window_draw_list();
    let font = ui.current_font();
    let [width, height] = cell_size;
    let highlight = ui.style_color(StyleColor::TextSelectedBg);
    let show_cursor = focused && (!screen.cursor_blink || ui.time() % 1.0 < 0.5);
    let text_ink = theme::ink(theme::TEXT);
    let paper = theme::ink(theme::CANVAS);
    let cursor_colour = colour(screen.cursor_colour, text_ink);
    let cursor_width = if screen.cursor_wide {
        2.0 * width
    } else {
        width
    };
    for row in 0..screen.rows {
        let selected = screen.selected_cols(row);
        let y = origin[1] + f32::from(row) * height;
        // Paint a wide glyph's continuation (including its background and
        // selection) before the leading cell draws the glyph over it.
        for col in (0..screen.cols).rev() {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            let text = cell.text.as_str();
            let x = origin[0] + f32::from(col) * width;
            if cell.inverse || cell.bg != Color::Default {
                let bg = if cell.inverse {
                    colour(cell.fg, text_ink)
                } else {
                    colour(cell.bg, paper)
                };
                list.add_rect([x, y], [x + width, y + height], bg)
                    .filled(true)
                    .build();
            }
            if selected.contains(&col) {
                list.add_rect([x, y], [x + width, y + height], highlight)
                    .filled(true)
                    .build();
            }
            let cursor = show_cursor && screen.cursor == Some((row, col));
            if text.is_empty() && !cell.underline && !cursor {
                continue;
            }
            let mut fg = if cell.inverse {
                colour(cell.bg, paper)
            } else {
                colour(cell.fg, text_ink)
            };
            if cell.dim {
                fg[3] *= 0.6;
            }
            if cursor && matches!(screen.cursor_shape, CursorShape::Block) {
                list.add_rect([x, y], [x + cursor_width, y + height], cursor_colour)
                    .filled(true)
                    .build();
                fg = if cell.inverse {
                    colour(cell.fg, text_ink)
                } else {
                    colour(cell.bg, paper)
                };
                // Keep the cursor glyph legible on an identically coloured cell.
                if fg == cursor_colour {
                    fg = if cursor_colour[0] + cursor_colour[1] + cursor_colour[2] > 1.5 {
                        theme::CURSOR_INK_DARK
                    } else {
                        theme::CURSOR_INK_LIGHT
                    };
                }
            }
            if !cell.wide_continuation && !text.is_empty() {
                if drawable(text, |c| font.is_glyph_in_font(c)) {
                    list.add_text([x, y], fg, text);
                    if cell.bold {
                        list.add_text([x + 0.7, y], fg, text);
                    }
                } else {
                    // The font has no glyph: one hollow box over the cell
                    // (two for a wide glyph), never Dear ImGui's "?".
                    let span = if screen.cell(row, col + 1).is_some_and(|c| c.wide_continuation) {
                        2.0
                    } else {
                        1.0
                    };
                    missing_box(&list, [x, y], [span * width, height], fg);
                }
            }
            if cell.underline {
                list.add_line([x, y + height - 1.0], [x + width, y + height - 1.0], fg)
                    .build();
            }
            if cursor {
                match screen.cursor_shape {
                    CursorShape::Block => {}
                    CursorShape::Bar => {
                        list.add_rect([x, y], [x + 1.5, y + height], cursor_colour)
                            .filled(true)
                            .build();
                    }
                    CursorShape::Underline => {
                        list.add_rect(
                            [x, y + height - 1.5],
                            [x + cursor_width, y + height],
                            cursor_colour,
                        )
                        .filled(true)
                        .build();
                    }
                }
            }
        }
    }
    // An unfocused terminal keeps its cursor as a hollow box, so the
    // prompt's place shows before a click gives it the keys.
    if !focused && let Some((row, col)) = screen.cursor {
        let (x, y) = (origin[0] + f32::from(col) * width, origin[1] + f32::from(row) * height);
        list.add_rect([x + 0.5, y + 0.5], [x + cursor_width - 0.5, y + height - 0.5], theme::ink(theme::DIM)).build();
    }
}

/// Whether every scalar of a cell's text can be drawn. Control characters
/// and spaces need no glyph.
fn drawable(text: &str, has: impl Fn(char) -> bool) -> bool {
    text.chars().all(|c| c.is_control() || c.is_whitespace() || has(c))
}

fn missing_box(list: &dear_imgui_rs::DrawListMut<'_>, at: [f32; 2], size: [f32; 2], fg: [f32; 4]) {
    let inset = (size[1] * 0.2).round();
    list.add_rect(
        [at[0] + 1.0, at[1] + inset],
        [at[0] + size[0] - 1.0, at[1] + size[1] - inset],
        fg,
    )
    .build();
}

fn colour(value: Color, default: [f32; 4]) -> [f32; 4] {
    const ANSI: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 49, 49],
        [13, 188, 121],
        [229, 229, 16],
        [36, 114, 200],
        [188, 63, 188],
        [17, 168, 205],
        [229, 229, 229],
        [102, 102, 102],
        [241, 76, 76],
        [35, 209, 139],
        [245, 245, 67],
        [59, 142, 234],
        [214, 112, 214],
        [41, 184, 219],
        [255, 255, 255],
    ];
    let rgb = match value {
        Color::Default => return default,
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Idx(n @ 0..=15) => ANSI[usize::from(n)],
        Color::Idx(n @ 16..=231) => {
            let levels = [0, 95, 135, 175, 215, 255];
            let n = usize::from(n - 16);
            [levels[n / 36], levels[n / 6 % 6], levels[n % 6]]
        }
        Color::Idx(n) => [8 + (n - 232) * 10; 3],
    };
    [
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
        1.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::drawable;

    #[test]
    fn a_cell_with_a_missing_glyph_is_not_drawable() {
        let has = |c: char| c != '\u{E0B0}';
        assert!(drawable("a", has));
        assert!(drawable("", has));
        assert!(drawable(" ", has));
        assert!(!drawable("\u{E0B0}", has));
        assert!(!drawable("e\u{E0B0}", has));
    }
}
