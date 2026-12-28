//! The selected controller, its comparison table and the button inspector.
//! The icon sheet belongs to the open source. Package edits only invalidate
//! the small pictures, never the source files.
use std::collections::HashMap;
use std::sync::Arc;

use content::controls::BUTTONS;
use font::icons::BUTTON_UNITS;

use crate::app::controls::glyphs;
use crate::app::glyph_set::GameGlyphs;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::Shown;
use crate::ui::kit::control_tiles::{Action, Board, Part, Prompt, Tile};
use crate::ui::screens::glyphs::Icons;
use crate::ui::shell::Cx;

const ORDER: [usize; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 14, 15, 16, 17, 8, 9, 10, 11, 12, 13];
const CACHE: &str = "controls/buttons/";

#[derive(Default)]
pub(super) struct Buttons {
    frame: Option<usize>,
    opened: Option<(String, u64)>,
    icons: Icons,
    font: Option<GameGlyphs>,
    revision: u64,
    pictures: HashMap<(usize, usize, bool), Result<Arc<Picture>, String>>,
    words: HashMap<&'static str, Arc<Picture>>,
}

fn upload(cx: &mut Cx<'_, '_>, key: &str, art: &Arc<Picture>) -> Option<Shown> {
    let texture = cx.studio.map_list.picture(cx.gpu, key, art)?;
    Some((texture, [art.width, art.height]))
}

impl Buttons {
    fn sync(&mut self, cx: &mut Cx<'_, '_>) {
        // Do not free a texture while another pane still has it in its
        // draw list. An edit this frame becomes visible on the next.
        if self.frame.replace(cx.ui.frame_count()) == Some(cx.ui.frame_count()) {
            return;
        }
        self.icons.sync(cx.app);
        let source_changed = if let Some(sheet) = self.icons.sheet_picture() {
            self.opened = None;
            self.font.as_ref().is_none_or(|f| !Arc::ptr_eq(&f.sheet, sheet))
        } else {
            let opened = cx.app.font_edit.open.as_ref().map(|f| (f.name.clone(), f.rev));
            let changed = self.opened != opened || opened.is_none() && self.font.is_some();
            self.opened = opened;
            changed
        };
        if source_changed {
            self.font =
                if self.opened.is_some() { cx.app.controls_glyphs().ok() } else { self.icons.sheet(cx).map(|s| s.glyphs.clone()) };
            self.words.clear();
            if let Some(sheet) = &self.font {
                const WORDS: [&str; 6] = [" SELECT  ", " BACK  ", " CLEAR FILTERS", "Hold ", " to pick up ", " to swap for "];
                if let Some(bytes) = cx.app.controls_words_font(&sheet.font, &WORDS.concat())
                    && let Ok(font) = font::Font::parse(&bytes)
                {
                    for words in WORDS {
                        if let Ok(pic) = crate::app::font_edit::line_in(&font, words) {
                            self.words.insert(words, Arc::new(pic));
                        }
                    }
                }
                // The weapon outline from the user's own HUD font.
                if let Some(pic) = sheet.cell_picture(0xe112) {
                    self.words.insert("SMG", Arc::new(pic));
                }
            }
        }
        if source_changed || self.revision != cx.app.controls.revision {
            self.revision = cx.app.controls.revision;
            cx.studio.map_list.forget(cx.gpu, CACHE);
            self.pictures.clear();
        }
    }

    fn image(&mut self, cx: &mut Cx<'_, '_>, set: usize, unit: usize, menu: bool) -> Result<Shown, String> {
        let menu = menu && set == 3 && unit == 1;
        let key = (set, unit, menu);
        let art = self
            .pictures
            .entry(key)
            .or_insert_with(|| glyphs::picture(&cx.app.controls.sets, set, unit, self.font.as_ref(), menu).map(Arc::new));
        let art = art.as_ref().map_err(|why| why.clone())?;
        upload(cx, &format!("{CACHE}{set}-{unit}-{menu}"), art).ok_or_else(|| "The picture could not be displayed.".to_owned())
    }

