//! The stripe tool (docs/apps/studio/design/picture.md, "A stripe"): bands
//! that are put on the picture or on what wears it, slid and widened on
//! either, and that stay a stripe for as long as nobody paints on their
//! layer. What a stripe is, is `bitmap_edit`'s; where its lines lie is
//! `app::bitmap_preview`'s.

use std::sync::Arc;

use bitmap_edit::{Around, BandLine, MeshHit, NodeId, Stripe};
use dear_imgui_rs::{Key, Ui};

use super::hand::{Hand, Hold};
use super::sheet::picked;
use crate::app::App;
use crate::app::bitmap_preview::{CM, Met, Skin, Striped};
use crate::app::model_view::Orbit;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::easel::Mark;
use crate::ui::kit::field::{Change, Combo, Number, colour};
use crate::ui::kit::form::Property;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::stage::Over;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::screens::parts::{Run, opens};

const NUMBER_W: f32 = size::VALUE_ROW_INLINE;
const WAY_W: f32 = size::FORM_INLINE_MIN;
/// How wide a band is, in centimetres, and the least and the most.
const WIDE: f32 = 4.0;
const WIDTHS: [f32; 2] = [0.1, 5000.0];
const MOST_BANDS: f32 = 64.0;
/// How much of a band's width at each side of an edge takes hold of that
/// edge, and how many points do at least.
const EDGE: f32 = 0.2;
const EDGE_POINTS: f32 = 5.0;
/// How large a grip is on the thing, from its middle, in points.
const GRIP: f32 = 4.0;
/// How far a line's end is from a cut and still on it, as a share of the
/// width.
const ON_CUT: f32 = 1e-3;

const AROUND: [(&str, &str); 3] = [
    ("Flat", "On the side it was put on, and not round the edge of it"),
    ("Round it", "All the way round, as tape goes"),
    ("Straight through", "On the side it was put on, and on the far side"),
];
const WAYS: [&str; 3] = ["Front to back", "Side to side", "Top to bottom"];

/// What the next stripe is, and the picked one while the tool is in hand.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Banding {
    pub around: Around,
    /// The way the bands follow one another. `None` is the way the thing is
    /// longest.
    pub along: Option<[f32; 3]>,
    /// In units of the world.
    pub wide: f32,
    pub edge: f32,
    pub wear: f32,
    pub skips: Vec<String>,
}

impl Default for Banding {
    fn default() -> Self {
        Self { around: Around::Round, along: None, wide: WIDE / CM, edge: 0.0, wear: 0.0, skips: Vec::new() }
    }
}

fn axis(n: usize) -> [f32; 3] {
    std::array::from_fn(|k| if k == n { 1.0 } else { 0.0 })
}

impl Banding {
    fn along(&self, skin: &Skin) -> [f32; 3] {
        self.along.unwrap_or_else(|| axis(skin.longest()))
    }

    /// `s` as this and the colour in hand have it. Bands that are to follow
    /// one another another way are as far along that as they were.
    fn on(&self, s: &Stripe, [r, g, b]: [u8; 3], skin: &Skin) -> Stripe {
        let along = self.along.unwrap_or(s.along);
        let mut to = Stripe {
            around: self.around,
            along,
            wide: self.wide,
            edge: self.edge,
            wear: self.wear,
            skips: self.skips.clone(),
            colour: [r, g, b, s.colour[3]],
            ..s.clone()
        };
        if along != s.along {
            let ([a, b], [c, d]) = (skin.reach(s.along), skin.reach(along));
            for band in &mut to.bands {
                *band = c + (*band - a) / (b - a).max(1e-6) * (d - c);
            }
        }
        to
    }

    fn take(&mut self, s: &Stripe) {
        *self = Self { around: s.around, along: Some(s.along), wide: s.wide, edge: s.edge, wear: s.wear, skips: s.skips.clone() };
    }

    /// One step wider or thinner, as `]` and `[` go: a tenth, and half a
    /// centimetre at least.
    pub(super) fn wider(&mut self, by: i32) {
        let cm = self.wide * CM;
        let step = (cm * 0.1).max(0.5);
        let to = ((cm + step * by as f32) * 10.0).round() / 10.0;
        self.wide = to.clamp(WIDTHS[0], WIDTHS[1]) / CM;
    }

