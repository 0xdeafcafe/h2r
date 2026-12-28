//! How water looks: words, the looks as pictures, how much of one there is and
//! what is mixed in, then every number of it with a lock. A look is the map's:
//! all the water that has it changes with it.

use water_edit::{Halo, Look, Op, Part, ShoreKind, Waters};

use super::{Target, told, whose};
use crate::app::map_pack::Picture;
use crate::app::mood::capital;
use crate::app::tag_api;
use crate::app::water_look::{DRAW_FIRST, LookNow};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::picks::{self, RowDid, Words};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::screens::world::properties::shown;
use crate::ui::screens::world::{land, swatch};
use crate::ui::shell::Cx;

/// How far across what a look's picture shows is, in world units: a shore at
/// its left, and water that gets deeper by one for each two along.
const SHOWN: f32 = 14.0;
const SHORE: f32 = 0.2;
const SAND: [f32; 3] = [0.42, 0.34, 0.22];
const SKY: [f32; 3] = [0.5, 0.65, 0.85];
/// Daylight on water, over its own colour.
const DAY: f32 = 1.8;

/// The map's looks: those every map has, as this one has changed them, then
/// its own.
pub(super) fn all(waters: &Waters) -> Vec<Look> {
    let usual = Look::presets();
    let known: Vec<String> = usual.iter().map(|l| l.name.clone()).collect();
    let changed = usual.into_iter().map(|l| waters.look(&l.name).unwrap_or(l));
    changed.chain(waters.looks.iter().filter(|l| !known.contains(&l.name)).cloned()).collect()
}

/// Water of this look off a shore, from above.
fn picture(look: &Look) -> Picture {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) };
    swatch::paint(|x, y| {
        let wander = 0.025 * (y * 7.0).sin() + 0.012 * (y * 19.0 + 1.0).sin();
        let out = (x - SHORE - wander) * SHOWN;
        if out <= 0.0 {
            return mix(SAND, [0.24, 0.19, 0.12], 1.0 + out / 0.6);
        }
        let hides = 1.0 - (-3.0 * out * 0.5 / look.clarity).exp();
        let mut c = mix(SAND.map(|v| v * 0.8), look.colour.map(|v| v * DAY), hides);
        let small = (x * 61.0 + (y * 23.0).sin() * 2.0).sin() * (y * 47.0 + (x * 17.0).sin() * 2.0).sin();
        c = mix(c, SKY, look.shine + look.ripples * 0.12 * small.max(0.0));
        let open = (out / 5.0).min(1.0);
        let crest = ((out + (y * 9.0).sin() * 0.4) / look.waves.length * std::f32::consts::TAU).sin();
        c = mix(c, SKY, open * (look.waves.height * 0.5).min(0.35) * crest.max(0.0));
        let lies = if look.foam.width > 0.0 { (1.0 - out / look.foam.width).max(0.0) * look.foam.amount } else { 0.0 };
        let breaks = open * look.foam.crests * (crest - 0.9).max(0.0) * 6.0;
        mix(c, [0.9; 3], (lies * (0.7 + 0.5 * small)).max(breaks))
    })
}

pub(super) struct Looks {
    made: swatch::Made<Look>,
    words: String,
    /// What the last words had in them that means nothing.
    notes: Vec<String>,
    /// A number is being dragged: what moves it on is no step of its own.
    dragged: bool,
    set_open: bool,
    xbox_open: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Self { made: swatch::Made::new("water-look-"), words: String::new(), notes: Vec::new(), dragged: false, set_open: true, xbox_open: false }
    }
}

/// The parts a look that is picked leaves alone, under the lock at the top of
/// the pane.
pub(super) fn locks(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let count = cx.app.water_look_locked().len();
    let does = if count == 0 { "Pick what the next look leaves as it is" } else { "Some of these stay as they are when a look is picked" };
    let tool = Tool::new("water-locks", Icon::Lock, "Lock", does).on(count > 0).more();
    let app = &mut *cx.app;
    form::popup_under(ui, "water-locks", &tool, || {
        for part in Part::ALL {
            let mut on = app.water_look_locked().contains(&part);
            if land::tick(ui, &format!("water-locks-{}", part.key()), part.label(), "Stays as it is", "A look that is picked leaves it alone", &mut on) {
                let done = app.water_look_lock(part, on);
                told(app, done);
            }
        }
    });
}

