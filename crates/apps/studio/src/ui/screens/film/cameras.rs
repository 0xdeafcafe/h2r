//! Cameras: the ways to make a shot at the left, and the shot that is picked
//! at the right, with what is about the whole film.

use dear_imgui_rs::{StyleVar, Ui};
use film_desk::{Edge, Edit, See, ShotSet, changes, edges, handheld, laid};
use short_film::{Arrival, CameraMove, Film, Id, Look, Shot, ShotCamera, Suggestion, evaluate};

use super::acting::tick;
use super::picture::{self, Pictures};
use super::{Shared, act, edit, secs};
use crate::app::App;
use crate::app::film::Act;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::choice::{Card, cards};
use crate::ui::kit::field::{Boxed, Combo, Number, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::model::parts::property;
use crate::ui::screens::parts::{button, fact, inset, words_in};
use crate::ui::shell::Cx;

const KIND_H: f32 = 62.0;
const KIND_PX: [u32; 2] = [220, 124];

/// The shots that can be picked, in the order of their keys.
pub(super) const KINDS: [(Suggestion, &str, &str); 8] = [
    (Suggestion::Wide, "Add a wide shot", "Everybody, and where they are"),
    (Suggestion::Both, "Add a shot of both of them", "The two of them, close enough to see their faces"),
    (Suggestion::OverShoulder, "Add a shot over the first one's shoulder", "Past the one who listens, to the one who talks"),
    (Suggestion::ReverseShoulder, "Add a shot over the other's shoulder", "The same from the other side"),
    (Suggestion::CloseUp, "Add a close up", "The face of whoever talks"),
    (Suggestion::PushIn, "Add a shot that pushes in", "Goes slowly closer to him"),
    (Suggestion::FromBelow, "Add a shot from below", "He looks large from there"),
    (Suggestion::Follow, "Add a shot that follows", "Goes along with whoever walks"),
];
const MOVES: [(&str, CameraMove); 3] = [("Stands still", CameraMove::Still), ("Slowly closer", CameraMove::Closer), ("Slowly away", CameraMove::Away)];
const LOOKS: [(&str, Look); 4] = [("Studio", Look::Studio), ("Spooky", Look::Spooky), ("Sunset", Look::Sunset), ("Disco", Look::Disco)];
const EDGES: [&str; 2] = ["Nothing", "Fade from black"];
const FADES: [&str; 2] = ["Nothing", "Fade to black"];

/// A shot from where the stage is looked at from now.
pub(super) fn shoot(app: &mut App) {
    let Some(desk) = &app.film.desk else { return };
    let camera = if desk.see == See::Stage || desk.see == See::Both { app.film.camera() } else { evaluate(desk.film(), desk.head, [1920, 1080]).camera };
    let at = desk.head;
    edit(app, &Edit::ShootFrom { camera, at }, None);
}

pub(super) fn shots(cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
    let (ui, room) = (cx.ui, cx.room);
    scroll(ui, "##film-shots", room, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let Some(desk) = &cx.app.film.desk else { return };
        let (film, head) = (desk.film().clone(), desk.head);
        let off = film.lines.is_empty().then_some("Nobody says anything yet: it cuts to whoever talks");
        let cut = Button::new("film-cut-for-me", "Cut it for me", "Puts new shots in place of those there are. Undo brings those back").icon(Icon::Knife).tone(Tone::Primary).off(off);
        if inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| cut.width(w).show(ui)) {
            edit(cx.app, &Edit::CutForMe {}, None);
        }
        words_in(ui, "One shot a line, on whoever talks.");
        if shared.band(ui, "film-kinds-band", "Or pick one", "") {
            kinds(cx, pictures, &film, head);
        }
        if shared.band(ui, "film-fly-band", "Or fly it yourself", "") {
            let stage = cx.app.film.desk.as_ref().is_some_and(|d| d.see != See::Shot);
            let does = if stage { "A shot at the playhead, from where you look at the stage" } else { "A shot at the playhead that stays as the picture is now" };
            if inset(ui, Pad::sides(space::EDGE, space::ICON), |w| Button::new("film-shoot", "Shoot what I see now", does).icon(Icon::Camera).width(w).show(ui)) {
                shoot(cx.app);
            }
            let does = "Shows the stage, where the sticks fly the camera. A or Cross then shoots what you see";
            if inset(ui, Pad::sides(space::EDGE, space::ICON), |w| Button::new("film-fly", "Fly with a controller", does).icon(Icon::Controller).width(w).show(ui)) {
                // From where the shot is, so it is that camera which is flown.
                cx.app.film.look_from(evaluate(&film, head, [1920, 1080]).camera);
                act(cx.app, &Act::See { see: See::Stage });
                cx.app.film.said = Some(Ok("The sticks fly the camera. A or Cross shoots what you see".to_owned()));
            }
        }
    });
}

