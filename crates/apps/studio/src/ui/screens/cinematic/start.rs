//! How a cinematic starts: the cards over the picture while there is
//! nothing in it.

use super::{act, own, stage};
use crate::app::cinematics::authored::{self, Edit, Template};
use crate::app::{App, CinematicAction};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;
use crate::ui::shell::Cx;

const WIDE: f32 = 400.0;

/// What a card starts with. The last brings in a camera from a file.
const CARDS: [(&str, Option<Template>, Icon, &str, &str, &str); 5] = [
    ("cine-start-one", Some(Template::Establishing), Icon::Camera, "One shot", "Holds what you see in the level now, for 3 seconds", "Puts a camera where you are and a shot from it"),
    ("cine-start-two", Some(Template::TwoShot), Icon::Players, "Two people talking", "A shot, then one from the other side", "Two cameras on what you see, one from each side, and a shot from each"),
    ("cine-start-round", Some(Template::Orbit), Icon::Repeat, "Round a thing", "Four points round it, 2 seconds each", "The camera goes round what is in the middle of the picture"),
    ("cine-start-empty", Some(Template::Empty), Icon::New, "Nothing", "Add shots from the timeline", "Starts with an empty timeline"),
    ("cine-start-jma", None, Icon::Download, "Bring in a camera", "JMA from another tool, or drop it here", "Reads a camera that was animated in another tool as one shot"),
];

#[derive(Default)]
pub(super) struct Start {
    /// The empty cinematic that is to stay as it is.
    left: Option<String>,
    /// The one being made is.
    leave: bool,
}

impl Start {
    /// Whether the cards are up: a new one was asked for, none is shown, or
    /// the one that is has nothing in it.
    pub(super) fn shows(&self, app: &App) -> bool {
        let tool = &app.cinematics;
        if !app.session.is_open() || super::game::captured(app) {
            return false;
        }
        tool.authored.form.is_some() || tool.row().is_none() || own(app).is_some_and(|(doc, _)| authored::empty(doc) && self.left.as_ref() != Some(&doc.script))
    }

    /// Take the new one that is to stay empty, now it is there.
    pub(super) fn follow(&mut self, app: &App) {
        if self.leave
            && let Some((doc, _)) = own(app)
            && authored::empty(doc)
        {
            self.left = Some(doc.script.clone());
            self.leave = false;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        let asked = cx.app.cinematics.authored.form.is_some();
        let wide = WIDE.min(w - 2.0 * space::WORD).max(1.0);
        let step = PICTURE_ROW + space::ICON;
        let foot = if asked { size::BUTTON + space::WORD } else { 0.0 };
        let tall = size::ROW + space::WORD + step * CARDS.len() as f32 + foot;
        let left = (x + (w - wide) * 0.5).round();
        let mut at = (y + ((h - tall) * 0.5).max(space::WORD)).round();
        ui.set_cursor_screen_pos([left - space::WORD, at - space::WORD]);
        bar::glass(ui, [wide + 2.0 * space::WORD, tall + 2.0 * space::WORD]);
        let head = "How does it start?";
        let head_w = ui.calc_text_size(head)[0];
        touch::text(ui, &theme::paint(), (left + (wide - head_w) * 0.5).round(), at, size::ROW, wide, t::TEXT, head);
        at += size::ROW + space::WORD;
        for (id, template, icon, name, note, does) in CARDS {
            ui.set_cursor_screen_pos([left, at]);
            let off = (template.is_none() && !cx.studio.dialogs).then_some("There is no file dialog here: cine.shot.import takes the path");
            let card = Card { id, tip: Tip::new(name, does), note, picture: None, icon, selected: false, off };
            if card.row(ui, wide).clicked {
                self.begin(cx, template);
            }
            at += step;
        }
        if asked {
            ui.set_cursor_screen_pos([left, at + space::ICON]);
            if Button::new("cine-start-close", "Not now", "Goes back to the one that was shown").width(wide).show(ui) {
                cx.actions.push(act(CinematicAction::NewForm(None)));
            }
        }
    }

    fn begin(&mut self, cx: &mut Cx<'_, '_>, template: Option<Template>) {
        // The empty one that is shown is filled. Otherwise it is a new one.
        let fill = cx.app.cinematics.authored.form.is_none().then(|| own(cx.app).map(|(doc, _)| doc.script.clone())).flatten();
        let Some(template) = template else {
            return bring(cx);
        };
        if let Some(script) = fill {
            if template == Template::Empty {
                self.left = Some(script);
            } else {
                let camera = stage::level_view(cx.app);
                let edit = Edit::Fill { template, eye: camera.eye(), forward: camera.forward() };
                cx.actions.push(act(CinematicAction::Author { name: None, edit }));
            }
            return;
        }
        let title = cx.app.cinematic_free_title();
        // Asked for with nothing in it: the cards do not come back.
        self.leave = template == Template::Empty;
        cx.actions.push(act(CinematicAction::New { title, template }));
    }
}

/// Asks for a camera's file, which comes in as a shot of the cinematic shown,
/// or of a new one when one is asked for or none of the package's is shown.
#[cfg(feature = "native")]
pub(super) fn bring(cx: &mut Cx<'_, '_>) {
    let new = cx.app.cinematics.authored.form.is_some();
    if let Some(file) = jma() {
        cx.actions.extend(cx.app.cinematic_bring(file, new));
    }
}

/// The page's picker answers later (`app/browser/cinematics.rs`).
#[cfg(not(feature = "native"))]
pub(super) fn bring(cx: &mut Cx<'_, '_>) {
    cx.app.ask_camera();
}

#[cfg(feature = "native")]
fn jma() -> Option<std::path::PathBuf> {
    crate::ui::file_dialog::FileDialog::new().set_title("Bring in a camera").add_filter("Camera animation", &["jma", "JMA"]).pick_file()
}
