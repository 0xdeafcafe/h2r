//! How a new clip starts: the cards over him while no bone has a key.

use super::clips::{Clips, NO_DIALOG};
use super::{CLIPS, bring, nothing_keyed};
use crate::app::App;
use crate::app::anim::bench::Showing;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;
use crate::ui::shell::Cx;

const WIDE: f32 = 400.0;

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
    let step = PICTURE_ROW + space::ICON;
    let tall = size::ROW + space::WORD + step * cards.len() as f32;
    let left = (x + (w - wide) * 0.5).round();
    let mut at = (y + ((h - tall) * 0.5).max(space::WORD)).round();
    let mut pressed = None;
    let glass = [wide + 2.0 * space::WORD, tall + 2.0 * space::WORD];
    ui.set_cursor_screen_pos([left - space::WORD, at - space::WORD]);
    // The picture under them is one item as big as the room, which would
    // have the pointer first in the same window.
    touch::still(ui, "##clip-start-cards", glass, || {
        bar::glass(ui, glass);
        let head = "Nothing moves yet";
        let head_w = ui.calc_text_size(head)[0];
        touch::text(ui, &theme::paint(), (left + (wide - head_w) * 0.5).round(), at, size::ROW, wide, t::TEXT, head);
        at += size::ROW + space::WORD;
        for (id, from, icon, name, note, does, off) in cards {
            ui.set_cursor_screen_pos([left, at]);
            let card = Card { id, tip: Tip::new(name, does), note, picture: None, icon, selected: false, off };
            if card.row(ui, wide).clicked {
                pressed = Some(from);
            }
            at += step;
        }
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
