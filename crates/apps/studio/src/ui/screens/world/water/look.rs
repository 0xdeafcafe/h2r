//! How water looks: the looks as pictures, and the numbers of the one that is
//! picked. A look is the map's: all the water that has it changes with it.

use water_edit::{Halo, Look, Op, ShoreKind, Waters};

use super::Target;
use crate::app::map_pack::Picture;
use crate::app::tag_api;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::tokens::size;
use crate::ui::kit::tile;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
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

/// `sea` is Sea.
pub(super) fn words(name: &str) -> String {
    let mut out = name.to_owned();
    if let Some(first) = out.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    out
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
    more_open: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Self { made: swatch::Made::new("water-look-"), more_open: false }
    }
}

impl Looks {
    /// The main looks and the selected look's surface fields.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, open: &mut bool, settings: &mut bool) -> Option<Look> {
        let ui = cx.ui;
        let has = on.look(cx.app);
        let looks = all(waters);
        let current = looks.iter().find(|look| look.name == has);
        let (first, rest) = card_groups(&looks, &has);
        let more = Tool::new("#water-more-looks", Icon::Down, "More looks", "Shows the other looks for this water");
        let details = Tool::new("#water-settings", Icon::Settings, "More water settings", "Shows shape and look details below");
        swatch::preset_band(ui, "water-looks", "Look", "", open, ((!rest.is_empty()).then_some(more), &mut self.more_open), (details, settings));
        if *open {
            let mut cards = first;
            if self.more_open {
                cards.extend(rest);
            }
            if let Some(name) = self.cards(cx, on, &has, &cards) {
                on.take_look(cx, name);
                return looks.iter().find(|look| look.name == name).cloned();
            }
            if let Some(look) = current {
                numbers(cx, on, look, false);
            }
        }
        current.cloned()
    }

    fn cards<'a>(&mut self, cx: &mut Cx<'_, '_>, on: &Target, has: &str, looks: &[&'a Look]) -> Option<&'a str> {
        let does = format!("Gives {} this look", on.words());
        let of = on.whose(cx.app);
        let mut tiles = Vec::new();
        let mut pictures = Vec::new();
        for look in looks {
            tiles.push(tile::Thumb::new(format!("water-look-{}", look.name), card_words(&look.name), &does));
            pictures.push(self.made.show(cx, &look.name, &of.wears((*look).clone()), picture));
        }
        let selected = looks.iter().position(|look| look.name == has);
        let hit = swatch::presets(cx.ui, &tiles, selected, size::WATER_PICTURE, Icon::Water, |i| pictures[i]);
        hit.map(|n| looks[n].name.as_str())
    }
}

pub(in crate::ui::screens::world) fn card_words(name: &str) -> String {
    match name {
        "lake" => "Lake, calm".to_owned(),
        "sea" => "Sea, rough".to_owned(),
        _ => words(name),
    }
}

fn card_groups<'a>(looks: &'a [Look], selected: &str) -> (Vec<&'a Look>, Vec<&'a Look>) {
    let third = if matches!(selected, "lake" | "sea") || !looks.iter().any(|look| look.name == selected) { "shallows" } else { selected };
    let first: Vec<_> = ["lake", "sea", third].into_iter().filter_map(|name| looks.iter().find(|look| look.name == name)).collect();
    let rest = looks.iter().filter(|look| !first.contains(look)).collect();
    (first, rest)
}

