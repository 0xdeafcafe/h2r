//! The picture: the sky as the game draws it with the level before it, or
//! the whole of it from outside, with the other of the two in its corner. A
//! press on something in the sky takes hold of it; one on nothing looks
//! round.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};
use scenario_edit::geometry::Camera as LevelCamera;
use sky_edit::{Cut, Kind, angles, apart, way};
use skybox::Camera;

use super::library::Library;
use super::{LOOKED, OWN, SHELF, act, arrange, told};
use crate::app::clouds_hands::CloudGrip;
use crate::app::environment as env;
use crate::app::sky_list::{Arrange, Item, Press, SkyAction};
use crate::app::sky_outside::{from_the_eye, onto, opened};
use crate::app::sky_scene::{Deed, Goes, New, Shown};
use crate::app::sky_screen::{From, Hand, Pull};
use crate::app::sky_shelf::Looked;
use crate::app::{App, pools};
use crate::camera::{Controller, camera_at};
use crate::ui::kit::card::{cover, cover_uv};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level, ToastHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::inset::Inset;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::marks::{Arms, Over};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, touch};
use crate::ui::screens::world::sky::layers;
use crate::ui::shell::Cx;
use crate::viewport::selection_outline::{Outline, OutlineDepth, Style};

/// The other picture, in the corner of the large one.
const INSET: [f32; 2] = size::SKYBOX_INSET;
/// The widest a picture Studio draws itself is, in pixels.
const FINEST: f32 = 960.0;
/// How far a press goes before it is a drag, in points.
const SLOP: f32 = space::FIELD;
/// How near a line the pointer takes it.
const NEAR: f32 = 6.0;
/// How much of a turn a point of a drag is, from outside.
const TURN: [f32; 2] = [0.35, 0.25];
/// How much a step of the wheel is.
const WHEEL: f32 = 1.08;
/// How high the eye of who stands in a level is.
const EYES: f32 = 0.62;
/// How long an arm is, of the picture's height.
const ARM: f32 = 0.12;
const MENU: &str = "##skybox-menu";

/// The view of the level from before this screen looked at its sky, and the
/// map it is of.
struct Free {
    map: Option<String>,
    camera: LevelCamera,
}

thread_local! {
    static FREE: RefCell<Option<Free>> = const { RefCell::new(None) };
}

/// Gives the level the view it had. The window calls it while another page is
/// in front.
pub(in crate::ui) fn rest(app: &mut App, control: &mut Controller) {
    if let Some(free) = FREE.take()
        && free.map.as_deref() == app.session.map_name()
    {
        *app.session.camera_mut() = free.camera;
        control.reset();
    }
}

pub(in crate::ui) fn borrowed_world_camera(app: &App) -> Option<LevelCamera> {
    FREE.with_borrow(|free| free.as_ref().filter(|f| f.map.as_deref() == app.session.map_name()).map(|f| f.camera))
}

/// The large picture is the other one.
pub(super) fn other_side(app: &mut App) {
    let from = &mut app.sky_screen.from;
    *from = if *from == From::Level { From::Outside } else { From::Level };
}

/// A picture of the sky on the screen, and what it was drawn from.
#[derive(Clone, Copy, Debug)]
struct View {
    cam: Camera,
    /// The ball the paint is on, from outside; `None` from the level.
    ball: Option<f32>,
    /// Where in the level it was drawn from, when the level is in it: only
    /// such a picture has the clouds with depth.
    stands: Option<[f32; 3]>,
    origin: [f32; 2],
    room: [f32; 2],
    /// Studio's rendered image before `cover` crops it to the viewport.
    image: Option<[u32; 2]>,
}

impl View {
    fn pixels(&self) -> [usize; 2] {
        self.image.map_or_else(|| self.room.map(|v| v.round().max(1.0) as usize), |size| size.map(|n| n as usize))
    }

    fn image_uv(&self) -> ([f32; 2], [f32; 2]) {
        self.image.map_or(([0.0; 2], [1.0; 2]), |size| cover_uv(size, self.room, [0.5; 2]))
    }

    fn at(&self, mouse: [f32; 2]) -> [f32; 2] {
        [mouse[0] - self.origin[0], mouse[1] - self.origin[1]]
    }

    /// Which way a place of the picture looks.
    fn to(&self, at: [f32; 2]) -> [f32; 3] {
        let pixels = self.pixels();
        let (from, to) = self.image_uv();
        let at = std::array::from_fn(|i| (from[i] + (to[i] - from[i]) * at[i] / self.room[i].max(1.0)) * pixels[i] as f32);
        self.cam.way(at, pixels)
    }

    /// The way its middle looks.
    fn looks(&self) -> [f32; 3] {
        way(self.cam.azimuth, self.cam.up)
    }

    /// Which way from the level's eye the paint there is.
    fn paint(&self, to: [f32; 3]) -> Option<[f32; 3]> {
        self.ball.map_or(Some(to), |radius| onto(self.cam.eye, to, radius))
    }

    /// Where a point is, 0 to 1.
    fn place(&self, point: [f32; 3]) -> Option<[f32; 2]> {
        let pixels = self.pixels();
        let (at, _) = self.cam.place(point, pixels)?;
        let (from, to) = self.image_uv();
        Some(std::array::from_fn(|i| (at[i] / pixels[i] as f32 - from[i]) / (to[i] - from[i])))
    }

    /// The sky camera's perspective and near plane, followed by the same
    /// centred crop as the picture. Keep W so the outline can clip triangles.
    fn clip(&self) -> impl Fn([f32; 3]) -> [f32; 4] {
        let eye = self.cam.eye;
        let ahead = self.looks();
        let (s, c) = self.cam.azimuth.to_radians().sin_cos();
        let right = [s, -c, 0.0];
        let above = cross(right, ahead);
        let half = (self.cam.across.clamp(1.0, 170.0) / 2.0).to_radians().tan();
        let [w, h] = self.pixels().map(|n| n as f32);
        let (from, to) = self.image_uv();
        let sx = 1.0 / (half * (to[0] - from[0]));
        let sy = w / (h * half * (to[1] - from[1]));
        move |point| {
            let p: [f32; 3] = std::array::from_fn(|i| point[i] - eye[i]);
            let dot = |axis: [f32; 3]| (0..3).map(|i| p[i] * axis[i]).sum::<f32>();
            let depth = dot(ahead);
            [sx * dot(right), sy * dot(above), depth - 0.5, depth]
        }
    }

    /// Where the paint towards `to` is.
    fn painted(&self, to: [f32; 3]) -> Option<[f32; 2]> {
        let far = self.ball.unwrap_or(1_000.0);
        self.place(to.map(|v| v * far))
    }

