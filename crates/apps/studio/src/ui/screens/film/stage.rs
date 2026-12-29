//! The middle of the page: the stage from where the person stands, the shot
//! as the video has it, or both. People, props and lights are dragged on
//! either, the floor with Shift, and a controller flies the camera.

use dear_imgui_rs::{MouseButton, Ui};
use film_desk::{Edit, Part, See, ShotSet, Thing, fly, moment, stands};
use film_stage::{Moment, View, What};
use film_view::{How, Quality};
use short_film::{ActionKind, Camera, Hand, Id, Target, evaluate};

use super::picture::{self, Pictures};
use super::{Mode, Shared, act, edit};
use crate::app::App;
use crate::app::film::Act;
use crate::ui::kit::button::Tool;
use crate::ui::kit::choice::spoken;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::marks::Over;
use crate::ui::kit::pad::Does;
use crate::ui::kit::stage::{Stage as Shown, StageHit};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, drag};
use crate::ui::screens::parts::{glass_width, on_glass, texels};
use crate::ui::shell::Cx;

/// Where a thing stands goes in steps of this with Snap on, in world units.
const STEP: f64 = 0.05;
/// How far a point of a drag turns a thing, in degrees.
const TURN: f64 = 0.6;

/// A thing in the hand, from the press on it on.
#[derive(Clone, Copy, Debug)]
struct Held {
    id: Id,
    /// From where the mouse has it on the floor to where the film has it.
    off: [f64; 2],
    was: [f64; 3],
    facing: f64,
    travel: f32,
}

pub(super) struct Stage {
    held: Option<Held>,
    /// The press under way is on the floor, and Shift was down.
    slides: Option<bool>,
    snap: bool,
    /// The words that are said show over the picture.
    pub text: bool,
    /// The camera of a shot is not moved by a drag.
    pub locked: bool,
    grid: bool,
}

impl Default for Stage {
    fn default() -> Self {
        Self { held: None, slides: None, snap: true, text: true, locked: false, grid: false }
    }
}

/// A place of the floor in steps, with Snap on.
fn caught(at: f64, snap: bool) -> f64 {
    if snap { (at / STEP).round() * STEP } else { at }
}

/// Where the film has `id`, which way it is turned, and where it is now.
fn place(app: &App, id: Id) -> Option<([f64; 3], f64, [f64; 3])> {
    let desk = app.film.desk.as_ref()?;
    let film = desk.film();
    Some(match desk.thing(id)? {
        Thing::Person => {
            let person = film.people.iter().find(|p| p.id == id)?;
            (person.place.position, person.place.facing, stands(person, desk.head))
        }
        Thing::Prop => {
            let place = film.props.iter().find(|p| p.id == id)?.place;
            (place.position, place.facing, place.position)
        }
        Thing::Light => {
            let at = film.lights.iter().find(|l| l.id == id)?.position;
            (at, 0.0, at)
        }
        _ => return None,
    })
}

/// Where the ray through `at` is as high as `high`.
fn at_height(view: &View, at: [f32; 2], high: f32) -> Option<[f64; 2]> {
    let way = view.ray(at);
    let far = (high - view.eye[2]) / way[2];
    (far.is_finite() && far > 0.0).then(|| [0, 1].map(|n| f64::from(view.eye[n] + way[n] * far)))
}

impl Stage {
    pub(super) fn tools(&mut self, ui: &Ui, shared: &mut Shared) {
        for (id, icon, name, does, mode) in [
            ("film-move", Icon::Move, "Move", "A drag moves a person, a prop or a light over the floor", Mode::Move),
            ("film-rotate", Icon::Rotate, "Rotate", "A drag to the side turns a person or a prop", Mode::Rotate),
        ] {
            if Tool::new(id, icon, name, does).switch(shared.mode == mode).show(ui) {
                shared.mode = mode;
            }
            bar::next(ui);
        }
        if Tool::new("film-stage-snap", Icon::Snap, "Snap", "What is dragged goes in small steps, so things line up").switch(self.snap).show(ui) {
            self.snap = !self.snap;
        }
    }

