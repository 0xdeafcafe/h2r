//! The two pictures of the page: the person, from the camera or from a take,
//! and the character who does what they do. How they stand is the kit's
//! ([`two_up`](crate::ui::kit::two_up)).

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use mocap::Joint;
use mocap_desk::State;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Acting, Ghost, Piece};

use super::super::parts::{glass_width, on_glass, texels};
use super::act;
use crate::app::App;
use crate::app::anim::PoseModel;
use crate::app::mocap::hold::Gun;
use crate::app::mocap::{Act, From, LINES, Places, SEEN, Step, part_words, unseen};
use crate::app::pose::{Angle, Character, View};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, Stick, across};
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::StageHit;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::two_up::{Side, Stand};
use crate::ui::pose::{Who, short_name};
use crate::ui::shell::Cx;
use crate::theme;
use crate::viewport::Gpu;

/// The side of his picture while he stands over the person.
const OVER: u32 = 1024;
/// A camera's picture, for a take that does not know the shape of its own.
const WIDE: f32 = 16.0 / 9.0;
/// How far an arrow key moves a joint, in metres.
const NUDGE: f32 = 0.01;
/// Room round him for his arms, as a share of how tall he is.
const REACH: f32 = 0.35;
/// How high the count before a recording is.
const COUNT: f32 = 160.0;
/// The Record button clears the slider between two pictures over each other.
const CLEAR: f32 = 64.0;

pub(super) const RECORD: &str = "Counts to five, then records you until you press Space or walk out of view";

type Bounds = ([f32; 3], [f32; 3]);

/// Which picture of the person is on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shot {
    Live(u64),
    Take(u32, usize),
}

struct Held {
    shot: Shot,
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

/// He alone, with nothing behind him.
struct Stands {
    piece: Arc<Piece>,
    /// What is in his hand.
    gun: Option<Arc<Piece>>,
    size: [u32; 2],
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<(u64, Look)>,
}

/// Where he was looked at from: the way, and how near.
type Look = ([f32; 2], f32);

/// A joint in hand, with where it was and what a drag over the picture is in
/// metres.
#[derive(Clone, Copy, Debug)]
struct Grab {
    joint: Joint,
    from: [f32; 2],
    was: [f32; 3],
    /// Metres of a frame for the width and the height of the picture.
    by: [[f32; 3]; 2],
}

pub(super) struct Pictures {
    person: Option<Held>,
    over: Option<Stands>,
    /// Where he is looked at from.
    view: View,
    /// What is framed of whom: him at rest, so that he does not swim as he
    /// moves.
    framed: Option<((u64, u32), Option<Bounds>)>,
    /// The joint that is put right by hand.
    pub(super) fixing: Option<Joint>,
    grab: Option<Grab>,
    /// A joint was moved, which is written when it is let go of.
    moved: bool,
}

impl Default for Pictures {
    fn default() -> Self {
        Self { person: None, over: None, view: View::angle(Angle::Front), framed: None, fixing: None, grab: None, moved: false }
    }
}

/// Him in one frame.
struct Him {
    picture: Option<TextureId>,
    /// Him with his weapon, clear round them, to lie over the picture.
    armed: Option<TextureId>,
    /// Metres for the width and the height of the picture, at each joint.
    metres: Option<Vec<Option<[[f32; 3]; 2]>>>,
    places: Places,
    name: String,
    /// Why there is no picture.
    words: String,
}

/// The bones over a picture, 0 to 1.
#[derive(Default)]
struct Bones {
    lines: Vec<([f32; 2], [f32; 2])>,
    joints: Vec<[f32; 2]>,
    guessed: Vec<[f32; 2]>,
    guessed_lines: Vec<([f32; 2], [f32; 2])>,
}

impl Bones {
    /// `sure` is false for a joint that is a guess.
    fn of(places: &Places, mirrored: bool, sure: impl Fn(usize) -> bool) -> Self {
        let at = |n: usize| places[n].map(|[x, y]| [if mirrored { 1.0 - x } else { x }, y]);
        let mut bones = Self::default();
        for (a, b) in LINES {
            let list = if sure(a as usize) && sure(b as usize) { &mut bones.lines } else { &mut bones.guessed_lines };
            list.extend(at(a as usize).zip(at(b as usize)));
        }
        for n in 0..places.len() {
            let Some(place) = at(n) else { continue };
            let list = if sure(n) { &mut bones.joints } else { &mut bones.guessed };
            list.push(place);
        }
        bones
    }