    /// A ring on the paint so many degrees round `mid`.
    fn ring(&self, mid: [f32; 3], degrees: f32) -> Vec<Option<[f32; 2]>> {
        const PARTS: usize = 48;
        let (s, c) = degrees.to_radians().sin_cos();
        let side = if mid[2].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let a = unit(cross(mid, side));
        let b = cross(mid, a);
        let on = |n: usize| {
            let (sin, cos) = (n as f32 / PARTS as f32 * std::f32::consts::TAU).sin_cos();
            self.painted(std::array::from_fn(|i| mid[i] * c + (a[i] * cos + b[i] * sin) * s))
        };
        (0..=PARTS).map(on).collect()
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let long = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    v.map(|v| v / long)
}

/// The smallest shape with no dent round `points`, from its left end round.
fn round(mut points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.retain(|p| p.iter().all(|v| v.is_finite()));
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let half = |points: &mut dyn Iterator<Item = &[f32; 2]>| {
        let mut side: Vec<[f32; 2]> = Vec::new();
        for p in points {
            while let [.., a, b] = side[..]
                && (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) <= 0.0
            {
                side.pop();
            }
            side.push(*p);
        }
        side.pop();
        side
    };
    let mut all = half(&mut points.iter());
    all.extend(half(&mut points.iter().rev()));
    all
}

/// Something in the sky as it is seen in a picture, 0 to 1.
struct Body {
    mid: [f32; 2],
    /// Its edge, closed.
    edge: Vec<Option<[f32; 2]>>,
    /// Its left, top, right and bottom.
    frame: [f32; 4],
    /// How far its glow goes.
    glow: Vec<Option<[f32; 2]>>,
    /// Which way it is, and how many degrees across a round one is.
    way: [f32; 3],
    across: Option<f32>,
}

impl Body {
    fn squares(&self) -> [[f32; 2]; 4] {
        let [l, t, r, b] = self.frame;
        let [x, y] = [(l + r) * 0.5, (t + b) * 0.5];
        // On a round one's edge, and at the corners of a shape.
        if self.across.is_some() { [[l, y], [x, t], [r, y], [x, b]] } else { [[l, t], [r, t], [r, b], [l, b]] }
    }
}

fn body(app: &mut App, view: &View, id: &str) -> Option<Body> {
    let hour = app.sky_hour();
    let sky = app.level_sky()?;
    let to = sky.way_to(id, hour)?;
    let number = |field: &str| crate::app::sky_screen::number(sky, id, field, hour).map(|n| n.0);
    let (edge, glow, across) = match &sky.layer(id)?.kind {
        Kind::Moon(orb) | Kind::Planet(orb) => {
            let across = sky_edit::day::at(&orb.size, hour);
            let glows = number("glow").unwrap_or(0.0) > 0.0;
            let reach = number("glow_reach").filter(|_| glows).map(|r| (across * 0.5 + r).min(120.0));
            (view.ring(to, across * 0.5), reach.map_or_else(Vec::new, |r| view.ring(to, r)), Some(across))
        }
        Kind::Piece(_) => {
            let shown = app.sky_seen().ok()?;
            let piece = shown.scene.pieces.iter().find(|p| p.id == id)?;
            let shape = if view.ball.is_some() { opened(&piece.shape, view.cam.eye) } else { Cow::Borrowed(&piece.shape) };
            let mut edge: Vec<_> = round(shape.points.iter().filter_map(|p| view.place(p.at)).collect()).into_iter().map(Some).collect();
            edge.extend(edge.first().copied());
            (edge, Vec::new(), None)
        }
        _ => return None,
    };
    let mut frame = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for [x, y] in edge.iter().flatten() {
        frame = [frame[0].min(*x), frame[1].min(*y), frame[2].max(*x), frame[3].max(*y)];
    }
    if frame[0] > frame[2] {
        return None;
    }
    let mid = view.painted(to).filter(|_| across.is_some()).unwrap_or([(frame[0] + frame[2]) * 0.5, (frame[1] + frame[3]) * 0.5]);
    Some(Body { mid, edge, frame, glow, way: to, across })
}

/// The marks round the clouds with depth, 0 to 1 over a picture
/// (`app::clouds_hands`).
#[derive(Clone, Debug, Default)]
struct Clouds {
    mid: Option<[f32; 2]>,
    edge: Vec<Option<[f32; 2]>>,
    reach: Vec<Option<[f32; 2]>>,
    size: [Option<[f32; 2]>; 4],
    cover: Option<[f32; 2]>,
    top: Option<[f32; 2]>,
    wind: Option<[f32; 2]>,
    /// The painted sky says where they are, so they cannot be moved, sized or
    /// spread.
    stay: bool,
}

/// The marks of the clouds, in a picture that has them.
fn clouds(app: &mut App, view: &View) -> Option<Clouds> {
    let marks = app.cloud_marks(view.stands?, view.looks())?;
    let closed = |ways: &[[f32; 3]]| -> Vec<_> { ways.iter().chain(ways.first()).map(|w| view.painted(*w)).collect() };
    Some(Clouds {
        mid: view.painted(marks.mid),
        edge: closed(&marks.edge),
        reach: closed(&marks.reach),
        size: marks.size.map(|w| view.painted(w)),
        cover: view.painted(marks.cover),
        top: view.painted(marks.top),
        wind: view.painted(marks.wind),
        stay: app.clouds_stay().is_some(),
    })
}

/// Whether the clouds with depth are all that is picked.
fn on_clouds(app: &App) -> bool {
    matches!(app.sky_picked().all(), [Item::Volume])
}

impl Clouds {
    /// What a press at `at`, in points, takes hold of.
    fn grip(&self, room: [f32; 2], at: [f32; 2], hand: Hand) -> Option<CloudGrip> {
        let marks = Over::new([0.0; 2], room);
        let on = |p: Option<[f32; 2]>| p.is_some_and(|p| marks.on_handle(p, at));
        if on(self.top) {
            return Some(CloudGrip::Depth);
        }
        if on(self.wind) {
            return Some(CloudGrip::Wind);
        }
        if !self.stay && on(self.cover) {
            return Some(CloudGrip::Cover);
        }
        if !self.stay && self.size.into_iter().any(on) {
            return Some(CloudGrip::Size);
        }
        match hand {
            Hand::Move => Some(CloudGrip::Body),
            Hand::Size if !self.stay => Some(CloudGrip::Size),
            _ => within(&self.edge, [0, 1].map(|i| at[i] / room[i].max(1.0))).then_some(CloudGrip::Body),
        }
    }

