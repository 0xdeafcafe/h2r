//! Wrap: what wears the picture beside it, to paint on. A stroke on the
//! thing goes through its skin into the same layers; the skin's outline is
//! over the picture, a face that is picked on either is lit on both, and
//! under it is all that wears it (docs/apps/studio/design/picture.md,
//! "Wrap").

use std::sync::Arc;

use bitmap_edit::unwrap::{Line, Look};
use dear_imgui_rs::{Key, TextureId};

use super::hand::{Hand, Hold};
use super::sheet::{How, Sheet, begin_on};
use super::worn::Worn;
use crate::app::art_reads::Got;
use crate::app::bitmap_preview::{Marked, Met, Skin};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::Mark;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::unwrap::{self, Unwrapped, Ways};
use crate::ui::screens::parts::texels;
use crate::ui::shell::Cx;

const KEY: &str = "picture-wrap";
/// How near and how far it is looked at from, as in the Preview pane.
const FAR: [f32; 2] = [0.05, 5.0];
/// The least the thing has, and the most of the room the list takes.
const LEAST: f32 = 80.0;
const LIST: f32 = 0.4;
const HINT: &str = "Paint on it or on the picture. Drag beside it, or with Space held, to turn it, wheel to go nearer.";
const PICKS: &str = "Press a face on the picture or on the model to see it on both. Again on the picture goes to the next one there.";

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
    ways: Ways,
    worn: Worn,
    /// The face that is picked.
    picked: Option<u32>,
    /// The face the pointer is on: on the thing, and on the picture.
    here: Option<u32>,
    there: Option<u32>,
    /// The lines round the picked face and round the other two, as long as
    /// they stay the same.
    lines: [Option<Marked>; 3],
    /// A pixel of the picture to bring to its middle.
    pub go: Option<[f32; 2]>,
}

/// What goes over the picture.
#[derive(Default)]
pub(super) struct Lies {
    ways: Ways,
    skin: Option<Arc<Skin>>,
    checker: Option<TextureId>,
    picked: Vec<Line>,
    lit: Vec<Line>,
}

impl Lies {
    pub(super) fn marks(&self) -> Vec<Mark<'_>> {
        let Some(skin) = &self.skin else { return Vec::new() };
        let laid = Unwrapped {
            size: [skin.map.width(), skin.map.height()],
            faces: &skin.faces_round,
            pieces: &skin.pieces_round,
            stretched: &skin.stretched,
            checker: self.checker,
            picked: &self.picked,
            lit: &self.lit,
            ..Unwrapped::default()
        };
        laid.marks(&self.ways)
    }
}

/// The lines round face `n`: the ones in `held` while they are its.
fn marked<'a>(held: &'a mut Option<Marked>, skin: &Skin, n: Option<u32>, piece: bool) -> Option<&'a Marked> {
    let n = n?;
    if !held.as_ref().is_some_and(|m| (m.face, m.piece) == (n, piece)) {
        *held = Some(skin.marked(n, piece));
    }
    held.as_ref()
}

impl Wrap {
    /// A press picks a face.
    pub(super) fn picks(&self) -> bool {
        self.ways.picks && self.skin.is_some()
    }

