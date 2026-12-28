//! The Fog tool over mist that stands somewhere
//! (docs/apps/studio/design/fog.md, "Mist in one place").
//!
//! ```text
//!          ▲ ceiling
//!   ○      │
//!    ■─────■─────■      ■ corners and sides    ○ turns it
//!    ┊ ╌╌╌╌╌╌╌╌╌ ┊      ╌ the soft edge
//!    ■ ┊ inside ┊ ■     inside: moves it
//!    ■─────■─────■
//!          ▼ floor
//! ```
//!
//! Box and Round are dragged on the ground, Draw is pressed corner by corner,
//! Hollow fills the low place that is pressed, and the brushes paint. What
//! each makes is `app::mist_places`; a drag changes the document each frame,
//! which is one step of Undo, and the picture follows.

use ::content::fog_doc::{Place, Shape};
use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::pool_tool::{Screen, apart, off_line};
use super::stage::{Mists, Stage};
use super::{Pointer, Press};
use crate::app::level_fog::FogView;
use crate::app::mist_places::{Brush, Grip, Hold, Way};
use crate::app::pools::words;
use crate::app::rays::{axis_param, ground_hit};
use crate::app::water::snap;
use crate::theme::{ACCENT, faded};

const OTHERS: [f32; 4] = [0.80, 0.86, 0.90, 0.55];
const KEEPS_OUT: [f32; 4] = [0.95, 0.55, 0.45, 0.8];
const RISES: [f32; 4] = [0.45, 0.80, 1.0, 0.95];
const PAINTS: [f32; 4] = [0.95, 0.80, 0.45, 0.9];
const WORDS: [f32; 4] = [1.0; 4];
const BEHIND: [f32; 4] = [0.05, 0.06, 0.07, 0.8];
/// How near a handle the pointer is to take it, and how near a line, in
/// points.
const REACH: f32 = 10.0;
const EDGE: f32 = 6.0;
/// How far a press moves before it draws or moves something.
const SLOP: f32 = 4.0;
/// How long the ceiling's arrow and the floor's are, and how far outside its
/// corner the knob is.
const ARROW: f32 = 46.0;
const DOWN: f32 = 30.0;
const KNOB: f32 = 26.0;
/// Heights go by this much, turns by so many degrees, with Shift by more.
const STEP: f32 = 0.05;
const LEAP: f32 = 0.5;
const DEGREES: [f32; 2] = [1.0, 15.0];
/// The dabs of a stroke are this share of the brush's radius apart.
const APART: f32 = 0.25;
/// A line on the ground bends this many times between two corners.
const BENDS: usize = 8;
/// The corners of the brush's ring.
const RING: usize = 48;

/// The keys while the pointer is over the level: the letter, whether with
/// Shift, and what they do. `app::shortcuts` lists them.
const KEYS: [(Key, bool, Does); 20] = [
    (Key::Key1, false, Does::Take(Way::Air)),
    (Key::Key2, false, Does::Take(Way::Box)),
    (Key::Key3, false, Does::Take(Way::Round)),
    (Key::Key4, false, Does::Take(Way::Draw)),
    (Key::Key5, false, Does::Take(Way::Hollow)),
    (Key::B, false, Does::Paint(Brush::Thicken)),
    (Key::B, true, Does::Paint(Brush::Thin)),
    (Key::LeftBracket, false, Does::Size(false)),
    (Key::RightBracket, false, Does::Size(true)),
    (Key::UpArrow, false, Does::Lift(STEP)),
    (Key::DownArrow, false, Does::Lift(-STEP)),
    (Key::UpArrow, true, Does::Lift(LEAP)),
    (Key::DownArrow, true, Does::Lift(-LEAP)),
    (Key::K, false, Does::Key),
    (Key::Comma, false, Does::Hour(-1.0)),
    (Key::Period, false, Does::Hour(1.0)),
    (Key::H, false, Does::Only),
    (Key::G, false, Does::Look(FogView::Game)),
    (Key::G, true, Does::Look(FogView::Off)),
    (Key::Enter, false, Does::Close),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Take(Way),
    Paint(Brush),
    Size(bool),
    Lift(f32),
    Key,
    Hour(f32),
    Only,
    Look(FogView),
    Close,
}