    fn draw(&self, marks: &Over, local: &Over, mouse: [f32; 2]) {
        let hot = |p: [f32; 2]| local.on_handle(p, mouse);
        marks.trace(&self.edge, t::MARK, false);
        if !self.stay {
            marks.trace(&self.reach, t::GOLD, true);
            for square in self.size.into_iter().chain([self.cover]).flatten() {
                marks.square(square, hot(square));
            }
        }
        for end in [self.top, self.wind] {
            if let Some((mid, end)) = self.mid.zip(end) {
                marks.handle(mid, end, hot(end));
            }
        }
    }
}

/// Whether `p` is inside the closed line `edge`. One with a place out of
/// sight has no inside.
fn within(edge: &[Option<[f32; 2]>], p: [f32; 2]) -> bool {
    let Some(edge) = edge.iter().copied().collect::<Option<Vec<_>>>() else { return false };
    let crossed = |w: &&[[f32; 2]]| {
        let (a, b) = (w[0], w[1]);
        (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
    };
    edge.windows(2).filter(crossed).count() % 2 == 1
}

/// How far `p` is from a line through `points`, all in points of the screen.
fn off(points: &[Option<[f32; 2]>], room: [f32; 2], p: [f32; 2]) -> f32 {
    let far = |a: [f32; 2], b: [f32; 2]| {
        let (a, b) = ([a[0] * room[0], a[1] * room[1]], [b[0] * room[0], b[1] * room[1]]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0] * d[0] + d[1] * d[1];
        let along = if long > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
        (p[0] - a[0] - d[0] * along).hypot(p[1] - a[1] - d[1] * along)
    };
    points.windows(2).filter_map(|w| Some(far(w[0]?, w[1]?))).fold(f32::MAX, f32::min)
}

/// What a press has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// Nothing: the picture.
    Look,
    /// Something in the sky, one way only with an arm of it.
    Take(Option<usize>),
    Turn,
    Size,
    /// A piece's corner with Option: its shape goes.
    Stretch,
    Glow,
    /// A part of the clouds with depth.
    Clouds(CloudGrip),
}

#[derive(Clone, Debug)]
struct Drag {
    grip: Grip,
    /// What is under the press, to pick before it goes.
    on: Option<Item>,
    /// Where it began in the picture, in points, and which way that is.
    from: [f32; 2],
    way: Option<[f32; 3]>,
    /// The middle of what is held there, and which way it is.
    mid: [f32; 2],
    mid_way: [f32; 3],
    across: f32,
    /// Its edge as the drag began.
    ghost: Vec<Option<[f32; 2]>>,
    look: [f32; 2],
    orbit: [f32; 2],
    moves: bool,
    refused: bool,
}

#[derive(Default)]
struct PieceOutlines {
    selected: Outline,
    hovered: Outline,
    depth: OutlineDepth,
    depth_key: Option<(u64, [u32; 2])>,
    opacity: Vec<(std::sync::Weak<skybox::Picture>, bool)>,
    /// Keep the previous scene alive so its cache identity cannot be reused.
    _shown: Option<Arc<Shown>>,
}

impl PieceOutlines {
    fn draw(&mut self, ui: &Ui, view: &View, shown: Arc<Shown>, picked: &[&str], over: Option<&str>) {
        let [x, y] = view.origin;
        let [w, h] = view.room;
        let rect = [x, y, w, h];
        let size = view.room.map(|n| n.round().max(1.0) as u32);
        let mut key = DefaultHasher::new();
        Arc::as_ptr(&shown).hash(&mut key);
        view.cam.eye.map(f32::to_bits).hash(&mut key);
        [view.cam.azimuth, view.cam.up, view.cam.across, w, h].map(f32::to_bits).hash(&mut key);
        view.image.hash(&mut key);
        view.ball.is_some().hash(&mut key);

        let clip = view.clip();
        let depth_key = (key.finish(), size);
        if (!picked.is_empty() || over.is_some()) && self.depth_key != Some(depth_key) {
            self.depth.reset(size);
            self.opacity.retain(|(picture, _)| picture.strong_count() > 0);
            for (piece, paint) in shown.scene.pieces.iter().zip(&shown.paints) {
                if paint.adds || paint.cover < 1.0 {
                    continue;
                }
                let opaque = paint.pictures.iter().all(|coat| {
                    let picture = Arc::downgrade(&coat.picture);
                    if let Some((_, opaque)) = self.opacity.iter().find(|(cached, _)| cached.ptr_eq(&picture)) {
                        return *opaque;
                    }
                    let opaque = coat.picture.rgba.chunks_exact(4).all(|p| p[3] == 255);
                    self.opacity.push((picture, opaque));
                    opaque
                });
                if opaque {
                    let shape = if view.ball.is_some() { opened(&piece.shape, view.cam.eye) } else { Cow::Borrowed(&piece.shape) };
                    for &tri in &shape.triangles {
                        self.depth.push_clip(tri.map(|i| clip(shape.points[i as usize].at)));
                    }
                }
            }
            self.depth_key = Some(depth_key);
        }

        let depth = &self.depth;
        for (outline, ids, style) in [
            (&mut self.hovered, over.as_slice(), Style::Hovered),
            (&mut self.selected, picked, Style::Selected),
        ] {
            let mut key = key.clone();
            ids.hash(&mut key);
            outline.update(key.finish(), size, |outline| {
                if ids.is_empty() { return }
                outline.enable_depth();
                for piece in shown.scene.pieces.iter().filter(|piece| ids.contains(&piece.id.as_str())) {
                    let shape = if view.ball.is_some() { opened(&piece.shape, view.cam.eye) } else { Cow::Borrowed(&piece.shape) };
                    outline.mesh(shape.points.iter().map(|p| clip(p.at)), shape.triangles.as_flattened());
                }
                outline.apply_occlusion(depth);
            });
            outline.draw(ui, rect, style);
        }
        self._shown = Some(shown);
    }
}

/// What a drag from `drag.from` to `at` asks for.
fn pull(drag: &Drag, view: &View, at: [f32; 2], level: bool) -> Option<Pull> {
    let away = |p: [f32; 2]| [p[0] - drag.mid[0], p[1] - drag.mid[1]];
    let (was, is) = (away(drag.from), away(at));
    match drag.grip {
        Grip::Look | Grip::Clouds(_) => None,
        Grip::Take(arm) => {
            let [round, up] = sky_edit::turn::between(drag.way?, view.paint(view.to(at))?);
            Some(Pull::Move(match arm {
                Some(0) => [round, 0.0],
                Some(_) => [0.0, up],
                None => [round, if level { 0.0 } else { up }],
            }))
        }
        Grip::Turn => {
            // Clockwise as it is seen: y goes down the picture.
            let by = (is[1].atan2(is[0]) - was[1].atan2(was[0])).to_degrees();
            Some(Pull::Turn((by + 180.0).rem_euclid(360.0) - 180.0))
        }
        Grip::Size => Some(Pull::Size((is[0].hypot(is[1]) / was[0].hypot(was[1]).max(1.0)).max(0.01))),
        Grip::Stretch => Some(Pull::Stretch(std::array::from_fn(|i| (is[i].abs() / was[i].abs().max(1.0)).max(0.01)))),
        Grip::Glow => Some(Pull::Glow((apart(drag.mid_way, view.paint(view.to(at))?) - drag.across * 0.5).max(0.5))),
    }
}

#[derive(Default)]
pub(super) struct Picture {
    drag: Option<Drag>,
    outlines: PieceOutlines,
    /// When the wheel was last turned.
    pub wheeled: f64,
    /// The ray used to find what was last under the pointer.
    seen: Option<[[f32; 3]; 2]>,
    /// What was not drawn, once somebody read it.
    read: Vec<String>,
    /// The picture of a sky that is only looked at.
    worn: Option<(String, Camera, std::sync::Arc<crate::app::map_pack::Picture>)>,
}

impl Picture {
    pub(super) fn drags(&self) -> bool {
        self.drag.is_some()
    }

    /// What the drag in hand does, for the status bar.
    pub(super) fn hint(&self, app: &App) -> Option<String> {
        let drag = self.drag.as_ref().filter(|d| d.moves && d.grip != Grip::Look);
        if on_clouds(app) {
            return Some(clouds_hint(drag.map(|d| d.grip), app.sky_screen.from).to_owned());
        }
        let drag = drag?;
        let id = app.sky_picked().lead()?.layer()?;
        let name = pools::words(id).to_lowercase();
        let piece = matches!(app.level_sky()?.layer(id)?.kind, Kind::Piece(_));
        Some(match drag.grip {
            Grip::Take(_) if piece => format!("Dragging the {name} at its own distance. The wheel takes it nearer or further. Shift holds it level."),
            Grip::Take(_) => format!("Dragging the {name}. Shift keeps its height, Option leaves a copy, Escape puts it back."),
            Grip::Turn => format!("Turning the {name}. Escape puts it back."),
            Grip::Glow => format!("How far the glow of the {name} goes. Escape puts it back."),
            _ => format!("Sizing the {name}. Option lets a piece's shape go, Escape puts it back."),
        })
    }

    /// Draws it in the room of `cx`. `wears`: a sky of the game's that is
    /// looked at, in place of the level's.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, wears: Option<&Looked>, library: &mut Library) {
        let identity = cx.app.page_key(cx.page);
        if let Some(record) = cx.studio.tags.open_preview::<Restart>(cx.app, RESTART, &identity) {
            if record.look.iter().chain(&record.orbit).chain([&record.across, &record.far]).all(|n| n.is_finite()) {
                let sky = &mut cx.app.sky_screen;
                sky.from = if record.outside { From::Outside } else { From::Level };
                sky.look_to(record.look, record.across);
                sky.orbit_to(record.orbit, record.far);
            } else {
                cx.app.info(format!("Restart: {identity} dropped an invalid sky camera."));
            }
        }
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let room = area.size();
        let (origin, end) = area.corners();
        let has = cx.app.level_sky().is_some();
        let large = cx.app.sky_screen.from;
        let fits = has && wears.is_none() && room[0] > 2.2 * INSET[0] && room[1] > 1.6 * INSET[1];
        let inset = area.pad(Pad::all(space::WORD)).stick(Stick::BottomLeft, INSET);
        let (corner, _) = inset.corners();
        // The corner takes its press before the picture under it does.
        let small = if fits { Some(self.corner(cx, inset, large)) } else { None };
        let Some((view, hovered)) = area.draw(ui, |_| match (wears, large) {
            (Some(looked), _) => self.wear(cx, looked, origin, room),
            (None, From::Outside) if has => self.outside(cx, origin, room),
            _ => self.level(cx, origin, room),
        }) else { return };
        if let (Some(view), None) = (&view, wears) {
            self.hands(cx, view, hovered);
            ui.with_clip_rect(origin, end, true, || self.marks(cx, view));
            self.landing(cx, view, library);
            if has || on_clouds(cx.app) {
                self.menu(cx);
            }
        }
        if let Some((picture, name, does)) = small {
            let words = "It is on its way";
            Inset { id: "skybox-inset", name, does, picture, words, key: Bound::Panel("From the level, or from outside") }.paint(ui, corner, inset.size());
        }
        if let (true, Some(view)) = (has, &view) {
            self.said(cx, view, wears);
        }
        area.pad(Pad::all(space::WORD)).draw(ui, |overlay| {
            if has {
                self.trouble(cx);
            } else {
                self.made_with(cx, overlay.width());
            }
        });
        let sky = &cx.app.sky_screen;
        cx.studio.tags.keep_preview(RESTART, &Restart {
            look: sky.look,
            across: sky.across,
            orbit: sky.orbit,
            far: sky.far,
            outside: sky.from == From::Outside,
        });
    }