    pub(super) fn camera_tools(&mut self, ui: &Ui) {
        if Tool::new("film-lock", Icon::Lock, "Lock", "The camera of a shot stays as it is: a drag on the picture does not move it").switch(self.locked).show(ui) {
            self.locked = !self.locked;
        }
        bar::next(ui);
        if Tool::new("film-thirds", Icon::Grid, "Grid", "Lines over the shot at a third and two thirds, to put a face on").switch(self.grid).show(ui) {
            self.grid = !self.grid;
        }
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
        let ui = cx.ui;
        let Some(see) = cx.app.film.desk.as_ref().map(|d| d.see) else { return };
        let whole = Area::here(ui, cx.room);
        if see == See::Both {
            let halves = whole.columns(&[Len::Rest { weight: 1.0, least: 0.0 }; 2], space::ICON);
            for (area, see) in halves.into_iter().zip([See::Stage, See::Shot]) {
                area.draw(ui, |area| self.one(cx, shared, pictures, area, see));
            }
        } else {
            whole.draw(ui, |area| self.one(cx, shared, pictures, area, see));
        }
    }

    /// One picture, and what the mouse does on it.
    fn one(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, area: Area, see: See) {
        let ui = cx.ui;
        let size = texels(ui, area.size());
        let Some(desk) = &cx.app.film.desk else { return };
        let (film, at, picked) = (desk.film().clone(), desk.head, desk.picked());
        let frame = evaluate(&film, at, size);
        let face = desk.person().map(|p| fly::before_face(p, stands(p, at)));
        let own = match see {
            See::Stage => Some(cx.app.film.camera()),
            See::Face => face,
            See::Shot | See::Both => None,
        };
        let camera = own.unwrap_or(frame.camera);
        let mut scene = moment::of(&frame, size, &|_, _| None);
        if own.is_some() {
            scene.camera = moment::stage_camera(&camera, size);
            (scene.focus, scene.bars, scene.fade) = (None, None, None);
        }
        let on_stage = see == See::Stage;
        let how = How {
            quality: if desk.playing || self.held.is_some() { Quality::Quick } else { Quality::Good },
            outline: picked.filter(|_| on_stage),
            marks: on_stage,
        };
        let id = if on_stage { "film-stage" } else { "film-shot-picture" };
        let of = picture::of((cx.app.film.rev, at.to_bits(), format!("{camera:?}{how:?}")));
        let shown = pictures.large(cx.gpu, id, of, size, how, || scene.clone());
        let words = match (&pictures.why, shown) {
            (Some(why), None) => why.clone(),
            _ if !pictures.missing.is_empty() => pictures.missing.join(". "),
            _ if !pictures.reading.is_empty() => format!("Reading {}", pictures.reading.join(", ")),
            _ => String::new(),
        };
        let (name, does) = if on_stage {
            ("The stage", "Drag anyone or anything. Drag beside them to look round, with Shift to slide the floor, and scroll to go nearer")
        } else {
            ("The shot", "What the camera sees at the playhead, as the video has it")
        };
        let picked_does = if on_stage { Does { slides: true, picked: Some("Shoots what you see") } } else { Does { slides: false, picked: None } };
        let view = Shown { id, tip: Tip::new(name, does), picture: shown.map(|(id, _)| id), icon: Icon::Film, words: &words, busy: !pictures.reading.is_empty() };
        let hit = view.show_as(ui, area.size(), &[], Some(picked_does));
        let lens = View::of(&scene.camera, scene.seconds, size);
        if on_stage {
            self.stage_mouse(cx, shared, pictures, &hit, &lens, &scene, camera);
            self.labels(cx, &scene, &lens, area);
        } else {
            self.shot_mouse(cx, shared, pictures, &hit, &lens, &scene, camera, see);
            if self.text
                && let Some(said) = &frame.subtitle
            {
                let words: Vec<(&str, bool)> = said.words.iter().enumerate().map(|(n, w)| (w.text.as_str(), said.word == Some(n))).collect();
                let whole = [(said.text.as_str(), false)];
                spoken(ui, area, if words.is_empty() { &whole } else { &words });
            }
            for title in &frame.titles {
                spoken(ui, area, &[(title.text.as_str(), false)]);
            }
            if self.grid {
                let over = Over::new(area.corners().0, area.size());
                for third in [1.0 / 3.0, 2.0 / 3.0] {
                    over.trace(&[Some([third, 0.0]), Some([third, 1.0])], t::DIM, false);
                    over.trace(&[Some([0.0, third]), Some([1.0, third])], t::DIM, false);
                }
            }
        }
        self.chips(cx, area, see, !words.is_empty());
        self.land(cx, pictures, &lens, area);
    }