    /// Why nothing can be painted here.
    pub(super) fn holds(&self) -> Option<&'static str> {
        match self.ways.look {
            Look::Own => None,
            Look::Checker => Some("The squares are in the way. Turn them off to paint"),
            Look::Stretch => Some("The colours of Stretch are in the way. Turn it off to paint"),
        }
    }

    pub(super) fn hint(&self) -> &'static str {
        if self.ways.picks { PICKS } else { HINT }
    }

    /// Nothing is under way any more: another picture or view comes. How it
    /// is looked at stays.
    pub(super) fn leave(&mut self, cx: &mut Cx<'_, '_>) {
        if self.doing == Doing::Stroke {
            let _ = cx.app.picture_end();
        }
        *self = Self { ways: self.ways, ..Self::default() };
    }

    /// Picks the face at `pixel` of the picture: the next one there when one
    /// of them is picked.
    pub(super) fn pick(&mut self, pixel: [f32; 2]) {
        self.picked = self.skin.as_ref().and_then(|s| s.next_at(pixel, self.picked));
    }

    /// What goes over the picture, once the thing is drawn.
    pub(super) fn lies(&mut self, cx: &mut Cx<'_, '_>) -> Lies {
        let Some(skin) = self.skin.clone() else { return Lies::default() };
        let checker = (self.ways.look == Look::Checker).then(|| {
            let squares = cx.app.bitmap_preview.checker([skin.map.width(), skin.map.height()]);
            cx.studio.map_list.picture(cx.gpu, "picture-squares", &squares)
        });
        let paints = self.doing == Doing::Stroke;
        let whole = self.ways.whole;
        let on = |m: Option<&Marked>| m.map(|m| m.on_picture.clone()).unwrap_or_default();
        let [picked, here, there] = &mut self.lines;
        let picked = on(marked(picked, &skin, self.picked, whole));
        let mut lit = on(marked(here, &skin, self.here.filter(|_| !paints), whole));
        lit.extend(on(marked(there, &skin, self.there.filter(|_| self.ways.picks), whole)));
        Lies { ways: self.ways, skin: Some(skin), checker: checker.flatten(), picked, lit }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], hand: &mut Hand, sheet: &Sheet, how: &How<'_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let got = cx.app.bitmap_skin();
        let tag = cx.app.pixels.tag.clone().unwrap_or_default();
        let known = cx.app.bitmap_preview_users_known(&tag);
        let users = if known { cx.app.bitmap_users(&tag).unwrap_or_default() } else { Vec::new() };
        self.tools(cx, room[0], sheet);
        let list = Worn::height(&users).min((room[1] * LIST).floor());
        let stage = [room[0], (room[1] - size::PANE_TOOLS - list).max(LEAST)];
        ui.set_cursor_screen_pos([x, y + size::PANE_TOOLS]);
        self.stage(cx, stage, got, hand, sheet, how);
        if known {
            ui.set_cursor_screen_pos([x, y + size::PANE_TOOLS + stage[1]]);
            let now = cx.app.bitmap_preview_subject(&users);
            if let Some(to) = self.worn.draw(cx, [room[0], list], &users, &now) {
                cx.app.bitmap_preview.pick(&tag, to);
            }
        }
    }

    /// The row over it: how the picture lies, and what is picked in sight.
    fn tools(&mut self, cx: &mut Cx<'_, '_>, width: f32, sheet: &Sheet) {
        let ui = cx.ui;
        let off = self.skin.is_none().then_some("Nothing is laid out yet");
        bar::pane_tools(ui, width, size::TOOL, |end| match end {
            End::Left => {
                unwrap::tools(ui, &mut self.ways, off);
                bar::gap(ui);
                unwrap::pick_tools(ui, &mut self.ways, off);
            }
            End::Right => {
                let on = cx.app.bitmap_preview.orbit.on.is_some();
                let none = (self.picked.is_none() && !on).then_some("Pick a face first");
                let tool = Tool::new("picture-look-at", Icon::Fit, "Look at it", "Brings what is picked near, on both sides. Off shows all of it");
                if tool.key(Bound::None).switch(on).off(off.or(none)).show(ui) {
                    self.look_at(cx, sheet, !on);
                }
            }
        });
    }

    /// Brings what is picked near, or shows the whole thing again.
    fn look_at(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, near: bool) {
        let whole = self.ways.whole;
        let round = self.skin.as_ref().zip(self.picked).filter(|_| near).and_then(|(s, n)| s.round(n, whole));
        let orbit = &mut cx.app.bitmap_preview.orbit;
        (orbit.on, orbit.zoom) = (round, 1.0);
        let Some(skin) = self.skin.clone().filter(|_| near && !sheet.busy()) else { return };
        let lines = marked(&mut self.lines[0], &skin, self.picked, whole);
        let ends = lines.map(|m| m.on_picture.iter().flatten().copied().collect::<Vec<_>>()).unwrap_or_default();
        self.go = (!ends.is_empty()).then(|| {
            [0, 1].map(|i| {
                let (lo, hi) = ends.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
                (lo + hi) * 0.5
            })
        });
    }

    /// The thing the picture is on.
    fn stage(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], got: Option<Got<Arc<Skin>>>, hand: &mut Hand, sheet: &Sheet, how: &How<'_>) {
        let ui = cx.ui;
        let corner = ui.cursor_screen_pos();
        if self.doing != Doing::Nothing {
            crate::perf::keep_drawing(KEY);
        }
        // It is drawn small while it changes, and sharp once it rests.
        let size = if self.doing == Doing::Nothing { texels(ui, room) } else { room.map(|v| (v.round() as u32).clamp(8, 4096)) };
        let (mut words, mut picture) = (String::new(), None);
        let waits = got.is_none();
        match got {
            None => {
                "Finding what wears it\u{2026}".clone_into(&mut words);
                crate::perf::keep_drawing(KEY);
            }
            Some(got) => {
                match cx.app.bitmap_preview_as(size, self.ways.look) {
                    Ok(shown) => {
                        picture = cx.studio.map_list.picture(cx.gpu, KEY, &shown.picture);
                        words = match shown.notes.first() {
                            Some(why) => why.clone(),
                            None if self.ways.look == Look::Stretch => "Red has wider pixels than usual here, blue has narrower ones".to_owned(),
                            None => String::new(),
                        };
                    }
                    Err(why) => words = why,
                }
                match got {
                    Ok(skin) => self.wear(Some(skin)),
                    Err(why) => {
                        self.wear(None);
                        words = format!("It takes no paint: {why}");
                    }
                }
            }
        }
        let orbit = cx.app.bitmap_preview.orbit;
        let mouse = ui.io().mouse_pos();
        let at = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
        let skin = self.skin.clone();
        let met = skin.as_ref().filter(|_| self.over).and_then(|s| s.met(&orbit, size, at));
        self.here = met.map(|m| m.hit.face);
        self.there = skin.as_ref().zip(sheet.pointer().filter(|_| !sheet.busy())).and_then(|(s, p)| s.next_at(p, None));
        let turns = self.ways.picks || (ui.is_key_down(Key::Space) && !ui.io().want_text_input());
        let ring = match (&skin, &met) {
            (Some(skin), Some(met)) if !turns && how.off.is_none() && hand.hold.strokes() => skin.ring(&orbit, size, met, hand.size / skin.map.pixels_per_unit().max(1e-6)),
            _ => Vec::new(),
        };
        let mut over = skin.as_ref().map(|s| self.round(s, &orbit, size)).unwrap_or_default();
        over.extend(ring.windows(2).map(|p| Over::Line { from: p[0], to: p[1], ink: t::TEXT }));
        let tip = Tip::new("What wears it", "The brush paints on it, through to the picture. Drag beside it, or with Space held, to turn it");
        let hit = Stage { id: KEY, tip, picture, icon: Icon::Picture, words: &words, busy: waits }.show_with(ui, room, &over);
        self.over = hit.touch.hovered || hit.touch.held;

        if let (true, Some(at), Some(skin)) = (self.ways.picks, hit.at, &skin) {
            self.picked = skin.met(&orbit, size, at).map(|m| m.hit.face);
        }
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

    /// Another thing wears it, or the same one laid out again: its faces
    /// have other numbers.
    fn wear(&mut self, skin: Option<Arc<Skin>>) {
        let same = match (&self.skin, &skin) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            (self.picked, self.here, self.there, self.lines) = (None, None, None, Default::default());
            self.skin = skin;
        }
    }

    /// The lines round what is picked and round what the pointer is on over
    /// the picture, on the thing.
    fn round(&mut self, skin: &Skin, orbit: &crate::app::model_view::Orbit, size: [u32; 2]) -> Vec<Over> {
        let (whole, paints) = (self.ways.whole, self.doing == Doing::Stroke);
        let [picked, here, there] = &mut self.lines;
        let all = [
            (marked(picked, skin, self.picked, whole), t::ACCENT),
            (marked(here, skin, self.here.filter(|_| self.ways.picks && !paints), whole), t::TEXT),
            (marked(there, skin, self.there, whole), t::TEXT),
        ];
        let each = all.into_iter().filter_map(|(m, ink)| Some((skin.seen(m?, orbit, size), ink)));
        each.flat_map(|(lines, ink)| lines.into_iter().map(move |[from, to]| Over::Line { from, to, ink })).collect()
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