    /// The other picture in the corner.
    fn corner(&mut self, cx: &mut Cx<'_, '_>, area: Area, large: From) -> (Option<dear_imgui_rs::TextureId>, &'static str, &'static str) {
        let ui = cx.ui;
        let pixels = Inset::picture_of(area.size()).map(|v| (v * 2.0) as usize);
        let (key, made, name, does) = if large == From::Level {
            let made = cx.app.sky_outside(pixels, self.busy(ui)).map(|o| std::sync::Arc::clone(&o.picture));
            ("sky-outside-small#", made, "From outside", "The whole sky with the level at its middle. A drag turns it, and the wheel goes nearer")
        } else {
            let screen = &cx.app.sky_screen;
            let camera = Camera { eye: [0.0; 3], azimuth: screen.look[0], up: screen.look[1], across: screen.across };
            ("sky-level-small#", cx.app.sky_by_itself(&camera, pixels), "From the level, the sky alone", "What who stands in the level sees behind it. A drag looks round")
        };
        let picture = made.ok().and_then(|made| cx.studio.map_list.picture(cx.gpu, key, &made));
        let inset = Inset { id: "skybox-inset", name, does, picture, words: "It is on its way", key: Bound::Panel("From the level, or from outside") };
        let (at, _) = area.corners();
        let hit = inset.show(ui, at, area.size());
        if hit.swapped {
            other_side(cx.app);
        }
        if hit.stage.moved() {
            let by = hit.stage.turn.map(f32::to_degrees);
            if large == From::Level {
                turned_round(cx.app, [-by[0], by[1]], hit.stage.nearer);
            } else {
                looked(cx.app, by, hit.stage.nearer);
            }
        }
        (picture, name, does)
    }

    /// Whether the next picture is wanted at once.
    fn busy(&self, ui: &Ui) -> bool {
        ui.is_mouse_down(MouseButton::Left)
    }

    /// The level with its sky, as the game draws it; the sky alone while
    /// there is no picture of the level.
    fn level(&mut self, cx: &mut Cx<'_, '_>, origin: [f32; 2], room: [f32; 2]) -> (Option<View>, bool) {
        self.aim(cx, room[0] / room[1].max(1.0));
        cx.studio.viewport.bare = true;
        cx.studio.viewport.bare_by = None;
        let alone = !world(cx, room);
        cx.studio.viewport.bare = false;
        if let Some(by) = cx.studio.viewport.bare_by.take() {
            let aspect = by.size[0] / by.size[1].max(1.0);
            let across = 2.0 * ((by.camera.fov_y * 0.5).tan() * aspect).atan().to_degrees();
            let [azimuth, up] = angles(by.camera.forward());
            let cam = Camera { eye: [0.0; 3], azimuth, up, across };
            return (Some(View { cam, ball: None, stands: Some(by.camera.eye()), origin: by.origin, room: by.size, image: None }), by.hovered);
        }
        if !alone {
            return (None, false);
        }
        let screen = &cx.app.sky_screen;
        let cam = Camera { eye: [0.0; 3], azimuth: screen.look[0], up: screen.look[1], across: screen.across };
        let made = cx.app.sky_by_itself(&cam, fine(room, 1.0));
        let image = made.as_ref().ok().map(|picture| [picture.width, picture.height]);
        let hovered = self.drawn(cx, "sky-level-large#", made, origin, room);
        (image.map(|size| View { cam, ball: None, stands: None, origin, room, image: Some(size) }), hovered)
    }

    /// The whole sky from outside.
    fn outside(&mut self, cx: &mut Cx<'_, '_>, origin: [f32; 2], room: [f32; 2]) -> (Option<View>, bool) {
        let quick = self.busy(cx.ui);
        let made = cx.app.sky_outside(fine(room, if quick { 0.5 } else { 1.0 }), quick);
        let (view, picture) = match made {
            Ok(out) => {
                let image = Some([out.picture.width, out.picture.height]);
                (Some(View { cam: out.camera, ball: Some(out.radius), stands: None, origin, room, image }), Ok(Arc::clone(&out.picture)))
            }
            Err(why) => (None, Err(why)),
        };
        let hovered = self.drawn(cx, "sky-outside-large#", picture, origin, room);
        (view, hovered)
    }

    /// The level's eye under a sky of the game's.
    fn wear(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, origin: [f32; 2], room: [f32; 2]) -> (Option<View>, bool) {
        let screen = &cx.app.sky_screen;
        let cam = Camera { eye: [0.0; 3], azimuth: screen.look[0], up: screen.look[1], across: screen.across };
        if self.worn.as_ref().is_none_or(|(map, from, _)| *map != looked.map || *from != cam) {
            let made = from_the_eye(&looked.paint, &looked.shown, &cam, fine(room, 1.0));
            self.worn = Some((looked.map.clone(), cam, std::sync::Arc::new(made)));
        }
        let made = self.worn.as_ref().map(|w| std::sync::Arc::clone(&w.2)).ok_or_else(String::new);
        let image = made.as_ref().ok().map(|picture| [picture.width, picture.height]);
        let hovered = self.drawn(cx, "sky-worn#", made, origin, room);
        (image.map(|size| View { cam, ball: None, stands: None, origin, room, image: Some(size) }), hovered)
    }

    /// A picture Studio drew itself, over the room. Whether the pointer is on
    /// it.
    fn drawn(&self, cx: &mut Cx<'_, '_>, key: &str, made: Result<std::sync::Arc<crate::app::map_pack::Picture>, String>, origin: [f32; 2], room: [f32; 2]) -> bool {
        let ui = cx.ui;
        let end = [origin[0] + room[0], origin[1] + room[1]];
        let made = match made {
            Ok(made) => made,
            Err(why) => {
                feedback::empty(ui, "skybox-none", Icon::Sky, "The sky cannot be drawn", &why, None, room);
                return false;
            }
        };
        let picture = cx.studio.map_list.picture(cx.gpu, key, &made);
        if let Some(picture) = picture {
            cover(ui, (picture, [made.width, made.height]), origin, end, [0.5; 2]);
        }
        let tip = Tip::new("The sky", "Click something in it to pick it, and drag it to move it. A drag on nothing looks round");
        touch::touch(ui, "##skybox-picture", room, &tip).hovered
    }

    /// Puts the level's camera where the sky is looked at from, keeping the
    /// view it had.
    fn aim(&self, cx: &mut Cx<'_, '_>, aspect: f32) {
        let stand = cx.app.sky_screen.stand.clone();
        let spot = stand.and_then(|name| cx.app.sky_spots().iter().find(|s| s.0 == name).map(|s| s.1));
        let app = &mut *cx.app;
        let at = spot.map_or_else(
            || {
                let bounds = app.session.play_bounds();
                std::array::from_fn(|i| if i == 2 { bounds.max[2] } else { (bounds.min[i] + bounds.max[i]) * 0.5 })
            },
            |[x, y, z]| [x, y, z + EYES],
        );
        let [round, up] = app.sky_screen.look;
        let Some(mut camera) = camera_at(at, [round.to_radians(), up.to_radians(), 0.0]) else { return };
        camera.fov_y = 2.0 * ((app.sky_screen.across * 0.5).to_radians().tan() / aspect).atan();
        FREE.with_borrow_mut(|free| {
            let map = app.session.map_name();
            if free.as_ref().is_none_or(|f| f.map.as_deref() != map) {
                *free = Some(Free { map: map.map(str::to_owned), camera: *app.session.camera() });
            }
        });
        if *app.session.camera() != camera {
            *app.session.camera_mut() = camera;
            // At once: a change from elsewhere is glided to otherwise.
            cx.studio.viewport.camera.reset();
        }
    }