/// `kind` alone, as it would be at `head`.
fn alone(film: &Film, kind: Suggestion, head: f64) -> Option<Film> {
    let shot = short_film::suggested_shots(film, head).into_iter().find(|s| matches!(s.camera, ShotCamera::Suggested { kind: k, .. } if k == kind))?;
    let mut one = film.clone();
    one.shots = vec![Shot { at: film.range.from, ..shot }];
    Some(one)
}

fn kinds(cx: &mut Cx<'_, '_>, pictures: &mut Pictures, film: &Film, head: f64) {
    let ui = cx.ui;
    let playing = cx.app.film.desk.as_ref().is_some_and(|d| d.playing);
    let films = KINDS.map(|(kind, ..)| alone(film, kind, head));
    let names = KINDS.map(|(kind, ..)| film_desk::shot_words(kind, film, film.people.get(1).map(|p| p.id)));
    let ids: Vec<String> = (1..=KINDS.len()).map(|n| format!("film-kind-shot-{n}")).collect();
    let rev = cx.app.film.rev;
    let shown: Vec<_> = films
        .iter()
        .enumerate()
        .map(|(n, one)| {
            // While it plays they stay as they are: they would never catch up.
            let at = if playing { head } else { head };
            pictures.small(cx.gpu, &ids[n], picture::of((rev, at.to_bits())), one.as_ref()?, at, KIND_PX)
        })
        .collect();
    let all: Vec<Card<'_>> = KINDS
        .iter()
        .enumerate()
        .map(|(n, (_, key, does))| Card {
            id: &ids[n],
            tip: Tip::new(&names[n], does).key(Bound::Panel(key)),
            picture: shown[n],
            icon: Icon::Camera,
            selected: false,
            off: films[n].is_none().then_some("It needs more people than there are in the film"),
        })
        .collect();
    let mut picked = None;
    cards(ui, 2, KIND_H, &all, |n, on| {
        if on.clicked {
            picked = Some(KINDS[n].0);
        }
    });
    if let Some(kind) = picked {
        edit(cx.app, &Edit::AddShot { kind, at: head }, None);
    }
}

/// People of the film in a field, and `none` first when there is one.
fn person(ui: &Ui, id: &str, tip: Tip<'_>, film: &Film, now: Option<Id>, none: &str) -> Option<Id> {
    let on = now.and_then(|now| film.people.iter().position(|p| p.id == now));
    let names: Vec<&str> = film.people.iter().map(|p| p.name.as_str()).collect();
    let mut picked = None;
    property(ui, &format!("{id}-row"), tip, "", None, |w| {
        picked = Combo::new(id, tip, on.map_or(none, |n| names[n]), w).icon(Icon::Link).choose(ui, &names, on.unwrap_or(names.len()));
    });
    picked.filter(|n| Some(*n) != on).map(|n| film.people[n].id)
}

/// One of `options` in a field.
fn choice(ui: &Ui, id: &str, tip: Tip<'_>, options: &[&str], on: usize) -> Option<usize> {
    let mut picked = None;
    property(ui, &format!("{id}-row"), tip, "", None, |w| picked = Combo::new(id, tip, options.get(on).copied().unwrap_or("Set by hand"), w).choose(ui, options, on));
    picked.filter(|n| *n != on)
}

