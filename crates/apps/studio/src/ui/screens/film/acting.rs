//! Stage's pane at the right: what whoever is picked does, or how a prop or
//! a light that is picked stands, and the lights of the whole stage.

use dear_imgui_rs::Ui;
use film_desk::{Edit, Lane, Thing, lane_of};
use short_film::{ActionKind, Animation, Film, Hand, Id, Look, Person, Suggestion, Target};

use super::picture::{self, Pictures};
use super::{Mode, Shared, edit, secs};
use crate::app::App;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::choice::{Card, Line, cards};
use crate::ui::kit::field::{self, Boxed, Change, Combo, Number, Search, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::model::parts::{property, thousands};
use crate::ui::screens::parts::{button, inset, words_in};
use crate::ui::shell::Cx;

pub(super) const ANIMATIONS: &str = "film-animations";
pub(super) const NO_POSE: &str = "A film keeps no pose made by hand yet. Hand on, Looks at and the animations are kept";
const NO_MOCAP: &str = "The page that records a movement is not in this build of ick";

/// How many animations show until all are asked for, and how tall each is.
const FEW: usize = 8;
const ANIMATION_H: f32 = 64.0;
const ANIMATION_PX: [u32; 2] = [136, 128];
/// The ones a film is most likely to want, by a word of their names.
const LIKED: [&str; 8] = ["point", "wave", "taunt", "cheer", "berserk", "surprise", "ping", "dance"];

const LOOKS: [((&str, &str), Look); 4] = [
    (("Studio", "A main light, a soft one across from it and one behind"), Look::Studio),
    (("Spooky", "Low, green and cold"), Look::Spooky),
    (("Sunset", "Low and warm from one side"), Look::Sunset),
    (("Disco", "Bright colours from all round"), Look::Disco),
];

/// The page that records a movement, for whoever is picked.
pub(super) fn act_it_out(app: &mut App) {
    if app.open_page("mocap").is_err() {
        app.film.said = Some(Err(NO_MOCAP.to_owned()));
    }
}

pub(super) fn pane(cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
    let (ui, room) = (cx.ui, cx.room);
    scroll(ui, "##film-does", room, || {
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
        let Some(desk) = &cx.app.film.desk else { return };
        let film = desk.film().clone();
        let picked = desk.picked().and_then(|id| Some((id, desk.thing(id)?)));
        match picked {
            Some((id, Thing::Prop)) => prop(ui, cx.app, shared, &film, id),
            Some((id, Thing::Light)) => light(ui, cx.app, shared, &film, id),
            _ => match desk.person().cloned() {
                Some(person) => {
                    does(ui, cx.app, shared, &person);
                    animations(cx, shared, pictures, &film, &person);
                    looks_and_hands(ui, cx.app, shared, &film, &person);
                }
                None => words_in(ui, "Nobody is in it yet. Drag somebody from People onto the stage."),
            },
        }
        lights(ui, cx.app, shared, &film);
    });
}

fn does(ui: &Ui, app: &mut App, shared: &mut Shared, person: &Person) {
    let head = app.film.desk.as_ref().map_or(0.0, |d| d.head);
    let now = person.actions.iter().find(|a| lane_of(&a.what) == Lane::Body && a.span.contains(head));
    let note = now.map_or_else(|| format!("from {} on", secs(head)), |a| format!("from {:.1} to {}", a.span.from, secs(a.span.to)));
    if !shared.band(ui, "film-does-band", "What does he do?", &note) {
        return;
    }
    let moves = app.film.found.mover(person).map_or(0, |b| b.moves.len());
    let under = if moves == 0 { "The game's are being read".to_owned() } else { format!("{} from the game", thousands(moves)) };
    let playing = matches!(now.map(|a| &a.what), Some(ActionKind::Play { .. }));
    let walking = shared.mode == Mode::Walk(person.id) || matches!(now.map(|a| &a.what), Some(ActionKind::Walk { .. }));
    let lines = [
        ("film-act-out", Icon::Camera, "Act it out", "Move, and he copies you", "Opens the page that records you with a camera", "Act out what he does, or the first way to start", false, None),
        ("film-animate", Icon::Clip, "An animation", under.as_str(), "Shows the animations he has, below. A press gives him one from the playhead on", "Give him an animation, or the second way to start", playing, None),
        ("film-pose", Icon::Bone, "Pose by hand", "Drag an arm, a leg, his head", "Puts his bones where you drag them", "Pose him by hand, or the third way to start", false, Some(NO_POSE)),
        ("film-walk", Icon::Target, "Walk to a mark", "Click the floor", "The next press on the stage is where he walks to, from the playhead on", "Have him walk to a mark, or start with nothing", walking, None),
    ];
    for (n, (id, icon, name, under, does, key, selected, off)) in lines.into_iter().enumerate() {
        let line = Line { id, icon: Some(icon), name, under, does, key: Bound::Panel(key), selected, off };
        if inset(ui, Pad::sides(space::EDGE, space::ICON), |w| line.show(ui, w)).clicked {
            match n {
                0 => act_it_out(app),
                1 => drop(shared.open.insert(ANIMATIONS, true)),
                3 => shared.mode = if shared.mode == Mode::Walk(person.id) { Mode::Move } else { Mode::Walk(person.id) },
                _ => {}
            }
        }
    }
}

/// A film of `person` alone doing one thing, for its picture.
fn doing(film: &Film, person: &Person, animation: Animation) -> Film {
    let mut one = Film::new("one");
    one.backdrop = short_film::Backdrop::PlainStage { colour: [0.1, 0.11, 0.13] };
    let mut person = person.clone();
    person.place = short_film::Place::default();
    let span = film.range;
    person.actions = vec![short_film::Action { span, what: ActionKind::Play { animation, speed: 1.0 } }];
    one.range = span;
    one.people.push(person);
    one.shots = short_film::suggested_shots(&one, span.from).into_iter().filter(|s| matches!(s.camera, short_film::ShotCamera::Suggested { kind: Suggestion::Wide, .. })).collect();
    one
}

fn animations(cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, film: &Film, person: &Person) {
    let ui = cx.ui;
    if !shared.band(ui, ANIMATIONS, "Animations", "") {
        return;
    }
    let Some(body) = cx.app.film.found.mover(person).cloned() else {
        return words_in(ui, "His animations are being read from the disc.");
    };
    let all = shared.open.get("film-all-animations").copied().unwrap_or(false);
    let words = if all { "Show a few" } else { "Show all" };
    if button(ui, Button::new("film-all", words, "Every animation he has, with a search, or the few a film is most likely to want").tone(Tone::Link)) {
        shared.open.insert("film-all-animations", !all);
    }
    if all {
        inset(ui, Pad::sides(space::EDGE, space::ICON), |w| {
            Search::new("film-animations-find", "Search his animations", w).show(ui, &mut shared.find, &mut shared.caret);
        });
    }
    let find: Vec<String> = if all { shared.find.split_whitespace().map(str::to_lowercase).collect() } else { Vec::new() };
    let mut rows: Vec<&crate::app::film::found::Move> = body.moves.iter().filter(|m| find.iter().all(|w| m.name.to_lowercase().contains(w))).collect();
    if !all {
        let liked = |name: &str| LIKED.iter().position(|w| name.contains(w)).unwrap_or(LIKED.len());
        rows.sort_by_key(|m| liked(&m.name));
        rows.truncate(FEW);
    }
    if rows.is_empty() {
        return words_in(ui, "None of his animations has these words in its name.");
    }
    let head = cx.app.film.desk.as_ref().map_or(0.0, |d| d.head);
    let playing = person.actions.iter().find_map(|a| match &a.what {
        ActionKind::Play { animation: Animation::Clip { name, .. }, .. } if a.span.contains(head) => Some(name.clone()),
        _ => None,
    });
    let clip = |name: &str| Animation::Clip { graph: body.graph.clone(), name: name.to_owned(), looped: false };
    let names: Vec<String> = rows.iter().map(|m| m.name.replace([':', '_'], " ")).collect();
    let ids: Vec<String> = rows.iter().map(|m| format!("film-animation-{}", m.name)).collect();
    // Those out of sight are not drawn.
    let top = ui.cursor_screen_pos()[1];
    let high = Card::height(ANIMATION_H) + space::EDGE;
    let sight = |n: usize| ui.is_rect_visible_min_max([ui.cursor_screen_pos()[0], top + (n / 4) as f32 * high], [ui.cursor_screen_pos()[0] + 1.0, top + (n / 4 + 1) as f32 * high]);
    let shots: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(n, m)| {
            let who = film_desk::who::of(person);
            let key = format!("move/{who}/{}", m.name);
            let of = picture::of((&who, &m.name));
            let at = film.range.from + (m.seconds * 0.5).min(film.range.duration());
            sight(n).then(|| pictures.small(cx.gpu, &key, of, &doing(film, person, clip(&m.name)), at, ANIMATION_PX)).flatten()
        })
        .collect();
    let does = "He does this from the playhead on. What he did there ends, or starts after it";
    let all: Vec<Card<'_>> = names
        .iter()
        .zip(&ids)
        .zip(&shots)
        .zip(&rows)
        .map(|(((name, id), picture), m)| Card { id, tip: Tip::new(name, does), picture: *picture, icon: Icon::Clip, selected: playing.as_ref() == Some(&m.name), off: None })
        .collect();
    let mut picked = None;
    cards(ui, 4, ANIMATION_H, &all, |n, on| {
        if on.clicked {
            picked = Some(n);
        }
    });
    if let Some(m) = picked.map(|n| rows[n]) {
        let to = (head + m.seconds.max(film_desk::LEAST)).min(film.range.to);
        edit(cx.app, &Edit::Play { person: person.id, animation: clip(&m.name), from: head, to }, None);
    }
}