/// How far one sees in the mist at an hour, which is further with less of it.
fn sight(place: &Place, hour: f32) -> f32 {
    sky_edit::day::at(&place.sight, hour) / sky_edit::day::at(&place.amount, hour).max(0.01)
}

fn step(v: f32, by: f32) -> f32 {
    (v / by).round() * by
}

/// The height `place` counts its floor and its ceiling from at a place of the
/// map: its ground's, or the world's.
fn base(place: &Place, at: [f32; 2]) -> f32 {
    place.ground.as_ref().map_or(0.0, |g| g.at(place.shape.frame().share(at)))
}

/// Places of the map at a height of `place`, in the level.
fn raised(place: &Place, at: &[[f32; 2]], z: f32) -> Vec<Vec3> {
    at.iter().map(|p| [p[0], p[1], base(place, *p) + z]).collect()
}

/// A line round `rim` that goes up and down with the ground `place` is on.
fn round(place: &Place, rim: &[[f32; 2]], z: f32) -> Vec<Vec3> {
    if place.ground.is_none() {
        return raised(place, rim, z);
    }
    let bends = |n: usize| {
        let (a, b) = (rim[n], rim[(n + 1) % rim.len()]);
        (0..BENDS).map(move |i| i as f32 / BENDS as f32).map(move |t| [0, 1].map(|k| a[k] + (b[k] - a[k]) * t))
    };
    raised(place, &(0..rim.len()).flat_map(bends).collect::<Vec<_>>(), z)
}

/// The line where all of the mist is there: `edge` inside its sides. `None`
/// for paint, and where the two sides' would cross.
fn inner(shape: &Shape, edge: f32) -> Option<Vec<[f32; 2]>> {
    let mut within = shape.clone();
    match &mut within {
        Shape::Painted { .. } => return None,
        Shape::Rectangle { size, .. } | Shape::Round { size, .. } => {
            *size = size.map(|s| s - 2.0 * edge);
            size.iter().all(|s| *s > 0.0).then(|| within.rim())
        }
        Shape::Outline { points } => {
            let was = points.clone();
            let count = was.len();
            let area: f32 = (0..count).map(|n| (was[n], was[(n + 1) % count])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
            // Into the shape from the side a to b.
            let inwards = |a: [f32; 2], b: [f32; 2]| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let long = d[0].hypot(d[1]).max(1e-6) * area.signum();
                [-d[1] / long, d[0] / long]
            };
            for (n, p) in points.iter_mut().enumerate() {
                let (before, after) = (inwards(was[(n + count - 1) % count], was[n]), inwards(was[n], was[(n + 1) % count]));
                let both = [before[0] + after[0], before[1] + after[1]];
                // A sharp corner's would go far past the others.
                let long = (both[0] * both[0] + both[1] * both[1]).max(0.5);
                *p = [0, 1].map(|k| was[n][k] + both[k] * 2.0 * edge / long);
            }
            let far = |p: &[f32; 2]| shape.depth(*p) >= edge * 0.5 - 1e-3;
            points.iter().all(far).then(|| points.clone())
        }
    }
}

/// The places on the screen, by the points the pointer is in.
struct Handles {
    /// The tips of the ceiling's arrow and the floor's.
    ends: [Option<[f32; 2]>; 2],
    knob: Option<[f32; 2]>,
    corners: Vec<Option<[f32; 2]>>,
    sides: Vec<Option<[f32; 2]>>,
}