pub(super) fn shot(cx: &mut Cx<'_, '_>, shared: &mut Shared) {
    let (ui, room) = (cx.ui, cx.room);
    scroll(ui, "##film-shot", room, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let Some(desk) = &cx.app.film.desk else { return };
        let film = desk.film().clone();
        match desk.shot().cloned() {
            Some(shot) => this_shot(ui, cx.app, shared, &film, &shot),
            None => words_in(ui, "There is no shot yet. Press Cut it for me, or pick one at the left."),
        }
        whole_film(ui, cx.app, shared, &film);
        let watch = Button::new("film-watch", "Watch it all", "Plays the film from its start, as the video has it").icon(Icon::Play).tone(Tone::Primary).big();
        if inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| watch.width(w).show(ui)) {
            for step in [Act::See { see: See::Shot }, Act::Go { at: film.range.from }, Act::Play { on: Some(true) }] {
                act(cx.app, &step);
            }
        }
    });
}

fn this_shot(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film, shot: &Shot) {
    let id = shot.id;
    let set = |set: ShotSet| Edit::Shot { id, set };
    let all = laid(film);
    let Some(own) = all.iter().find(|s| s.id == id) else { return };
    let camera = evaluate(film, (own.from + own.to) / 2.0, [1920, 1080]).camera;
    let by_hand = matches!(shot.camera, ShotCamera::Manual { .. });
    if shared.band(ui, "film-shot-band", "Shot", "") {
        let subject = match shot.camera {
            ShotCamera::Suggested { subject, .. } => subject,
            ShotCamera::Manual { .. } => None,
        };
        let shows = if by_hand { "What you flew to" } else { "Whoever talks" };
        if let Some(who) = person(ui, "film-shows", Tip::new("Shows", "Who the shot is of"), film, subject, shows) {
            edit(app, &set(ShotSet { shows: Some(who), ..ShotSet::default() }), None);
        }
        let tip = Tip::new("Lasts", "How long it is on. The shots after it move along");
        let (mut long, mut changed) = (own.seconds() as f32, false);
        property(ui, "film-lasts-row", tip, "", None, |w| changed = Number::new("film-lasts", tip, w).step(0.01, 2).unit("s").ends([film_desk::LEAST as f32, film.range.duration() as f32]).show(ui, &mut long));
        if changed {
            shared.drags(app, &Edit::ShotEnds { id, at: own.from + f64::from(long) });
        }
        let black = matches!(shot.comes_in, Arrival::ThroughBlack { .. });
        if let Some(n) = choice(ui, "film-comes-in", Tip::new("Comes in", "How the picture goes over to it"), &["Straight cut", "Through black"], usize::from(black)) {
            edit(app, &set(ShotSet { through_black: Some(n == 1), ..ShotSet::default() }), None);
        }
        let moves = changes(shot).and_then(|c| c.moves).or(match &shot.camera {
            ShotCamera::Suggested { kind: Suggestion::PushIn, .. } => Some(CameraMove::Closer),
            ShotCamera::Manual { push: Some(_), .. } => Some(CameraMove::Closer),
            _ => None,
        });
        let on = MOVES.iter().position(|(_, m)| *m == moves.unwrap_or(CameraMove::Still)).unwrap_or(0);
        if let Some(n) = choice(ui, "film-moves", Tip::new("Moves", "What the camera does while the shot is on"), &MOVES.map(|(words, _)| words), on) {
            edit(app, &set(ShotSet { moves: Some(MOVES[n].1), ..ShotSet::default() }), None);
        }
    }
    if shared.band(ui, "film-camera-band", "Camera", "") {
        let tip = Tip::new("Lens", "How much it sees: less is closer. The wheel over the shot changes it too");
        let (mut lens, mut changed) = (camera.fov as f32, false);
        property(ui, "film-lens-row", tip, "", None, |w| changed = Number::new("film-lens", tip, w).step(0.2, 0).unit("\u{b0}").ends([5.0, 100.0]).show(ui, &mut lens));
        if changed {
            shared.drags(app, &set(ShotSet { lens: Some(lens.into()), ..ShotSet::default() }));
        }
        let tip = Tip::new("Handheld", "Shakes a little, as if somebody held it");
        let (mut shake, mut changed) = ((handheld(camera.shake) * 100.0) as f32, false);
        property(ui, "film-handheld-row", tip, "", None, |w| changed = Slider { id: "film-handheld", tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off: None }.show(ui, &mut shake));
        if changed {
            shared.drags(app, &set(ShotSet { handheld: Some(f64::from(shake) / 100.0), ..ShotSet::default() }));
        }
        let tip = Tip::new("Tilt", "Leans the picture to one side");
        let (mut tilt, mut changed) = (camera.roll.to_degrees() as f32, false);
        property(ui, "film-tilt-row", tip, "", None, |w| changed = Number::new("film-tilt", tip, w).step(0.2, 0).unit("\u{b0}").usual(0.0).ends([-90.0, 90.0]).show(ui, &mut tilt));
        if changed {
            shared.drags(app, &set(ShotSet { tilt: Some(tilt.into()), ..ShotSet::default() }));
        }
    }
    if shared.band(ui, "film-focus-band", "Focus", "") {
        let focus = camera.focus;
        if let Some(who) = person(ui, "film-sharp-on", Tip::new("Sharp on", "Who is sharp. What is nearer or further blurs"), film, focus.and_then(|f| f.on), "Everything") {
            edit(app, &set(ShotSet { sharp_on: Some(who), ..ShotSet::default() }), None);
        }
        let tip = Tip::new("Blur behind", "How much of the rest is out of focus");
        let (mut blur, mut changed) = ((focus.map_or(0.0, |f| f.blur) * 100.0) as f32, false);
        property(ui, "film-blur-row", tip, "", None, |w| changed = Slider { id: "film-blur", tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off: None }.show(ui, &mut blur));
        if changed {
            shared.drags(app, &set(ShotSet { blur: Some(f64::from(blur) / 100.0), ..ShotSet::default() }));
        }
        let follows = focus.is_some_and(|f| f.follows_talker);
        if let Some(on) = tick(ui, "film-follows", "Follows whoever is talking", "What is sharp goes over to whoever says something", follows, None) {
            edit(app, &set(ShotSet { follows_talker: Some(on), ..ShotSet::default() }), None);
        }
    }
}