/// Everything a hand or a look can be on, but the person himself.
fn targets(film: &Film, but: Id) -> Vec<(Target, String)> {
    let people = film.people.iter().filter(|p| p.id != but).map(|p| (Target::Person { id: p.id, offset: [0.0, 0.0, p.head_height] }, p.name.clone()));
    let props = film.props.iter().map(|p| (Target::Prop { id: p.id, offset: [0.0; 3] }, p.name.clone()));
    people.chain(props).collect()
}

fn same(a: &Target, b: &Target) -> bool {
    matches!((a, b), (Target::Person { id: a, .. }, Target::Person { id: b, .. }) | (Target::Prop { id: a, .. }, Target::Prop { id: b, .. }) if a == b)
}

/// What somebody looks at, over the time the playhead is in.
pub(super) fn looks_at(ui: &Ui, app: &mut App, film: &Film, person: &Person, [from, to]: [f64; 2]) {
    let head = app.film.desk.as_ref().map_or(0.0, |d| d.head);
    let now = person.actions.iter().find_map(|a| match &a.what {
        ActionKind::Look { target } if a.span.contains(head) => Some(target.clone()),
        _ => None,
    });
    let all = targets(film, person.id);
    let tip = Tip::new("Looks at", "His head and eyes turn to it, from the playhead on");
    if let Some(target) = target(ui, "film-looks-at", tip, &all, now.as_ref(), "Straight on") {
        edit(app, &Edit::LooksAt { person: person.id, target, from, to }, None);
    }
}