    fn draw(&self, area: Area) {
        let (from, _) = area.corners();
        let over = Over::new(from, area.size());
        over.bones(&self.lines, &self.joints);
        over.guessed_bones(&self.guessed_lines);
        over.guessed(&self.guessed);
    }
}

/// `[from, size]` with left and right swapped.
fn flipped([[x, y], [w, h]]: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
    [[1.0 - x - w, y], [w, h]]
}

fn wider((a, b): Bounds) -> Bounds {
    let reach = (b[2] - a[2]).max(0.0) * REACH;
    ([a[0] - reach, a[1] - reach, a[2]], [b[0] + reach, b[1] + reach, b[2]])
}

impl Pictures {
    /// The picture of the person now, and its shape.
    fn person(&mut self, app: &App, gpu: &mut Gpu<'_>) -> Option<(TextureId, f32)> {
        let bench = &app.mocap;
        let live = matches!(bench.step, Step::SetUp | Step::Record);
        let shot = if live {
            bench.picture.as_ref().map(|(n, _)| Shot::Live(*n))
        } else {
            bench.taken().map(|t| (t.id, t.at(bench.head), t.pictures.len())).filter(|(_, n, all)| n < all).map(|(id, n, _)| Shot::Take(id, n))
        };
        let Some(shot) = shot else {
            if let Some(held) = self.person.take() {
                let _ = gpu.renderer.unregister_external_texture(held.id);
            }
            return None;
        };
        if self.person.as_ref().is_none_or(|h| h.shot != shot) {
            match shot {
                Shot::Live(_) => {
                    let (_, p) = bench.picture.as_ref()?;
                    self.put(gpu, shot, [p.width, p.height], &p.rgba)?;
                }
                Shot::Take(_, n) => {
                    let file = bench.taken()?.pictures.get(n)?.clone();
                    let p = image::load_from_memory_with_format(&file, image::ImageFormat::Jpeg).ok()?.to_rgba8();
                    self.put(gpu, shot, [p.width(), p.height()], &p)?;
                }
            }
        }
        let held = self.person.as_ref()?;
        Some((held.id.texture_id(), held.texture.width() as f32 / held.texture.height().max(1) as f32))
    }

    fn put(&mut self, gpu: &mut Gpu<'_>, shot: Shot, [w, h]: [u32; 2], rgba: &[u8]) -> Option<()> {
        if self.person.as_ref().is_none_or(|p| [p.texture.width(), p.texture.height()] != [w, h]) {
            let (texture, id) = texture(gpu, [w, h], rgba)?;
            if let Some(was) = self.person.replace(Held { shot, texture, id }) {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            return Some(());
        }
        let held = self.person.as_mut()?;
        held.shot = shot;
        write(gpu, &held.texture, rgba)
    }

    /// Him alone on a clear picture, with what is in his hand.
    fn alone(&mut self, gpu: &mut Gpu<'_>, model: &PoseModel, gun: Option<&Gun>, mark: u64, look: Look, camera: &Camera, size: [u32; 2]) -> Option<TextureId> {
        let same = |a: Option<&Arc<Piece>>, b: Option<&Arc<Piece>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let held = gun.map(|g| &g.piece);
        if self.over.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece) || s.size != size || !same(s.gun.as_ref(), held)) {
            if let Some(was) = self.over.take() {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            let pieces: Vec<&Piece> = std::iter::once(&*model.piece).chain(held.map(|p| &**p)).collect();
            let ghost = Ghost::new(gpu.device, gpu.queue, &pieces, size);
            let id = gpu.renderer.register_external_texture(&ghost.texture().create_view(&Default::default())).ok()?;
            self.over = Some(Stands { piece: model.piece.clone(), gun: held.cloned(), size, ghost, id, drawn: None });
        }
        let stands = self.over.as_mut()?;
        if stands.drawn != Some((mark, look)) {
            let mut acting = vec![Acting { piece: 0, nodes: model.nodes.clone(), sphere: model.sphere }];
            // It is in his hand: where he is in sight, so is it.
            acting.extend(gun.map(|g| Acting { piece: 1, nodes: g.nodes(&model.nodes), sphere: model.sphere }));
            stands.ghost.render_acting(gpu.device, gpu.queue, &acting, camera);
            stands.drawn = Some((mark, look));
        }
        Some(stands.id.texture_id())
    }

