//! What is in the sky before its backdrop: stars, moons, planets, a ring,
//! clouds and far hills. The nearest is at the top, as in a picture's layers.

use sky_edit::{Clouds, Far, Kind, Layer, Op, Orb, Place, Ring, Stars};

use super::dials::Dials;
use super::{art, number};
use crate::app::pools;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::land;
use crate::ui::screens::world::properties::shown;
use crate::ui::shell::Cx;

/// What can be added: what it is called, and the word its name begins with.
const ADDS: [(&str, &str); 6] = [("Clouds", "clouds"), ("Hills far off", "hills"), ("A moon", "moon"), ("A planet", "planet"), ("The ring", "ring"), ("Stars", "stars")];

fn new(word: &str) -> Kind {
    match word {
        "hills" => Kind::Far(Far::default()),
        "moon" => Kind::Moon(Orb::new(Place::AcrossSun { on: 0.0 }, 2.0)),
        "planet" => Kind::Planet(Orb::new(Place::At { azimuth: 40.0.into(), up: 30.0.into() }, 18.0)),
        "ring" => Kind::Ring(Ring::default()),
        "stars" => Kind::Stars(Stars::default()),
        _ => Kind::Clouds(Clouds::default()),
    }
}

/// How near a kind is: what is nearer goes before it.
fn near(kind: &Kind) -> u8 {
    match kind {
        Kind::Stars(_) => 0,
        Kind::Ring(_) | Kind::Moon(_) | Kind::Planet(_) => 1,
        Kind::Clouds(_) => 2,
        Kind::Far(_) | Kind::Piece(_) => 3,
    }
}

/// Where a new one goes: before all as far off as it, behind what is nearer.
fn place(layers: &[Layer], kind: &Kind) -> usize {
    layers.iter().position(|l| near(&l.kind) > near(kind)).unwrap_or(layers.len())
}

fn icon(kind: &Kind) -> Icon {
    match kind {
        Kind::Stars(_) => Icon::Star,
        Kind::Moon(_) => Icon::Moon,
        Kind::Planet(_) => Icon::Material,
        Kind::Ring(_) => Icon::Loop,
        Kind::Clouds(_) => Icon::Fog,
        Kind::Far(_) => Icon::Ground,
        Kind::Piece(_) => Icon::Mesh,
    }
}

/// The list, and the numbers of the `picked` one. What was asked for.
pub(super) fn draw(cx: &mut Cx<'_, '_>, dials: &Dials<'_>, picked: &mut Option<String>) -> Vec<Op> {
    let ui = cx.ui;
    let sky = dials.sky;
    let mut asked = Vec::new();
    for layer in sky.layers.iter().rev() {
        let on = picked.as_ref() == Some(&layer.id);
        let (name, does) = if layer.hidden { ("Show", "Puts it back in the sky") } else { ("Hide", "Takes it out of the sky and keeps it here") };
        let row = Row::new(&format!("sky-layer-{}", layer.id), &pools::words(&layer.id))
            .icon(icon(&layer.kind))
            .list()
            .selected(on, cx.focused)
            .dim(layer.hidden)
            .note(if layer.hidden { "hidden" } else { "" })
            .does("Its numbers are under the list. What is higher in the list is nearer")
            .trail_on_hover(Icon::Show, name, does)
            .show(ui);
        if row.trail {
            asked.push(Op::PutLayer { layer: Layer { hidden: !layer.hidden, ..layer.clone() }, at: None });
        } else if row.clicked {
            *picked = (!on).then(|| layer.id.clone());
        }
    }
    if sky.layers.is_empty() {
        land::say(ui, Level::Info, "Nothing is in the sky but its colours");
    }
    land::acts(ui, |w| {
        let tip = Tip::new("Add", "Puts something more in the sky");
        let words = ADDS.map(|(words, _)| words);
        let full = (sky.layers.len() >= sky_edit::doc::MAX_LAYERS).then_some("A sky holds no more than this");
        if let Some(n) = Combo::new("sky-add", tip, "Add to the sky", w).icon(Icon::Add).off(full).choose(ui, &words, usize::MAX) {
            let kind = new(ADDS[n].1);
            let at = Some(place(&sky.layers, &kind));
            let id = sky.new_id(ADDS[n].1);
            *picked = Some(id.clone());
            asked.push(Op::PutLayer { layer: Layer::new(id, kind), at });
        }
    });
    let found = picked.as_ref().and_then(|id| sky.layers.iter().position(|l| &l.id == id));
    let Some(n) = found else { return asked };
    let layer = &sky.layers[n];
    asked.extend(dials.show(cx, &layer.id, &[]));
    let mut next = layer.clone();
    let tint = sky_edit::day::at(&layer.tint, dials.hour);
    if own(cx, &mut next.kind, tint) {
        asked.push(Op::PutLayer { layer: next, at: None });
    }
    land::acts(ui, |w| {
        let w = ((w - 2.0 * space::ICON) / 3.0).floor();
        let last = (n + 1 == sky.layers.len()).then_some("Nothing is nearer");
        if Button::new("sky-nearer", "Nearer", "Puts it before the next one").width(w).off(last).show(ui) {
            asked.push(Op::Order { id: layer.id.clone(), to: n + 1 });
        }
        ui.same_line_with_spacing(0.0, space::ICON);
        let first = (n == 0).then_some("Nothing is further off");
        if Button::new("sky-further", "Further", "Puts it behind the next one").width(w).off(first).show(ui) {
            asked.push(Op::Order { id: layer.id.clone(), to: n - 1 });
        }
        ui.same_line_with_spacing(0.0, space::ICON);
        if Button::new("sky-layer-remove", "Remove", "Takes it out of the sky").tone(Tone::Danger).width(w).show(ui) {
            asked.push(Op::Remove { id: layer.id.clone() });
        }
    });
    asked
}