/// A field with everything a target can be. `Some(None)` is none.
fn target(ui: &Ui, id: &str, tip: Tip<'_>, all: &[(Target, String)], now: Option<&Target>, none: &str) -> Option<Option<Target>> {
    let on = now.and_then(|now| all.iter().position(|(t, _)| same(t, now)));
    let shown = match (now, on) {
        (None, _) => none,
        (_, Some(n)) => &all[n].1,
        (Some(_), None) => "A place on the stage",
    };
    let options: Vec<&str> = [none].into_iter().chain(all.iter().map(|(_, name)| name.as_str())).collect();
    let mut picked = None;
    property(ui, &format!("{id}-row"), tip, "", None, |w| {
        picked = Combo::new(id, tip, shown, w).icon(Icon::Link).choose(ui, &options, on.map_or(if now.is_none() { 0 } else { options.len() }, |n| n + 1));
    });
    picked.map(|n| n.checked_sub(1).map(|n| all[n].0.clone()))
}

fn looks_and_hands(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film, person: &Person) {
    let head = app.film.desk.as_ref().map_or(0.0, |d| d.head);
    let to = head + super::stage::acting_seconds(film, head);
    let now = |hand: Hand| {
        person.actions.iter().find_map(|a| match &a.what {
            ActionKind::Reach { hand: h, target } if *h == hand && a.span.contains(head) => Some(target.clone()),
            _ => None,
        })
    };
    let all = targets(film, person.id);
    let chests: Vec<(Target, String)> = all
        .iter()
        .map(|(t, name)| {
            let t = match t {
                Target::Person { id, offset } => Target::Person { id: *id, offset: [0.1, 0.0, offset[2] * 0.75] },
                other => other.clone(),
            };
            (t, name.clone())
        })
        .collect();
    for (id, hand, name) in [("film-hand-right", Hand::Right, "Hand on"), ("film-hand-left", Hand::Left, "Left hand on")] {
        let tip = Tip::new(name, "His hand is on it from the playhead on. Its bar in the timeline says for how long");
        if let Some(target) = target(ui, id, tip, &chests, now(hand).as_ref(), "Nothing") {
            edit(app, &Edit::HandOn { person: person.id, hand, target, from: head, to }, None);
        }
        let pick = format!("{id}-pick");
        let words = if hand == Hand::Right { "Click where the hand goes" } else { "Click where the left hand goes" };
        let picking = Mode::Reach(person.id, hand);
        if button(ui, Button::new(&pick, words, "The next press on the stage is what the hand is on").icon(Icon::Hand).tone(Tone::Link)) {
            shared.mode = if shared.mode == picking { Mode::Move } else { picking };
        }
    }
    looks_at(ui, app, film, person, [head, to]);
    if let Some(other) = film.people.iter().find(|p| p.id != person.id) {
        let (words, does) = (format!("Hug {}", other.name), format!("{} hugs {} from the playhead on", person.name, other.name));
        if button(ui, Button::new("film-hug", &words, &does).icon(Icon::Players)) {
            edit(app, &Edit::Hug { person: person.id, other: other.id, from: head, to }, None);
        }
    }
}