/// The row of a part, by its id, and what it is.
fn row_of(part: Part) -> (&'static str, &'static str) {
    match part {
        Part::Colour => ("water-colour", "The colour of water too deep to see through"),
        Part::Clear => ("water-clear", "How far down one sees into it"),
        Part::Waves => ("water-waves", "How high they are, from the bottom of one to its top"),
        Part::WaveLength => ("water-wave-length", "From one to the next"),
        Part::WaveSpeed => ("water-wave-speed", "How fast they go"),
        Part::Ripples => ("water-ripples", "How strong the small ones are"),
        Part::FoamEdges => ("water-foam", "How much lies along the shore"),
        Part::FoamCrests => ("water-crests", "How much breaks on the tops of waves"),
        Part::Shine => ("water-shine", "How much of the sky it shows, looked straight down on"),
    }
}

/// Why water of `of` that looks like `look` has no use for a part.
fn part_off(part: Part, of: Halo, look: &Look) -> Option<&'static str> {
    let still = (look.waves.height <= 0.0).then_some("It has no waves");
    let bare = (look.shore == ShoreKind::None).then_some("It has no shore");
    match part {
        Part::Colour => of.no_colour(),
        Part::Clear => of.no_depth(),
        Part::Waves => of.no_waves(),
        Part::WaveLength | Part::WaveSpeed | Part::FoamCrests => of.no_waves().or(still),
        Part::Ripples => None,
        Part::FoamEdges => of.no_waves().or(bare),
        Part::Shine => of.no_shine(),
    }
}

impl Looks {
    fn begins(&mut self) -> bool {
        !std::mem::replace(&mut self.dragged, true)
    }

