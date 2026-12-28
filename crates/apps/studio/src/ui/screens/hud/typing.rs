//! The words of a text, typed over the picture where they stand. Those of the
//! game's menus and HUDs are drafts of their string in the language that is
//! typed (`App::menus_type`), and show in every picture as they are typed.
//! Those of a screen of ours are its file's.

use dear_imgui_rs::Key;

use super::Facts;
use crate::app::Action;
use crate::app::glyph_set;
use crate::app::menus::texts::{Text, language_name};
use crate::app::pieces::{Front, Piece};
use crate::app::ui_screens::edit::EditAction;
use crate::ui::kit::field::{TextField, returned};
use crate::ui::kit::flat::View;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

const POPUP: &str = "##hud-typing";
/// How wide the field is at the least and at the most.
const WIDE: [f32; 2] = [280.0, 520.0];

struct On {
    piece: String,
    /// The string it is, of the game's own.
    text: Option<Text>,
    /// What it said, and what is typed, as the field shows them.
    was: String,
    typed: String,
}

#[derive(Default)]
pub(super) struct Typing {
    /// The box of the piece picked, in the picture's pixels.
    pub at: Option<[f32; 4]>,
    on: Option<On>,
    /// The field is to open, and to have the keyboard.
    asked: bool,
}

impl Typing {
    /// Types over `p`. False for a piece whose words are changed elsewhere.
    pub(super) fn open(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, p: &Piece) -> bool {
        if f.off().is_some() {
            return false;
        }
        let (text, words) = match (&f.front, &p.text) {
            (Front::Ours(_), Some(words)) => (None, words.clone()),
            (Front::Menu(_) | Front::Hud(_), Some(_)) if cfg!(feature = "native") => {
                let Some(text) = cx.app.menus_text(&f.front, &p.id) else { return false };
                let words = text.words[cx.app.menus.language as usize].clone().unwrap_or_default();
                (Some(text), words)
            }
            _ => return false,
        };
        let was = glyph_set::to_tokens(&words);
        self.on = Some(On { piece: p.id.clone(), text, typed: was.clone(), was });
        self.asked = true;
        true
    }

    /// The field, while it is open, over the piece in the picture that `view`
    /// shows from `corner`.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, view: &View, corner: [f32; 2]) {
        let ui = cx.ui;
        let (Some(on), Some(at)) = (&mut self.on, self.at) else { return };
        let first = std::mem::take(&mut self.asked);
        if first {
            menu::open_here(ui, POPUP);
        }
        let (a, b) = view.on_screen(corner, cx.room, &at);
        let wide = (b[0] - a[0] + 2.0 * space::EDGE).clamp(WIDE[0], WIDE[1]);
        let mut done = false;
        match menu::over(ui, POPUP, [a[0] - space::EDGE, a[1] - space::ICON], wide) {
            Some(_over) => {
                let language = cx.app.menus.language;
                let name = if on.text.is_some() { language_name(language) } else { "Words" };
                let tip = Tip::new(name, "What it says. Return keeps it, Escape puts it back");
                if first {
                    ui.set_keyboard_focus_here();
                }
                let room = ui.content_region_avail()[0];
                let changed = TextField::new("hud-typing-words", tip, "Type the words", room).select_all().show(ui, &mut on.typed);
                let escape = ui.is_key_pressed(Key::Escape);
                if escape {
                    on.typed.clone_from(&on.was);
                }
                done = escape || returned(ui);
                if changed || escape {
                    type_in(cx, on);
                }
                words_in(ui, &if on.text.is_some() { format!("In {name}. Return keeps it, Escape puts it back") } else { "Return keeps it, Escape puts it back".to_owned() });
                if done {
                    ui.close_current_popup();
                }
            }
            // It was closed by a press beside it, which keeps what was typed.
            None if !first => done = true,
            None => {}
        }
        if done && let Some(on) = self.on.take() {
            if on.text.is_none() && on.typed != on.was && matches!(f.front, Front::Ours(_)) {
                let text = glyph_set::from_tokens(&on.typed);
                cx.actions.push(Action::UiEdit(EditAction::SetText { id: on.piece, text }));
            }
            #[cfg(feature = "native")]
            cx.app.string_drafts.seal();
        }
    }
}

/// The string says what is typed from now on.
#[cfg(feature = "native")]
fn type_in(cx: &mut Cx<'_, '_>, on: &On) {
    if let Some(text) = &on.text {
        let language = cx.app.menus.language;
        cx.app.menus_type(text, language, &glyph_set::from_tokens(&on.typed));
    }
}

/// The browser has no package to write a string to.
#[cfg(not(feature = "native"))]
fn type_in(_: &mut Cx<'_, '_>, _: &On) {}