fn whole_film(ui: &Ui, app: &mut App, shared: &mut Shared, film: &Film) {
    if !shared.band(ui, "film-whole-band", "The whole film", "") {
        return;
    }
    let tip = Tip::new("Name", "What the film and its file are called");
    let mut typed = None;
    property(ui, "film-whole-name-row", tip, "", None, |w| typed = shared.typed.show(ui, "film-whole-name", &Boxed { tip, width: w, ..Boxed::default() }, "soda", &film.name));
    if let Some(name) = typed {
        edit(app, &Edit::Name { name }, None);
    }
    let tip = Tip::new("Length", "How long the film is");
    let (mut long, mut changed) = (film.range.duration() as f32, false);
    property(ui, "film-whole-length-row", tip, "", None, |w| changed = Number::new("film-whole-length", tip, w).step(0.05, 1).unit("s").ends([1.0, film_desk::LONGEST as f32]).show(ui, &mut long));
    if changed {
        shared.drags(app, &Edit::Length { seconds: long.into() });
    }
    if let Some(n) = choice(ui, "film-bars", Tip::new("Black bars", "Over and under the picture, as at the cinema"), &["None", "Cinema, 2.35 to 1"], usize::from(film.black_bars)) {
        edit(app, &Edit::BlackBars { on: n == 1 }, None);
    }
    let on = film.look.and_then(|look| LOOKS.iter().position(|(_, l)| *l == look)).unwrap_or(LOOKS.len());
    if let Some(n) = choice(ui, "film-whole-look", Tip::new("Look", "The lights of the whole stage"), &LOOKS.map(|(words, _)| words), on) {
        edit(app, &Edit::Look { look: LOOKS[n].1 }, None);
    }
    let [starts, ends] = edges(film).map(|e| usize::from(e == Edge::Black));
    let edge = |n: usize| if n == 1 { Edge::Black } else { Edge::Nothing };
    if let Some(n) = choice(ui, "film-starts", Tip::new("Starts with", "What the film begins with"), &EDGES, starts) {
        edit(app, &Edit::Starts { with: edge(n) }, None);
    }
    if let Some(n) = choice(ui, "film-ends", Tip::new("Ends with", "What the film ends with"), &FADES, ends) {
        edit(app, &Edit::Ends { with: edge(n) }, None);
    }
    fact(ui, "film-shot-count", "Shots", "How many there are, and how long all of them are", &format!("{} in {}", film.shots.len(), secs(film.range.duration())));
}