    /// The Look tab. `whole` is whether a pick is for all of the level's
    /// water.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, whole: &mut bool) {
        if !cx.ui.is_any_item_active() {
            self.dragged = false;
        }
        whose::row(cx, *whole);
        self.say(cx, on, *whole);
        let has = on.look(cx.app);
        let now = cx.app.water_look_now(&has);
        self.cards(cx, on, waters, now.as_ref(), *whole);
        for note in &self.notes {
            land::say(cx.ui, Level::Info, note);
        }
        self.how_strong(cx, on, now.as_ref());
        self.mix(cx, on, now.as_ref());
        whose::all(cx, whole);
        with_the_mood(cx);
        let Some(now) = now else { return };
        self.what_it_set(cx, on, waters, &now);
        self.on_xbox(cx);
    }

    fn say(&mut self, cx: &mut Cx<'_, '_>, on: &Target, whole: bool) {
        let words = Words {
            id: "water",
            tip: Tip::new("Say how it looks", "A water, or how it is: \u{201c}rough and dark\u{201d}, \u{201c}a clear green lake\u{201d}"),
            hint: "rough and dark",
            does: "Gives the water what the words ask for",
            off: None,
            empty: "Say how it looks first",
        };
        if !words.show(cx.ui, &mut self.words) {
            return;
        }
        let done = cx.app.water_look_words(on.id(), &self.words, whole).map(|notes| self.notes = notes);
        told(cx.app, done);
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, now: Option<&LookNow>, whole: bool) {
        let looks = all(waters);
        let does = if whole { "Gives all of the level's own water this look".to_owned() } else { format!("Gives {} this look", on.words()) };
        let of = on.whose(cx.app);
        let mixed = now.and_then(|now| now.wear.mix.as_ref());
        let mut parts = Vec::new();
        for look in &looks {
            let share = mixed.filter(|(other, _)| *other == look.name).map_or_else(String::new, |(_, share)| percent(*share));
            let picture = self.made.show(cx, &look.name, &of.wears(look.clone()), picture);
            parts.push((format!("water-look-{}", look.name), capital(&look.name), share, picture));
        }
        let cards: Vec<Card<'_>> = parts
            .iter()
            .zip(&looks)
            .map(|((id, name, share, picture), look)| Card {
                id,
                tip: Tip::new(name, &does).note("Pressed again, it is as it came"),
                note: share,
                picture: *picture,
                icon: Icon::Water,
                selected: now.is_some_and(|now| now.look.name == look.name),
                off: None,
            })
            .collect();
        let [pressed, _] = picks::cards(cx.ui, &cards, size::WEATHER_PICTURE);
        if let Some(n) = pressed {
            let done = cx.app.water_look_pick(on.id(), &looks[n].name, whole);
            told(cx.app, done);
        }
    }

    fn how_strong(&mut self, cx: &mut Cx<'_, '_>, on: &Target, now: Option<&LookNow>) {
        let ui = cx.ui;
        let off = why_off(on, now);
        let mut strong = now.map_or(100.0, |now| (now.wear.strong * 100.0).round());
        let tip = Tip::new("How strong", "How much of the look there is: at 0 the water is plain and still");
        let mut moved = false;
        land::property(ui, "water-strong", tip, None, |w| {
            moved = Number::new("water-strong", tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off).show(ui, &mut strong);
        });
        if moved {
            let begin = self.begins();
            let done = cx.app.water_look_strong(on.id(), strong / 100.0, begin);
            told(cx.app, done);
        }
    }

    /// A second look, and how much of the two is that.
    fn mix(&mut self, cx: &mut Cx<'_, '_>, on: &Target, now: Option<&LookNow>) {
        let ui = cx.ui;
        let off = why_off(on, now);
        let mix = now.and_then(|now| now.wear.mix.clone());
        let others = Look::presets();
        let names: Vec<String> = std::iter::once("Nothing".to_owned()).chain(others.iter().map(|look| capital(&look.name))).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let at = mix.as_ref().and_then(|(name, _)| others.iter().position(|look| look.name == *name)).map_or(0, |n| n + 1);
        let tip = Tip::new("Mix in", "A second look, blended into the one that is picked");
        let mut share = mix.as_ref().map_or(water_edit::dress::USUAL_SHARE, |(_, share)| *share);
        let share_tip = Tip::new("How much of it", "What of the two is the second one's");
        let (mut picked, mut moved) = (None, false);
        land::property(ui, "water-mix", tip, None, |w| {
            if mix.is_none() {
                picked = Combo::new("water-mix", tip, names[at], w).off(off).choose(ui, &names, at);
                return;
            }
            picks::halves(ui, w, |first, w| {
                if first {
                    picked = Combo::new("water-mix", tip, names[at], w).off(off).choose(ui, &names, at);
                } else {
                    let mut much = (share * 100.0).round();
                    moved = Number::new("water-share", share_tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off).show(ui, &mut much);
                    if moved {
                        share = much / 100.0;
                    }
                }
            });
        });
        let to = match picked.filter(|n| *n != at) {
            Some(n) => Some(n.checked_sub(1).map(|n| (others[n].name.clone(), share))),
            None if moved => Some(mix.map(|(name, _)| (name, share))),
            None => None,
        };
        let Some(to) = to else { return };
        let begin = !moved || self.begins();
        let done = cx.app.water_look_mix(on.id(), to, begin);
        told(cx.app, done);
    }

    /// Every part of the look. Each can be locked, and the pick's own put back.
    fn what_it_set(&mut self, cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, now: &LookNow) {
        let ui = cx.ui;
        let by = now.mood.clone().unwrap_or_else(|| capital(&now.look.name));
        let count = Part::ALL.len();
        let note = if now.changed.is_empty() { count.to_string() } else { format!("{count}, {} changed", now.changed.len()) };
        form::band(ui, "water-set-rows", &format!("What {by} set"), &note, &mut self.set_open);
        if !self.set_open {
            return;
        }
        let mut look = now.look.clone();
        let mut changed = false;
        for part in Part::ALL {
            let did = row(cx, on, part, now, &mut look, &mut changed);
            if did.lock {
                let on = !cx.app.water_look_locked().contains(&part);
                let done = cx.app.water_look_lock(part, on);
                told(cx.app, done);
            }
            if did.back {
                let done = cx.app.water_look_back(on.id(), part);
                told(cx.app, done);
            }
        }
        changed |= shore_rows(cx, on, &mut look);
        changed |= drawn_by(cx, &mut look);
        if changed {
            on.edit(cx, &[Op::PutLook { look, at: None }]);
        }
        own_look(cx, on, waters, now);
    }

    /// What of it an original Xbox has when the level is exported: nothing.
    fn on_xbox(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "water-xbox", "Original Xbox", "none of it goes across", &mut self.xbox_open);
        if self.xbox_open {
            let tip = Tip::new("Instead", "An original Xbox has nothing to draw these waves and this foam with");
            shown(ui, "water-xbox-instead", tip, "The water the level had");
        }
    }
}