/// What it is called, for anything that has a name of its own.
fn name(ui: &Ui, app: &mut App, shared: &mut Shared, id: Id, now: &str) {
    let tip = Tip::new("Name", "What it is called in the film. Return puts it in");
    let mut typed = None;
    property(ui, "film-name-row", tip, "", None, |w| typed = shared.typed.show(ui, "film-thing-name", &Boxed { tip, width: w, ..Boxed::default() }, "Its name", now));
    if let Some(name) = typed {
        edit(app, &Edit::Rename { id, name }, None);
    }
}

fn prop(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film, id: Id) {
    let Some(prop) = film.props.iter().find(|p| p.id == id) else { return };
    if !shared.band(ui, "film-prop-band", "How it stands", "") {
        return;
    }
    name(ui, app, shared, id, &prop.name);
    let tip = Tip::new("Turned", "Which way it faces, in degrees");
    let mut facing = prop.place.facing.to_degrees() as f32;
    let mut changed = false;
    property(ui, "film-turned-row", tip, "", None, |w| changed = Number::new("film-turned", tip, w).step(0.5, 0).unit("\u{b0}").show(ui, &mut facing));
    if changed {
        shared.drags(app, &Edit::Put { id, at: prop.place.position, facing: Some(facing.into()) });
    }
    let tip = Tip::new("Size", "1 is as large as it is in the game");
    let (mut scale, mut changed) = (prop.scale as f32, false);
    property(ui, "film-size-row", tip, "", None, |w| changed = Number::new("film-size", tip, w).step(0.01, 2).unit("\u{d7}").usual(1.0).ends([0.05, 20.0]).show(ui, &mut scale));
    if changed {
        shared.drags(app, &Edit::Size { id, scale: scale.into() });
    }
}