    /// Leaves part `name` alone, or takes it again.
    fn skip(&mut self, name: &str) {
        match self.skips.iter().position(|s| s == name) {
            Some(n) => {
                self.skips.remove(n);
            }
            None => self.skips.push(name.to_owned()),
        }
    }
}

/// How the pointer is on one of the two sides.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pointer {
    /// In pixels of the picture, or in points of the thing's room.
    pub at: [f32; 2],
    pub met: Option<Met>,
    /// How much of `at` a point of the screen is.
    pub point: f32,
    pub down: bool,
    pub held: bool,
}

/// How a drag on a side goes along the thing: for a point of that side
/// across and one down.
pub(super) enum Way {
    Picture,
    Thing { orbit: Orbit, size: [u32; 2], room: [f32; 2] },
}

impl Way {
    fn slope(&self, skin: &Skin, met: &Met, along: [f32; 3]) -> Option<[f32; 2]> {
        match self {
            Way::Picture => skin.map.way_on(met.hit.face, along),
            Way::Thing { orbit, size, room } => skin.drag_along(orbit, *size, *room, met.at, met.facing, along),
        }
    }
}

struct Held {
    /// The layer, or the one a new one goes over.
    id: Option<NodeId>,
    over: Option<NodeId>,
    /// The stripe before any of it, when there was one.
    was: Option<Stripe>,
    /// The stripe as it was taken hold of, the last one that was laid, and
    /// the band in hand.
    from: Stripe,
    laid: Stripe,
    band: usize,
    /// Its edge is dragged.
    edge: bool,
    at: [f32; 2],
    slope: [f32; 2],
    /// Where along the thing it was taken hold of.
    place: f32,
}

/// What is drawn of the picked stripe on both sides.
pub(super) struct Laid {
    of: (Arc<Skin>, Stripe),
    is: Striped,
    /// Each line's band, and whether it is one of that one's two cuts: the
    /// lower or the upper.
    bands: Vec<(usize, Option<bool>)>,
}

#[derive(Default)]
pub(super) struct Bands {
    held: Option<Held>,
    /// The band that was touched last, and where on the thing.
    touched: Option<(usize, [f32; 3])>,
    /// What the tool and the layer last agreed on.
    agreed: Option<(NodeId, Stripe)>,
    laid: Option<Laid>,
    /// The band of its fields is folded.
    folded: bool,
}

fn number(ui: &Ui, id: &str, words: &str, does: &str, unit: &str, [lo, hi]: [f32; 2], decimals: usize, value: &mut f32) -> bool {
    bar::word(ui, words);
    let step = 0.1f32.powi(decimals as i32);
    let field = Number::new(id, Tip::new(words, does), NUMBER_W).step(step, decimals).unit(unit);
    let went = bar::centred(ui, size::FIELD, || field.show(ui, value));
    *value = value.clamp(lo, hi);
    went
}

/// Along which way the bands go, in words.
fn way_words(along: [f32; 3], weapon: bool) -> &'static str {
    match (0..3).find(|n| along[*n].abs() > 0.999) {
        Some(0) if weapon => "Barrel",
        Some(n) => WAYS[n],
        None => "Its own way",
    }
}

/// The tool's options.
pub(super) fn options(ui: &Ui, app: &mut App, hand: &mut Hand) {
    bar::word(ui, "Lay it");
    let banding = &mut hand.banding;
    const ALL: [Around; 3] = [Around::Flat, Around::Round, Around::Through];
    let now = ALL.iter().position(|a| *a == banding.around).unwrap_or(1);
    if let Some(n) = tabs::switch(ui, "stripe-around", &AROUND, now) {
        banding.around = ALL[n];
    }
    bar::next(ui);
    let mut cm = banding.wide * CM;
    if number(ui, "stripe-wide", "Wide", "How wide a band is on the thing, wherever it goes. [ and ] step it", "cm", WIDTHS, 1, &mut cm) {
        banding.wide = cm / CM;
    }
    bar::next(ui);
    let mut edge = banding.edge * 100.0;
    if number(ui, "stripe-edge", "Edge", "How much of a band fades out at its edges", "%", [0.0, 100.0], 0, &mut edge) {
        banding.edge = edge / 100.0;
    }
    bar::next(ui);
    bar::word(ui, "Along");
    let weapon = app.bitmap_preview_is_weapon();
    let longest = app.bitmap_skin().and_then(Result::ok).map_or(0, |s| s.longest());
    let along = banding.along.unwrap_or_else(|| axis(longest));
    let tip = Tip::new("Along", "The way the bands follow one another. Each lies across it");
    Combo::new("stripe-along", tip, way_words(along, weapon), WAY_W).bar().list(ui, || {
        for n in 0..3 {
            let to = axis(n);
            if MenuRow::new(&format!("along-{n}"), way_words(to, weapon)).radio(along == to).show(ui) {
                banding.along = Some(to);
            }
        }
    });
}