/// What a kind has that does not change over the day. `tint` is the colour a
/// body has now, which the light round it starts from.
fn own(cx: &mut Cx<'_, '_>, kind: &mut Kind, tint: [f32; 3]) -> bool {
    let ui = cx.ui;
    match kind {
        Kind::Stars(stars) => {
            let mut count = stars.count as f32;
            let changed = number(ui, "sky-count", Tip::new("How many", "All round, over the horizon and under it"), 3_000.0, &mut count, [0.0, 20_000.0], 20.0, "");
            stars.count = count.round() as u32;
            shuffle(cx, &mut stars.seed) || changed
        }
        Kind::Moon(orb) => body(cx, orb, true, tint),
        Kind::Planet(orb) => body(cx, orb, false, tint),
        Kind::Ring(ring) => {
            let usual = Ring::default();
            let mut changed = number(
                ui,
                "sky-ring-azimuth",
                Tip::new("Rises", "Which way its near end is: 0 is north, 90 west"),
                usual.azimuth,
                &mut ring.azimuth,
                [-180.0, 180.0],
                0.5,
                "\u{b0}",
            );
            changed |=
                number(ui, "sky-ring-tilt", Tip::new("Leans", "How far it leans from straight overhead"), usual.tilt, &mut ring.tilt, [-80.0, 80.0], 0.25, "\u{b0}");
            changed |= number(
                ui,
                "sky-ring-width",
                Tip::new("Width", "How wide it is at its highest, where it is furthest"),
                usual.width,
                &mut ring.width,
                [0.05, 60.0],
                0.05,
                "\u{b0}",
            );
            art(cx, "sky-art", Tip::new("Picture", "What is on it, once round"), &mut ring.art) || changed
        }
        Kind::Clouds(clouds) => {
            let usual = Clouds::default();
            let mut changed = number(ui, "sky-cloud-size", Tip::new("Size", "How far across a large one is"), usual.size, &mut clouds.size, [1.0, 4_000.0], 2.0, "units");
            changed |= number(ui, "sky-ragged", Tip::new("Ragged", "How torn their edges are"), usual.ragged, &mut clouds.ragged, [0.0, 1.0], 0.005, "");
            changed |= number(ui, "sky-wisps", Tip::new("Wisps", "How far they are curled and pulled thin"), usual.wisps, &mut clouds.wisps, [0.0, 1.0], 0.005, "");
            changed |= number(ui, "sky-stretch", Tip::new("Streaks", "How many times longer than wide they are: 1 is heaps"), usual.stretch, &mut clouds.stretch, [1.0, 20.0], 0.02, "\u{d7}");
            if clouds.stretch > 1.0 {
                let tip = Tip::new("Lie towards", "Which way the streaks lie, whichever way the wind is: 0 is north, 90 west");
                changed |= number(ui, "sky-along", tip, usual.along, &mut clouds.along, [-180.0, 180.0], 0.5, "\u{b0}");
            }
            shuffle(cx, &mut clouds.seed) || changed
        }
        Kind::Far(far) => {
            let changed = number(ui, "sky-hill-width", Tip::new("Width", "How far across a hill is"), Far::default().wide, &mut far.wide, [1.0, 180.0], 0.25, "\u{b0}");
            shuffle(cx, &mut far.seed) || changed
        }
        Kind::Piece(piece) => {
            shown(ui, "sky-piece", Tip::new("Shape", "The sky it was cut from, or the mesh it is"), &piece.from.to_string());
            art(cx, "sky-art", Tip::new("Picture", "One of the map's own in place of its picture"), &mut piece.art)
        }
    }
}