    /// Frame him as he is at rest.
    fn frame(&mut self, app: &mut App, c: &Character) {
        let of = (c.doc, c.object.0);
        if self.framed.as_ref().is_none_or(|(was, _)| *was != of) {
            let rest = app.anim_doc_at_rest(c.doc, c.object).ok().and_then(|f| f.pose.model).and_then(|m| m.bounds);
            self.framed = Some((of, rest.map(wider)));
            self.view = View::angle(Angle::Front);
        }
        self.view.bounds = self.framed.as_ref().and_then(|(_, b)| *b);
    }

    /// He as he is now, `room` large, or alone to lay over the person.
    fn him(&mut self, cx: &mut Cx<'_, '_>, who: &Who, room: [f32; 2], over: bool) -> Him {
        let mut him = Him { picture: None, armed: None, metres: None, places: [None; mocap::JOINTS], name: "The character".to_owned(), words: String::new() };
        let c = match who {
            Who::Here(c) => c,
            Who::NoSource => return Him { words: "No game is open, so there is nobody to become".to_owned(), ..him },
            Who::Nobody => return Him { words: "Choose who you become under Set up".to_owned(), ..him },
            Who::Coming => return Him { words: "Reading him from the disc".to_owned(), ..him },
            Who::Away(c, why) => return Him { name: short_name(&c.name).to_owned(), words: why.clone(), ..him },
        };
        him.name = short_name(&c.name).to_owned();
        self.frame(cx.app, c);
        let mark = cx.app.mocap_mark();
        let model = match cx.app.mocap_drawn().map(|face| face.pose.model) {
            Ok(Some(model)) => model,
            Ok(None) => return Him { words: "He has no model to draw".to_owned(), ..him },
            Err(why) => return Him { words: why, ..him },
        };
        let (view, pixels) = if over {
            (View { bounds: self.view.bounds, ..View::angle(Angle::Front) }, [OVER; 2])
        } else {
            (self.view, texels(cx.ui, room))
        };
        let camera = view.camera(&model, pixels);
        let look = ([view.yaw, view.pitch], view.zoom);
        let drawn = if over {
            self.alone(cx.gpu, &model, None, mark, look, &camera, pixels).ok_or_else(|| "He could not be drawn".to_owned())
        } else {
            let studio = &mut *cx.studio;
            studio.pose.plain(cx.app, cx.gpu, c, &model, mark, view, pixels).map_err(|[why, _]| why)
        };
        match drawn {
            Ok(picture) => him.picture = Some(picture),
            Err(why) => him.words = why,
        }
        // The clear picture is free here: he does not stand over the person.
        if !over
            && cx.app.mocap.step == Step::PutIn
            && let Some(Ok(gun)) = cx.app.mocap_gun()
        {
            him.armed = self.alone(cx.gpu, &model, Some(&*gun), mark, look, &camera, pixels);
        }
        if over || cx.app.mocap.bones || self.fixing.is_some() {
            him.places = cx.app.mocap_places(&model, &camera, pixels.map(|v| v as f32));
        }
        if self.fixing.is_some() {
            him.metres = cx.app.mocap_metres(&model, &camera, pixels.map(|v| v as f32)).ok();
        }
        him
    }

    fn turn(&mut self, ui: &Ui, hit: &StageHit) {
        // None was drawn: nothing was asked of it.
        if hit.nearer <= 0.0 {
            return;
        }
        if hit.moved() {
            self.view.yaw -= hit.turn[0];
            self.view.pitch = (self.view.pitch + hit.turn[1]).clamp(-1.45, 1.45);
            self.view.zoom_by(1.0 / hit.nearer);
        }
        if hit.picked || (hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) {
            let bounds = self.view.bounds;
            self.view = View { bounds, ..View::angle(Angle::Front) };
        }
    }