impl Laid {
    fn new(skin: &Arc<Skin>, stripe: Stripe) -> Option<Self> {
        let is = skin.striped(&stripe).ok()?;
        let half = stripe.wide * 0.5;
        let near = stripe.wide * ON_CUT + 1e-6;
        let band = |l: &BandLine| {
            let ends = l.on_model.map(|p| stripe.place_of(p));
            let n = stripe.nearest((ends[0] + ends[1]) * 0.5).map_or(0, |(n, _)| n);
            let cut = [(false, -half), (true, half)].into_iter();
            let mut cut = cut.filter(|(_, by)| ends.iter().all(|e| (e - stripe.bands[n] - by).abs() < near));
            (n, cut.next().map(|(upper, _)| upper))
        };
        let bands = is.lines.iter().map(band).collect();
        Some(Self { of: (Arc::clone(skin), stripe), is, bands })
    }

    /// The two lines a grip is on, the lower first: of band `n`, the ones
    /// nearest to `at` among `of`.
    fn grips(&self, n: usize, at: [f32; 3], of: impl Iterator<Item = usize> + Clone) -> [Option<usize>; 2] {
        let far = |i: usize| {
            let [a, b] = self.is.lines[i].on_model;
            (0..3).map(|k| ((a[k] + b[k]) * 0.5 - at[k]).powi(2)).sum::<f32>()
        };
        [false, true].map(|upper| of.clone().filter(|i| self.bands[*i] == (n, Some(upper))).min_by(|a, b| far(*a).total_cmp(&far(*b))))
    }
}

fn middle<const N: usize>([a, b]: [[f32; N]; 2]) -> [f32; N] {
    std::array::from_fn(|k| (a[k] + b[k]) * 0.5)
}

impl Bands {
    /// A band is dragged.
    pub(super) fn busy(&self) -> bool {
        self.held.is_some()
    }

    /// Another picture or another view is in front.
    pub(super) fn leave(&mut self, run: &mut Run) {
        if self.held.take().is_some() {
            run.dragged(true);
        }
        *self = Self { folded: self.folded, ..Self::default() };
    }

    /// The tool and the picked stripe are the same: what is said of the tool
    /// goes to the layer, and a stripe that is picked, or changed another
    /// way, gives the tool its own. Then its lines, for both sides.
    pub(super) fn follow(&mut self, app: &mut App, hand: &mut Hand, run: &mut Run, skin: Option<&Arc<Skin>>) {
        let now = app.stripe_picked().filter(|_| hand.hold == Hold::Stripe);
        let (Some((id, stripe)), Some(skin)) = (now, skin) else {
            (self.agreed, self.laid, self.touched) = (None, None, None);
            return;
        };
        let mut stripe = stripe;
        if self.agreed.as_ref().is_some_and(|(of, was)| *of == id && *was == stripe) && self.held.is_none() {
            let wanted = hand.banding.on(&stripe, hand.colours[0], skin);
            if wanted != stripe {
                match app.stripe_lay(run.typed(), Some(id), None, &wanted, skin) {
                    Ok(_) => stripe = wanted,
                    Err(why) => {
                        hand.banding.take(&stripe);
                        app.info(why);
                    }
                }
            }
        } else {
            hand.banding.take(&stripe);
            let [r, g, b, _] = stripe.colour;
            hand.colours[0] = [r, g, b];
        }
        if self.touched.is_some_and(|(n, _)| n >= stripe.bands.len()) {
            self.touched = None;
        }
        if !self.laid.as_ref().is_some_and(|l| Arc::ptr_eq(&l.of.0, skin) && l.of.1 == stripe) {
            self.laid = Laid::new(skin, stripe.clone());
        }
        self.agreed = Some((id, stripe));
    }

