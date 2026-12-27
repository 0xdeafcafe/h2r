//! Wrap: what wears the picture beside it, to paint on. A stroke on the
//! thing goes through its skin into the same layers; the skin's outline is
//! over the picture (docs/apps/studio/design/picture.md, "Wrap").

use std::sync::Arc;

use dear_imgui_rs::Key;

use super::hand::{Hand, Hold};
use super::sheet::{How, Sheet, begin_on};
use crate::app::bitmap_preview::{Met, Skin};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens as t;
use crate::ui::screens::parts::texels;
use crate::ui::shell::Cx;

const KEY: &str = "picture-wrap";
/// How near and how far it is looked at from, as in the Preview pane.
const FAR: [f32; 2] = [0.05, 5.0];
pub(super) const HINT: &str = "Paint on it or on the picture. Drag beside it, or with Space held, to turn it, wheel to go nearer.";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    Stroke,
    /// It is turned, or the press did all it had to.
    Other,
}

#[derive(Default)]
pub(super) struct Wrap {
    doing: Doing,
    over: bool,
    skin: Option<Arc<Skin>>,
}

impl Wrap {
    /// The outline that goes over the picture.
    pub(super) fn skin(&self) -> Option<Arc<Skin>> {
        self.skin.clone()
    }

    /// Nothing is under way any more: another picture or view comes.
    pub(super) fn leave(&mut self, cx: &mut Cx<'_, '_>) {
        if self.doing == Doing::Stroke {
            let _ = cx.app.picture_end();
        }
        *self = Self::default();
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], hand: &mut Hand, sheet: &Sheet, how: &How<'_>) {
        let ui = cx.ui;
        let corner = ui.cursor_screen_pos();
        if self.doing != Doing::Nothing {
            crate::perf::keep_drawing(KEY);
        }
        // It is drawn small while it changes, and sharp once it rests.
        let size = if self.doing == Doing::Nothing { texels(ui, room) } else { room.map(|v| (v.round() as u32).clamp(8, 4096)) };
        let got = cx.app.bitmap_skin();
        let (mut words, mut picture) = (String::new(), None);
        let waits = got.is_none();
        match got {
            None => {
                "Finding what wears it\u{2026}".clone_into(&mut words);
                crate::perf::keep_drawing(KEY);
            }
            Some(got) => {
                match cx.app.bitmap_preview(size) {
                    Ok(shown) => {
                        picture = cx.studio.map_list.picture(cx.gpu, KEY, &shown.picture);
                        words = shown.notes.first().cloned().unwrap_or_default();
                    }
                    Err(why) => words = why,
                }
                match got {
                    Ok(skin) => self.skin = Some(skin),
                    Err(why) => (self.skin, words) = (None, format!("It takes no paint: {why}")),
                }
            }
        }
        let orbit = cx.app.bitmap_preview.orbit;
        let mouse = ui.io().mouse_pos();
        let at = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
        let skin = self.skin.clone();
        let met = skin.as_ref().filter(|_| self.over).and_then(|s| s.met(&orbit, size, at));
        let turns = ui.is_key_down(Key::Space) && !ui.io().want_text_input();
        let ring = match (&skin, &met) {
            (Some(skin), Some(met)) if !turns && how.off.is_none() && hand.hold.strokes() => skin.ring(&orbit, size, met, hand.size / skin.map.pixels_per_unit().max(1e-6)),
            _ => Vec::new(),
        };
        let over: Vec<Over> = ring.windows(2).map(|p| Over::Line { from: p[0], to: p[1], ink: t::TEXT }).collect();
        let tip = Tip::new("What wears it", "The brush paints on it, through to the picture. Drag beside it, or with Space held, to turn it");
        let hit = Stage { id: KEY, tip, picture, icon: Icon::Picture, words: &words, busy: waits }.show_with(ui, room, &over);
        self.over = hit.touch.hovered || hit.touch.held;

        if hit.touch.pressed {
            self.doing = Doing::Other;
            if let (Some(skin), Some(met), false) = (&skin, &met, turns) {
                match press(cx, hand, sheet, how, skin, met) {
                    Ok(doing) => self.doing = doing,
                    Err(why) => cx.app.info(why),
                }
            }
        } else if self.doing == Doing::Stroke && hit.touch.held {
            if let (Some(skin), Some(met)) = (&skin, &met)
                && let Err(why) = cx.app.picture_go(|d| d.stroke_on(&skin.map, &met.hit))
            {
                cx.app.picture_cancel();
                self.doing = Doing::Other;
                cx.app.info(why);
            }
        } else if !hit.touch.held
            && std::mem::take(&mut self.doing) == Doing::Stroke
            && let Err(why) = cx.app.picture_end()
        {
            cx.app.info(why);
        }
        let orbit = &mut cx.app.bitmap_preview.orbit;
        if self.doing != Doing::Stroke {
            orbit.yaw -= hit.turn[0];
            orbit.pitch = (orbit.pitch + hit.turn[1]).clamp(-1.5, 1.5);
        }
        orbit.zoom = (orbit.zoom / hit.nearer.max(0.01)).clamp(FAR[0], FAR[1]);
        if hit.picked {
            *orbit = Default::default();
        }
    }
}

/// What the tool in hand does where it went down.
fn press(cx: &mut Cx<'_, '_>, hand: &mut Hand, sheet: &Sheet, how: &How<'_>, skin: &Skin, met: &Met) -> Result<Doing, String> {
    let alt = cx.ui.io().key_alt();
    if hand.hold == Hold::Pick || (alt && (hand.hold.strokes() || hand.hold == Hold::Fill)) {
        sheet.take(cx.app, hand, how, met.pixel);
        return Ok(Doing::Other);
    }
    if !hand.hold.strokes() && hand.hold != Hold::Fill {
        // The other tools are for the picture beside it: here they turn it.
        return Ok(Doing::Other);
    }
    if let Some(why) = how.off {
        return Err(why.to_owned());
    }
    match hand.hold {
        Hold::Fill => sheet.fill(cx.app, hand, how, met.pixel).map(|()| Doing::Other),
        Hold::Copy => Err("The copy brush works on the picture itself".to_owned()),
        Hold::Line => Err("A straight line goes on the picture itself".to_owned()),
        _ => {
            begin_on(cx.app, hand, how, &skin.map)?;
            if let Err(why) = cx.app.picture_go(|d| d.stroke_on(&skin.map, &met.hit)) {
                cx.app.picture_cancel();
                return Err(why);
            }
            Ok(Doing::Stroke)
        }
    }
}