    /// Whether a joint was moved, which is written when it is let go of.
    pub(super) fn let_go(&mut self) -> bool {
        self.grab = None;
        std::mem::take(&mut self.moved)
    }

    /// Put a joint right by hand, or stop: the one that is guessed at the
    /// playhead, else the left hand.
    pub(super) fn fix_by_hand(&mut self, app: &mut App) {
        if self.fixing.take().is_some() {
            return;
        }
        let guessed = app.mocap_guessed().first().map(|(_, g)| g.part);
        self.fixing = Some(guessed.filter(|j| *j != Joint::Root).unwrap_or(Joint::LeftWrist));
        app.mocap.playing = false;
        app.mocap.said = Some(Ok("Drag a joint of his to where it was, or move it with the arrow keys. N takes the next joint, F or Esc is done".to_owned()));
        if app.mocap.two.stand == Stand::Over {
            app.mocap.two.turn(Stand::Side);
        }
    }

    /// The keys of a joint that is put right: whether one was pressed.
    pub(super) fn fix_keys(&mut self, ui: &Ui, app: &mut App) -> bool {
        let Some(joint) = self.fixing else { return false };
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            self.fixing = None;
            return true;
        }
        if ui.is_key_pressed_with_repeat(Key::N, false) {
            let next = (joint as usize + 1) % mocap::JOINTS;
            // The hips are what the rest is measured from.
            self.fixing = Some(if next == Joint::Root as usize { Joint::ALL[(next + 1) % mocap::JOINTS] } else { Joint::ALL[next] });
            return true;
        }
        // Right in the picture is his left.
        let across = if app.mocap.mirror { -NUDGE } else { NUDGE };
        let ways = [
            (Key::LeftArrow, [-across, 0.0, 0.0]),
            (Key::RightArrow, [across, 0.0, 0.0]),
            (Key::UpArrow, [0.0, NUDGE, 0.0]),
            (Key::DownArrow, [0.0, -NUDGE, 0.0]),
            (Key::PageDown, [0.0, 0.0, NUDGE]),
            (Key::PageUp, [0.0, 0.0, -NUDGE]),
        ];
        let Some((_, by)) = ways.into_iter().find(|(key, _)| ui.is_key_pressed(*key)) else { return false };
        if let Some(was) = app.mocap_joint(joint) {
            self.put_right(app, joint, std::array::from_fn(|k| was[k] + by[k]));
        }
        true
    }

    fn put_right(&mut self, app: &mut App, joint: Joint, to: [f32; 3]) {
        let run = Some(app.mocap.run());
        if let Err(why) = app.mocap_fix(joint, None, Some(to), run) {
            app.mocap.said = Some(Err(why));
        }
        self.moved = true;
    }

    /// A joint of his is taken hold of and dragged. Whether one is in hand.
    fn fix(&mut self, cx: &mut Cx<'_, '_>, area: Area, him: &Him) -> bool {
        let ui = cx.ui;
        let Some(metres) = him.metres.as_ref().filter(|_| self.fixing.is_some()) else { return false };
        let mouse = ui.io().mouse_pos();
        let mirror = cx.app.mocap.mirror;
        let over = Over::new(area.corners().0, area.size());
        let there = |j: usize| him.places[j].map(|[x, y]| [if mirror { 1.0 - x } else { x }, y]);
        if ui.is_mouse_clicked(MouseButton::Left) && ui.is_window_hovered() {
            // The one that is being put right is taken before its neighbours.
            let now = self.fixing.map(|j| j as usize);
            let all = now.into_iter().chain(0..mocap::JOINTS).filter(|j| *j != Joint::Root as usize);
            let hit = all.into_iter().find(|j| there(*j).is_some_and(|at| over.on_handle(at, mouse)));
            if let Some(joint) = hit.map(|j| Joint::ALL[j])
                && let (Some(was), Some(by)) = (cx.app.mocap_joint(joint), metres[joint as usize])
            {
                self.fixing = Some(joint);
                self.grab = Some(Grab { joint, from: mouse, was, by });
            }
        }
        let Some(grab) = self.grab else { return false };
        if !ui.is_mouse_down(MouseButton::Left) {
            return false;
        }
        let [w, h] = area.size();
        let share = [(mouse[0] - grab.from[0]) / w.max(1.0) * if mirror { -1.0 } else { 1.0 }, (mouse[1] - grab.from[1]) / h.max(1.0)];
        if share != [0.0; 2] {
            let to = std::array::from_fn(|k| grab.was[k] + grab.by[0][k] * share[0] + grab.by[1][k] * share[1]);
            self.put_right(cx.app, grab.joint, to);
        }
        true
    }