fn numbers(cx: &mut Cx<'_, '_>, on: &Target, was: &Look, advanced: bool) {
    let ui = cx.ui;
    let mut look = was.clone();
    let usual = Look::presets().into_iter().find(|l| l.name == was.name).unwrap_or_else(|| was.clone());
    let all_of_it = format!("All water that looks like {} changes with it", words(&was.name));
    let mut changed = false;
    let of: Halo = on.whose(cx.app);
    let bare = (look.shore == ShoreKind::None).then_some("It has no shore");
    // What this Halo's water has no use for is off, and says why.
    let off = |id: &str| match id {
        "water-clear" => of.no_depth(),
        "water-shine" => of.no_shine(),
        "water-ripples" => None,
        "water-foam" | "water-foam-width" => of.no_waves().or(bare),
        _ => of.no_waves(),
    };
    let number = |id: &'static str, name: &'static str, does: &'static str, usual: f32, value: &mut f32, ends: [f32; 2], step: f32, unit: &'static str| {
        let decimals = if step < 0.01 { 3 } else { 2 };
        land::number(ui, id, Tip::new(name, does).note(&all_of_it), usual, value, |n| n.ends(ends).step(step, decimals).unit(unit).off(off(id)))
    };
    let units = "units";
    if advanced {
        if look.waves.height > 0.0 {
            changed |= number("water-wave-length", "Wave length", "From one to the next", usual.waves.length, &mut look.waves.length, [0.2, 60.0], 0.05, units);
            changed |=
                number("water-wave-speed", "Wave speed", "How fast they go", usual.waves.speed, &mut look.waves.speed, [0.0, 20.0], 0.02, "units a second");
            changed |=
                number("water-crests", "Foam on waves", "How much breaks on their tops", usual.foam.crests, &mut look.foam.crests, [0.0, 1.0], 0.005, "");
        }
        changed |= number("water-ripples", "Ripples", "How strong the small ones are", usual.ripples, &mut look.ripples, [0.0, 1.0], 0.005, "");
        if look.foam.amount > 0.0 {
            changed |= number(
                "water-foam-width",
                "Foam reaches",
                "How far out from the shore it lies",
                usual.foam.width,
                &mut look.foam.width,
                [0.0, 20.0],
                0.02,
                units,
            );
        }
        changed |= drawn_by(cx, &mut look);
    } else {
        let tip = Tip::new("Colour", "The colour of water too deep to see through").note(&all_of_it);
        land::property(ui, "water-colour", tip, None, |w| {
            changed |= swatch::colour_in(ui, "water-colour", tip, &mut look.colour, w, 1.0, of.no_colour());
        });
        changed |= number("water-clear", "Clear to", "How far down one sees into it", usual.clarity, &mut look.clarity, [0.05, 60.0], 0.02, units);
        changed |= number(
            "water-waves",
            "Waves",
            "How high they are, from the bottom of one to its top",
            usual.waves.height,
            &mut look.waves.height,
            [0.0, 4.0],
            0.01,
            units,
        );
        let tip = Tip::new("Shore", super::shore::TIP).note(&all_of_it);
        let words = ShoreKind::ALL.map(ShoreKind::words);
        let on = ShoreKind::ALL.iter().position(|kind| *kind == look.shore).unwrap_or(0);
        let mut picked = None;
        land::property(ui, "water-look-shore", tip, None, |w| {
            picked = Combo::new("water-look-shore", tip, words[on], w).off(of.no_waves()).choose(ui, &words, on);
        });
        if let Some(n) = picked.filter(|n| *n != on) {
            look.shore = ShoreKind::ALL[n];
            changed = true;
        }
        changed |= number("water-foam", "Foam at edges", "How much lies along the shore", usual.foam.amount, &mut look.foam.amount, [0.0, 1.0], 0.005, "");
        changed |= number("water-shine", "Shine", "How much of the sky it shows, looked straight down on", usual.shine, &mut look.shine, [0.0, 1.0], 0.002, "");
    }
    if changed {
        on.edit(cx, &[Op::PutLook { look, at: None }]);
    }
}

pub(super) fn details(cx: &mut Cx<'_, '_>, on: &Target, waters: &Waters, was: &Look) {
    numbers(cx, on, was, true);
    let ui = cx.ui;
    let own = waters.looks.iter().any(|l| l.name == was.name);
    let mine = !Look::presets().iter().any(|l| l.name == was.name);
    land::action_row(ui, |w, buttons| {
        let half = land::half(w);
        if buttons.show(Button::new("water-look-new", "Keep as new", "Makes another look of these numbers, for this water alone to have").width(half)) {
            let named = new_name(waters, &was.name);
            on.keep_look(cx, Look { name: named, ..was.clone() });
        }
        let (words, does) =
            if mine { ("Take it away", "Takes this look out of the map") } else { ("As it was", "Gives the look back the numbers it came with") };
        let used = mine && uses(waters, &was.name);
        let off = if used { Some("Water has this look: give it another first") } else { (!own).then_some("It is as it came") };
        if buttons.show(Button::new("water-look-back", words, does).width(half).off(off)) {
            on.edit(cx, &[Op::RemoveLook { name: was.name.clone() }]);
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
    fn water_cards_keep_the_active_custom_look_in_the_first_row() {
        let mut looks = Look::presets();
        looks.push(Look { name: "tar".into(), ..looks[0].clone() });
        let (first, rest) = card_groups(&looks, "tar");
        assert_eq!(first.iter().map(|look| look.name.as_str()).collect::<Vec<_>>(), ["lake", "sea", "tar"]);
        assert_eq!(first.len() + rest.len(), looks.len());
        assert_eq!(card_groups(&looks, "lake").0[2].name, "shallows");
        assert_eq!(["lake", "sea", "shallows", "tar"].map(card_words), ["Lake, calm", "Sea, rough", "Shallows", "Tar"]);
    }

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
        assert_eq!((new_name(&waters, "lake"), new_name(&waters, "lake 2"), words("ice melt")), ("lake 2".into(), "lake 2".into(), "Ice melt".into()));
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