    /// What is told on the picture's corners. With `words` along the foot
    /// (what is read, what could not be drawn) the hint is at the top.
    fn chips(&self, cx: &Cx<'_, '_>, area: Area, see: See, words: bool) {
        let ui = cx.ui;
        let Some(desk) = &cx.app.film.desk else { return };
        let inside = area.pad(Pad::all(space::EDGE));
        let chip = |id: &str, stick: Stick, words: &[(&str, [f32; 4])]| {
            let wide = glass_width(ui, None, words);
            if wide <= inside.width() {
                on_glass(ui, id, inside.stick(stick, [wide, size::TOOL]).corners().0, None, words);
            }
        };
        let talks = desk.film().lines.iter().find(|l| l.span.contains(desk.head));
        if see == See::Stage {
            let stick = if words { Stick::TopLeft } else { Stick::BottomLeft };
            chip("film-drags", stick, &[("Drag anyone or anything. Shift drags the floor.", t::TEXT)]);
        } else if desk.part == Part::Cameras {
            let shots = film_desk::laid(desk.film());
            if let Some((n, shot)) = shots.iter().enumerate().find(|(_, s)| s.from <= desk.head && desk.head < s.to) {
                let place = format!("shot {} of {}", n + 1, shots.len());
                chip("film-shot-name", Stick::TopLeft, &[(shot.name.as_str(), t::TEXT), (place.as_str(), t::DIM)]);
            }
            let words = if self.locked { "The camera is locked" } else { "Drag to move the camera. Scroll for the lens." };
            chip("film-camera-drags", Stick::TopRight, &[(words, t::TEXT)]);
        } else if desk.part == Part::Talk
            && let Some(line) = talks
        {
            let name = cx.app.film_named(line.person).unwrap_or_default();
            let into = desk.head - line.span.from;
            let word = line.words.iter().find(|w| w.span.contains(into)).map(|w| format!("{}, says \"{}\"", super::secs(into), w.text));
            chip("film-says-now", Stick::TopLeft, &[(name.as_str(), t::TEXT), (word.as_deref().unwrap_or("talks"), t::DIM)]);
        }
    }

    /// Names over the lights and over who is picked, and where they walk.
    fn labels(&self, cx: &Cx<'_, '_>, scene: &Moment, view: &View, area: Area) {
        let ui = cx.ui;
        let Some(desk) = &cx.app.film.desk else { return };
        let (corner, room) = (area.corners().0, area.size());
        let film = desk.film();
        let name = |id: &str, at: [f32; 3], words: &str| {
            let Some(([x, y], _)) = view.project(at).filter(|(p, _)| p.iter().all(|v| (0.02..0.98).contains(v))) else { return };
            let wide = glass_width(ui, None, &[(words, t::TEXT)]);
            on_glass(ui, id, [corner[0] + x * room[0] - wide * 0.5, corner[1] + y * room[1] - size::TOOL], None, &[(words, t::TEXT)]);
        };
        for (light, own) in scene.lights.iter().zip(&film.lights) {
            name(&format!("film-light-{}", own.id), [light.at[0], light.at[1], light.at[2] + 0.1], &own.name);
        }
        let Some(person) = desk.picked().and_then(|id| film.people.iter().find(|p| p.id == id)) else { return };
        let head = stands(person, desk.head);
        name("film-picked", [head[0] as f32, head[1] as f32, (head[2] + person.head_height * 1.25) as f32], &person.name);
        let over = Over::new(corner, room);
        let floor = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32 + 0.01];
        for (n, action) in person.actions.iter().enumerate() {
            let ActionKind::Walk { mark, .. } = action.what else { continue };
            let from = floor(stands(person, action.span.from));
            let to = floor(mark);
            let way: Vec<Option<[f32; 2]>> = (0..=16).map(|k| view.project(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k as f32 / 16.0)).map(|(p, _)| p)).collect();
            over.trace(&way, t::OK, true);
            name(&format!("film-walk-from-{n}"), from, &format!("{} starts", person.name));
            name(&format!("film-walk-to-{n}"), to, &super::secs(action.span.duration()));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_mouse(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &Pictures, hit: &StageHit, view: &View, scene: &Moment, camera: Camera) {
        let ui = cx.ui;
        let on = &hit.touch;
        let room = [0, 1].map(|n| (on.max[n] - on.min[n]).max(1.0));
        let mouse = ui.io().mouse_pos();
        let at = [0, 1].map(|n| (mouse[n] - on.min[n]) / room[n]);
        let under = |bodies: &film_stage::Bodies| bodies.under(view, at, scene);
        if on.held && ui.is_mouse_clicked(MouseButton::Left) {
            let found = pictures.bodies().and_then(under);
            self.press(cx.app, shared, found.map(|h| (h.what, h.place)), view, at, ui.io().key_shift());
        }
        if on.held && ui.is_mouse_dragging(MouseButton::Left) {
            if let Some(held) = self.held {
                self.drag(cx.app, shared, pictures, held, view, at, ui.io().mouse_delta()[0]);
            }
        } else if !on.held {
            (self.held, self.slides) = (None, None);
        }
        // Beside a thing the drag looks round; with Shift it slides.
        let mut next = camera;
        let turn = if self.held.is_some() || self.slides == Some(true) { hit.flown } else { hit.turn };
        if turn != [0.0; 2] {
            next = fly::orbit(next, turn.map(f64::from));
        }
        let mut slid = hit.slid;
        if self.slides == Some(true) && ui.is_mouse_dragging(MouseButton::Left) {
            slid = [0, 1].map(|n| slid[n] + ui.io().mouse_delta()[n]);
        }
        if slid != [0.0; 2] {
            next = fly::slide(next, [f64::from(-slid[0] / room[1]), f64::from(slid[1] / room[1])]);
        }
        if hit.nearer != 1.0 {
            next = fly::nearer(next, f64::from(hit.nearer));
        }
        if next != camera {
            cx.app.film.look_from(next);
        }
        if hit.picked {
            super::cameras::shoot(cx.app);
        }
    }