    /// What was guessed at the playhead, and what to do about it.
    fn guesses(&mut self, cx: &mut Cx<'_, '_>, area: Area, guesses: &[(usize, mocap::Guess)]) {
        let ui = cx.ui;
        let fixing = self.fixing.map(part_words);
        let words = match (guesses.first(), fixing) {
            (_, Some(part)) => format!("{part}: drag it to where it was"),
            (Some((_, guess)), None) => format!("{} was not seen here. The gold part is a guess.", part_words(guess.part)),
            (None, None) => return,
        };
        let parts = [(words.as_str(), t::TEXT)];
        let under = Pad { top: 2.0 * space::EDGE + size::TOOL, ..Pad::all(space::EDGE) };
        let level = fixing.is_none().then_some(Level::Warning);
        let at = area.inset(Stick::Top, [glass_width(ui, level, &parts), size::TOOL], under);
        on_glass(ui, "mocap-guessed", at.corners().0, level, &parts);
        let right = Button::new("mocap-looks-right", "Looks right", "The guess stays as it is, and is off the list").key(Bound::Panel("The guess looks right")).off(guesses.is_empty().then_some("Nothing is guessed at the playhead"));
        let (name, does) = if fixing.is_some() { ("Done", "The joints stay where you put them") } else { ("Fix by hand", "Drag the joint on him to where it was") };
        let hand = Button::new("mocap-fix", name, does).key(Bound::Panel("Fix a joint by hand"));
        let wide = [right.natural(ui), hand.natural(ui)];
        let below = Pad { top: under.top + size::TOOL + space::ICON, ..under };
        let high = size::dialog_button_height();
        let mut pressed = [false; 2];
        area.inset(Stick::Top, [wide[0] + space::ICON + wide[1], high], below).overlay_controls(ui, "##mocap-guess-at", |row| {
            across(ui, row.size(), &[Len::Is(wide[0]), Len::Is(wide[1])], space::ICON, |n, _| pressed[n] = if n == 0 { right.show(ui) } else { hand.show(ui) });
        });
        if pressed[0]
            && let Some((guess, _)) = guesses.first()
        {
            act(cx.app, &Act::LooksRight { guess: *guess });
        }
        if pressed[1] {
            self.fix_by_hand(cx.app);
        }
    }

    /// He alone in a pane, copying the person.
    pub(super) fn copy(&mut self, cx: &mut Cx<'_, '_>, who: &Who, room: [f32; 2]) {
        let him = self.him(cx, who, room, false);
        let bones = cx.app.mocap.bones.then(|| Bones::of(&him.places, cx.app.mocap.mirror, |_| true));
        let words = if cx.app.mocap.step == Step::PutIn { in_game(cx.app) } else { Vec::new() };
        let side = character(&him, cx.app.mocap.mirror);
        let hit = side.alone(cx.ui, room, |at| {
            if let Some(armed) = him.armed {
                side.lay(armed, at);
            }
            if !words.is_empty() {
                let words: Vec<_> = words.iter().map(|(words, ink)| (words.as_str(), *ink)).collect();
                chip(cx.ui, "mocap-in-game", at, &words);
            }
            if let Some(bones) = &bones {
                bones.draw(at);
            }
        });
        self.turn(cx.ui, &hit);
    }