fn light(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film, id: Id) {
    let Some(light) = film.lights.iter().find(|l| l.id == id) else { return };
    if !shared.band(ui, "film-light-band", "This light", "") {
        return;
    }
    name(ui, app, shared, id, &light.name);
    let tip = Tip::new("Height", "How far over the floor it hangs. A drag on the stage moves it over the floor");
    let (mut up, mut changed) = (light.position[2] as f32, false);
    property(ui, "film-light-up-row", tip, "", None, |w| changed = Number::new("film-light-up", tip, w).step(0.01, 2).ends([0.0, 50.0]).show(ui, &mut up));
    if changed {
        shared.drags(app, &Edit::Put { id, at: [light.position[0], light.position[1], up.into()], facing: None });
    }
    let tip = Tip::new("Reach", "How far its light goes");
    let (mut reach, mut changed) = (light.reach as f32, false);
    property(ui, "film-light-reach-row", tip, "", None, |w| changed = Number::new("film-light-reach", tip, w).step(0.05, 1).ends([0.1, 200.0]).show(ui, &mut reach));
    if changed {
        shared.drags(app, &Edit::Light { id, colour: None, strength: None, reach: Some(reach.into()) });
    }
}

/// The lights of the stage, each its colour and how strong, and the looks
/// that set them all.
fn lights(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film) {
    if !shared.band(ui, "film-lights-band", "Lights", "") {
        return;
    }
    if film.lights.is_empty() {
        words_in(ui, "There is none. A look puts three in.");
    }
    for light in &film.lights {
        let (row, colour_id, slider) = (format!("film-lit-{}", light.id), format!("film-lit-colour-{}", light.id), format!("film-lit-strength-{}", light.id));
        let tip = Tip::new(&light.name, "Its colour, and how strong it is");
        let mut colour = light.colour.map(|v| v as f32);
        let mut strength = (light.strength * 100.0) as f32;
        let (mut tinted, mut stronger) = (false, false);
        property(ui, &row, tip, "", None, |w| {
            let halves = crate::ui::kit::layout::Area::here(ui, [w, crate::ui::kit::tokens::size::FIELD]).columns(&[crate::ui::kit::layout::Len::Rest { weight: 1.0, least: 0.0 }; 2], space::ICON);
            halves[0].draw(ui, |a| tinted = field::colour(ui, &colour_id, tip, &mut colour, a.width(), Change::None, None));
            halves[1].draw(ui, |a| stronger = Slider { id: &slider, tip, width: a.width(), ends: [0.0, 200.0], decimals: 0, unit: "%", usual: 100.0, off: None }.show(ui, &mut strength));
        });
        if tinted {
            shared.drags(app, &Edit::Light { id: light.id, colour: Some(colour.map(f64::from)), strength: None, reach: None });
        }
        if stronger {
            shared.drags(app, &Edit::Light { id: light.id, colour: None, strength: Some(f64::from(strength) / 100.0), reach: None });
        }
    }
    let on = LOOKS.iter().position(|(_, look)| Some(*look) == film.look).unwrap_or(LOOKS.len());
    let picked = inset(ui, Pad::sides(space::EDGE, space::ICON), |_| tabs::switch(ui, "film-look", &LOOKS.map(|(words, _)| words), on));
    if let Some(n) = picked {
        edit(app, &Edit::Look { look: LOOKS[n].1 }, None);
    }
}

/// A setting that is on or off.
pub(super) fn tick(ui: &Ui, id: &str, name: &str, does: &str, on: bool, off: Option<&str>) -> Option<bool> {
    let mut now = on;
    let hit = inset(ui, Pad::sides(space::EDGE, space::ICON), |_| check(ui, id, &Tip::new(name, does), &mut now, false, off));
    (hit && now != on).then_some(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_is_the_same_thing_wherever_on_it_the_hand_is() {
        let on = |id, x| Target::Prop { id, offset: [x, 0.0, 0.0] };
        assert!(same(&on(3, 0.0), &on(3, 0.4)) && !same(&on(3, 0.0), &on(4, 0.0)));
        assert!(!same(&on(3, 0.0), &Target::Person { id: 3, offset: [0.0; 3] }));
    }
}