    /// The button went down on `found`.
    fn press(&mut self, app: &mut App, shared: &mut Shared, found: Option<(What, [f32; 3])>, view: &View, at: [f32; 2], shift: bool) {
        let head = app.film.desk.as_ref().map_or(0.0, |d| d.head);
        let thing = found.and_then(|(what, _)| match what {
            What::Person(id) | What::Prop(id) | What::Light(id) => Some(id),
            What::Ground => None,
        });
        let place_of = found.map(|(_, place)| place.map(f64::from));
        match (shared.mode, place_of) {
            (Mode::Walk(person), Some(to)) => {
                shared.mode = Mode::Move;
                return edit(app, &Edit::Walk { person, to: [to[0], to[1], 0.0], from: head }, None);
            }
            (Mode::Reach(person, hand), Some(to)) => {
                shared.mode = Mode::Move;
                return reach(app, person, hand, thing, to);
            }
            _ => {}
        }
        self.slides = Some(shift);
        let Some(id) = thing.filter(|_| !shift) else { return };
        act(app, &Act::Pick { id: Some(id) });
        let Some((was, facing, now)) = place(app, id) else { return };
        let grabbed = at_height(view, at, now[2] as f32).unwrap_or([now[0], now[1]]);
        self.slides = None;
        self.held = Some(Held { id, off: [0, 1].map(|n| was[n] - grabbed[n]), was, facing, travel: 0.0 });
    }

    #[allow(clippy::too_many_arguments)]
    fn drag(&mut self, app: &mut App, shared: &mut Shared, pictures: &Pictures, mut held: Held, view: &View, at: [f32; 2], across: f32) {
        held.travel += across;
        self.held = Some(held);
        let Held { id, off, was, facing, travel } = held;
        if shared.mode == Mode::Rotate {
            let turned = facing.to_degrees() + f64::from(travel) * TURN;
            return shared.drags(app, &Edit::Put { id, at: was, facing: Some(turned) });
        }
        let light = app.film.desk.as_ref().and_then(|d| d.thing(id)) == Some(Thing::Light);
        // A thing stands on what is under it; a light keeps its height.
        let to = if light {
            at_height(view, at, was[2] as f32).map(|[x, y]| [x + off[0], y + off[1], was[2]])
        } else {
            let stood = pictures.bodies().and_then(|b| b.stand(view, at, Some(id)));
            stood.map(|h| [f64::from(h.place[0]), f64::from(h.place[1]), f64::from(h.place[2])])
        };
        if let Some([x, y, z]) = to {
            shared.drags(app, &Edit::Put { id, at: [caught(x, self.snap), caught(y, self.snap), z], facing: None });
        }
    }