/// A moon, which goes with the sun unless it is put somewhere, or a planet,
/// which stands where it was put.
fn body(cx: &mut Cx<'_, '_>, orb: &mut Orb, moon: bool, tint: [f32; 3]) -> bool {
    let ui = cx.ui;
    let mut changed = false;
    let ways = ["Goes with the sun", "Stays in one place"];
    let does = if moon { "Across the sky from the sun, as a moon is, or always in one place" } else { "Always in one place, or across the sky from the sun" };
    let on = usize::from(matches!(orb.place, Place::At { .. }));
    if let Some(n) = land::choice(ui, "sky-place", Tip::new("Goes", does), &ways, on) {
        orb.place = if n == 0 { Place::AcrossSun { on: 0.0 } } else { Place::At { azimuth: 0.0.into(), up: 35.0.into() } };
        changed = true;
    }
    if let Place::AcrossSun { on } = &mut orb.place {
        let tip = Tip::new("Behind it by", "0 is a full moon, straight across from the sun, and 90 a half one");
        changed |= number(ui, "sky-phase", tip, 0.0, on, [-180.0, 180.0], 0.5, "\u{b0}");
    }
    changed |= land::tick(ui, "sky-lit", "Light", "The sun lights one side", "Only the side to the sun is bright. Off, it all is", &mut orb.lit);
    let tip = Tip::new("Its glow is", "The colour of the light round it");
    let own = usize::from(orb.halo.colour.is_some());
    if let Some(n) = land::choice(ui, "sky-glow-own", tip, &["Its own colour", "Another colour"], own) {
        orb.halo.colour = (n == 1).then(|| tint.into());
        changed = true;
    }
    art(cx, "sky-art", Tip::new("Picture", "What is on its face"), &mut orb.art) || changed
}

/// The same thing with its parts in other places.
fn shuffle(cx: &Cx<'_, '_>, seed: &mut u32) -> bool {
    let mut hit = false;
    land::acts(cx.ui, |w| hit = Button::new("sky-shuffle", "Shuffle", "The same numbers, with everything in another place").width(w).show(cx.ui));
    if hit {
        *seed = seed.wrapping_add(1);
    }
    hit
}

#[cfg(test)]
mod tests {
    use sky_edit::Sky;

    use super::*;

    #[test]
    fn what_is_added_goes_behind_what_is_nearer() {
        let mut sky = Sky { layers: Vec::new(), ..Sky::default() };
        for (_, word) in ADDS {
            let kind = new(word);
            let at = place(&sky.layers, &kind);
            sky.apply(&Op::PutLayer { layer: Layer::new(sky.new_id(word), kind), at: Some(at) }).unwrap();
        }
        let names: Vec<&str> = sky.layers.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(names, ["stars-1", "moon-1", "planet-1", "ring-1", "clouds-1", "hills-1"]);
    }
}