    /// The camera's picture alone, for standing in front of it.
    pub(super) fn camera(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let Some(person) = self.person(cx.app, cx.gpu) else {
            return off(cx);
        };
        let (bones, mirror) = (person_bones(cx.app), cx.app.mocap.mirror);
        let from = cx.app.mocap.from.as_ref().map(From::name).unwrap_or_default();
        let mut at = Area::here(ui, room);
        you(Some(person), mirror, "").alone(ui, room, |area| {
            at = area;
            bones.iter().for_each(|b| b.draw(area));
            chip(ui, "mocap-you", area, &[("You", t::TEXT), (from.as_str(), t::LABEL)]);
        });
        over(cx, at, Area::here(ui, room));
    }

    /// Both of them, as the page has them stand.
    pub(super) fn both(&mut self, cx: &mut Cx<'_, '_>, who: &Who) {
        let (ui, room) = (cx.ui, cx.room);
        let all = Area::here(ui, room);
        let person = self.person(cx.app, cx.gpu);
        let live = matches!(cx.app.mocap.step, Step::SetUp | Step::Record);
        let guesses = if live { Vec::new() } else { cx.app.mocap_guessed() };
        let stand = cx.app.mocap.two.stand;
        let size = cx.app.mocap.two.sizes(room)[1];
        let him = self.him(cx, who, size, stand == Stand::Over);
        let (mirror, shown) = (cx.app.mocap.mirror, cx.app.mocap.bones);
        let own = cx.app.mocap.taken().and_then(|t| t.take.shape).filter(|_| !live).map(|[w, h]| w as f32 / h.max(1) as f32);
        let shape = person.map(|(_, shape)| shape).or(own).unwrap_or(WIDE);
        let laid = if stand == Stand::Over { cx.app.mocap_laid(&him.places, [1.0; 2], [shape, 1.0]) } else { None };
        let laid = laid.map(|at| if mirror { flipped(at) } else { at });
        let bones = [person_bones(cx.app), shown.then(|| Bones::of(&him.places, mirror, |n| !guesses.iter().any(|g| g.1.part as usize == n)))];
        let (from, does) = said(cx.app);
        let words = no_person(cx.app);
        let mut at = all;
        let mut his = None;
        let fixing = self.fixing;
        let mut first = you(person, mirror, words);
        first.shape = Some(shape);
        let sides = [first, character(&him, mirror)];
        let bench = &mut cx.app.mocap;
        let seen = bench.two.show(ui, "mocap", room, sides, laid, |n, area| {
            bones[n].iter().for_each(|b| b.draw(area));
            if n == 1 && stand != Stand::Over {
                his = Some(area);
                if let Some(place) = fixing.and_then(|j| him.places[j as usize]) {
                    let place = if mirror { [1.0 - place[0], place[1]] } else { place };
                    Over::new(area.corners().0, area.size()).handle(place, place, true);
                }
            }
            // The small one has its name from the kit.
            let large = match stand {
                Stand::Side => true,
                Stand::Over | Stand::First => n == 0,
                Stand::Second => n == 1,
            };
            if large && n == 0 {
                at = area;
                chip(ui, "mocap-you", area, &[("You", t::TEXT), (from.as_str(), t::LABEL)]);
            } else if large {
                chip(ui, "mocap-him", area, &[(him.name.as_str(), t::TEXT), (does.as_str(), t::LABEL)]);
            }
        });
        let holds = his.is_some_and(|area| self.fix(cx, area, &him));
        if stand != Stand::Over && !holds {
            self.turn(ui, &seen.hits[1]);
        }
        over(cx, at, all);
        if !live {
            // The small picture has no room for words.
            let room = his.filter(|_| matches!(stand, Stand::Side | Stand::Second)).unwrap_or(all);
            self.guesses(cx, room, &guesses);
        }
    }
}

/// The clip in the game in words: where it plays, and where the playhead is.
fn in_game(app: &mut App) -> Vec<(String, [f32; 4])> {
    let Some((set, action)) = app.mocap_place() else { return vec![(app.mocap.name.clone(), t::TEXT)] };
    let long = app.mocap_long();
    let head = app.mocap_head();
    let whose = if app.mocap.put.his { "the game's" } else { "yours" };
    vec![
        (format!("{}, {}", crate::app::mocap::put::set_words(&set), action.replace('_', " ")), t::TEXT),
        (whose.to_owned(), t::LABEL),
        (format!("{head:.1} of {long:.1} s, frame {}", (head * mocap::FPS as f32) as u32 + 1), t::LABEL),
    ]
}