/// Where an arrow stands: on the ceiling's middle, or the floor's.
fn stem(place: &Place, hour: f32, floor: bool) -> Vec3 {
    let at = place.shape.middle();
    [at[0], at[1], base(place, at) + place.heights(hour)[usize::from(!floor)]]
}

fn handles(screen: &Screen<'_>, place: &Place, hour: f32) -> Handles {
    let floor = place.heights(hour)[0];
    let on = |at: Vec<[f32; 2]>| -> Vec<Option<[f32; 2]>> { raised(place, &at, floor).into_iter().map(|p| screen.at(p)).collect() };
    let corners = on(place.shape.corners());
    let knob = place.shape.turn().and_then(|_| {
        let middle = screen.at(raised(place, &[place.shape.middle()], floor)[0])?;
        let corner = (*corners.get(2)?)?;
        let long = apart(corner, middle).max(1.0);
        Some([0, 1].map(|k| corner[k] + (corner[k] - middle[k]) / long * KNOB))
    });
    let up = screen.at(stem(place, hour, false)).map(|[x, y]| [x, y - ARROW]);
    let down = screen.at(stem(place, hour, true)).map(|[x, y]| [x, y + DOWN]);
    // An outline is pulled by its corners, and a press on a side of it adds
    // one.
    let sides = if matches!(place.shape, Shape::Outline { .. }) { Vec::new() } else { on(place.shape.sides()) };
    Handles { ends: [up, down], knob, corners, sides }
}

/// The nearest of the lines round `places` to `pixel`, and the corner it goes
/// from.
fn on_line(places: &[Option<[f32; 2]>], pixel: [f32; 2]) -> Option<usize> {
    let count = places.len();
    let off = |n: usize| Some((n, off_line(pixel, places[n]?, places[(n + 1) % count]?).0));
    let nearest = (0..count).filter_map(off).min_by(|a, b| a.1.total_cmp(&b.1))?;
    (nearest.1 <= EDGE).then_some(nearest.0)
}

/// Where the pointer is on the floor of `place`: the ground under it, or a
/// level floor's plane.
fn on_floor(pointer: &Pointer, place: &Place, hour: f32, ground: Option<Vec3>) -> Option<[f32; 2]> {
    let hit = if place.ground.is_some() { ground } else { ground_hit(&pointer.ray, place.heights(hour)[0]) };
    hit.map(|p| [p[0], p[1]])
}

/// How a place is turned round the middle of `place`, in degrees.
fn angle(place: &Place, at: [f32; 2]) -> f32 {
    let middle = place.shape.middle();
    (at[1] - middle[1]).atan2(at[0] - middle[0]).to_degrees()
}

/// Degrees as a turn has them, over -180 and up to 180.
fn half_turns(degrees: f32) -> f32 {
    180.0 - (180.0 - degrees).rem_euclid(360.0)
}

fn snapped(p: [f32; 2]) -> [f32; 2] {
    p.map(snap)
}

