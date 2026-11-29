use crate::theme;
use dear_imgui_rs::Ui;
use vt100::{Color, Screen};

pub(super) fn draw(ui: &Ui, screen: &Screen, cell_size: [f32; 2], focused: bool) {
    let origin = ui.cursor_screen_pos();
    let list = ui.get_window_draw_list();
    let (rows, cols) = screen.size();
    let [width, height] = cell_size;
    let cursor = screen.cursor_position();
    for row in 0..rows {
        let y = origin[1] + f32::from(row) * height;
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            let x = origin[0] + f32::from(col) * width;
            let mut fg = colour(cell.fgcolor(), theme::TEXT);
            let mut bg = colour(cell.bgcolor(), theme::PANEL);
            if cell.inverse() {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.dim() {
                fg[3] = 0.6;
            }
            if cell.inverse() || cell.bgcolor() != Color::Default {
                list.add_rect([x, y], [x + width, y + height], bg)
                    .filled(true)
                    .build();
            }
            if cell.has_contents() {
                list.add_text([x, y], fg, cell.contents());
                if cell.bold() {
                    list.add_text([x + 0.7, y], fg, cell.contents());
                }
            }
            if cell.underline()
                || (focused
                    && cursor == (row, col)
                    && !screen.hide_cursor()
                    && screen.scrollback() == 0)
            {
                list.add_line([x, y + height - 1.0], [x + width, y + height - 1.0], fg)
                    .build();
            }
        }
    }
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