fn write(gpu: &Gpu<'_>, texture: &wgpu::Texture, rgba: &[u8]) -> Option<()> {
    let extent = texture.size();
    if rgba.len() < extent.width as usize * extent.height as usize * 4 {
        return None;
    }
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * extent.width), rows_per_image: Some(extent.height) },
        extent,
    );
    Some(())
}

/// A picture on the GPU for the page to draw.
pub(super) fn texture(gpu: &mut Gpu<'_>, [w, h]: [u32; 2], rgba: &[u8]) -> Option<(wgpu::Texture, ExternalTextureId)> {
    if w == 0 || h == 0 || rgba.len() < w as usize * h as usize * 4 {
        return None;
    }
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("motion capture picture"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // Dear ImGui takes texels as sRGB-encoded already.
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
    write(gpu, &texture, rgba)?;
    Some((texture, id))
}

fn you(person: Option<(TextureId, f32)>, mirrored: bool, words: &str) -> Side<'_> {
    Side {
        id: "mocap-person",
        name: "You",
        does: "What the camera sees, with your bones over it. A ring is a joint the camera had to guess",
        picture: person.map(|(picture, _)| picture),
        shape: person.map(|(_, shape)| shape),
        mirrored,
        icon: Icon::Camera,
        // Over a picture they would stand at its foot.
        words: if person.is_some() { "" } else { words },
    }
}

fn character(him: &Him, mirrored: bool) -> Side<'_> {
    Side {
        id: "mocap-character",
        name: &him.name,
        does: "Drag to look round him, scroll to go nearer. A double click looks from the front",
        picture: him.picture,
        shape: None,
        mirrored,
        icon: Icon::Players,
        words: &him.words,
    }
}

fn person_bones(app: &App) -> Option<Bones> {
    let frame = app.mocap_person().filter(|_| app.mocap.bones)?;
    // What was never measured has no place.
    let places: Places = std::array::from_fn(|n| (frame.seen[n] > 0.0).then_some(frame.flat[n]));
    Some(Bones::of(&places, app.mocap.mirror, |n| frame.seen[n] >= SEEN))
}

/// Where the picture of the person is from, and what the character does.
fn said(app: &App) -> (String, String) {
    let bench = &app.mocap;
    match (bench.step, bench.take) {
        (Step::SetUp | Step::Record, _) => (bench.from.as_ref().map(From::name).unwrap_or_default(), "Copies you live".to_owned()),
        (_, Some(take)) => (format!("Take {take}"), "As the clip has him".to_owned()),
        _ => Default::default(),
    }
}

fn no_person(app: &App) -> &'static str {
    match app.mocap.step {
        Step::SetUp | Step::Record if app.mocap.looking() => "Waiting for the first picture",
        Step::SetUp | Step::Record => "The camera is off. Record turns it on",
        _ => "This take has no pictures: they were not kept. Its bones are all there",
    }
}

/// Words on glass in the top left corner of `area`.
fn chip(ui: &Ui, id: &str, area: Area, words: &[(&str, [f32; 4])]) {
    let (from, _) = area.pad(Pad::all(space::EDGE)).corners();
    on_glass(ui, id, from, None, words);
}

/// The camera is off: turn it on, or open a video.
fn off(cx: &mut Cx<'_, '_>) {
    let (ui, room) = (cx.ui, cx.room);
    let none = cx.app.mocap.no_camera();
    if cx.app.mocap.looking() {
        feedback::empty(ui, "mocap-waits", Icon::Camera, "Waiting for the first picture", "The first time, macOS asks whether ick may use the camera", None, room);
        return;
    }
    let (words, hint, press) = match none {
        Some(why) => ("No camera to turn on", why, ("Refresh", "Looks for cameras again")),
        None => (
            "The camera is off",
            "Stand where it sees all of you, or let a video go here. The pictures stay on this Mac",
            ("Turn on the camera", "Shows what it sees. Nothing is recorded yet"),
        ),
    };
    if feedback::empty(ui, "mocap-on", Icon::Camera, words, hint, Some(press), room) {
        act(cx.app, &if none.is_some() { Act::Cameras {} } else { Act::Look { on: true } });
    }
}