    /// The pointer and the wheel over the picture.
    fn hands(&mut self, cx: &mut Cx<'_, '_>, view: &View, hovered: bool) {
        let ui = cx.ui;
        let io = ui.io();
        let at = view.at(io.mouse_pos());
        let to = view.to(at);
        let paint = view.paint(to);
        let wheel = io.mouse_wheel();
        if let Some(mut drag) = self.drag.take() {
            crate::perf::keep_drawing("sky drag");
            if ui.is_key_pressed(Key::Escape) {
                cx.app.clouds_let_go(true);
                let done = cx.app.sky_let_go(true);
                told(cx.app, done);
                return;
            }
            let far = (at[0] - drag.from[0]).hypot(at[1] - drag.from[1]);
            if !drag.moves && far > SLOP {
                drag.moves = true;
                drag.refused = match drag.grip {
                    Grip::Look => false,
                    Grip::Clouds(grip) => !begin_clouds(cx.app, view, &drag, grip),
                    _ => !begin(cx.app, drag.on.as_ref()),
                };
            }
            if drag.moves && !drag.refused {
                if drag.grip == Grip::Look {
                    let by = [at[0] - drag.from[0], at[1] - drag.from[1]];
                    follow(cx.app, view, &drag, by);
                } else if let Grip::Clouds(_) = drag.grip {
                    let mut done = cx.app.clouds_pull(to, io.key_shift());
                    if wheel != 0.0 {
                        done = done.and(cx.app.clouds_wheel(WHEEL.powf(-wheel)));
                    }
                    drag.refused = done.is_err();
                    told(cx.app, done);
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
                } else {
                    if wheel != 0.0 {
                        cx.app.sky_hold_away(WHEEL.powf(-wheel));
                    }
                    if let Some(pull) = pull(&drag, view, at, io.key_shift()) {
                        let copy = matches!(drag.grip, Grip::Take(_)) && drag::copies(ui);
                        let done = cx.app.sky_pull(pull, copy);
                        drag.refused = done.is_err();
                        told(cx.app, done);
                    }
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
                }
            }
            if ui.is_mouse_down(MouseButton::Left) {
                self.drag = Some(drag);
            } else if drag.moves {
                cx.app.clouds_let_go(false);
                let done = cx.app.sky_let_go(false);
                told(cx.app, done);
            } else if cx.app.level_sky().is_some() {
                click(cx.app, &drag, view, press(ui));
                if cx.app.sky_picked().lead().is_none()
                    && cx.app.pairing.environment.picked == Some(crate::app::environment::SkyPick::Sun)
                {
                    cx.show_pane(super::PICKED);
                    cx.show_pane(super::DAY);
                }
            }
            return;
        }
        if !hovered || drag::carrying() {
            self.seen = None;
            cx.app.sky_screen.over = None;
            return;
        }
        let ray = [view.cam.eye, to];
        if self.seen != Some(ray) {
            self.seen = Some(ray);
            cx.app.sky_screen.over = cx.app.sky_edge_under(view.cam.eye, to, paint);
        }
        if wheel != 0.0 {
            let times = WHEEL.powf(wheel);
            if io.key_super() || io.key_ctrl() {
                let done = cx.app.sky_wheel(1.0 / times);
                told(cx.app, done);
            } else if view.ball.is_some() {
                turned_round(cx.app, [0.0; 2], times);
            } else {
                looked(cx.app, [0.0; 2], times);
            }
        }
        let over = cx.app.sky_screen.over.clone();
        let grip = self.grip(cx.app, view, at, over.as_ref(), io.key_alt());
        if ui.is_mouse_clicked(MouseButton::Right) {
            if let Grip::Clouds(_) = grip {
                menu::open_here(ui, MENU);
            } else if let Some(over) = &over {
                if !cx.app.sky_picked().has(over) {
                    cx.app.sky_pick(vec![over.clone()]);
                }
                menu::open_here(ui, MENU);
            }
            return;
        }
        if grip != Grip::Look {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
        }
        if ui.is_mouse_double_clicked(MouseButton::Left) && over.is_some() && !matches!(grip, Grip::Clouds(_)) {
            let done = cx.app.sky_look_at_picked();
            told(cx.app, done);
            return;
        }
        if ui.is_mouse_clicked(MouseButton::Left) {
            // What is under the press is what goes, and its middle is what a
            // turn and a size are about.
            let on = if matches!(grip, Grip::Take(None)) { over } else { None };
            let of = on.clone().or_else(|| cx.app.sky_picked().lead().cloned());
            let body = of.as_ref().and_then(Item::layer).and_then(|id| body(cx.app, view, id));
            let screen = &cx.app.sky_screen;
            self.drag = Some(Drag {
                grip,
                on,
                from: at,
                way: paint,
                mid: body.as_ref().map_or(at, |b| [b.mid[0] * view.room[0], b.mid[1] * view.room[1]]),
                mid_way: body.as_ref().map_or(to, |b| b.way),
                across: body.as_ref().and_then(|b| b.across).unwrap_or(0.0),
                ghost: body.map_or_else(Vec::new, |b| b.edge),
                look: screen.look,
                orbit: screen.orbit,
                moves: false,
                refused: false,
            });
        }
    }

    /// What a press at `at` would take hold of.
    fn grip(&self, app: &mut App, view: &View, at: [f32; 2], over: Option<&Item>, alt: bool) -> Grip {
        let hand = app.sky_screen.hand;
        if on_clouds(app)
            && let Some(grip) = clouds(app, view).and_then(|c| c.grip(view.room, at, hand))
        {
            return Grip::Clouds(grip);
        }
        let lead = app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
        let picked = lead.and_then(|id| body(app, view, &id));
        if let Some(picked) = &picked {
            let marks = Over::new([0.0; 2], view.room);
            if picked.squares().iter().any(|s| marks.on_handle(*s, at)) {
                return if alt && picked.across.is_none() { Grip::Stretch } else { Grip::Size };
            }
            if off(&picked.glow, view.room, at) <= NEAR {
                return Grip::Glow;
            }
            if hand == Hand::Move
                && let Some(arm) = marks.arm_at(&arms(picked.mid, view.room), at)
            {
                return Grip::Take(Some(arm));
            }
        }
        let on = over.is_some_and(|over| over.layer().is_some());
        match hand {
            Hand::Turn if picked.is_some() => Grip::Turn,
            Hand::Size if picked.is_some() => Grip::Size,
            _ if on => Grip::Take(None),
            // With a tool in hand what is all round goes with a drag too.
            Hand::Move if !app.sky_picked().layers().is_empty() => Grip::Take(None),
            _ => Grip::Look,
        }
    }

