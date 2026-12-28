//! Sources for the Controls page that differ by host. The live page also
//! follows the browser's disc font table through the shared string sheet.
use crate::app::App;
use crate::app::glyph_set::GameGlyphs;
use crate::app::map_pack::Picture;
use std::sync::Arc;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn controls_glyphs(&self) -> Result<GameGlyphs, String> {
        #[cfg(feature = "native")]
        if let Some(origin) = self.font_origin() {
            return GameGlyphs::load(&origin);
        }
        self.font_edit
            .open
            .as_ref()
            .and_then(|f| GameGlyphs::of(&f.name, &f.bytes))
            .ok_or_else(|| "Open a game font with button pictures.".into())
    }

    pub(crate) fn controls_backdrop(&self) -> Option<&Arc<Picture>> {
        #[cfg(feature = "native")]
        {
            self.halo2_card("coagulation").and_then(|card| card.picture.as_ref())
        }
        #[cfg(not(feature = "native"))]
        {
            None
        }
    }

    /// The font a prompt's `words` are drawn in: the buttons' own font
    /// `name`, or the game's HUD font when that one has buttons and no
    /// letters.
    pub(crate) fn controls_words_font(&mut self, name: &str, words: &str) -> Option<Vec<u8>> {
        let draws = |bytes: &Vec<u8>| font::Font::parse(bytes).is_ok_and(|f| words.encode_utf16().all(|unit| f.has_glyph(unit)));
        let own = self.controls_font_bytes(name).filter(draws);
        own.or_else(|| self.controls_hud_font().and_then(|name| self.controls_font_bytes(&name)).filter(draws))
    }

    /// The file of the font the HUD writes in, by the game's font table.
    fn controls_hud_font(&mut self) -> Option<String> {
        const HUD: usize = 6;
        #[cfg(feature = "native")]
        if let Some(origin) = self.font_origin() {
            let listed = crate::app::font_edit::list(&origin).ok()?;
            return listed.into_iter().find(|f| f.slots.contains(&HUD)).map(|f| f.name);
        }
        #[cfg(all(not(feature = "native"), feature = "web-screens"))]
        if let Some(fonts) = self.ui_screens.fonts() {
            return fonts.table.get(HUD).cloned();
        }
        None
    }

    fn controls_font_bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        #[cfg(feature = "native")]
        if let Some(origin) = self.font_origin() {
            return crate::app::font_edit::read(&origin, name).ok();
        }
        #[cfg(all(not(feature = "native"), feature = "web-screens"))]
        if let Some(fonts) = self.ui_screens.fonts() {
            return fonts.files().find(|(n, _)| *n == name).map(|(_, bytes)| bytes.to_vec());
        }
        self.font_edit.open.as_ref().filter(|f| f.name == name).map(|f| f.bytes.clone())
    }
}

/// The same default keyboard as Studio's play window.
#[cfg(any(feature = "native", feature = "web-screens"))]
pub(crate) fn keyboard(menu: bool) -> font::icons::KeyLabels {
    #[cfg(feature = "native")]
    use boot::icons;
    #[cfg(not(feature = "native"))]
    use game_core::icons;
    let mut keys = icons::key_labels(&input::bindings::Bindings::default());
    if menu {
        keys.extend(icons::menu_key_labels());
    }
    keys
}

// The small browser build omits game-core, including its label helpers.
#[cfg(not(any(feature = "native", feature = "web-screens")))]
pub(crate) fn keyboard(menu: bool) -> font::icons::KeyLabels {
    use Button::*;
    use font::icons::{self, BUTTON_UNITS, Button, KeyIcon, MouseIcon};
    BUTTON_UNITS
        .into_iter()
        .map(|(_, button)| {
            let icon = match button {
                RightTrigger => KeyIcon::Mouse(MouseIcon::Left),
                RightStick => KeyIcon::Mouse(MouseIcon::Move),
                RightStickClick => KeyIcon::Mouse(MouseIcon::Right),
                key => KeyIcon::Key(icons::key_label(match key {
                    A => "space",
                    B if menu => "escape",
                    B => "v",
                    X => "e",
                    Y => "q",
                    Black => "f",
                    White => "r",
                    LeftTrigger => "g",
                    DpadUp => "arrowup",
                    DpadDown => "arrowdown",
                    DpadLeft => "arrowleft",
                    DpadRight => "arrowright",
                    Start => "escape",
                    Back => "tab",
                    LeftStick => "wasd",
                    LeftStickClick => "controlleft",
                    _ => unreachable!(),
                })),
            };
            (button, icon)
        })
        .collect()
}
