//! What wears the picture beside it, to paint on. A stroke on the thing goes
//! through its skin into the same layers, and the brush's ring is on both
//! sides at once. In Wrap the skin's outline is over the picture as well, and
//! a face that is picked on either is lit on both
//! (docs/apps/studio/design/picture.md, "Both sides" and "Wrap").

use std::sync::Arc;

use bitmap_edit::unwrap::{Line, Look};
use bitmap_edit::{MeshHit, Rect};
use dear_imgui_rs::{Key, TextureId, Ui};

use super::chip::Chip;
use super::hand::{Hand, Hold, Source};
use super::sheet::{How, STILL, Sheet, Within, begin_on, ink, level};
use super::stripe::{Bands, Pointer, Way};
use crate::app::App;
use crate::app::art_reads::Got;
use crate::app::bitmap_preview::{Marked, Met, Skin, Subject, User};
use crate::app::model_view::Orbit;
use crate::app::object_picture::ObjectPicture;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::Mark;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::unwrap::{self, Unwrapped, Ways};
use crate::ui::screens::lit_by::{LIGHT_TOOLS_W, LIGHT_TOOLS_WIDE, light_tools, run_tool, time_tools, time_tools_w};
use crate::ui::screens::parts::{left_out, texels};
use crate::ui::shell::Cx;

const KEY: &str = "picture-wrap";
/// How near and how far it is looked at from, as in the Preview pane.
const FAR: [f32; 2] = [0.05, 5.0];
/// The least the thing has.
/// How far apart, in points, a straight line finds the thing again, and how
/// many times at most.
const APART: f32 = 3.0;
const MOST: f32 = 2048.0;
/// How wide the ring of a tool that has no size is, in pixels.
const DOT: f32 = 6.0;
/// What the row over it needs beside the time and the light in full.
const NAME_W: f32 = size::LEVEL_CARD;
const HINT: &str = "Paint on it or on the picture. Drag beside it, or with Space held, to turn it, wheel to go nearer.";
const PICKS: &str = "Press a face on the picture or on the model to see it on both. Again on the picture goes to the next one there.";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    Stroke,
    /// A straight line, painted when it is let go. 0 to 1 from the top left.
    Line { from: [f32; 2] },
    /// A band of a stripe, which the page drags ([`Wrap::band`]).
    Band,
    /// It is turned, or the press did all it had to.
    Other,
}

impl Doing {
    fn paints(self) -> bool {
        matches!(self, Doing::Stroke | Doing::Line { .. } | Doing::Band)
    }
}

/// Where the copy brush reads.
#[derive(Clone, Copy)]
struct Copies {
    /// The pixel that was picked, and where on the thing that is.
    pixel: [f32; 2],
    from: MeshHit,
    /// Where the first stroke from it began.
    was: Option<MeshHit>,
}

/// How the thing is looked at: from where, how large it is drawn, and the
/// room it has in points.
#[derive(Clone, Copy)]
struct Eye {
    orbit: Orbit,
    size: [u32; 2],
    room: [f32; 2],
}

impl Eye {
    fn points(&self, at: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| at[i] * self.room[i])
    }

    /// The end of a line that is held level.
    fn level(&self, from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
        let to = level(self.points(from), self.points(to));
        [0, 1].map(|i| to[i] / self.room[i].max(1.0))
    }
}

#[derive(Default)]
pub(super) struct Wrap {
    /// It stands beside Paint: none of its faces are shown or picked.
    pub plain: bool,
    doing: Doing,
    over: bool,
    /// The thing itself while the pointer is on it.
    pub under: Option<u32>,
    /// The ring the picture has while the pointer is on the thing.
    ring: Option<[f32; 2]>,
    skin: Option<Arc<Skin>>,
    /// What wears it now is not read yet: `skin` is what did before.
    reading: bool,
    ways: Ways,
    /// Something else that wears the picture, for how that lies on it.
    pub other: Option<Arc<Skin>>,
    /// The face that is picked.
    picked: Option<u32>,
    /// The face the pointer is on: on the thing, and on the picture.
    here: Option<u32>,
    there: Option<u32>,
    /// The lines round the picked face and round the other two, as long as
    /// they stay the same.
    lines: [Option<Marked>; 3],
    /// Where the last stroke on the thing ended.
    last: Option<MeshHit>,
    copies: Option<Copies>,
    /// A pixel of the picture to bring to its middle.
    pub go: Option<[f32; 2]>,
    /// The pointer on the thing, while the stripe tool is in hand.
    pub band: Option<(Pointer, Way)>,
    /// What a chip has shown while the pointer is on it: the lines round the
    /// pieces its faces are in.
    outlined: Option<Outlined>,
    /// The thing by the game's renderer, and whether it is what is shown.
    whole: ObjectPicture,
    in_game: bool,
}