/// The pointer while the Fog tool is in hand and mist can stand somewhere.
/// Answers whether the tool took it. `press.double` is the second press of a
/// double click.
pub(super) fn input(ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    let Some(mists) = stage.mists() else { return false };
    let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
    let ground = mists.ground(&pointer.ray);
    let io = ui.io();
    if let Some(mut hold) = mists.placing().hold.clone() {
        hold.moved |= apart(pixel, hold.pixel) > SLOP;
        follow(mists, pointer, &mut hold, ground, io.key_shift());
        // A change that was refused has let go already.
        let held = mists.placing().hold.is_some();
        if held && ui.is_mouse_down(MouseButton::Left) && !press.released {
            mists.placing_mut().hold = Some(hold);
        } else if held {
            mists.hold(None);
            finish(mists, pointer, &hold, ground, io.key_shift());
        }
        crate::perf::keep_drawing("mist gesture");
        return true;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let over = ground.filter(|_| inside);
    mists.placing_mut().cursor = over;
    if over.is_some() {
        mists.placing_mut().last = over;
    }
    let on = if inside { mists.at(&pointer.ray, ground) } else { None };
    mists.placing_mut().over = on.clone();
    if press.cancel || !inside {
        return false;
    }
    // The day's pane answers its own.
    let free = !io.want_text_input() && !mists.placing().day_has_keys(ui.frame_count());
    if free && !io.key_ctrl() && !io.key_super() && !io.key_alt() {
        keys(ui, mists, io.key_shift());
    }
    if !press.pressed {
        return false;
    }
    if let Some(brush) = mists.placing().brush {
        let Some(at) = ground else { return true };
        let was = mists.picked().cloned();
        let grip = Grip::Paint { dabs: vec![[at[0], at[1]]], z: at[2], thin: brush == Brush::Thin };
        take(mists, grip, pixel, was);
        mists.dab(&[[at[0], at[1]]], at[2], brush == Brush::Thin);
        return true;
    }
    if !mists.placing().outline.is_empty() {
        bend(mists, press, ground, |p| Screen { camera: &pointer.camera, aspect: pointer.aspect, origin: [0.0; 2], size }.at(p).is_some_and(|s| apart(s, pixel) <= REACH));
        return true;
    }
    if grip(mists, pointer, press, pixel, size, ground, io.key_alt()) {
        return true;
    }
    let picked = mists.picked().cloned();
    if let Some(place) = picked.filter(|p| on.as_ref() == Some(&p.id)) {
        // Where the pointer goes over the level its mist goes along, at the
        // height it was taken at.
        let from = ground.or_else(|| ground_hit(&pointer.ray, stem(&place, mists.hour(), true)[2]));
        if let Some(from) = from {
            take(mists, Grip::Move { from }, pixel, Some(place));
            return true;
        }
    }
    let way = mists.placing().way;
    if way == Way::Air && on.is_none() {
        // The level's own to pick, or the camera's.
        let some = mists.placing().picked.is_some();
        mists.placing_mut().pick(None);
        return some;
    }
    let from = ground.map(|p| [snap(p[0]), snap(p[1]), p[2]]);
    take(mists, Grip::Press { from, to: from }, pixel, None);
    true
}

fn take(mists: &mut dyn Mists, grip: Grip, pixel: [f32; 2], was: Option<Place>) {
    mists.placing_mut().corner = if let Grip::Corner(n) = grip { Some(n) } else { None };
    mists.hold(Some(Hold { grip, pixel, moved: false, was: was.map(Box::new) }));
}

fn keys(ui: &Ui, mists: &mut dyn Mists, shift: bool) {
    for (key, shifted, does) in KEYS {
        let repeat = matches!(does, Does::Lift(_) | Does::Size(_) | Does::Hour(_));
        if shifted != shift || !ui.is_key_pressed_with_repeat(key, repeat) {
            continue;
        }
        match does {
            Does::Take(way) => mists.placing_mut().take(way),
            Does::Paint(brush) => mists.placing_mut().flip(brush),
            Does::Size(up) => mists.placing_mut().resize(up),
            Does::Lift(by) => mists.lift(by),
            Does::Key => mists.key_here(),
            Does::Hour(by) => mists.hour_by(by),
            Does::Only => mists.only(),
            Does::Look(view) => mists.look(view),
            Does::Close if mists.placing().outline.is_empty() => {}
            Does::Close => mists.close(),
        }
    }
}

/// One more corner of the outline, or its end: the second press of two, or
/// one on its first corner.
fn bend(mists: &mut dyn Mists, press: Press, ground: Option<Vec3>, on: impl Fn(Vec3) -> bool) {
    let outline = &mists.placing().outline;
    if outline.len() > 2 && (press.double || on(outline[0])) {
        mists.close();
    } else if let Some(p) = ground {
        mists.placing_mut().outline.push([snap(p[0]), snap(p[1]), p[2]]);
    }
}

/// A press on a handle of the picked mist. With `other` a press on the
/// ceiling's arrow takes the floor.
fn grip(mists: &mut dyn Mists, pointer: &Pointer, press: Press, pixel: [f32; 2], size: [f32; 2], ground: Option<Vec3>, other: bool) -> bool {
    let Some(place) = mists.picked().cloned() else { return false };
    let screen = Screen { camera: &pointer.camera, aspect: pointer.aspect, origin: [0.0; 2], size };
    let hour = mists.hour();
    let at = handles(&screen, &place, hour);
    let near = |p: &Option<[f32; 2]>| p.is_some_and(|p| apart(p, pixel) <= REACH);
    let floor = on_floor(pointer, &place, hour, ground);
    let grip = if let Some(end) = at.ends.iter().position(&near) {
        let low = end == 1 || other;
        let foot = stem(&place, hour, low);
        let base = base(&place, [foot[0], foot[1]]);
        axis_param(&pointer.ray, foot, [0.0, 0.0, 1.0]).map(|grab| Grip::Height { at: foot, base, grab, floor: low })
    } else if near(&at.knob) {
        floor.map(|p| Grip::Turn { from: angle(&place, p) - place.shape.turn().unwrap_or_default() })
    } else if let Some(n) = at.corners.iter().position(&near) {
        Some(Grip::Corner(n))
    } else if press.double
        && let Some(n) = on_line(&at.corners, pixel)
        && let Some(shape) = floor.and_then(|p| place.shape.with_more(n, snapped(p)))
    {
        let next = place.reshaped(shape);
        take(mists, Grip::Corner(n + 1), pixel, Some(next.clone()));
        mists.put(next);
        return true;
    } else if let Some(n) = at.sides.iter().position(&near) {
        Some(Grip::Side(n))
    } else {
        let low = place.heights(hour)[0];
        let dashed = inner(&place.shape, place.edge).unwrap_or_default();
        let dashed: Vec<_> = raised(&place, &dashed, low).into_iter().map(|p| screen.at(p)).collect();
        let taken = floor.filter(|_| on_line(&dashed, pixel).is_some());
        taken.map(|p| Grip::Edge { grab: place.shape.depth(p) - place.edge })
    };
    let Some(grip) = grip else { return false };
    take(mists, grip, pixel, Some(place));
    true
}

/// What is held with the pointer where it is now, done to the mist it is of.
fn follow(mists: &mut dyn Mists, pointer: &Pointer, hold: &mut Hold, ground: Option<Vec3>, shift: bool) {
    let hour = mists.hour();
    if let Grip::Press { to, .. } = &mut hold.grip {
        *to = ground.map(|p| [snap(p[0]), snap(p[1]), p[2]]).or(*to);
        return;
    }
    if let Grip::Paint { dabs, z, thin } = &mut hold.grip {
        let radius = mists.placing().size;
        if let Some(at) = ground.map(|p| [p[0], p[1]])
            && let Some(last) = dabs.last().copied()
        {
            let gap = (radius * APART).max(0.01);
            let more = (apart(at, last) / gap) as usize;
            let whole = apart(at, last).max(1e-6);
            // A leap over a cliff is no thousand dabs.
            let along = (1..=more.min(400)).map(|n| n as f32 * gap / whole);
            dabs.extend(along.map(|t| [0, 1].map(|k| last[k] + (at[k] - last[k]) * t)));
            if more > 0 {
                mists.dab(dabs, *z, *thin);
            }
        }
        return;
    }
    let Some(was) = hold.was.as_deref().filter(|_| hold.moved) else { return };
    let floor = on_floor(pointer, was, hour, ground);
    let next = match &hold.grip {
        Grip::Corner(n) => floor.map(|p| was.reshaped(was.shape.with_corner(*n, snapped(p), shift))),
        Grip::Side(n) => floor.map(|p| was.reshaped(was.shape.with_side(*n, snapped(p), shift))),
        Grip::Edge { grab } => floor.map(|p| {
            let size = was.shape.frame().size;
            // The line is there to be pulled out again.
            let most = (size[0].min(size[1]) / 2.0 - 0.1).max(0.0);
            Place { edge: step(was.shape.depth(p) - grab, STEP).clamp(0.0, most), ..was.clone() }
        }),
        Grip::Turn { from } => floor.map(|p| was.turned(half_turns(step(angle(was, p) - from, DEGREES[usize::from(shift)])))),
        Grip::Move { from } => ground_hit(&pointer.ray, from[2]).map(|p| was.moved([snap(p[0] - from[0]), snap(p[1] - from[1])])),
        Grip::Height { at, base, grab, floor } => {
            if let Some(now) = axis_param(&pointer.ray, *at, [0.0, 0.0, 1.0]) {
                mists.set_end(*floor, step(at[2] + now - grab - base, STEP));
            }
            None
        }
        Grip::Press { .. } | Grip::Paint { .. } => None,
    };
    if let Some(next) = next.filter(|next| mists.picked() != Some(next)) {
        mists.put(next);
    }
}

/// The button came up on a press that drew nothing yet.
fn finish(mists: &mut dyn Mists, pointer: &Pointer, hold: &Hold, ground: Option<Vec3>, shift: bool) {
    let Grip::Press { from, to } = hold.grip else { return };
    let way = mists.placing().way;
    if hold.moved && matches!(way, Way::Box | Way::Round) {
        if let Some((from, to)) = from.zip(to)
            && let Some(shape) = Shape::drawn([from[0], from[1]], [to[0], to[1]], way == Way::Round, shift)
        {
            mists.lay(shape, from[2].min(to[2]));
        }
        return;
    }
    let on = mists.at(&pointer.ray, ground);
    let nothing = on.is_none();
    mists.placing_mut().pick(on);
    match (way, from) {
        (Way::Hollow, Some(at)) if nothing => mists.fill(at),
        (Way::Draw, Some(at)) if nothing => mists.placing_mut().outline.push(at),
        _ => {}
    }
}

/// The mists that stand somewhere, and the handles of the picked one, over
/// the picture `camera` drew.
pub(super) fn overlay(ui: &Ui, stage: &mut dyn Stage, camera: &Camera, origin: [f32; 2], size: [f32; 2]) {
    let Some(mists) = stage.mists() else { return };
    let mists: &dyn Mists = mists;
    let (tool, hour) = (mists.placing(), mists.hour());
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let line = |a: Vec3, b: Vec3, colour: [f32; 4], thick: f32| {
        if let (Some(a), Some(b)) = (s.at(a), s.at(b)) {
            list.add_line(a, b, colour).thickness(thick).build();
        }
    };
    let ring = |places: &[Vec3], colour: [f32; 4], thick: f32| {
        for (n, a) in places.iter().enumerate() {
            line(*a, places[(n + 1) % places.len()], colour, thick);
        }
    };
    let say = |at: [f32; 2], words: &str| {
        let [w, h] = ui.calc_text_size(words);
        let at = [at[0] + 14.0, at[1] - h - 10.0];
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], BEHIND).filled(true).rounding(3.0).build();
        list.add_text(at, WORDS, words);
        crate::ui::kit::overlay::record_overlay(words, at, [w, h]);
    };
    let square = |[x, y]: [f32; 2], half: f32, name: &str| {
        list.add_rect([x - half, y - half], [x + half, y + half], ACCENT).filled(true).build();
        crate::ui::kit::overlay::record_overlay_block(name, [x - half, y - half], [2.0 * half; 2]);
    };
    for place in mists.mists().iter().filter(|p| !p.hidden && tool.picked.as_ref() != Some(&p.id)) {
        let colour = if place.keeps_out { KEEPS_OUT } else { OTHERS };
        let on = tool.over.as_ref() == Some(&place.id);
        ring(&round(place, &place.shape.rim(), place.heights(hour)[0]), colour, if on { 2.5 } else { 1.0 });
        if on && let Some(at) = tool.cursor.and_then(|p| s.at(p)) {
            say(at, &words(&place.id));
        }
    }
    let place = mists.picked();
    if let Some(place) = place {
        let ([low, high], rim) = (place.heights(hour), place.shape.rim());
        ring(&round(place, &rim, low), if place.keeps_out { KEEPS_OUT } else { ACCENT }, 2.5);
        ring(&round(place, &rim, high), faded(RISES, 0.7), 1.0);
        for at in place.shape.corners() {
            let up = raised(place, &[at], low)[0];
            line(up, [up[0], up[1], up[2] + high - low], faded(RISES, 0.4), 1.0);
        }
        if place.edge > 0.0
            && let Some(dashed) = inner(&place.shape, place.edge)
        {
            // Every other one of its short pieces.
            let ends = |n: usize| (dashed[n], dashed[(n + 1) % dashed.len()]);
            for (a, b) in (0..dashed.len()).map(ends) {
                let long = (apart(a, b) / 0.25).clamp(1.0, 64.0) as usize;
                let there = |t: f32| [0, 1].map(|k| a[k] + (b[k] - a[k]) * t);
                for n in (0..long).filter(|n| n % 2 == 0 || long == 1) {
                    let ends = raised(place, &[n, n + 1].map(|n| there(n as f32 / long as f32)), low);
                    line(ends[0], ends[1], faded(ACCENT, 0.8), 1.5);
                }
            }
        }
        // The brush is not to take a handle for the ground.
        if tool.brush.is_none() {
            let at = handles(&s, place, hour);
            for (n, p) in at.corners.iter().enumerate() {
                if let Some(p) = p {
                    square(*p, if tool.corner == Some(n) { 6.0 } else { 4.0 }, "mist corner");
                }
            }
            for p in at.sides.iter().flatten() {
                square(*p, 3.0, "mist side");
            }
            if let Some([x, y]) = at.knob {
                list.add_circle([x, y], 5.0, ACCENT).filled(true).build();
                crate::ui::kit::overlay::record_overlay_block("mist turn", [x - 5.0, y - 5.0], [10.0; 2]);
            }
            let held = match &tool.hold {
                Some(Hold { grip: Grip::Height { floor, .. }, .. }) => Some(*floor),
                _ => None,
            };
            // Up from the ceiling and down from the floor.
            let ends = [("mist ceiling", "Ceiling", high, -1.0, ARROW), ("mist floor", "Floor", low, 1.0, DOWN)];
            for (tip, (id, name, z, way, long)) in at.ends.into_iter().zip(ends) {
                let Some([x, y]) = tip else { continue };
                list.add_line([x, y - way * long], [x, y - way * 6.0], RISES).thickness(2.0).build();
                list.add_triangle([x, y + way * 6.0], [x + 6.0, y - way * 6.0], [x - 6.0, y - way * 6.0], RISES).filled(true).build();
                crate::ui::kit::overlay::record_overlay_block(id, [x - 7.0, y - 7.0], [14.0; 2]);
                // The ceiling says what it is all the time, and the floor
                // while it is held.
                if held == Some(name == "Floor") || held.is_none() && name == "Ceiling" {
                    let over = if place.ground.is_some() { " over the ground" } else { "" };
                    let see = if place.keeps_out || held.is_some() { String::new() } else { format!(", one sees {:.0} in it", sight(place, hour)) };
                    say([x, y], &format!("{name} {z:.2}{over}{see}"));
                }
            }
        }
        let [wide, deep] = place.shape.frame().size;
        say([origin[0], origin[1] + 44.0], &format!("{}, {wide:.1} by {deep:.1}", words(&place.id)));
    }
    if let Some(Hold { grip: Grip::Press { from: Some(from), to: Some(to) }, moved: true, .. }) = &tool.hold
        && matches!(tool.way, Way::Box | Way::Round)
        && let Some(shape) = Shape::drawn([from[0], from[1]], [to[0], to[1]], tool.way == Way::Round, ui.io().key_shift())
    {
        let z = from[2].min(to[2]);
        ring(&shape.rim().iter().map(|p| [p[0], p[1], z]).collect::<Vec<_>>(), ACCENT, 2.0);
        let [wide, deep] = shape.frame().size;
        if let Some(at) = s.at(*to) {
            say(at, &format!("{wide:.1} by {deep:.1}"));
        }
    }
    for (n, p) in tool.outline.iter().enumerate() {
        if let Some(next) = tool.outline.get(n + 1).copied().or(tool.cursor) {
            line(*p, next, ACCENT, 2.0);
        }
        if let Some(at) = s.at(*p) {
            square(at, 4.0, "mist corner");
        }
    }
    if let (Some(brush), Some([x, y, z])) = (tool.brush, tool.cursor) {
        let about = |n: usize| (n as f32 / RING as f32 * std::f32::consts::TAU).sin_cos();
        let places: Vec<Vec3> = (0..RING).map(about).map(|(sin, cos)| [x + cos * tool.size, y + sin * tool.size, z]).collect();
        ring(&places, if brush == Brush::Thin { KEEPS_OUT } else { PAINTS }, 2.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f32) -> Shape {
        Shape::drawn([0.0; 2], [size; 2], false, false).unwrap()
    }

    #[test]
    fn the_dashed_line_is_as_far_in_as_the_edge_is_soft() {
        let round = Shape::drawn([0.0; 2], [6.0, 4.0], true, false).unwrap();
        for shape in [square(4.0), square(4.0).with_more(0, [2.0, 0.0]).unwrap()] {
            for p in inner(&shape, 0.5).unwrap() {
                assert!((shape.depth(p) - 0.5).abs() < 1e-3, "{p:?} is {} in", shape.depth(p));
            }
        }
        assert_eq!(inner(&round, 0.5).unwrap().len(), round.rim().len());
        assert_eq!(inner(&square(4.0), 2.5), None, "there is none of it left");
    }

    #[test]
    fn lines_on_the_ground_go_up_and_down_with_it() {
        let level = Place::new("mist-1", square(8.0), 1.0, 2.0);
        let rim = level.shape.rim();
        assert!(round(&level, &rim, 1.0).iter().all(|p| p[2] == 1.0) && round(&level, &rim, 1.0).len() == 4);
        let laid = level.laid(|[x, _]| Some(x));
        let line = round(&laid, &rim, 1.0);
        assert_eq!(line.len(), 4 * BENDS);
        for [x, _, z] in line {
            assert!((z - 1.0 - x).abs() < 0.1, "{z} over {x}");
        }
        assert!((stem(&laid, 12.0, false)[2] - 6.0).abs() < 0.1, "on the ceiling's middle");
    }

    #[test]
    fn a_turn_stays_in_half_a_turn_either_way() {
        assert_eq!([190.0, -190.0, 180.0, 0.0, 725.0].map(half_turns), [-170.0, 170.0, 180.0, 0.0, 5.0]);
    }

    #[test]
    fn a_line_is_taken_by_the_corner_it_goes_from() {
        let places = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]].map(Some);
        assert_eq!([[50.0, 3.0], [97.0, 50.0], [2.0, 50.0], [50.0, 50.0]].map(|p| on_line(&places, p)), [Some(0), Some(1), Some(3), None]);
        assert_eq!(on_line(&[], [0.0; 2]), None);
    }

    #[test]
    fn every_key_is_in_the_shortcut_table() {
        use crate::app::shortcuts::{Context, TABLE};
        let listed = TABLE.iter().filter(|row| row.context == Context::Fog).count();
        assert_eq!(listed, KEYS.len());
    }
}
