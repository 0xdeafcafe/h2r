//! How a new clip starts: the cards over him while no bone has a key.

use super::clips::{Clips, NO_DIALOG};
use super::{CLIPS, bring, nothing_keyed};
use crate::app::App;
use crate::app::anim::bench::Showing;
use crate::ui::kit::card::{Card, CHOICE};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch;
use crate::ui::kit::words;
use crate::ui::shell::Cx;

const WIDE: f32 = 400.0;
const PREVIEW: f32 = 340.0;
pub(super) const TIMELINE: f32 = 208.0;

pub(super) fn split(room: [f32; 2]) -> f32 {
    PREVIEW.min((room[0] - WIDE - 2.0 * space::EDGE).max(0.0))
}

/// Why Act it out rests.
pub(super) const NOT_RECORDED: &str = "The game does not record a character's bones yet";

#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Poses,
    Another,
    File,
    Play,
}

/// Whether the cards are up.
pub(super) fn shows(app: &App, s: &Showing) -> bool {
    s.retail().is_none() && s.why.is_none() && nothing_keyed(app, s) && s.doc.is_some_and(|doc| !app.anim.bench.begun.contains(&doc))
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, s: &Showing, clips: &mut Clips) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = cx.room;
    let his = cx.app.clip_info().map_or(0, |i| i.animations.len());
    let another = format!("{his} of his own, or one from another body");
    let file = (!cx.studio.dialogs).then_some(NO_DIALOG);
    let cards = [
        ("clip-start-pose", From::Poses, Icon::Key, "Pose him and press K", "Each pose you key becomes part of the clip", "Takes the cards away, so that you can turn his bones", None),
        ("clip-start-another", From::Another, Icon::Duplicate, "Start from another clip", another.as_str(), "Goes to the clips. The one you press is copied", None),
        ("clip-start-file", From::File, Icon::Download, "Bring one in", "GLB or glTF, or drop it here", "Puts a clip from another tool on his bones", file),
        ("clip-start-play", From::Play, Icon::Record, "Act it out", "Take a character in the game and record", "What you do in the game becomes the clip", Some(NOT_RECORDED)),
    ];
    let wide = WIDE.min(w - 2.0 * space::WORD).max(1.0);
    let tall = size::ROW + (CHOICE + space::WORD) * cards.len() as f32;
    let left = (x + (w - wide) * 0.5).round();
    let top = (y + ((h - tall) * 0.5).max(space::WORD)).round();
    let mut pressed = None;
    touch::scroll(ui, "##clip-start-cards", [w, h], || {
        ui.set_cursor_screen_pos([left, top]);
        ui.group(|| {
            words::bold_text(ui, &cx.studio.fonts(), "Nothing moves yet");
            for (id, from, icon, name, note, does, off) in cards {
                words::gap_after_item(ui, space::WORD);
                let card = Card { id, tip: Tip::new(name, does), note, picture: None, icon, selected: from == From::Poses, off };
                if card.choice(ui, wide).clicked {
                    pressed = Some(from);
                }
            }
        });
    });
    match pressed {
        Some(From::Poses) => cx.app.anim.bench.begun.extend(s.doc),
        Some(From::Another) => {
            clips.ask();
            cx.show_pane(CLIPS);
        }
        Some(From::File) => bring(cx.app),
        Some(From::Play) | None => {}
    }
}