/// Whose faces are outlined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    Stripe,
    /// What is worn in more places than one.
    Shared,
}

struct Outlined {
    of: Of,
    faces: Vec<u32>,
    lines: Marked,
}

/// What goes over the picture.
#[derive(Default)]
pub(super) struct Lies {
    ways: Ways,
    skin: Option<Arc<Skin>>,
    checker: Option<TextureId>,
    picked: Vec<Line>,
    lit: Vec<Line>,
    /// Where the pointer on the thing is on the picture, and how wide the
    /// brush is there.
    ring: Option<([f32; 2], f32)>,
    /// The pieces a chip shows.
    outlined: Vec<Line>,
    /// Something else that wears it: every piece of that.
    other: Option<Arc<Skin>>,
}

impl Lies {
    pub(super) fn marks(&self) -> Vec<Mark<'_>> {
        let mut marks = self.laid();
        if !self.outlined.is_empty() {
            marks.push(Mark::Wires { lines: &self.outlined, ink: t::ACCENT });
        }
        if let Some(other) = &self.other {
            marks.push(Mark::Wires { lines: &other.pieces_round, ink: t::ACCENT });
        }
        marks.extend(self.ring.map(|(at, across)| Mark::Ring { at, across, whole: 1.0 }));
        marks
    }

    fn laid(&self) -> Vec<Mark<'_>> {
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
    /// What is shown of its faces: nothing beside Paint.
    fn ways(&self) -> Ways {
        if self.plain { Ways { lines: false, ..Ways::default() } } else { self.ways }
    }

    /// A press picks a face.
    pub(super) fn picks(&self) -> bool {
        self.ways().picks && self.skin.is_some()
    }

    /// Its faces show `look`.
    pub(super) fn shows(&mut self, look: Look) {
        self.ways.look = look;
    }

    /// Why nothing can be painted here.
    pub(super) fn holds(&self) -> Option<&'static str> {
        match self.ways().look {
            Look::Own => None,
            Look::Checker => Some("The squares are in the way. Turn them off to paint"),
            Look::Stretch => Some("The colours of Stretch are in the way. Turn it off to paint"),
        }
    }

    pub(super) fn hint(&self) -> &'static str {
        if self.ways().picks { PICKS } else { HINT }
    }

    /// Nothing is under way any more: another picture or view comes. How it
    /// is looked at stays.
    pub(super) fn leave(&mut self, cx: &mut Cx<'_, '_>) {
        if self.doing == Doing::Stroke {
            let _ = cx.app.picture_end();
        }
        *self = Self { ways: self.ways, plain: self.plain, ..Self::default() };
    }

    /// Picks the face at `pixel` of the picture: the next one there when one
    /// of them is picked.
    pub(super) fn pick(&mut self, pixel: [f32; 2]) {
        self.picked = self.skin.as_ref().and_then(|s| s.next_at(pixel, self.picked));
    }

    /// What goes over the picture, once the thing is drawn.
    pub(super) fn lies(&mut self, cx: &mut Cx<'_, '_>, hand: &Hand) -> Lies {
        let ring = self.ring.map(|at| (at, wide(hand)));
        let outlined = self.outlined.as_ref().map(|o| o.lines.on_picture.clone()).unwrap_or_default();
        let other = self.other.take();
        let Some(skin) = self.skin.clone().filter(|_| !self.plain) else { return Lies { ring, outlined, other, ..Lies::default() } };
        let checker = (self.ways.look == Look::Checker).then(|| {
            let squares = cx.app.bitmap_preview.checker([skin.map.width(), skin.map.height()]);
            cx.studio.map_list.picture(cx.gpu, "picture-squares", &squares)
        });
        let paints = self.doing.paints();
        let whole = self.ways.whole;
        let on = |m: Option<&Marked>| m.map(|m| m.on_picture.clone()).unwrap_or_default();
        let [picked, here, there] = &mut self.lines;
        let picked = on(marked(picked, &skin, self.picked, whole));
        let mut lit = on(marked(here, &skin, self.here.filter(|_| !paints), whole));
        lit.extend(on(marked(there, &skin, self.there.filter(|_| self.ways.picks), whole)));
        Lies { ways: self.ways, skin: Some(skin), checker: checker.flatten(), picked, lit, ring, outlined, other }
    }

    /// Has every piece that `faces` are in outlined on both sides from the
    /// next frame on, and with `None` what `of` had is not any more.
    pub(super) fn outline(&mut self, of: Of, faces: Option<&[u32]>) {
        let had = self.outlined.as_ref().filter(|o| o.of == of);
        let Some((skin, faces)) = self.skin.as_ref().zip(faces) else {
            if had.is_some() {
                self.outlined = None;
                crate::perf::keep_drawing(KEY);
            }
            return;
        };
        if had.is_none_or(|o| o.faces != faces) {
            self.outlined = Some(Outlined { of, faces: faces.to_vec(), lines: skin.around(faces) });
            crate::perf::keep_drawing(KEY);
        }
    }

    /// The thing's faces on the picture, once they are laid out.
    pub(super) fn skin(&self) -> Option<&Arc<Skin>> {
        self.skin.as_ref()
    }

    /// Has the faces of what wears the picture while the thing itself is not
    /// drawn.
    pub(super) fn wears(&mut self, cx: &mut Cx<'_, '_>) {
        let got = cx.app.bitmap_skin();
        self.reading = got.is_none();
        match got {
            None => crate::perf::keep_drawing(KEY),
            Some(got) => self.wear(got.ok()),
        }
    }

    /// What a stroke that begins on the picture stays inside, for one that
    /// is held to a piece. Nothing holds it where nothing wears the picture.
    pub(super) fn within(&self) -> Within {
        match &self.skin {
            _ if self.reading => Within::Reading,
            Some(skin) => Within::Piece(skin.clone()),
            None => Within::Anywhere,
        }
    }

    /// The picture is in front alone, with the lines of the thing's faces
    /// over it: the row of [`Wrap::draw`], and no thing.
    pub(super) fn alone(&mut self, cx: &mut Cx<'_, '_>, width: f32, sheet: &Sheet) {
        self.wears(cx);
        self.there = self.lit_by(sheet);
        self.tools(cx, width, sheet);
    }

    /// The face under the pointer on the picture.
    fn lit_by(&self, sheet: &Sheet) -> Option<u32> {
        let at = sheet.pointer().filter(|_| !sheet.busy())?;
        self.skin.as_ref()?.next_at(at, None)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], hand: &mut Hand, sheet: &Sheet, bands: &Bands, how: &How<'_>) {
        let ui = cx.ui;
        let mut page = Dock::new(ui, Area::here(ui, room));
        let got = cx.app.bitmap_skin();
        let tag = cx.app.pixels.tag.clone().unwrap_or_default();
        let known = cx.app.bitmap_preview_users_known(&tag);
        let users = if known { cx.app.bitmap_users(&tag).unwrap_or_default() } else { Vec::new() };
        let now = known.then(|| cx.app.bitmap_preview_subject(&users));
        page.top(size::PANE_TOOLS, |head| {
            if self.plain {
                self.head(cx, head.width(), now.as_ref(), &users);
            } else {
                self.tools(cx, head.width(), sheet);
            }
        });
        page.fill(|stage| self.stage(cx, stage, got, hand, sheet, bands, how));
    }

    /// How long what moves by itself on the thing takes to come round.
    pub(super) fn swing(&self) -> Option<f64> {
        self.whole.swing().filter(|_| self.in_game)
    }

    /// The thing as the game draws it, and what is said of it. Nothing until
    /// it has been read, and for what the game does not draw: a plain shape,
    /// a surface of the level, a picture no level has.
    fn as_in_game(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) -> (Option<TextureId>, String) {
        self.in_game = false;
        if cx.gpu.ctx.is_none() {
            return (None, String::new());
        }
        let Ok((stood, shot)) = cx.app.bitmap_in_game(texels(cx.ui, room), None) else { return (None, String::new()) };
        let picture = self.whole.stands(cx.app, cx.gpu, shot, &stood);
        self.in_game = picture.is_some();
        (picture, self.whole.said(self.in_game).unwrap_or_default())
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
        cx.app.pixels.page.look = self.ways.look;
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
    #[allow(clippy::too_many_arguments)]
    fn stage(&mut self, cx: &mut Cx<'_, '_>, stage: Area, got: Option<Got<Arc<Skin>>>, hand: &mut Hand, sheet: &Sheet, bands: &Bands, how: &How<'_>) {
        let ui = cx.ui;
        let (corner, _) = stage.corners();
        let room = stage.size();
        if self.doing != Doing::Nothing {
            crate::perf::keep_drawing(KEY);
        }
        let ways = self.ways();
        // It is drawn small while it changes, and sharp once it rests.
        let size = if self.doing == Doing::Nothing { texels(ui, room) } else { room.map(|v| (v.round() as u32).clamp(8, 4096)) };
        let waits = got.is_none();
        let (mut picture, mut words) = (None, String::new());
        if ways.look == Look::Own && !waits {
            (picture, words) = self.as_in_game(cx, room);
        } else {
            self.in_game = false;
        }
        match got {
            None => {
                "Finding what wears it\u{2026}".clone_into(&mut words);
                crate::perf::keep_drawing(KEY);
            }
            Some(got) => {
                if picture.is_none() {
                    match cx.app.bitmap_preview_as(size, ways.look) {
                        Ok(shown) => {
                            picture = cx.studio.map_list.picture(cx.gpu, KEY, &shown.picture);
                            if let Some(why) = shown.notes.first() {
                                words.clone_from(why);
                            } else if ways.look == Look::Stretch {
                                "Red has wider pixels than usual here, blue has narrower ones".clone_into(&mut words);
                            }
                        }
                        Err(why) => words = why,
                    }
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
        self.there = self.lit_by(sheet);
        let turns = ways.picks || (ui.is_key_down(Key::Space) && !ui.io().want_text_input());
        // The place under the pointer has its ring on both sides, whichever
        // of them that is on.
        let works = !turns && how.off.is_none();
        self.ring = met.filter(|_| works).map(|m| m.pixel);
        let there = skin.as_ref().zip(sheet.pointer()).filter(|_| works).and_then(|(s, p)| s.place(&s.map.hit_at(p)?));
        let ring = match (&skin, met.filter(|_| works && hand.hold.strokes()).or(there)) {
            (Some(skin), Some(on)) => skin.ring(&orbit, size, &on, wide(hand) / skin.map.pixels_per_unit().max(1e-6)),
            _ => Vec::new(),
        };
        // And everywhere else that wears the same dot.
        let dot = met.map(|m| m.pixel).or(sheet.pointer()).filter(|_| works);
        let places = skin.as_ref().zip(dot).map(|(s, dot)| s.worn_at(dot)).unwrap_or_default();
        let eye = Eye { orbit, size, room };
        let shift = ui.io().key_shift();
        let reads = match &skin {
            Some(skin) if hand.hold == Hold::Copy && how.off.is_none() => self.read_ring(cx.app, hand, skin, &eye, met.as_ref()),
            _ => Vec::new(),
        };
        let mut over = skin.as_ref().map(|s| self.round(s, &orbit, size)).unwrap_or_default();
        over.extend(bands.on_thing(&orbit, size, room));
        if let (Some(skin), Some(o)) = (&skin, &self.outlined) {
            over.extend(skin.seen(&o.lines, &orbit, size).into_iter().map(|[from, to]| Over::Line { from, to, ink: t::ACCENT }));
        }
        if let Some(skin) = &skin {
            let own = met.or(there).map(|m| m.at);
            let wide = wide(hand) / skin.map.pixels_per_unit().max(1e-6);
            for place in places.iter().filter(|p| own.is_none_or(|own| apart(own, p.at) > 1.0 / skin.map.pixels_per_unit().max(1e-6))) {
                let ring = skin.ring(&orbit, size, place, wide);
                over.extend(ring.windows(2).map(|p| Over::Line { from: p[0], to: p[1], ink: t::LINK }));
            }
        }
        over.extend(ring.windows(2).map(|p| Over::Line { from: p[0], to: p[1], ink: t::TEXT }));
        over.extend(reads.windows(2).map(|p| Over::Line { from: p[0], to: p[1], ink: t::ACCENT }));
        if let Doing::Line { from } = self.doing {
            let to = if shift && hand.hold == Hold::Line { eye.level(from, at) } else { at };
            over.push(Over::Line { from, to, ink: ink(hand.colour()) });
        }
        let tip = Tip::new("What wears it", "The brush paints on it, through to the picture. Drag beside it, or with Space held, to turn it");
        let hit = Stage { id: KEY, tip, picture, icon: Icon::Picture, words: &words, busy: waits }.show_with(ui, room, &over);
        if let Some(skin) = &skin {
            let up = if words.is_empty() { 0.0 } else { size::TOOL + space::ICON };
            self.shared(ui, skin, &places, stage.pad(Pad { bottom: up, ..Pad::default() }));
        }
        let lacks = self.whole.left_out(self.in_game).to_vec();
        left_out(cx, "picture-left-out", corner, room, &lacks);
        self.over = hit.touch.hovered || hit.touch.held;
        self.under = self.over.then_some(hit.touch.id);

        if let (true, Some(at), Some(skin)) = (ways.picks, hit.at, &skin) {
            self.picked = skin.met(&orbit, size, at).map(|m| m.hit.face);
        }
        if hit.touch.pressed {
            self.doing = Doing::Other;
            if let (Some(skin), Some(met), false) = (&skin, &met, turns) {
                match self.press(cx, hand, sheet, how, skin, met, at) {
                    Ok(doing) => self.doing = doing,
                    Err(why) => cx.app.info(why),
                }
            }
        } else if self.doing.paints() && ui.is_key_pressed(Key::Escape) {
            if self.doing == Doing::Stroke {
                cx.app.picture_cancel();
            }
            self.doing = Doing::Other;
        } else if self.doing == Doing::Stroke && hit.touch.held {
            if let (Some(skin), Some(met)) = (&skin, &met) {
                if let Err(why) = cx.app.picture_go(|d| d.stroke_on(&skin.map, &met.hit)) {
                    cx.app.picture_cancel();
                    self.doing = Doing::Other;
                    cx.app.info(why);
                } else {
                    self.last = Some(met.hit);
                }
            }
        } else if !hit.touch.held {
            let done = match (std::mem::take(&mut self.doing), &skin) {
                (Doing::Stroke, _) => cx.app.picture_end().map(|_| ()),
                (Doing::Line { from }, Some(skin)) => {
                    let to = if shift && hand.hold == Hold::Line { eye.level(from, at) } else { at };
                    self.straight(cx.app, hand, how, skin, &eye, [from, to])
                }
                _ => Ok(()),
            };
            if let Err(why) = done {
                cx.app.info(why);
            }
        }
        self.band = (hand.hold == Hold::Stripe).then(|| {
            let on = self.doing == Doing::Band;
            let pointer = Pointer { at: eye.points(at), met, point: 1.0, down: on && hit.touch.pressed, held: on && hit.touch.held };
            (pointer, Way::Thing { orbit, size, room })
        });
        let orbit = &mut cx.app.bitmap_preview.orbit;
        if !self.doing.paints() {
            orbit.yaw -= hit.turn[0];
            orbit.pitch = (orbit.pitch + hit.turn[1]).clamp(-1.5, 1.5);
        }
        orbit.zoom = (orbit.zoom / hit.nearer.max(0.01)).clamp(FAR[0], FAR[1]);
        if hit.picked {
            *orbit = Default::default();
        }
    }

    /// At its foot, where else what is painted goes: of the dot the pointer
    /// is on, which is at `places`, or else of the whole picture.
    fn shared(&mut self, ui: &Ui, skin: &Skin, places: &[Met], stage: Area) {
        let Some(shared) = skin.shared() else { return };
        let (words, more) = if places.is_empty() { shared.words() } else { (skin.worn_words(places), "") };
        let does = "Places of it that lie on the same part of the picture take the same paint. Outlines every piece that has another like it";
        let on = Chip { id: "picture-shared", words: &words, more, does }.show(ui, stage);
        let some = on && !shared.faces.is_empty();
        self.outline(Of::Shared, some.then_some(&shared.faces));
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
            (self.last, self.copies, self.outlined) = (None, None, None);
            self.skin = skin;
        }
    }

    /// The lines round what is picked and round what the pointer is on over
    /// the picture, on the thing.
    fn round(&mut self, skin: &Skin, orbit: &Orbit, size: [u32; 2]) -> Vec<Over> {
        if self.plain {
            return Vec::new();
        }
        let (whole, paints) = (self.ways.whole, self.doing.paints());
        let [picked, here, there] = &mut self.lines;
        let all = [
            (marked(picked, skin, self.picked, whole), t::ACCENT),
            (marked(here, skin, self.here.filter(|_| self.ways.picks && !paints), whole), t::TEXT),
            (marked(there, skin, self.there, whole), t::TEXT),
        ];
        let each = all.into_iter().filter_map(|(m, ink)| Some((skin.seen(m?, orbit, size), ink)));
        each.flat_map(|(lines, ink)| lines.into_iter().map(move |[from, to]| Over::Line { from, to, ink })).collect()
    }

    // ------------------------------------------------------------- the tools

    /// What the tool in hand does where it went down, `at` on the stage.
    fn press(&mut self, cx: &mut Cx<'_, '_>, hand: &mut Hand, sheet: &Sheet, how: &How<'_>, skin: &Skin, met: &Met, at: [f32; 2]) -> Result<Doing, String> {
        let (shift, alt) = (cx.ui.io().key_shift(), cx.ui.io().key_alt());
        if hand.hold == Hold::Copy && alt {
            let tag = cx.app.pixels.tag.clone().unwrap_or_default();
            hand.from = Some(Source { tag, image: cx.app.pixels.at, at: met.pixel, off: None });
            self.copies = Some(Copies { pixel: met.pixel, from: met.hit, was: None });
            return Ok(Doing::Other);
        }
        if hand.hold == Hold::Pick || (alt && (hand.hold.strokes() || hand.hold == Hold::Fill)) {
            sheet.take(cx.app, hand, how, met.pixel);
            return Ok(Doing::Other);
        }
        if hand.hold == Hold::Stripe {
            return how.off.map_or(Ok(Doing::Band), |why| Err(why.to_owned()));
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
            hold if hold == Hold::Line || shift => {
                if hold == Hold::Copy {
                    self.source(cx.app, hand, skin)?;
                }
                Ok(Doing::Line { from: at })
            }
            _ => {
                self.begin(cx.app, hand, how, skin, &met.hit)?;
                Ok(Doing::Stroke)
            }
        }
    }

    /// Starts a stroke of the tool in hand at `on`.
    fn begin(&mut self, app: &mut App, hand: &Hand, how: &How<'_>, skin: &Skin, on: &MeshHit) -> Result<(), String> {
        let from = if hand.hold == Hold::Copy {
            let copies = self.source(app, hand, skin)?;
            let was = *copies.was.get_or_insert(*on);
            let from = skin.map.beside(&was, &copies.from, on);
            Some(from.ok_or("What it copies does not go on that far. Option and a press says where to copy from")?)
        } else {
            None
        };
        let within = if app.pixels.one_piece { skin.cover(&[on.face])? } else { None };
        begin_on(app, hand, how, &skin.map, from, within)?;
        if let Err(why) = app.picture_go(|d| d.stroke_on(&skin.map, on)) {
            app.picture_cancel();
            return Err(why);
        }
        self.last = Some(*on);
        Ok(())
    }

    /// Where the copy brush reads, found on this thing when it was picked on
    /// the picture.
    fn source(&mut self, app: &App, hand: &Hand, skin: &Skin) -> Result<&mut Copies, String> {
        let here = (app.pixels.tag.as_deref(), app.pixels.at);
        let picked = hand.from.as_ref().filter(|s| (Some(s.tag.as_str()), s.image) == here);
        let pixel = picked.ok_or("Option and a press says where to copy from")?.at;
        if self.copies.is_none_or(|c| c.pixel != pixel) {
            self.copies = None;
            let from = skin.map.hit_at(pixel);
            let from = from.ok_or("No face here shows the place it copies from. Option and a press picks another")?;
            return Ok(self.copies.insert(Copies { pixel, from, was: None }));
        }
        self.copies.as_mut().ok_or_else(|| "Option and a press says where to copy from".to_owned())
    }

    /// The ring round where the copy brush reads for the pointer on `met`.
    fn read_ring(&mut self, app: &App, hand: &Hand, skin: &Skin, eye: &Eye, met: Option<&Met>) -> Vec<[f32; 2]> {
        let Ok(copies) = self.source(app, hand, skin) else { return Vec::new() };
        let at = match (&copies.was, met) {
            (Some(was), Some(met)) => skin.map.beside(was, &copies.from, &met.hit),
            _ => Some(copies.from),
        };
        let place = at.and_then(|hit| skin.place(&hit));
        place.map(|p| skin.ring(&eye.orbit, eye.size, &p, across(hand, skin))).unwrap_or_default()
    }

    /// Paints straight between two places of the stage, on what is seen
    /// there; what lies between two parts of the thing is left out. A press
    /// alone goes on from where the last stroke ended.
    fn straight(&mut self, app: &mut App, hand: &Hand, how: &How<'_>, skin: &Skin, eye: &Eye, [from, to]: [[f32; 2]; 2]) -> Result<(), String> {
        let (a, b) = (eye.points(from), eye.points(to));
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut hits: Vec<Option<MeshHit>> = Vec::new();
        if long < STILL && hand.hold != Hold::Line {
            hits.extend(self.last.map(Some));
            hits.push(skin.met(&eye.orbit, eye.size, from).map(|m| m.hit));
        } else {
            let steps = (long / APART).ceil().clamp(1.0, MOST) as u32;
            let at = |n: u32| [0, 1].map(|i| from[i] + (to[i] - from[i]) * n as f32 / steps as f32);
            let points: Vec<_> = (0..=steps).map(at).collect();
            let mets = skin.met_along(&eye.orbit, eye.size, &points);
            hits.extend(mets.into_iter().map(|m| m.map(|m| m.hit)));
        }
        let mut on = hits.into_iter().skip_while(Option::is_none);
        let Some(first) = on.next().flatten() else { return Ok(()) };
        self.begin(app, hand, how, skin, &first)?;
        let mut last = first;
        let went = app.picture_go(|d| {
            let mut all = Rect::default();
            for hit in on {
                match hit {
                    Some(hit) => {
                        all = all.union(d.stroke_on(&skin.map, &hit)?);
                        last = hit;
                    }
                    None => d.stroke_lift(),
                }
            }
            Ok(all)
        });
        if let Err(why) = went {
            app.picture_cancel();
            return Err(why);
        }
        self.last = Some(last);
        app.picture_end().map(|_| ())
    }
}

impl Wrap {
    /// The row over the thing beside Paint: what it is, and with the game's
    /// picture of it the light it stands in and the clock of what moves on
    /// it.
    fn head(&self, cx: &mut Cx<'_, '_>, width: f32, now: Option<&Subject>, users: &[User]) {
        let ui = cx.ui;
        let user = match now {
            Some(Subject::User(key)) => users.iter().find(|u| u.key() == *key),
            _ => None,
        };
        let words = match (now, user) {
            (None, _) => "What wears it",
            (_, Some(user)) if user.surface.is_some() => "The surface wearing it",
            (_, Some(_)) => "The model wearing it",
            _ => "Shown on a shape",
        };
        let swing = self.swing();
        let clock_w = time_tools_w(swing);
        let full_clock = width >= NAME_W + clock_w + LIGHT_TOOLS_W;
        let clock = if full_clock { clock_w } else if swing.is_some() { size::TOOL + bar::NEXT } else { 0.0 };
        let inline = width >= NAME_W + clock + LIGHT_TOOLS_WIDE;
        let lights = if inline { LIGHT_TOOLS_WIDE } else { LIGHT_TOOLS_W };
        let right = if self.in_game { clock + lights } else { 0.0 };
        bar::pane_tools(ui, width, right, |end| match end {
            End::Left => {
                bar::word(ui, words);
                bar::said(ui, user.map_or("", User::label));
            }
            End::Right if !self.in_game => {}
            End::Right => {
                if full_clock {
                    time_tools(cx, ["picture-runs", "picture-time"], swing, Bound::Own("Space"));
                } else if swing.is_some() {
                    run_tool(cx, "picture-runs", Bound::Own("Space"));
                    bar::next(ui);
                }
                light_tools(cx, ["picture-light", "picture-lit-from"], [Bound::None, Bound::None], inline);
            }
        });
    }
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// How wide the ring of the tool in hand is, in pixels of the picture.
fn wide(hand: &Hand) -> f32 {
    if hand.hold.strokes() { hand.size } else { DOT }
}

/// How wide the brush is on the thing.
fn across(hand: &Hand, skin: &Skin) -> f32 {
    hand.size / skin.map.pixels_per_unit().max(1e-6)
}