    pub(super) fn thumbnail(&mut self, cx: &mut Cx<'_, '_>, set: usize) -> Option<Shown> {
        self.sync(cx);
        let unit = match set {
            1 => 4,
            3 => 2,
            5 => 12,
            n if n >= BUTTONS.len() => cx.app.controls.unit,
            _ => 0,
        };
        self.image(cx, set, unit, false).ok()
    }

    fn tile(&mut self, cx: &mut Cx<'_, '_>, set: usize, unit: usize) -> Tile<'static> {
        let code = BUTTON_UNITS[unit].0;
        let fallback = glyphs::missing(&cx.app.controls.sets, set, unit);
        let image = self.image(cx, set, unit, false);
        let note = match &image {
            Ok((_, [w, h])) => {
                format!("U+{code:04X} · {w} × {h} px{}", if fallback { " · Uses Xbox until you add a picture" } else { "" })
            }
            Err(why) => format!("U+{code:04X} · {why}"),
        };
        Tile { name: glyphs::name(unit), note, art: image.ok(), fallback }
    }

    fn prompts(&mut self, cx: &mut Cx<'_, '_>, set: usize) -> [Prompt<'static>; 3] {
        let cover = cx.app.controls_backdrop().cloned().and_then(|pic| upload(cx, "controls/pickup", &pic));
        let mut button = |n, menu| Part { art: self.image(cx, set, n, menu).ok(), words: glyphs::name(n) };
        let buttons = [button(0, true), button(1, true), button(2, true), button(2, false), button(2, false)];
        let [a, b, x, pick, swap] = buttons;
        let mut words =
            |s: &'static str| Part { art: self.words.get(s).and_then(|pic| upload(cx, &format!("controls/text/{s}"), pic)), words: s };
        [
            Prompt { parts: vec![a, words(" SELECT  "), b, words(" BACK  "), x, words(" CLEAR FILTERS")], backdrop: None },
            Prompt { parts: vec![words("Hold "), pick, words(" to pick up "), words("SMG")], backdrop: cover },
            Prompt { parts: vec![words("Hold "), swap, words(" to swap for "), words("SMG")], backdrop: None },
        ]
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, side: bool) {
        self.sync(cx);
        let ui = cx.ui;
        let desk = &cx.app.controls;
        let names = desk.button_names();
        let sets: Vec<_> = names.iter().map(String::as_str).collect();
        let (set, unit) = (desk.button, desk.unit);
        if set >= sets.len() || unit >= ORDER.len() {
            return;
        }
        let board =
            Board { sets: &sets, set, unit, compare: desk.compare, order: &ORDER, listening: desk.listening, stock: BUTTONS.len() };
        let hit = if side {
            let physical =
                set.checked_sub(BUTTONS.len()).and_then(|i| desk.sets.buttons.get(i)).map_or(unit, |s| s.mapping[unit] as usize);
            let tile = self.tile(cx, set, unit);
            board.inspect(ui, cx.room, &tile, glyphs::name(physical))
        } else {
            let mut tiles = Vec::new();
            for i in 0..if board.compare { sets.len() } else { 1 } {
                let col = if board.compare { i } else { set };
                tiles.extend((0..ORDER.len()).map(|n| self.tile(cx, col, n)));
            }
            let keys = cx.focused && super::bare(ui);
            board.draw(ui, cx.room, keys, &tiles, &self.prompts(cx, set))
        };
        if hit.hover.is_some() {
            cx.app.controls.hover = hit.hover;
            cx.app.controls.over_picture = side;
        }
        match hit.action {
            Some(Action::Pick(button, unit)) => {
                cx.app.controls.button = button;
                cx.app.controls.unit = unit;
            }
            Some(Action::Replace) => cx.app.controls_replace(),
            Some(Action::Copy(i)) => cx.app.controls_copy(i),
            Some(Action::Clear) => cx.app.controls_clear(),
            Some(Action::Listen) => cx.app.controls_listen(),
            Some(Action::Cancel) => cx.app.controls_cancel(),
            None => (),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_button_is_present_once() {
        let mut units = super::ORDER;
        units.sort_unstable();
        assert_eq!(units, std::array::from_fn(|i| i));
    }
}
