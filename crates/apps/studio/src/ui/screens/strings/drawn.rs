//! Words as the game draws them: its icons, which a string holds as
//! characters of their own, are the pictures of its font
//! (`app::glyph_set`).

use dear_imgui_rs::{TextureId, Ui};

use crate::app::App;
use crate::app::font_edit::Origin;
use crate::app::glyph_set::{self, GameGlyphs, Run};
use crate::theme;
use crate::ui::kit::icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, mid, scroll, text, touch};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

/// An icon to pick, and how many stand side by side.
const CELL: f32 = 28.0;
const ACROSS: usize = 12;
/// Rows of them seen at once.
const ROWS: f32 = 9.0;

/// The icons of the game's font, read once for each disc or folder.
#[derive(Default)]
pub(super) struct Icons {
    read: Option<(Option<Origin>, Result<GameGlyphs, String>)>,
}

impl Icons {
    pub(super) fn sync(&mut self, app: &App) {
        let origin = app.font_origin();
        if self.read.as_ref().is_some_and(|(of, _)| *of == origin) {
            return;
        }
        let glyphs = match &origin {
            Some(origin) => GameGlyphs::load(origin),
            None => Err("Open a disc or a folder of maps to see the game's icons".to_owned()),
        };
        self.read = Some((origin, glyphs));
    }

    /// The icons with their picture on the graphics card, if there are any.
    pub(super) fn sheet(&self, cx: &mut Cx<'_, '_>) -> Option<Sheet<'_>> {
        let glyphs = self.read.as_ref()?.1.as_ref().ok()?;
        let picture = cx.studio.map_list.picture(cx.gpu, "text-glyphs", &glyphs.sheet)?;
        Some(Sheet { glyphs, picture })
    }

    /// Why there are none.
    pub(super) fn why(&self) -> &str {
        match &self.read {
            Some((_, Err(why))) => why,
            _ => "The game's icons did not load",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sheet<'a> {
    glyphs: &'a GameGlyphs,
    picture: TextureId,
}

/// One line of `words` down the middle of a row `h` tall from `at`, cut to
/// `room`. An icon the font has no picture of is an empty box.
pub(super) fn words(ui: &Ui, sheet: Option<Sheet<'_>>, [x, y]: [f32; 2], h: f32, room: f32, ink: [f32; 4], words: &str) {
    let dl = theme::paint();
    let side = theme::FONT_SIZE.ceil() + 2.0;
    let top = mid(y, h, side);
    let end = x + room;
    let mut x = x;
    for run in glyph_set::runs(words) {
        match run {
            Run::Text(part) => {
                let cut = ui.calc_text_size(part)[0] > end - x;
                x += text(ui, &dl, x, y, h, end - x, ink, part);
                if cut {
                    return;
                }
            }
            Run::Icon(unit) => {
                if x + side > end {
                    return;
                }
                match sheet.and_then(|s| s.glyphs.uv(unit).map(|uv| (s.picture, uv))) {
                    Some((picture, (from, to))) => icon::part(ui, picture, [x, top], [x + side, top + side], from, to),
                    None => line(&dl, [x + 2.0, top + 2.0], [x + side - 2.0, top + side - 2.0], t::DIM),
                }
                x += side + 1.0;
            }
        }
    }
}

/// Every icon there is, to pick one of.
pub(super) fn pick(ui: &Ui, sheet: Option<Sheet<'_>>, why: &str) -> Option<u16> {
    let wide = ACROSS as f32 * CELL + space::EDGE + size::ICON;
    let Some(sheet) = sheet else {
        scroll(ui, "##string-icons-none", [wide, size::ROW + 2.0 * space::ICON], || words_in(ui, why));
        return None;
    };
    let units = &sheet.glyphs.units;
    let rows = units.len().div_ceil(ACROSS);
    let mut picked = None;
    scroll(ui, "##string-icons", [wide, (rows as f32).min(ROWS) * CELL], || {
        let [left, top] = ui.cursor_screen_pos();
        for (n, unit) in units.iter().enumerate() {
            let at = [left + (n % ACROSS) as f32 * CELL, top + (n / ACROSS) as f32 * CELL];
            ui.set_cursor_screen_pos(at);
            let says = glyph_set::describe(*unit);
            let on = touch(ui, &format!("##string-icon-{unit:04x}"), [CELL, CELL], &Tip::new(&says, "Puts it in the words, at the cursor"));
            let dl = theme::paint();
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
            if let Some((from, to)) = sheet.glyphs.uv(*unit) {
                icon::part(ui, sheet.picture, on.min.map(|v| v + 2.0), on.max.map(|v| v - 2.0), from, to);
            }
            on.ring(ui, &dl, false);
            if on.clicked {
                picked = Some(*unit);
            }
        }
    });
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}
