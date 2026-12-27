//! Words as the game draws them: its icons, which a string holds as
//! characters of their own, are the pictures of its font
//! (`app::glyph_set`).

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

use crate::app::App;
#[cfg(feature = "native")]
use crate::app::font_edit::Origin;
use crate::app::glyph_set::{self, GameGlyphs, Run, Token};
use crate::app::map_pack::Picture;
use crate::theme;
use crate::ui::kit::icon;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{fill, mid, text};
use crate::ui::shell::Cx;

/// What the icons are read from: a disc or a folder of maps.
#[cfg(feature = "native")]
type Of = Option<Origin>;
/// The fonts the disc's table names.
#[cfg(not(feature = "native"))]
type Of = (u32, Vec<String>);

/// The icons of the game's font, read once for each disc or folder.
#[derive(Default)]
pub(super) struct Icons {
    read: Option<(Of, Result<GameGlyphs, String>)>,
}

impl Icons {
    /// Read them, once the page has the disc's fonts.
    #[cfg(all(not(feature = "native"), feature = "web-screens"))]
    pub(super) fn sync(&mut self, app: &mut App) {
        let disc = app.start.discs;
        let Some(fonts) = app.ui_screens.fonts() else {
            self.read = None;
            return;
        };
        if self.read.as_ref().is_none_or(|((was, table), _)| *was != disc || *table != fonts.table) {
            let best = GameGlyphs::best(fonts.files().map(|(name, bytes)| GameGlyphs::of(name, bytes)));
            self.read = Some(((disc, fonts.table.clone()), best));
        }
    }

    #[cfg(not(any(feature = "native", feature = "web-screens")))]
    pub(super) fn sync(&mut self, _app: &mut App) {}

    #[cfg(feature = "native")]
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

    /// All of them on one sheet, if there are any.
    pub(super) fn sheet_picture(&self) -> Option<&Arc<Picture>> {
        Some(&self.read.as_ref()?.1.as_ref().ok()?.sheet)
    }

    /// The one of `unit` alone.
    pub(super) fn one(&self, unit: u16) -> Option<Picture> {
        self.read.as_ref()?.1.as_ref().ok()?.picture(unit)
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
    pub(super) glyphs: &'a GameGlyphs,
    pub(super) picture: TextureId,
}

/// One line of `words` down the middle of a row `h` tall from `at`, cut to
/// `room`. What the game writes in as it draws is a word on a plate, and the
/// button of an action the one it is on. Without the font's pictures an icon
/// is its name.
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
                // The places of a line, which draw nothing.
                if (0xe405..=0xe407).contains(&unit) {
                    continue;
                }
                let shown = match glyph_set::token(unit) {
                    Some(Token::Button(button, _)) => button,
                    _ => unit,
                };
                if let Some((sheet, (from, to))) = sheet.and_then(|s| Some((s, s.glyphs.uv(shown)?))) {
                    let wide = (side * sheet.glyphs.shape(shown)).round();
                    if x + wide > end {
                        return;
                    }
                    icon::part(ui, sheet.picture, [x, top], [x + wide, top + side], from, to);
                    x += wide + 1.0;
                    continue;
                }
                let said = plate(shown);
                let wide = ui.calc_text_size(&said)[0].ceil() + space::WORD;
                if x + wide > end {
                    return;
                }
                fill(&dl, [x, top], [x + wide, top + side], t::BUTTON);
                text(ui, &dl, x + (space::WORD * 0.5).floor(), y, h, wide, ink, &said);
                x += wide + 2.0;
            }
        }
    }
}

/// What stands for `unit` where there is no picture of it.
fn plate(unit: u16) -> String {
    match (glyph_set::token(unit), glyph_set::name_of(unit)) {
        (Some(Token::Words(what)), _) => what.to_owned(),
        (_, Some(name)) => name.strip_suffix(" button").unwrap_or(name).to_owned(),
        _ => format!("{unit:X}"),
    }
}