/// Why there can be no more and no less of the look of `on`.
fn why_off<'a>(on: &Target, now: Option<&'a LookNow>) -> Option<&'a str> {
    if matches!(on, Target::Next) {
        return Some(DRAW_FIRST);
    }
    now.and_then(|now| now.off.as_deref())
}

/// Whether a mood that is picked gives the water its look.
fn with_the_mood(cx: &mut Cx<'_, '_>) {
    let mut goes = cx.app.water_goes_with_mood();
    let does = "A mood that is picked gives the level's own water its look. Water the level came with stays as it is";
    if land::tick(cx.ui, "water-with-mood", "", "Goes with the mood", does, &mut goes) {
        let done = cx.app.water_go_with_mood(goes);
        told(cx.app, done);
    }
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// The row of one part: its lock, its mark, and its number. `changed` when
/// that moved.
fn row(cx: &mut Cx<'_, '_>, on: &Target, part: Part, now: &LookNow, look: &mut Look, changed: &mut bool) -> RowDid {
    let ui = cx.ui;
    let (id, does) = row_of(part);
    let all_of_it = format!("All water that looks like {} changes with it", capital(&look.name));
    let tip = Tip::new(part.label(), does).note(&all_of_it);
    let off = part_off(part, on.whose(cx.app), look);
    let shown = picks::Row { id, tip, changed: now.changed.contains(&part), locked: cx.app.water_look_locked().contains(&part), off };
    if part == Part::Colour {
        return shown.show(ui, |w| *changed |= swatch::colour_in(ui, id, tip, &mut look.colour, w, 1.0, off));
    }
    let (value, ends, step, unit) = match part {
        Part::Colour | Part::Clear => (&mut look.clarity, [0.05, 60.0], 0.02, "units"),
        Part::Waves => (&mut look.waves.height, [0.0, 4.0], 0.01, "units high"),
        Part::WaveLength => (&mut look.waves.length, [0.2, 60.0], 0.05, "units"),
        Part::WaveSpeed => (&mut look.waves.speed, [0.0, 20.0], 0.02, "units a second"),
        Part::Ripples => (&mut look.ripples, [0.0, 1.0], 0.005, ""),
        Part::FoamEdges => (&mut look.foam.amount, [0.0, 1.0], 0.005, ""),
        Part::FoamCrests => (&mut look.foam.crests, [0.0, 1.0], 0.005, ""),
        Part::Shine => (&mut look.shine, [0.0, 1.0], 0.002, ""),
    };
    let decimals = if step < 0.01 { 3 } else { 2 };
    shown.show(ui, |w| *changed |= Number::new(id, tip, w).ends(ends).step(step, decimals).unit(unit).off(off).show(ui, value))
}

/// Where its shore comes from, and how far out its foam lies.
fn shore_rows(cx: &mut Cx<'_, '_>, on: &Target, look: &mut Look) -> bool {
    let ui = cx.ui;
    let of = on.whose(cx.app);
    let mut changed = false;
    let tip = Tip::new("Shore", super::shore::TIP);
    let words = ShoreKind::ALL.map(ShoreKind::words);
    let at = ShoreKind::ALL.iter().position(|kind| *kind == look.shore).unwrap_or(0);
    let mut picked = None;
    land::property(ui, "water-look-shore", tip, None, |w| {
        picked = Combo::new("water-look-shore", tip, words[at], w).off(of.no_waves()).choose(ui, &words, at);
    });
    if let Some(n) = picked.filter(|n| *n != at) {
        look.shore = ShoreKind::ALL[n];
        changed = true;
    }
    if look.foam.amount > 0.0 {
        let usual = Look::preset_of(&look.name).map_or(look.foam.width, |usual| usual.foam.width);
        let tip = Tip::new("Foam reaches", "How far out from the shore it lies");
        let off = part_off(Part::FoamEdges, of, look);
        changed |= land::number(ui, "water-foam-width", tip, usual, &mut look.foam.width, |n| n.ends([0.0, 20.0]).step(0.02, 2).unit("units").off(off));
    }
    changed
}

/// Makes a look of its own of these numbers, or takes one out of the map.
fn own_look(cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, now: &LookNow) {
    let ui = cx.ui;
    let name = &now.look.name;
    let own = waters.looks.iter().any(|l| l.name == *name);
    let mine = Look::preset(name).is_none();
    land::action_row(ui, |w, buttons| {
        let half = land::half(w);
        if buttons.show(Button::new("water-look-new", "Keep as new", "Makes another look of these numbers, for this water alone to have").width(half)) {
            let done = cx.app.water_look_new(on.id(), &new_name(waters, name));
            told(cx.app, done);
        }
        let (words, does) =
            if mine { ("Take it away", "Takes this look out of the map") } else { ("As it was", "Gives the look back the numbers it came with") };
        let used = mine && uses(waters, name);
        let off = if used { Some("Water has this look: give it another first") } else { (!own).then_some("It is as it came") };
        if buttons.show(Button::new("water-look-back", words, does).width(half).off(off)) {
            let done = if mine { cx.app.pools_do(&[Op::RemoveLook { name: name.clone() }]) } else { cx.app.water_look_pick(on.id(), name, false) };
            told(cx.app, done);
        }
    });
}

/// Which of the level's own water materials draws it, or these numbers.
fn drawn_by(cx: &mut Cx<'_, '_>, look: &mut Look) -> bool {
    let mut own = cx.app.desk().water_looks();
    own.retain(|l| l != level_packs::water_authored::PLAIN);
    if own.is_empty() && look.material.is_none() {
        return false;
    }
    if let Some(m) = look.material.as_ref().filter(|m| !own.contains(m)) {
        own.push(m.clone());
    }
    let names: Vec<&str> = std::iter::once("These numbers").chain(own.iter().map(|l| tag_api::path_leaf(l).unwrap_or(l))).collect();
    let on = look.material.as_ref().and_then(|m| own.iter().position(|l| l == m)).map_or(0, |n| n + 1);
    let tip = Tip::new("Drawn with", "The numbers here, or one of the level's own water materials in place of them");
    let Some(n) = land::choice(cx.ui, "water-material", tip, &names, on) else {
        return false;
    };
    look.material = n.checked_sub(1).map(|n| own[n].clone());
    true
}

fn uses(waters: &Waters, name: &str) -> bool {
    waters.level.look == name || waters.bodies.iter().any(|b| b.look == name)
}

/// `name` with the first number after it that no look has.
fn new_name(waters: &Waters, name: &str) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    (2..).map(|n| format!("{stem} {n}")).find(|name| waters.look(name).is_none()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_s_own_look_takes_the_place_of_the_one_it_is_named_after() {
        let mut waters = Waters::default();
        let murky = Look { clarity: 0.3, ..waters.look("lake").unwrap() };
        let mine = Look { name: "tar".into(), ..murky.clone() };
        waters.apply(&Op::PutLook { look: murky.clone(), at: None }).unwrap();
        waters.apply(&Op::PutLook { look: mine, at: None }).unwrap();
        let looks = all(&waters);
        assert_eq!(looks.len(), Look::presets().len() + 1);
        assert_eq!(looks[1], murky);
        assert_eq!(looks.last().map(|l| l.name.as_str()), Some("tar"));
        assert_eq!((new_name(&waters, "lake"), new_name(&waters, "lake 2"), capital("ice melt")), ("lake 2".into(), "lake 2".into(), "Ice melt".into()));
    }

    #[test]
    fn a_look_s_picture_is_its_water() {
        let look = |name: &str| Waters::default().look(name).unwrap();
        let far = |p: &Picture| p.rgba[(p.width as usize - 2) * 4..][..3].to_vec();
        let (sea, marsh) = (picture(&look("sea")), picture(&look("marsh")));
        assert_ne!(far(&sea), far(&marsh));
        assert!(far(&sea)[2] > far(&sea)[0], "the sea is blue");
        assert_eq!(sea.rgba[..3], marsh.rgba[..3], "and the shore is the same");
    }
}