    /// A press picks who is there; on Cameras a drag moves the shot's camera
    /// and the wheel changes its lens.
    #[allow(clippy::too_many_arguments)]
    fn shot_mouse(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &Pictures, hit: &StageHit, view: &View, scene: &Moment, camera: Camera, see: See) {
        if let Some(at) = hit.at {
            let found = pictures.bodies().and_then(|b| b.under(view, at, scene));
            if let Some(What::Person(id) | What::Prop(id)) = found.map(|h| h.what) {
                act(cx.app, &Act::Pick { id: Some(id) });
            }
        }
        let Some(desk) = &cx.app.film.desk else { return };
        if desk.part != Part::Cameras || self.locked || see == See::Face {
            return;
        }
        let now = film_desk::laid(desk.film()).into_iter().rfind(|s| s.from <= desk.head).map(|s| s.id);
        let Some(id) = now else { return };
        if hit.turn != [0.0; 2] {
            let camera = fly::orbit(camera, hit.turn.map(f64::from));
            shared.drags(cx.app, &Edit::Aim { id, camera });
        }
        if hit.nearer != 1.0 {
            let lens = (camera.fov / f64::from(hit.nearer)).clamp(5.0, 100.0);
            shared.drags(cx.app, &Edit::Shot { id, set: ShotSet { lens: Some(lens), ..ShotSet::default() } });
        }
    }

    /// A person or a prop carried from its list is put on the floor.
    fn land(&mut self, cx: &mut Cx<'_, '_>, pictures: &Pictures, view: &View, area: Area) {
        let ui = cx.ui;
        let (a, b) = area.corners();
        let carried = drag::land(ui, a, b, |c| match &c.what {
            drag::Cargo::Entry { of, .. } if of == super::lists::PEOPLE_OF || of == super::lists::PROPS_OF => Some(Ok(format!("Let go to put {} here", c.name))),
            _ => None,
        });
        let Some(drag::Carried { what: drag::Cargo::Entry { key, .. }, .. }) = carried else { return };
        let mouse = ui.io().mouse_pos();
        let at = [0, 1].map(|n| (mouse[n] - a[n]) / (b[n] - a[n]).max(1.0));
        let stood = pictures.bodies().and_then(|bodies| bodies.stand(view, at, None));
        super::lists::add(cx.app, &key, stood.map(|h| h.place.map(f64::from)));
    }
}

/// A hand on a thing, or on a place of the floor.
fn reach(app: &mut App, person: Id, hand: Hand, thing: Option<Id>, to: [f64; 3]) {
    let Some(desk) = &app.film.desk else { return };
    let from = desk.head;
    let until = (from + acting_seconds(desk.film(), from)).min(desk.film().range.to);
    let target = match thing.map(|id| (id, desk.thing(id))) {
        Some((id, Some(Thing::Person))) => Target::Person { id, offset: local(app, id, to) },
        Some((id, Some(Thing::Prop))) => Target::Prop { id, offset: local(app, id, to) },
        _ => Target::Point { position: to },
    };
    edit(app, &Edit::HandOn { person, hand, target: Some(target), from, to: until }, None);
}

/// How long something a person does lasts, from `from` on, until it is
/// dragged.
pub(super) fn acting_seconds(film: &short_film::Film, from: f64) -> f64 {
    (film.range.to - from).clamp(film_desk::LEAST, 2.0)
}

/// `to` from `id`, along its own front, left and up.
fn local(app: &App, id: Id, to: [f64; 3]) -> [f64; 3] {
    let Some((_, facing, at)) = place(app, id) else { return [0.0; 3] };
    let (sin, cos) = facing.sin_cos();
    let [x, y] = [to[0] - at[0], to[1] - at[1]];
    [x * cos + y * sin, y * cos - x * sin, to[2] - at[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_in_steps_with_snap_alone() {
        assert!((caught(0.261, true) - 0.25).abs() < 1e-9);
        assert_eq!(caught(0.261, false), 0.261);
    }

    #[test]
    fn a_light_goes_over_the_floor_at_its_own_height() {
        let camera = film_stage::Camera { at: [0.0, -2.0, 1.0], toward: [0.0, 0.0, 0.0], ..film_stage::Camera::default() };
        let view = View::of(&camera, 0.0, [400, 400]);
        let [x, y] = at_height(&view, [0.5, 0.5], 0.0).unwrap();
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "the middle of the picture is what it looks at: {x} {y}");
        assert!(at_height(&view, [0.5, 0.5], 3.0).is_none(), "above the camera, looking down, there is no such place");
    }
}