/// What is said over the pictures: the count, what the camera does not see,
/// and Record.
fn over(cx: &mut Cx<'_, '_>, person: Area, all: Area) {
    let ui = cx.ui;
    let bench = &cx.app.mocap;
    if !matches!(bench.step, Step::SetUp | Step::Record) {
        return;
    }
    if let Some(n) = bench.count() {
        person.stick(Stick::Centre, [COUNT, COUNT]).overlay(ui, |area| {
            let _font = ui.push_font_with_size(theme::BOLD_FONT.get(), COUNT);
            let words = n.to_string();
            let ([x, y], _) = area.corners();
            let wide = ui.calc_text_size(&words)[0];
            text(ui, &theme::paint(), x + (area.width() - wide) * 0.5, y, area.height(), wide + 1.0, t::TEXT, &words);
        });
    }
    if matches!(bench.state(), State::Recording(_)) {
        let (secs, _) = bench.so_far();
        let words = format!("{secs:.1} s");
        let parts = [("Recording", t::DIALOG_ERROR), (words.as_str(), t::TEXT)];
        let at = person.inset(Stick::TopRight, [glass_width(ui, None, &parts), size::TOOL], Pad::all(space::EDGE));
        on_glass(ui, "mocap-recording", at.corners().0, None, &parts);
    }
    let warns = match &bench.live {
        Some(frame) => unseen(frame),
        None => bench.nobody.then_some("Nobody is in view. Step in front of the camera."),
    };
    if let Some(words) = warns.filter(|_| bench.looking()) {
        let parts = [(words, t::TEXT)];
        let pad = Pad { top: 2.0 * space::EDGE + size::TOOL, ..Pad::all(space::EDGE) };
        let at = person.inset(Stick::Top, [glass_width(ui, Some(Level::Warning), &parts), size::TOOL], pad);
        on_glass(ui, "mocap-unseen", at.corners().0, Some(Level::Warning), &parts);
    }
    if bench.busy() {
        return;
    }
    let off = bench.no_camera();
    let button = Button::new("mocap-record", "Record", RECORD).icon(Icon::Record).tone(Tone::Primary).big().key(Bound::Panel("Record, stop, or play the take")).off(off);
    let foot = if bench.step == Step::Record && bench.two.stand == Stand::Over { CLEAR } else { 2.0 * space::EDGE };
    let place = [button.natural(ui), size::dialog_button_height()];
    let mut pressed = false;
    all.inset(Stick::Bottom, place, Pad { bottom: foot, ..Pad::sides(space::EDGE, space::EDGE) }).overlay_controls(ui, "##mocap-record-at", |_| {
        pressed = button.show(ui);
    });
    if pressed {
        act(cx.app, &Act::Record {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_swaps_left_and_right_of_him_too() {
        assert_eq!(flipped([[0.125, 0.25], [0.25, 0.5]]), [[0.625, 0.25], [0.25, 0.5]]);
        let there = [[0.25, 0.0], [0.5, 1.0]];
        assert_eq!(flipped(there), there, "in the middle he stays");
    }

    #[test]
    fn a_joint_with_no_place_has_no_line() {
        let mut places: Places = [Some([0.25, 0.5]); mocap::JOINTS];
        places[mocap::Joint::LeftWrist as usize] = None;
        let bones = Bones::of(&places, true, |n| n != mocap::Joint::Root as usize);
        // Three lines end at the hips.
        assert_eq!((bones.lines.len(), bones.guessed_lines.len()), (LINES.len() - 4, 3));
        assert_eq!((bones.joints.len(), bones.guessed.len()), (mocap::JOINTS - 2, 1));
        assert_eq!(bones.guessed[0], [0.75, 0.5]);
    }
}