    /// The picked stripe's lines on the picture, a list for the bands and
    /// one for the band that was touched, and that one's two grips.
    pub(super) fn on_picture(&self) -> OnPicture {
        let Some(laid) = &self.laid else { return OnPicture::default() };
        let hot = self.touched.map(|(n, _)| n);
        let split = |on: bool| {
            let all = laid.is.on_picture().into_iter().zip(&laid.bands);
            all.filter(|(_, (n, _))| (Some(*n) == hot) == on).map(|(l, _)| l).collect()
        };
        let grips = self.touched.map(|(n, at)| laid.grips(n, at, 0..laid.is.lines.len())).unwrap_or_default();
        OnPicture { bands: split(false), hot: split(true), grips: grips.into_iter().flatten().map(|i| middle(laid.is.lines[i].on_picture)).collect(), held: self.held.as_ref().is_some_and(|h| h.edge) }
    }

    /// The same on the thing, as far as it can be seen from there.
    pub(super) fn on_thing(&self, orbit: &Orbit, size: [u32; 2], room: [f32; 2]) -> Vec<Over> {
        let Some(laid) = &self.laid else { return Vec::new() };
        let hot = self.touched.map(|(n, _)| n);
        let seen = laid.of.0.seen_bands(&laid.is.lines, orbit, size);
        let ink = |n: usize| if Some(laid.bands[n].0) == hot { t::ACCENT } else { t::TEXT };
        let mut over: Vec<Over> = seen.iter().map(|(n, [from, to])| Over::Line { from: *from, to: *to, ink: ink(*n) }).collect();
        let Some((n, at)) = self.touched else { return over };
        for i in laid.grips(n, at, seen.iter().map(|(n, _)| *n)).into_iter().flatten() {
            let Some(at) = laid.of.0.seen_at(orbit, size, middle(laid.is.lines[i].on_model)) else { continue };
            let by = [0, 1].map(|k| GRIP / room[k].max(1.0));
            let ends = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|s: [f32; 2]| [at[0] + s[0] * by[0], at[1] + s[1] * by[1]]);
            over.extend((0..4).map(|k| Over::Line { from: ends[k], to: ends[(k + 1) % 4], ink: t::TEXT }));
        }
        over
    }

    // -------------------------------------------------------------- dragging

    /// The pointer on the picture or on the thing does what the tool does.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn work(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, run: &mut Run, skin: &Skin, pointer: &Pointer, way: &Way) {
        let went = if self.held.is_some() && ui.is_key_pressed(Key::Escape) {
            self.drop_it(app, run)
        } else if pointer.down {
            match pointer.met {
                Some(met) if ui.io().key_alt() => {
                    self.skip(app, hand, skin, &met.hit);
                    Ok(())
                }
                Some(met) => self.press(app, hand, run, skin, pointer, &met, way),
                None => Err("None of what wears it shows this part of the picture".to_owned()),
            }
        } else if !pointer.held {
            if self.held.take().is_some() {
                run.dragged(true);
            }
            Ok(())
        } else {
            self.go(app, run, skin, pointer.at)
        };
        if let Err(why) = went {
            app.info(why);
        }
    }

    /// The piece that is pressed on is left alone, or not any more.
    fn skip(&mut self, app: &mut App, hand: &mut Hand, skin: &Skin, hit: &MeshHit) {
        if app.stripe_picked().is_none() {
            return app.info("Put a stripe on first. Then Option and a press leaves a piece alone");
        }
        if let Some(name) = skin.piece_name(hit.face) {
            hand.banding.skip(&name);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn press(&mut self, app: &mut App, hand: &Hand, run: &mut Run, skin: &Skin, pointer: &Pointer, met: &Met, way: &Way) -> Result<(), String> {
        let at = pointer.at;
        let now = app.stripe_picked();
        let along = now.as_ref().map_or_else(|| hand.banding.along(skin), |(_, s)| s.along);
        // A band can be put on where it cannot be dragged.
        let slope = way.slope(skin, met, along).unwrap_or_default();
        let (id, over) = (now.as_ref().map(|(id, _)| *id), picked(app));
        let was = now.map(|(_, s)| s);
        let mut from = was.clone().unwrap_or_else(|| {
            let [r, g, b] = hand.colours[0];
            let Banding { around, wide, edge, wear, .. } = hand.banding;
            // Pieces are numbered anew on each thing: only what it has.
            let skips = hand.banding.skips.iter().filter(|s| skin.has_part(s)).cloned().collect();
            Stripe { around, along, facing: met.facing, bands: Vec::new(), wide, edge, colour: [r, g, b, 255], wear, skips }
        });
        let place = from.place_of(met.at);
        let half = from.wide * 0.5;
        let near = slope[0].hypot(slope[1]) * pointer.point * EDGE_POINTS;
        let grab = (from.wide * EDGE).max(near);
        let on = from.nearest(place).filter(|(_, off)| off.abs() <= half + grab);
        let (band, edge) = match on {
            // One too thin on the screen to tell its edge from it is moved.
            Some((n, off)) => (n, half > grab && off.abs() >= half - grab.min(half * 0.5)),
            None => {
                if from.bands.len() as f32 >= MOST_BANDS {
                    return Err(format!("A stripe has at most {MOST_BANDS} bands"));
                }
                from.bands.push(place);
                (from.bands.len() - 1, false)
            }
        };
        if on.is_none() {
            app.stripe_lay(run.dragged(false), id, over, &from, skin)?;
            app.textures.remember(from.colour);
        }
        self.touched = Some((band, met.at));
        self.held = Some(Held { id, over, was, laid: from.clone(), from, band, edge, at, slope, place });
        Ok(())
    }

    fn go(&mut self, app: &mut App, run: &mut Run, skin: &Skin, at: [f32; 2]) -> Result<(), String> {
        let Some(h) = &mut self.held else { return Ok(()) };
        let by = (0..2).map(|i| (at[i] - h.at[i]) * h.slope[i]).sum::<f32>();
        let mut to = h.from.clone();
        if h.edge {
            // The other edge goes as far the other way.
            let was = (h.place - h.from.bands[h.band]).abs();
            let now = (h.place + by - h.from.bands[h.band]).abs();
            to.wide = (h.from.wide + 2.0 * (now - was)).clamp(WIDTHS[0] / CM, WIDTHS[1] / CM);
        } else {
            to.bands[h.band] += by;
        }
        if to == h.laid {
            return Ok(());
        }
        app.stripe_lay(run.dragged(false), h.id, h.over, &to, skin)?;
        if let Some((_, on)) = &mut self.touched {
            let along = to.along;
            let (a, b) = (to.bands[h.band], h.laid.bands[h.band]);
            let long = along.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
            *on = std::array::from_fn(|k| on[k] + along[k] / long * (a - b));
        }
        h.laid = to;
        Ok(())
    }

    /// What was dragged is as it was before.
    fn drop_it(&mut self, app: &mut App, run: &mut Run) -> Result<(), String> {
        let Some(h) = self.held.take() else { return Ok(()) };
        let went = if h.was.as_ref() == Some(&h.laid) { Ok(()) } else { app.pixels_undo(false).map(drop) };
        run.dragged(true);
        self.touched = None;
        went
    }

    // -------------------------------------------------------------- the keys

    /// The keys of the tool. Whether `key` was one that nothing else is to
    /// have.
    pub(super) fn keys(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, run: &mut Run) -> bool {
        if hand.hold != Hold::Stripe || self.held.is_some() {
            return false;
        }
        for (key, by) in [(Key::LeftBracket, -1), (Key::RightBracket, 1)] {
            if ui.is_key_pressed(key) {
                hand.banding.wider(by);
            }
        }
        let Some((id, stripe)) = app.stripe_picked() else { return false };
        let Some(skin) = self.laid.as_ref().map(|l| Arc::clone(&l.of.0)) else { return false };
        let step = if ui.io().key_shift() { 10.0 } else { 1.0 } / CM;
        for (key, by) in [(Key::LeftArrow, -step), (Key::RightArrow, step)] {
            if ui.is_key_pressed(key) {
                let mut to = stripe.clone();
                for (n, band) in to.bands.iter_mut().enumerate() {
                    if self.touched.is_none_or(|(on, _)| on == n) {
                        *band += by;
                    }
                }
                if let Err(why) = app.stripe_lay(run.typed(), Some(id), None, &to, &skin) {
                    app.info(why);
                }
            }
        }
        let gone = [Key::Delete, Key::Backspace].iter().any(|k| ui.is_key_pressed_with_repeat(*k, false));
        if !gone {
            return false;
        }
        let went = match self.touched.take().filter(|_| stripe.bands.len() > 1) {
            Some((n, _)) => {
                let mut to = stripe;
                to.bands.remove(n);
                app.stripe_lay(None, Some(id), None, &to, &skin).map(drop)
            }
            None => app.picture_edit(None, |d| d.remove(id)),
        };
        if let Err(why) = went {
            app.info(why);
        }
        true
    }

    // ------------------------------------------------------------ its fields

    /// What the picked stripe is, under the layers, when that is one.
    pub(super) fn fields(&mut self, ui: &Ui, app: &mut App, run: &mut Run, off: Option<&str>) {
        let Some((id, stripe)) = app.stripe_picked() else { return };
        let mut open = !self.folded;
        opens(ui, "picture-stripe", "This stripe", "", &mut open);
        self.folded = !open;
        if !open {
            return;
        }
        let skin = app.bitmap_skin();
        let off = off.or(match &skin {
            Some(Ok(_)) => None,
            Some(Err(_)) => Some("Nothing it can be laid on wears the picture"),
            None => Some("What wears it is still being laid out"),
        });
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        let mut to = stripe.clone();
        let row = |id: &str, name: &str, does: &str, field: &mut dyn FnMut(f32)| {
            Property { id, tip: Tip::new(name, does), off, ..Property::default() }.show(ui, |w, _| field(w));
        };
        row("stripe-colour", "Colour", "What it is painted in", &mut |w| {
            let [r, g, b, a] = to.colour;
            let mut c = [r, g, b].map(|v| f32::from(v) / 255.0);
            if colour(ui, "stripe-colour-is", Tip::new("Colour", "What it is painted in"), &mut c, w, Change::None, off) {
                let [r, g, b] = c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
                to.colour = [r, g, b, a];
            }
        });
        row("stripe-bands", "Bands", "How many there are. More go on after the last, as far apart as the last two", &mut |w| {
            let mut n = to.bands.len() as f32;
            let field = Number::new("stripe-bands-are", Tip::new("Bands", "How many there are"), w).step(0.05, 0);
            if field.show(ui, &mut n) {
                count(&mut to, n.round().clamp(1.0, MOST_BANDS) as usize);
            }
        });
        row("stripe-width", "Wide", "How wide a band is on the thing", &mut |w| {
            let mut cm = to.wide * CM;
            if Number::new("stripe-width-is", Tip::new("Wide", "How wide a band is on the thing"), w).step(0.1, 1).unit("cm").show(ui, &mut cm) {
                to.wide = cm.clamp(WIDTHS[0], WIDTHS[1]) / CM;
            }
        });
        const WEAR: &str = "How much of the wear of the picture under all the layers is seen in it: its scratches and dirt, without its colours";
        row("stripe-wear", "Old wear shows", WEAR, &mut |w| {
            let mut wear = to.wear * 100.0;
            if Number::new("stripe-wear-is", Tip::new("Old wear shows", WEAR), w).ends([0.0, 100.0]).step(1.0, 0).unit("%").show(ui, &mut wear) {
                to.wear = (wear / 100.0).clamp(0.0, 1.0);
            }
        });
        if let Some(Ok(skin)) = &skin {
            row("stripe-skips", "Skips", SKIPS, &mut |w| skips(ui, skin, &mut to.skips, w));
        }
        if to != stripe
            && let Some(Ok(skin)) = &skin
            && let Err(why) = app.stripe_lay(run.typed(), Some(id), None, &to, skin)
        {
            app.info(why);
        }
    }

    /// What is said of the picked stripe over the picture, and the faces it
    /// is on.
    pub(super) fn said(&self) -> Option<(String, &[u32])> {
        let is = &self.laid.as_ref()?.is;
        let words = match is.pieces {
            0 => "One stripe, on none of it".to_owned(),
            1 => "One stripe, 1 piece".to_owned(),
            n => format!("One stripe, {n} pieces"),
        };
        Some((words, &is.faces))
    }
}

const SKIPS: &str = "The parts it leaves alone. Option and a press on a piece, with the tool in hand, does the same";

/// Gives `s` `n` bands: more after its last, as far on as the last two are
/// apart, or without its last ones.
fn count(s: &mut Stripe, n: usize) {
    s.bands.truncate(n.max(1));
    while s.bands.len() < n {
        let last = s.bands[s.bands.len() - 1];
        let apart = s.bands.len().checked_sub(2).map_or(s.wide * 2.0, |k| last - s.bands[k]);
        s.bands.push(last + if apart.abs() > 1e-6 { apart } else { s.wide * 2.0 });
    }
}

/// The parts with a name and the pieces that are left alone.
fn skips(ui: &Ui, skin: &Skin, skips: &mut Vec<String>, w: f32) {
    let words = if skips.is_empty() { "Nothing".to_owned() } else { skips.join(", ") };
    let mut turn = None;
    Combo::new("stripe-skips-are", Tip::new("Skips", SKIPS), &words, w).list(ui, || {
        if skin.parts().is_empty() && skips.is_empty() {
            MenuRow::new("skip-none", "Its parts have no names").off(Some("Option and a press leaves a piece alone")).show(ui);
        }
        let parts = skin.parts().iter();
        let pieces = skips.iter().filter(|s| !skin.parts().contains(s));
        for name in parts.chain(pieces) {
            if MenuRow::new(&format!("skip-{name}"), name).check(skips.contains(name)).show(ui) {
                turn = Some(name.clone());
            }
        }
        if !skips.is_empty() {
            menu::rule(ui);
            if MenuRow::new("skip-all", "Skip nothing").show(ui) {
                turn = Some(String::new());
            }
        }
    });
    match turn {
        Some(name) if name.is_empty() => skips.clear(),
        Some(name) => match skips.iter().position(|s| *s == name) {
            Some(n) => {
                skips.remove(n);
            }
            None => skips.push(name),
        },
        None => {}
    }
}

/// The picked stripe on the picture.
#[derive(Default)]
pub(super) struct OnPicture {
    bands: Vec<[[f32; 2]; 2]>,
    hot: Vec<[[f32; 2]; 2]>,
    grips: Vec<[f32; 2]>,
    held: bool,
}

impl OnPicture {
    pub(super) fn marks(&self) -> Vec<Mark<'_>> {
        let lines = [(&self.bands, t::TEXT), (&self.hot, t::ACCENT)];
        let mut marks: Vec<Mark<'_>> = lines.into_iter().filter(|(l, _)| !l.is_empty()).map(|(lines, ink)| Mark::Wires { lines, ink }).collect();
        marks.extend(self.grips.iter().map(|at| Mark::Corner { at: *at, held: self.held }));
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripe(bands: &[f32]) -> Stripe {
        Stripe { around: Around::Round, along: axis(0), facing: axis(2), bands: bands.to_vec(), wide: 0.1, edge: 0.0, colour: [1, 2, 3, 200], wear: 0.0, skips: Vec::new() }
    }

    #[test]
    fn more_bands_go_on_as_the_last_two_do() {
        let mut s = stripe(&[0.0, 0.25]);
        count(&mut s, 4);
        assert_eq!(s.bands, [0.0, 0.25, 0.5, 0.75]);
        count(&mut s, 1);
        assert_eq!(s.bands, [0.0]);
        count(&mut s, 2);
        assert_eq!(s.bands, [0.0, 0.2]);
    }

    #[test]
    fn the_keys_step_a_band_by_half_a_centimetre_or_a_tenth() {
        let mut b = Banding::default();
        let cm = |b: &Banding| (b.wide * CM * 10.0).round() / 10.0;
        b.wider(1);
        assert_eq!(cm(&b), 4.5);
        b.wide = 50.0 / CM;
        b.wider(-1);
        assert_eq!(cm(&b), 45.0);
        b.wide = 0.2 / CM;
        b.wider(-1);
        assert_eq!(cm(&b), 0.1);
    }

    #[test]
    fn a_part_is_skipped_and_taken_again() {
        let mut b = Banding::default();
        b.skip("grip");
        b.skip("sight");
        b.skip("grip");
        assert_eq!(b.skips, ["sight"]);
    }
}