    /// The lines, squares and arms over the picture.
    fn marks(&mut self, cx: &mut Cx<'_, '_>, view: &View) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let marks = Over::new(view.origin, view.room);
        let over = app.sky_over().and_then(Item::layer).map(str::to_owned);
        let picked = app.sky_picked().layers();
        let hovered = over.as_deref().filter(|id| !picked.iter().any(|picked| picked.as_str() == *id));
        let piece = |id: &str| app.level_sky().and_then(|sky| sky.layer(id)).is_some_and(|layer| matches!(&layer.kind, Kind::Piece(_)));
        let piece_picked = picked.iter().map(String::as_str).filter(|id| piece(id)).collect::<Vec<_>>();
        let piece_over = hovered.filter(|id| piece(id));
        if (!piece_picked.is_empty() || piece_over.is_some()) && let Ok(shown) = app.sky_seen() {
            self.outlines.draw(ui, view, shown, &piece_picked, piece_over);
        }
        if let Some(radius) = view.ball {
            level_marks(app, &marks, view, radius);
        }
        let local = Over::new([0.0; 2], view.room);
        let mouse = view.at(ui.io().mouse_pos());
        if on_clouds(app) {
            if let Some(clouds) = clouds(app, view) {
                clouds.draw(&marks, &local, mouse);
            }
        } else if app.sky_over() == Some(&Item::Volume)
            && let Some(clouds) = clouds(app, view)
        {
            marks.trace(&clouds.edge, t::MARK_PART, false);
        }
        if let Some(over) = hovered.filter(|id| Some(*id) != piece_over)
            && let Some(body) = body(app, view, over)
        {
            marks.trace(&body.edge, t::MARK_PART, false);
        }
        if let Some(drag) = self.drag.as_ref().filter(|d| d.moves && d.grip != Grip::Look) {
            marks.trace(&drag.ghost, t::MARK_PART, true);
        }
        let lead = app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
        for id in &picked {
            let Some(body) = body(app, view, id) else { continue };
            if !piece_picked.contains(&id.as_str()) {
                marks.trace(&body.edge, t::MARK, false);
            }
            if lead.as_ref() != Some(id) {
                continue;
            }
            marks.trace(&body.glow, t::GOLD, true);
            if let Some(path) = path(app, view, id) {
                marks.trace(&path, t::LINK, true);
            }
            if let Some(radius) = view.ball.filter(|_| body.across.is_none()) {
                sides(&marks, view, &body, radius);
            }
            for square in body.squares() {
                marks.square(square, local.on_handle(square, mouse));
            }
            match app.sky_screen.hand {
                Hand::Move => {
                    let arms = arms(body.mid, view.room);
                    marks.arms(&arms, local.arm_at(&arms, mouse));
                }
                Hand::Turn => marks.rings(&[Vec::new(), Vec::new(), turn_ring(&body, view.room)], None),
                Hand::Pick | Hand::Size => {}
            }
        }
    }

    /// The menu of what was right clicked.
    fn menu(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(_menu) = menu::here(ui, MENU) else { return };
        let done = layers::picked_menu(cx);
        told(cx.app, done);
        let id = cx.app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
        let from = id.as_deref().and_then(|id| match &cx.app.level_sky()?.layer(id)?.kind {
            Kind::Piece(piece) => Some(piece.from.clone()),
            _ => None,
        });
        let (Some(id), Some(from)) = (id, from) else { return };
        menu::rule(ui);
        let own = matches!(from, Cut::Own { .. }).then_some("It is a mesh of your own, all in one");
        if MenuRow::new("skybox-split", "Split into its bits").does("Each separate bit of it is a piece").icon(Icon::Split).off(own).show(ui) {
            let done = cx.app.sky_do(Deed::Split(id));
            told(cx.app, done);
        }
        if let Cut::Game(cut) = &from {
            let words = format!("The sky of {}", cx.app.name_of_map(&cut.map));
            if MenuRow::new("skybox-its-sky", &words).does("Opens the sky it is from, to see what else is in it").icon(Icon::Open).show(ui) {
                cx.app.sky_shelf.open = Some(cut.map.clone());
            }
        }
    }

    /// A piece carried over the picture stands where it is let go.
    fn landing(&mut self, cx: &mut Cx<'_, '_>, view: &View, library: &mut Library) {
        let ui = cx.ui;
        if !drag::carrying() {
            return;
        }
        let at = view.at(ui.io().mouse_pos());
        let to = view.to(at);
        let paint = view.paint(to);
        let has = cx.app.level_sky().is_some();
        let on = cx.app.sky_edge_under(view.cam.eye, to, paint);
        let onto = on.as_ref().and_then(Item::layer).filter(|id| matches!(cx.app.level_sky().and_then(|s| s.layer(id)).map(|l| &l.kind), Some(Kind::Piece(_))));
        let onto = onto.map(str::to_owned);
        cx.app.sky_screen.over = onto.clone().map(Item::Layer);
        let end = [view.origin[0] + view.room[0], view.origin[1] + view.room[1]];
        let says = |carried: &Carried| match &carried.what {
            Cargo::Entry { of, .. } if [SHELF, LOOKED, OWN].contains(&&**of) => Some(match (&onto, has) {
                (_, false) => Err("Make the level's sky yours first".to_owned()),
                (Some(id), _) if of != OWN => Ok(format!("Take the place of the {}", pools::words(id).to_lowercase())),
                _ if paint.is_none() => Err("Let go over the sky".to_owned()),
                _ => Ok("Stand it here. Shift keeps the height it has in its own sky".to_owned()),
            }),
            _ => None,
        };
        let Some(Carried { what: Cargo::Entry { of, key }, .. }) = drag::land(ui, view.origin, end, says) else { return };
        let Some(new) = carried(cx.app, &of, &key) else { return };
        if let (Some(id), New::Game(cut)) = (&onto, &new) {
            let done = cx.app.sky_do(Deed::Swap { id: id.clone(), cut: cut.clone() });
            told(cx.app, done);
            return;
        }
        let Some([round, up]) = paint.map(angles) else { return };
        let up = if ui.io().key_shift() { own_height(cx.app, &new).unwrap_or(up) } else { up };
        library.add(cx.app, new, &Goes { to: Some([round, up]), ..Goes::default() });
    }

    /// The chips over the picture: where what is picked is, and the hour.
    fn said(&self, cx: &mut Cx<'_, '_>, view: &View, wears: Option<&Looked>) {
        let ui = cx.ui;
        let [x, y] = view.origin;
        let [w, h] = view.room;
        let app = &mut *cx.app;
        let wide = |name: &str, facts: &str| (ui.calc_text_size(name)[0] + ui.calc_text_size(facts)[0]).ceil() + 4.0 * space::WORD;
        let chip = match wears {
            Some(looked) => Some((app.name_of_map(&looked.map), "its sky, drawn without the level".to_owned())),
            None => facts(app, self.drag.as_ref()),
        };
        if let Some((name, facts)) = chip {
            let room = wide(&name, &facts).min(w - 2.0 * space::WORD);
            bar::facts(ui, [x + ((w - room) * 0.5).round(), y + space::WORD + size::TOOL], room, &name, &facts);
        }
        if wears.is_some() {
            return;
        }
        let from = match (view.ball, &app.sky_screen.stand) {
            (Some(_), _) => "from outside".to_owned(),
            (None, Some(stand)) => format!("from {}", stand.to_lowercase()),
            (None, None) => "from the middle of the level".to_owned(),
        };
        let hour = env::clock(app.sky_hour());
        let room = wide(&hour, &from).min(w * 0.6);
        bar::facts(ui, [x + w - room - space::WORD, y + h - space::WORD], room, &hour, &from);
    }

    /// The sky is the one the level was made with, which is only looked at.
    fn made_with(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        if cx.app.sky_waits() {
            feedback::message(ui, Level::Info, "Reading the sky from your disc", width);
            return;
        }
        // The page's picture has none of the level's own models, its sky among
        // them, until that is in pieces.
        let words = if cfg!(feature = "native") {
            "This is the sky the level was made with"
        } else {
            "The sky the level was made with is not drawn in the browser until you change it"
        };
        let does = "Takes the sky the level was made with apart: each part of it is a piece to move, hide, tint or take out. The game's own stays on your disc";
        if let Some(ToastHit::Act) = feedback::toast(ui, "skybox-mine", Level::Info, words, "Change this sky", does) {
            act(cx.app, &SkyAction::Take { map: None, path: None });
        }
    }

    /// What of the sky is not in the picture, and why.
    fn trouble(&mut self, cx: &mut Cx<'_, '_>) {
        let app = &mut *cx.app;
        if app.level_sky().is_none() {
            return;
        }
        let mut all: Vec<String> = app.level_sky_missing().to_vec();
        all.extend(app.level_sky_notes().iter().cloned());
        match app.sky_seen() {
            Ok(shown) => {
                all.extend(shown.scene.missing.iter().map(|(id, why)| format!("{} is not shown: {why}", pools::words(id))));
                all.extend(shown.scene.notes.iter().map(|(id, why)| format!("{}: {why}", pools::words(id))));
            }
            Err(why) => all.push(format!("The pieces are not shown: {why}")),
        }
        all.extend(app.level_sky_problem().map(str::to_owned));
        all.dedup();
        if all.is_empty() || all == self.read {
            return;
        }
        let ui = cx.ui;
        let words = if all.len() == 1 { all[0].clone() } else { format!("{} things of this sky are not as they will be in the game", all.len()) };
        match feedback::toast(ui, "skybox-trouble", Level::Warning, &words, "Say all", &all.join("\n")) {
            Some(ToastHit::Act) => all.into_iter().for_each(|why| cx.app.info(why)),
            Some(ToastHit::Close) => self.read = all,
            None => {}
        }
    }
}

/// The level with its sky as the game draws it, at the cursor. False, with
/// nothing drawn, when there is no such picture and the sky is drawn alone.
#[cfg(feature = "native")]
fn world(cx: &mut Cx<'_, '_>, _room: [f32; 2]) -> bool {
    cx.studio.play.prepare_world(cx.app);
    let shown = cx.studio.take_world_picture(cx.app);
    if !shown.engine && !shown.level && cx.app.level_sky().is_some() {
        return false;
    }
    cx.studio.viewport.tools.no_daylight = true;
    cx.studio.draw_world_picture(cx.ui, cx.app, cx.gpu, shown, cx.actions);
    cx.studio.viewport.tools.no_daylight = false;
    cx.studio.hint = None;
    true
}

/// The same drawn by the page: the level's own surfaces in the light of the
/// hour, under the sky the build draws.
#[cfg(not(feature = "native"))]
fn world(cx: &mut Cx<'_, '_>, room: [f32; 2]) -> bool {
    let ui = cx.ui;
    if let Err(why) = crate::ui::screens::world::page_picture(cx, room) {
        if cx.app.level_sky().is_none() {
            feedback::empty(ui, "skybox-no-picture", Icon::Warning, "The level could not be drawn", why, None, room);
        }
        return cx.app.level_sky().is_none();
    }
    let camera = *cx.app.session.camera();
    let by = crate::viewport::World::of_item(ui, camera);
    let mut asked = Vec::new();
    cx.studio.viewport.draw(ui, cx.app, cx.gpu, &by, &mut asked);
    cx.actions.extend(crate::viewport::action::queued(asked));
    true
}

