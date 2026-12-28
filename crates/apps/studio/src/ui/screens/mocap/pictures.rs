//! The two pictures of the page: the person, from the camera or from a take,
//! and the character who does what they do. How they stand is the kit's
//! ([`two_up`](crate::ui::kit::two_up)).

use std::sync::Arc;

use dear_imgui_rs::{MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use mocap_desk::State;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Acting, Ghost, Piece};

use super::super::parts::{glass_width, on_glass, texels};
use super::act;
use crate::app::App;
use crate::app::anim::PoseModel;
use crate::app::mocap::{Act, From, LINES, Places, SEEN, Step, unseen};
use crate::app::pose::{Angle, Character, View};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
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
/// A camera's picture, for a take whose pictures are gone.
const WIDE: f32 = 16.0 / 9.0;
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
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<u64>,
}

pub(super) struct Pictures {
    person: Option<Held>,
    over: Option<Stands>,
    /// Where he is looked at from.
    view: View,
    /// What is framed of whom: him at rest, so that he does not swim as he
    /// moves.
    framed: Option<((u64, u32), Option<Bounds>)>,
}

impl Default for Pictures {
    fn default() -> Self {
        Self { person: None, over: None, view: View::angle(Angle::Front), framed: None }
    }
}

/// Him in one frame.
struct Him {
    picture: Option<TextureId>,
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
}

impl Bones {
    /// `sure` is false for a joint that is a guess.
    fn of(places: &Places, mirrored: bool, sure: impl Fn(usize) -> bool) -> Self {
        let at = |n: usize| places[n].map(|[x, y]| [if mirrored { 1.0 - x } else { x }, y]);
        let mut bones = Self::default();
        for (a, b) in LINES {
            bones.lines.extend(at(a as usize).zip(at(b as usize)));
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
        if w == 0 || h == 0 || rgba.len() < w as usize * h as usize * 4 {
            return None;
        }
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        if self.person.as_ref().is_none_or(|p| [p.texture.width(), p.texture.height()] != [w, h]) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("motion capture picture"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Dear ImGui takes texels as sRGB-encoded already.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
            if let Some(was) = self.person.replace(Held { shot, texture, id }) {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
        }
        let held = self.person.as_mut()?;
        held.shot = shot;
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &held.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            extent,
        );
        Some(())
    }

    /// Him alone on a clear picture, [`OVER`] a side.
    fn alone(&mut self, gpu: &mut Gpu<'_>, model: &PoseModel, mark: u64, camera: &Camera) -> Option<TextureId> {
        if self.over.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece)) {
            if let Some(was) = self.over.take() {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            let ghost = Ghost::new(gpu.device, gpu.queue, &[&*model.piece], [OVER; 2]);
            let id = gpu.renderer.register_external_texture(&ghost.texture().create_view(&Default::default())).ok()?;
            self.over = Some(Stands { piece: model.piece.clone(), ghost, id, drawn: None });
        }
        let stands = self.over.as_mut()?;
        if stands.drawn != Some(mark) {
            let him = Acting { piece: 0, nodes: model.nodes.clone(), sphere: model.sphere };
            stands.ghost.render_acting(gpu.device, gpu.queue, &[him], camera);
            stands.drawn = Some(mark);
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
        let mut him = Him { picture: None, places: [None; mocap::JOINTS], name: "The character".to_owned(), words: String::new() };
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
        let drawn = if over {
            self.alone(cx.gpu, &model, mark, &camera).ok_or_else(|| "He could not be drawn".to_owned())
        } else {
            let studio = &mut *cx.studio;
            studio.pose.plain(cx.app, cx.gpu, c, &model, mark, view, pixels).map_err(|[why, _]| why)
        };
        match drawn {
            Ok(picture) => him.picture = Some(picture),
            Err(why) => him.words = why,
        }
        if over || cx.app.mocap.bones {
            him.places = cx.app.mocap_places(&model, &camera, pixels.map(|v| v as f32));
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

    /// He alone in a pane, copying the person.
    pub(super) fn copy(&mut self, cx: &mut Cx<'_, '_>, who: &Who, room: [f32; 2]) {
        let him = self.him(cx, who, room, false);
        let bones = cx.app.mocap.bones.then(|| Bones::of(&him.places, cx.app.mocap.mirror, |_| true));
        let hit = character(&him, cx.app.mocap.mirror).alone(cx.ui, room, |at| {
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
        let stand = cx.app.mocap.two.stand;
        let size = cx.app.mocap.two.sizes(room)[1];
        let him = self.him(cx, who, size, stand == Stand::Over);
        let (mirror, shown) = (cx.app.mocap.mirror, cx.app.mocap.bones);
        let shape = person.map_or(WIDE, |(_, shape)| shape);
        let laid = if stand == Stand::Over { cx.app.mocap_laid(&him.places, [1.0; 2], [shape, 1.0]) } else { None };
        let laid = laid.map(|at| if mirror { flipped(at) } else { at });
        let bones = [person_bones(cx.app), shown.then(|| Bones::of(&him.places, mirror, |_| true))];
        let (from, does) = said(cx.app);
        let words = no_person(cx.app);
        let mut at = all;
        let mut first = you(person, mirror, words);
        first.shape = Some(shape);
        let sides = [first, character(&him, mirror)];
        let bench = &mut cx.app.mocap;
        let seen = bench.two.show(ui, "mocap", room, sides, laid, |n, area| {
            bones[n].iter().for_each(|b| b.draw(area));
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
        if stand != Stand::Over {
            self.turn(ui, &seen.hits[1]);
        }
        over(cx, at, all);
    }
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
        _ => "This take has no pictures: they are never written to a file. Its bones are all there",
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
        assert_eq!(bones.lines.len(), LINES.len() - 1);
        assert_eq!((bones.joints.len(), bones.guessed.len()), (mocap::JOINTS - 2, 1));
        assert_eq!(bones.guessed[0], [0.75, 0.5]);
    }
}