/// How large a picture Studio draws for `room`, in pixels.
fn fine(room: [f32; 2], share: f32) -> [usize; 2] {
    let k = (FINEST / room[0].max(1.0)).min(1.0) * share;
    room.map(|v| (v * k).round().max(16.0) as usize)
}

/// Picks what goes and takes hold of it. Whether it may.
fn begin(app: &mut App, on: Option<&Item>) -> bool {
    if let Some(on) = on.filter(|on| !app.sky_picked().has(on)) {
        app.sky_pick(vec![on.clone()]);
    }
    let held = app.sky_hold();
    let may = held.is_ok();
    told(app, held);
    may
}

/// Takes hold of the clouds with depth. Whether it may: why not is said.
fn begin_clouds(app: &mut App, view: &View, drag: &Drag, grip: CloudGrip) -> bool {
    let (Some(eye), Some(from)) = (view.stands, drag.way) else { return false };
    let held = app.clouds_hold(grip, eye, from, view.looks());
    let may = held.is_ok();
    told(app, held);
    may
}

/// What a hand on the clouds does, for the status bar.
fn clouds_hint(grip: Option<Grip>, from: From) -> &'static str {
    match (grip, from) {
        (Some(Grip::Clouds(CloudGrip::Body)), _) => "Moving the clouds. The wheel takes them nearer or further, Shift keeps them as far off, Escape puts them back.",
        (Some(Grip::Clouds(CloudGrip::Size)), _) => "How large the clouds are. Escape puts them back.",
        (Some(Grip::Clouds(CloudGrip::Cover)), _) => "How much of the sky is cloud. Escape puts it back.",
        (Some(Grip::Clouds(CloudGrip::Depth)), _) => "How deep the clouds are. Escape puts it back.",
        (Some(Grip::Clouds(CloudGrip::Wind)), _) => "Where the wind takes the clouds, and how fast. Escape puts it back.",
        (_, From::Outside) => "The clouds with depth are only drawn from the level. Tab looks at them from there.",
        _ => "Drag a cloud to move them, its squares for how large they are, the dashed ring's for how much of the sky they cover. The handles are the wind and how deep they are.",
    }
}

/// Looks round from the level, by degrees, and sees less when `nearer` is
/// over 1.
fn looked(app: &mut App, by: [f32; 2], nearer: f32) {
    let screen = &mut app.sky_screen;
    let [round, up] = screen.look;
    screen.look_to([round + by[0], up + by[1]], screen.across / nearer);
}

/// The same from outside.
fn turned_round(app: &mut App, by: [f32; 2], nearer: f32) {
    let screen = &mut app.sky_screen;
    let [round, up] = screen.orbit;
    screen.orbit_to([round + by[0], up + by[1]], screen.far / nearer);
}

/// A drag on nothing: the sky stays under the pointer.
fn follow(app: &mut App, view: &View, drag: &Drag, by: [f32; 2]) {
    if view.ball.is_some() {
        app.sky_screen.orbit = drag.orbit;
        turned_round(app, [-by[0] * TURN[0], by[1] * TURN[1]], 1.0);
    } else {
        let each = view.cam.across / view.room[0].max(1.0);
        app.sky_screen.look = drag.look;
        looked(app, [by[0] * each, by[1] * each], 1.0);
    }
}

fn press(ui: &Ui) -> Press {
    let io = ui.io();
    if io.key_shift() || io.key_super() || io.key_ctrl() { Press::More } else { Press::One }
}

/// A press that went nowhere picks what is there, or the one behind it.
fn click(app: &mut App, drag: &Drag, view: &View, press: Press) {
    if view.ball.is_none() {
        if let Some(to) = drag.way {
            app.sky_click(to, press);
        }
        return;
    }
    let to = view.to(drag.from);
    match app.sky_edge_under(view.cam.eye, to, drag.way) {
        Some(item) => {
            app.sky_press(&item, press);
            app.sky_list.show = true;
        }
        None => app.sky_pick(Vec::new()),
    }
}

/// The arms that move what is at `mid`: round, and up.
fn arms(mid: [f32; 2], room: [f32; 2]) -> Arms {
    let long = [ARM * room[1] / room[0].max(1.0), ARM];
    Arms { at: mid, ends: [Some([mid[0] + long[0], mid[1]]), Some([mid[0], mid[1] - long[1]]), None], square: false }
}

/// The ring round what a drag turns.
fn turn_ring(body: &Body, room: [f32; 2]) -> Vec<[f32; 2]> {
    let [l, t, r, b] = body.frame;
    let radius = ((r - l) * room[0]).hypot((b - t) * room[1]) * 0.5 + 2.0 * space::WORD;
    let on = |n: usize| {
        let (s, c) = (n as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
        [body.mid[0] + c * radius / room[0].max(1.0), body.mid[1] + s * radius / room[1].max(1.0)]
    };
    (0..=48).map(on).collect()
}

/// The way something goes over the day, when it goes anywhere.
fn path(app: &App, view: &View, id: &str) -> Option<Vec<Option<[f32; 2]>>> {
    let sky = app.level_sky()?;
    let ways: Vec<[f32; 3]> = (0..=96).filter_map(|n| sky.way_to(id, n as f32 * 0.25)).collect();
    let first = *ways.first()?;
    let goes = ways.iter().any(|w| apart(*w, first) > 0.5);
    goes.then(|| ways.into_iter().map(|w| (view.ball.is_some() || w[2] > -0.1).then(|| view.painted(w)).flatten()).collect())
}

/// The level at the middle of the sky, from outside.
fn level_marks(app: &App, marks: &Over, view: &View, radius: f32) {
    let bounds = app.session.play_bounds();
    let half: [f32; 2] = std::array::from_fn(|i| ((bounds.max[i] - bounds.min[i]) * 0.5).clamp(radius * 0.01, radius));
    let corner = |x: f32, y: f32| view.place([half[0] * x, half[1] * y, 0.0]);
    let round = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0)];
    marks.trace(&round, t::LINK, false);
}

/// Lines from the level to a piece's two sides, from outside.
fn sides(marks: &Over, view: &View, body: &Body, radius: f32) {
    let middle = view.place([0.0, 0.0, radius * 0.001]);
    let by = |a: &&[f32; 2], b: &&[f32; 2]| a[0].total_cmp(&b[0]);
    let points = || body.edge.iter().flatten();
    for end in [points().min_by(by), points().max_by(by)] {
        marks.trace(&[middle, end.copied()], t::LINK, true);
    }
}

/// The name of what is picked and where it is, with where it was dragged
/// from.
fn facts(app: &App, drag: Option<&Drag>) -> Option<(String, String)> {
    let hour = app.sky_hour();
    let sky = app.level_sky()?;
    if app.sky_sun_picked() {
        let up = angles(sky.day.sun(hour))[1];
        return Some(("Sun".into(), if up >= 0.0 { format!("{up:.0}° up") } else { format!("{:.0}° below horizon", -up) }));
    }
    let id = app.sky_picked().lead()?.layer()?;
    let [round, up] = angles(sky.way_to(id, hour)?);
    let mut said = format!("across {:.0}\u{b0}, up {up:.1}\u{b0}", round.rem_euclid(360.0));
    if let Some([_, _, away]) = sky.seen_at(id, hour).filter(|at| at[2] > 0.0) {
        said.push_str(&format!("   {away:.0} away"));
    }
    if let Some(drag) = drag.filter(|d| d.moves && matches!(d.grip, Grip::Take(_))) {
        said.push_str(&format!("   from {:.0}\u{b0}", angles(drag.mid_way)[0].rem_euclid(360.0)));
    }
    Some((pools::words(id), said))
}

/// The layer a row of the window with a sky of the game's carries: `key` is
/// the sky's map and the layer's id.
fn looked_layer<'a>(app: &'a App, key: &str) -> Option<&'a sky_edit::Layer> {
    let (map, id) = key.split_once(' ')?;
    app.sky_looked(map)?.as_ref().ok()?.opened.sky.layer(id)
}

/// What a card carries, as a piece to add.
pub(super) fn carried(app: &App, of: &str, key: &str) -> Option<New> {
    match of {
        SHELF => app.sky_shelf.pieces.get(key.parse::<usize>().ok()?).map(|p| New::Game(p.entry.cut.clone())),
        OWN => Some(New::Own(key.to_owned())),
        LOOKED => match &looked_layer(app, key)?.kind {
            Kind::Piece(piece) => match &piece.from {
                Cut::Game(cut) => Some(New::Game(cut.clone())),
                Cut::Own { mesh } => Some(New::Own(mesh.clone())),
            },
            _ => None,
        },
        _ => None,
    }
}

/// How far up a piece is in the sky it is from.
fn own_height(app: &App, new: &New) -> Option<f32> {
    let New::Game(cut) = new else { return None };
    let at = app.sky_shelf.piece(cut)?.entry.at;
    Some(angles(unit(at))[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level() -> View {
        View { cam: Camera { eye: [0.0; 3], azimuth: 90.0, up: 0.0, across: 90.0 }, ball: None, stands: Some([0.0; 3]), origin: [100.0, 50.0], room: [800.0, 400.0], image: None }
    }

    fn drag(grip: Grip, from: [f32; 2]) -> Drag {
        let view = level();
        Drag {
            grip,
            on: None,
            from,
            way: view.paint(view.to(from)),
            mid: [400.0, 200.0],
            mid_way: way(90.0, 0.0),
            across: 4.0,
            ghost: Vec::new(),
            look: [0.0; 2],
            orbit: [0.0; 2],
            moves: true,
            refused: false,
        }
    }

    #[test]
    fn a_drag_takes_a_body_as_far_as_the_pointer_went() {
        let view = level();
        let Some(Pull::Move([round, up])) = pull(&drag(Grip::Take(None), [400.0, 200.0]), &view, [0.0, 200.0], false) else { panic!() };
        assert!((round - 45.0).abs() < 0.1 && up.abs() < 0.1, "to the left edge: {round} {up}");
        let Some(Pull::Move([_, up])) = pull(&drag(Grip::Take(None), [400.0, 200.0]), &view, [380.0, 100.0], true) else { panic!() };
        assert_eq!(up, 0.0, "held level");
        let Some(Pull::Move([round, _])) = pull(&drag(Grip::Take(Some(1)), [400.0, 200.0]), &view, [380.0, 100.0], false) else { panic!() };
        assert_eq!(round, 0.0, "up only, by its arm");
    }

    #[test]
    fn a_size_is_by_how_far_from_the_middle_the_pointer_is() {
        let view = level();
        assert_eq!(pull(&drag(Grip::Size, [500.0, 200.0]), &view, [600.0, 200.0], false), Some(Pull::Size(2.0)));
        assert_eq!(pull(&drag(Grip::Stretch, [500.0, 300.0]), &view, [600.0, 300.0], false), Some(Pull::Stretch([2.0, 1.0])));
        let Some(Pull::Turn(by)) = pull(&drag(Grip::Turn, [500.0, 200.0]), &view, [400.0, 300.0], false) else { panic!() };
        assert!((by - 90.0).abs() < 0.1, "clockwise as it is seen: {by}");
    }

    #[test]
    fn the_glow_goes_as_far_from_the_edge_as_the_pointer() {
        let view = level();
        let at = view.painted(way(100.0, 0.0)).unwrap();
        let Some(Pull::Glow(reach)) = pull(&drag(Grip::Glow, [500.0, 200.0]), &view, [at[0] * 800.0, at[1] * 400.0], false) else { panic!() };
        assert!((reach - 8.0).abs() < 0.1, "ten degrees off, less half its size: {reach}");
    }

    #[test]
    fn a_place_of_the_picture_and_the_way_it_looks_are_the_same_either_way() {
        for ball in [None, Some(500.0)] {
            let cam = if ball.is_some() { crate::app::sky_outside::camera([40.0, 20.0], 2.6, 500.0) } else { level().cam };
            let view = View { cam, ball, ..level() };
            let to = view.paint(view.to([420.0, 180.0])).unwrap();
            let [x, y] = view.painted(to).unwrap();
            assert!((x * 800.0 - 420.0).abs() < 0.5 && (y * 400.0 - 180.0).abs() < 0.5, "{x} {y}");
        }
    }

    #[test]
    fn the_clip_projection_follows_the_cropped_picture() {
        let view = View { image: Some([320, 320]), ..level() };
        let point = [2.0, 10.0, 1.0];
        let [x, y, _, w] = view.clip()(point);
        let projected = [(1.0 + x / w) * 0.5, (1.0 - y / w) * 0.5];
        let at = view.place(point).unwrap();
        assert!(projected.into_iter().zip(at).all(|(clip, image)| (clip - image).abs() < 1e-5));
        let ray = view.to([at[0] * view.room[0], at[1] * view.room[1]]);
        assert!(apart(ray, unit(point)) < 0.1);
    }

    #[test]
    fn the_edge_of_a_shape_goes_round_all_of_it_with_no_dent() {
        let edge = round(vec![[0.0, 0.0], [1.0, 0.0], [0.5, 0.5], [1.0, 1.0], [0.0, 1.0], [0.4, 0.2]]);
        assert_eq!(edge.len(), 4, "{edge:?}");
        assert!(!edge.contains(&[0.5, 0.5]));
    }

    #[test]
    fn a_press_on_the_clouds_takes_the_mark_under_it_or_a_cloud() {
        let ring = |r: f32| [[0.5 - r, 0.5 - r], [0.5 + r, 0.5 - r], [0.5 + r, 0.5 + r], [0.5 - r, 0.5 + r], [0.5 - r, 0.5 - r]].map(Some).to_vec();
        let mut clouds = Clouds {
            mid: Some([0.5; 2]),
            edge: ring(0.2),
            reach: ring(0.4),
            size: [[0.5, 0.3], [0.3, 0.5], [0.5, 0.7], [0.7, 0.5]].map(Some),
            cover: Some([0.1, 0.1]),
            top: Some([0.5, 0.1]),
            wind: Some([0.9, 0.5]),
            stay: false,
        };
        let room = [800.0, 400.0];
        let at = |x: f32, y: f32| [x * room[0], y * room[1]];
        for (press, hand, grip) in [
            (at(0.5, 0.1), Hand::Pick, Some(CloudGrip::Depth)),
            (at(0.9, 0.5), Hand::Move, Some(CloudGrip::Wind)),
            (at(0.1, 0.1), Hand::Pick, Some(CloudGrip::Cover)),
            (at(0.3, 0.5), Hand::Pick, Some(CloudGrip::Size)),
            (at(0.45, 0.45), Hand::Pick, Some(CloudGrip::Body)),
            (at(0.05, 0.9), Hand::Pick, None),
            (at(0.05, 0.9), Hand::Move, Some(CloudGrip::Body)),
            (at(0.05, 0.9), Hand::Size, Some(CloudGrip::Size)),
        ] {
            assert_eq!(clouds.grip(room, press, hand), grip, "{press:?} {hand:?}");
        }
        // Where the painted sky places them only the wind and the depth go. A
        // press on one is still a cloud, which says why it stays.
        clouds.stay = true;
        assert_eq!(clouds.grip(room, at(0.1, 0.1), Hand::Pick), None);
        assert_eq!(clouds.grip(room, at(0.45, 0.45), Hand::Pick), Some(CloudGrip::Body));
        assert_eq!(clouds.grip(room, at(0.9, 0.5), Hand::Pick), Some(CloudGrip::Wind));
        assert!(clouds_hint(None, From::Outside).contains("only drawn from the level"));
        // Partly behind the eye there is no inside.
        clouds.edge[2] = None;
        assert_eq!(clouds.grip(room, at(0.45, 0.45), Hand::Pick), None);
    }

    #[test]
    fn a_line_is_taken_near_it_and_not_through_a_gap() {
        let line = [Some([0.0, 0.0]), Some([1.0, 0.0]), None, Some([0.0, 1.0])];
        assert_eq!(off(&line, [100.0, 100.0], [50.0, 3.0]), 3.0);
        assert!(off(&line, [100.0, 100.0], [50.0, 60.0]) > 50.0);
    }
}

const RESTART: &str = "skybox preview";

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    look: [f32; 2],
    across: f32,
    orbit: [f32; 2],
    far: f32,
    outside: bool,
}
