//! The picture over the Timeline (docs/apps/studio/design/effect.md, "The
//! picture"): the effect at the clock's time, its particles drawn by the
//! game's own draw (`app::fx::render`) where the thing it is fired from
//! would have them. A decal, a flare and a light are drawn as they are
//! laid out. It draws again only when something it shows is another one.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::{FocusedFlags, Key, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use effect_edit::{ItemId, List};
use map::{FourCC, TagId};
use native_render::particle_ranges;
use scenario_edit::native_view::preview::Matrix;

use super::lines::{self, Seg, View};
use super::Open;
use crate::app::art_reads::{Got, MapKey, Thing};
use crate::app::fx::preview::{self, Dot, MAX_PARTICLES};
use crate::app::fx::render::{self, Batch, Look, picture};
use crate::app::fx::{self, Effect, Particle};
use crate::app::{App, TagDoc};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::parts::{leaf, objects, on_glass};
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

pub(super) const SPEEDS: [(&str, f32); 5] = [("0.1\u{d7}", 0.1), ("0.25\u{d7}", 0.25), ("0.5\u{d7}", 0.5), ("1\u{d7}", 1.0), ("2\u{d7}", 2.0)];
/// How it is looked at to start.
const TURN: [f32; 2] = [picture::YAW, picture::PITCH];
const STEEP: f32 = 1.5;
/// How near and how far it is looked at from.
const AWAY: [f32; 2] = [0.05, 10_000.0];
/// How much more room than it takes the first look gives an effect.
const ROOM: f32 = 1.15;
/// The least it is taken to reach, for a spark no wider than a point.
const LEAST: f32 = 0.1;
/// How many moments of its life an effect is measured at.
const MOMENTS: usize = 90;
/// The most a frame moves the clock, in seconds.
const FRAME: f32 = 0.05;

/// What is drawn over the picture, a bit each.
const SHOW: [(&str, &str); 5] = [
    ("Where they start", "The shape each source sends its particles from"),
    ("Paths", "A line from where each particle started"),
    ("Its box", "The least box all of its particles are in"),
    ("The ground", "Squares half a unit wide"),
    ("A figure", "Someone standing there, for its size"),
];
const STARTS: u32 = 1;
const PATHS: u32 = 1 << 1;
const BOX: u32 = 1 << 2;
const GROUND: u32 = 1 << 3;
const FIGURE: u32 = 1 << 4;

/// What there is to draw.
#[derive(Clone, Copy)]
pub(super) enum Of<'a> {
    Effect { open: &'a Open, muted: &'a BTreeSet<ItemId>, picked: &'a [ItemId] },
    /// A particle across one life.
    Particle(TagId, &'a Particle),
    /// A particle in an effect that has it.
    Within(&'a Effect),
    Decal(&'a fx::Decal),
    Lens(&'a fx::Lens),
    Light(&'a fx::Light),
}

/// The picture on the device.
struct Face {
    stage: render::Stage,
    id: ExternalTextureId,
}

/// A bitmap that is drawn flat.
struct Flat {
    path: String,
    id: Option<ExternalTextureId>,
    _view: Option<wgpu::TextureView>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    turn: [f32; 2],
    away: Option<f32>,
    centre: [f32; 3],
    time: f32,
}

const RESTART: &str = "effect stage";

pub(super) struct Film {
    pub time: f32,
    pub playing: bool,
    pub repeat: bool,
    pub speed: usize,
    turn: [f32; 2],
    /// None fits all of it.
    away: Option<f32>,
    /// Fits every source, whichever is picked: how an effect opens.
    whole: bool,
    /// What it is looked round: a controller slides it.
    centre: [f32; 3],
    light: bool,
    grid: bool,
    show: u32,
    /// The object it is fired from.
    pub from: Option<TagId>,
    from_manual: bool,
    thing: Option<(TagId, Got<Thing>)>,
    typed: String,
    face: Option<Face>,
    /// The particles as the game's draw takes them, by what their bytes were.
    systems: HashMap<TagId, (u64, Got<render::System>)>,
    prints: (u64, HashMap<TagId, u64>),
    drawn: Option<Vec<u32>>,
    flat: Option<Flat>,
    of: Option<(MapKey, TagId)>,
    /// When the first of it is seen.
    first: Option<f32>,
    pub count: usize,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            time: 0.0,
            playing: false,
            repeat: true,
            speed: 1,
            turn: TURN,
            away: None,
            whole: true,
            centre: [0.0; 3],
            light: false,
            grid: false,
            show: 0,
            from: None,
            from_manual: false,
            thing: None,
            typed: String::new(),
            face: None,
            systems: HashMap::new(),
            prints: (u64::MAX, HashMap::new()),
            drawn: None,
            flat: None,
            of: None,
            first: None,
            count: 0,
        }
    }
}

/// The picture's texels for `room` points: what the screen has, in steps of
/// 16 so that a drag of an edge does not make a new one at each point.
fn texels(scale: [f32; 2], room: [f32; 2]) -> [u32; 2] {
    [0, 1].map(|i| (((room[i] * scale[i].max(1.0)).max(16.0) as u32).div_ceil(16) * 16).min(4096))
}

/// What a tag's bytes are, in a number: another one when any of them is.
fn print(doc: &TagDoc, tag: TagId) -> u64 {
    let mut hash = DefaultHasher::new();
    if let Some(entry) = doc.tag(tag) {
        doc.read(tag, entry.address, entry.size).hash(&mut hash);
    }
    hash.finish()
}

/// An item's name for one system of an effect.
pub(super) fn item_of(event: usize, system: usize) -> ItemId {
    ItemId { event, list: List::Particles, index: system }
}

/// The particles of `read` at `t`, without those that are off.
fn dots(read: &Effect, t: f32, muted: &BTreeSet<ItemId>) -> Vec<Dot> {
    let mut out = Vec::new();
    for (n, (event, window)) in read.events.iter().zip(read.timeline()).enumerate() {
        for system in &event.systems {
            if !muted.contains(&item_of(n, system.index as usize)) {
                preview::system(system, window, t, n, &mut out);
            }
        }
    }
    out
}

/// The particles an effect sends out at any time, each once.
fn sent(read: &Effect) -> Vec<TagId> {
    let of: BTreeSet<u32> = read.events.iter().flat_map(|e| &e.systems).map(|s| s.particle).filter(|p| *p != TagId::NULL).map(|p| p.0).collect();
    of.into_iter().map(TagId).collect()
}

/// The closest object that refers to the effect, with direct users first.
fn fired_from(doc: &TagDoc, effect: TagId) -> Option<TagId> {
    let scenario = doc.tags().iter().find(|t| t.group.0 == *b"scnr").map(|t| t.id);
    let index = doc.reverse_index(scenario);
    let mut seen = BTreeSet::from([effect]);
    let mut next = VecDeque::from([effect]);
    while let Some(at) = next.pop_front() {
        for &(tag, _) in index.names(at) {
            if seen.insert(tag) {
                if doc.tag(tag).is_some_and(|t| doc.fits(t.group, &[FourCC(*b"obje")])) {
                    return Some(tag);
                }
                next.push_back(tag);
            }
        }
    }
    None
}

/// The moments an effect of `length` seconds is measured at: evenly over it,
/// and as each event starts, for a flash that is gone a frame later.
fn moments(read: &Effect, length: f32) -> Vec<f32> {
    let length = length.clamp(0.0, picture::SEARCH);
    let steps = ((length / preview::TICK).ceil() as usize).clamp(1, MOMENTS);
    let starts = read.timeline().into_iter().map(|[start, _]| start).filter(|start| *start <= length);
    (0..=steps).map(|n| length * n as f32 / steps as f32).chain(starts).collect()
}

/// The least box the particles of some draws are in, with their sprites.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Held(Option<([f32; 3], [f32; 3])>);

impl Held {
    /// Takes in what is seen of `draws`. A particle that is not read, or that
    /// has no size or is clear at that age, is not seen.
    fn take(&mut self, draws: &[Batch], systems: &HashMap<TagId, (u64, Got<render::System>)>) {
        for batch in draws {
            let Some((_, Ok(system))) = systems.get(&batch.particle) else { continue };
            for birth in &batch.births {
                let (size, alpha, _) = particle_ranges::evaluate(&system.definition, birth);
                let radius = size * batch.look.size;
                let seen = radius.is_finite() && radius > 0.0 && alpha * batch.look.alpha > 0.0;
                if !seen || birth.position.iter().any(|v| !v.is_finite()) {
                    continue;
                }
                let (low, high) = self.0.unwrap_or((birth.position, birth.position));
                self.0 = Some((
                    std::array::from_fn(|i| low[i].min(birth.position[i] - radius)),
                    std::array::from_fn(|i| high[i].max(birth.position[i] + radius)),
                ));
            }
        }
    }

    /// What it is looked round and from how far, so that all of it is in a
    /// picture `aspect` as wide as it is high, however it is turned.
    fn view(self, aspect: f32) -> Option<([f32; 3], f32)> {
        let (low, high) = self.0?;
        let centre = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
        let reach = (0..3).map(|i| ((high[i] - low[i]) * 0.5).powi(2)).sum::<f32>().sqrt();
        let half_view = ((render::FOV * 0.5).tan() * aspect.clamp(0.1, 1.0)).atan();
        let away = reach.max(LEAST) * ROOM / half_view.sin();
        Some((centre, away.clamp(AWAY[0], AWAY[1])))
    }
}

impl Film {
    /// Starts another tag paused where the burst is most visible.
    pub(super) fn follow(&mut self, app: &App, tag: TagId, open: Option<&Open>) {
        let now = (app.art_map(), tag);
        if self.of.as_ref() == Some(&now) {
            if let Some(open) = open {
                self.first = picture::first_burst(&open.read);
                if open.line.items.is_empty() {
                    if !self.from_manual {
                        (self.from, self.thing) = (None, None);
                    }
                    self.go(0.0);
                }
            }
            return;
        }
        if self.of.as_ref().is_some_and(|(map, _)| *map != now.0) {
            self.systems.clear();
            self.prints = (u64::MAX, HashMap::new());
            // Its path may be another picture's there.
            self.flat = None;
        }
        self.of = Some(now);
        self.from = open.filter(|o| !o.line.items.is_empty()).and_then(|_| fired_from(app.shown_tags(), tag));
        self.from_manual = false;
        self.thing = None;
        let read = open.map(|o| &o.read);
        self.first = read.and_then(picture::first_burst);
        (self.time, self.playing) = (read.and_then(picture::peak_burst).or(self.first).unwrap_or(0.0), false);
        self.fit();
        self.whole = true;
    }

    pub(super) fn play(&mut self, length: f32) {
        self.playing = !self.playing;
        if self.playing && self.time >= length {
            self.time = 0.0;
        }
    }

    /// Frames what is picked over its life, or all of it.
    pub(super) fn fit(&mut self) {
        (self.away, self.turn, self.centre, self.whole) = (None, TURN, [0.0; 3], false);
    }

    /// Where the effect is seen from to have all of what is `picked` in the
    /// picture over its life, or all there is when nothing is.
    fn over_its_life(&self, read: &Effect, muted: &BTreeSet<ItemId>, picked: &[ItemId], length: f32, aspect: f32) -> Option<([f32; 3], f32)> {
        let mut held = Held::default();
        for at in moments(read, length) {
            let mut some = dots(read, at, muted);
            some.retain(|d| picked.is_empty() || picked.contains(&item_of(d.event, d.system)));
            self.place(read, &mut some);
            held.take(&render::births_by_particle(read, &some, at), &self.systems);
        }
        held.view(aspect)
    }

    pub(super) fn again(&mut self) {
        (self.time, self.playing) = (0.0, true);
    }

    /// Goes to a time and stays there.
    pub(super) fn go(&mut self, at: f32) {
        (self.time, self.playing) = (at.max(0.0), false);
    }

    /// Stops the clock a tick of the game before or after where it is.
    pub(super) fn tick(&mut self, by: f32, length: f32) {
        let tick = effect_edit::TICK as f32;
        self.go((((self.time / tick).round() + by) * tick).min(length));
    }

    /// Moves the clock. Once a frame.
    pub(super) fn step(&mut self, seconds: f32, length: f32) {
        if !self.playing {
            return;
        }
        self.time += seconds.clamp(0.0, FRAME) * SPEEDS[self.speed.min(SPEEDS.len() - 1)].1;
        if self.time >= length {
            if self.repeat && length > 0.0 {
                self.time %= length;
            } else {
                (self.time, self.playing) = (length, false);
            }
        }
        crate::perf::keep_animating("effect plays");
    }

    /// The object it is fired from, once it is read.
    fn thing(&mut self, app: &mut App) -> Option<&Got<Thing>> {
        let from = self.from?;
        if self.thing.as_ref().is_none_or(|(of, _)| *of != from) {
            // The last one stays until this one is in.
            if let Some(got) = app.art_thing(from) {
                self.thing = Some((from, got));
            }
        }
        self.thing.as_ref().filter(|(of, _)| *of == from).map(|(_, got)| got)
    }

    pub(super) fn refresh_markers(&mut self, app: &mut App) {
        let _ = self.thing(app);
    }

    /// The markers of the object it is fired from.
    pub(super) fn markers(&self) -> Vec<String> {
        match (&self.thing, self.from) {
            (Some((of, Ok(thing))), Some(from)) if *of == from => {
                let mut names: Vec<String> = thing.markers.iter().map(|(name, _)| name.clone()).collect();
                names.sort();
                names.dedup();
                names
            }
            _ => Vec::new(),
        }
    }

    /// Puts `dots` where the object has their markers.
    fn place(&self, read: &Effect, dots: &mut [Dot]) {
        for dot in dots {
            let system = read.events.get(dot.event).and_then(|e| e.systems.iter().find(|s| s.index as usize == dot.system));
            if let Some(frame) = system.and_then(|s| self.frame(read, s)) {
                (dot.position, dot.velocity) = (frame.point(dot.position), frame.vector(dot.velocity));
            }
        }
    }

    /// Where `system` is on the object, or the way it goes.
    fn frame(&self, read: &Effect, system: &fx::System) -> Option<Matrix> {
        if let Some(way) = read.way(system) {
            let [forward, left, up] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| way.turned(v));
            return Some(Matrix { forward, left, up, ..Matrix::IDENTITY });
        }
        let name = read.locations.get(usize::try_from(system.location).ok()?)?;
        let (of, got) = self.thing.as_ref()?;
        let thing = got.as_ref().ok().filter(|_| Some(*of) == self.from)?;
        thing.markers.iter().find(|(marker, _)| marker == name).map(|(_, frame)| *frame)
    }

    /// Asks for `particles`. Whether any is not in yet, and why the game
    /// would not draw one.
    fn fetch(&mut self, app: &mut App, particles: Vec<TagId>) -> (bool, Option<(TagId, String)>) {
        let rev = app.shown_tags().rev();
        if self.prints.0 != rev {
            self.prints = (rev, HashMap::new());
        }
        let (mut busy, mut refused) = (false, None);
        for tag in particles {
            let now = *self.prints.1.entry(tag).or_insert_with(|| print(app.shown_tags(), tag));
            if self.systems.get(&tag).is_none_or(|(was, _)| *was != now) {
                match app.art_system(&(tag, now)) {
                    Some(got) => {
                        self.systems.insert(tag, (now, got));
                    }
                    None => busy = true,
                }
            }
            if let Some((_, Err(why))) = self.systems.get(&tag) {
                refused.get_or_insert_with(|| (tag, why.clone()));
            }
        }
        (busy, refused)
    }

    /// The picture, `size` in texels.
    fn paint(&mut self, gpu: &mut Gpu<'_>, camera: &frame_scene::RenderCamera, draws: &[Batch], size: [u32; 2]) {
        let dark = crate::theme::look_colour(t::DOCUMENT);
        let ground = if self.light { picture::LIGHT } else { [dark[0], dark[1], dark[2]].map(f64::from) };
        let mut key = vec![size[0], size[1], u32::from(self.grid)];
        key.extend(ground.map(|value| (value as f32).to_bits()));
        key.extend(camera.position.iter().chain(&camera.forward).map(|f| f.to_bits()));
        let tags = render::particles(draws);
        for tag in &tags {
            let print = self.systems.get(tag).map_or(0, |(print, _)| *print);
            key.extend([print as u32, (print >> 32) as u32]);
        }
        draws.iter().for_each(|b| b.key(&mut key));
        if self.face.as_ref().is_none_or(|f| f.stage.size() != size) {
            let stage = render::Stage::new(gpu.device, size);
            let kept = self.face.take().map(|f| f.id);
            let kept = kept.filter(|id| gpu.renderer.update_external_texture(*id, stage.colour_view()).is_ok());
            let id = kept.or_else(|| gpu.renderer.register_external_texture(stage.colour_view()).ok());
            self.face = id.map(|id| Face { stage, id });
            self.drawn = None;
        }
        let Some(face) = &mut self.face else { return };
        if self.drawn.as_ref() == Some(&key) {
            return;
        }
        for tag in &tags {
            if let Some((print, Ok(system))) = self.systems.get(tag)
                && let Err(why) = face.stage.prepare(gpu.device, gpu.queue, *print, system)
            {
                self.systems.insert(*tag, (*print, Err(why)));
            }
        }
        face.stage.draw_on(gpu.device, gpu.queue, camera, ground, draws, self.grid);
        self.drawn = Some(key);
    }

    /// The bitmap `tag` as a texture to lay flat, once it is in: all of it,
    /// or one `mark` of a sheet of them.
    fn flat(&mut self, app: &mut App, gpu: &mut Gpu<'_>, tag: TagId, mark: bool) -> Option<ExternalTextureId> {
        let path = app.shown_tags().tag(tag)?.name.clone();
        if self.flat.as_ref().is_none_or(|f| f.path != path) {
            let got = if mark { app.art_mark(&path)? } else { app.art_image(&path)? };
            if let Some(id) = self.flat.take().and_then(|f| f.id) {
                gpu.retire(id);
            }
            let view = got.ok().map(|image| native_render::gpu::texture(gpu.device, gpu.queue, &image, "studio effect bitmap"));
            let id = view.as_ref().and_then(|v| gpu.renderer.register_external_texture(v).ok());
            self.flat = Some(Flat { path, id, _view: view });
        }
        self.flat.as_ref().and_then(|f| f.id)
    }

    /// The picture in the room there is, with what is drawn over it.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, of: Of<'_>, length: f32) {
        let identity = cx.app.page_key(cx.page);
        if let Some(record) = cx.studio.tags.open_preview::<Restart>(cx.app, RESTART, &identity) {
            if record.turn.iter().chain(&record.centre).all(|v| v.is_finite())
                && record.away.is_none_or(|v| v.is_finite() && v > 0.0)
                && record.time.is_finite()
            {
                (self.turn, self.away, self.centre) = (record.turn, record.away, record.centre);
                self.go(record.time.clamp(0.0, length.max(0.0)));
            } else {
                cx.app.info(format!("Restart: {identity} dropped an invalid effect camera."));
            }
        }
        let ui = cx.ui;
        let room = cx.room;
        let area = Area::here(ui, room);
        let size = texels(ui.io().display_framebuffer_scale(), room);
        let aspect = room[0] / room[1].max(1.0);
        let missing = self.thing(cx.app).and_then(|got| got.as_ref().err().cloned());
        let none = BTreeSet::new();
        let read = match of {
            Of::Effect { open, muted, .. } => Some((&open.read, muted)),
            Of::Within(read) => Some((read, &none)),
            _ => None,
        };
        let mut over: Vec<Seg> = Vec::new();
        let mut faces: Vec<Over> = Vec::new();
        let some = read.map(|(read, muted)| {
            let mut some = dots(read, self.time, muted);
            self.place(read, &mut some);
            some
        });
        let mut draws = read.zip(some.as_deref()).map_or_else(Vec::new, |((read, _), some)| {
            render::births_by_particle(read, some, self.time)
        });
        let strip = if let Of::Particle(tag, p) = of {
            let spacing = picture::alone_spacing(p);
            draws = vec![Batch { particle: tag, look: Look::ONE, births: render::strip(picture::ALONE, picture::ALONE_LIFE, spacing) }];
            Some(spacing)
        } else {
            None
        };
        let (mut busy, refused) = self.fetch(cx.app, render::particles(&draws));
        let away = match (self.away, read, of) {
            (Some(away), ..) => away,
            (None, Some((read, muted)), _) => {
                // What comes later in it has to be in too, to know its size.
                busy |= self.fetch(cx.app, sent(read)).0;
                let placed = self.from.is_none() || self.thing.as_ref().is_some_and(|(of, _)| Some(*of) == self.from);
                let ready = !busy && placed;
                let picked = match of {
                    Of::Effect { picked, .. } if !self.whole => picked,
                    _ => &[],
                };
                let all = if ready {
                    // One that is picked and is no particle has nothing to frame.
                    self.over_its_life(read, muted, picked, length, aspect).or_else(|| self.over_its_life(read, muted, &[], length, aspect))
                } else {
                    // What is in, till the rest is.
                    let mut now = Held::default();
                    now.take(&draws, &self.systems);
                    now.view(aspect)
                };
                if let Some((centre, away)) = all {
                    self.centre = centre;
                    if ready {
                        self.away = Some(away);
                    }
                    away
                } else {
                    // Nothing of it is ever seen: that is not measured again.
                    if ready && !sent(read).is_empty() {
                        self.away = Some(picture::DISTANCE);
                    }
                    picture::DISTANCE
                }
            }
            // From there on it stays, so that another size is seen as one.
            (None, None, Of::Decal(d)) => *self.away.insert(lines::decal_radius(d) * 3.4),
            (None, None, Of::Light(l)) => *self.away.insert(lines::light_reach(l) * 2.6),
            _ => picture::DISTANCE,
        };
        let view = View { turn: self.turn, centre: self.centre, away, aspect };
        let camera = if let Some(spacing) = strip {
            render::strip_camera(picture::ALONE, spacing, size)
        } else {
            let mut camera = render::orbit_camera(self.turn[0], self.turn[1], away, size);
            camera.position = [0, 1, 2].map(|i| camera.position[i] + self.centre[i]);
            camera
        };
        self.count = draws.iter().map(|batch| batch.births.len()).sum();
        if let (Some((read, _)), Some(some)) = (read, &some) {
            if self.show & PATHS != 0 {
                over.extend(some.iter().map(lines::path));
            }
            if self.show & BOX != 0 {
                over.extend(lines::boxed(some.iter().map(|d| d.position), t::GOLD));
            }
            if self.show & STARTS != 0 {
                let picked = if let Of::Effect { picked, .. } = of { picked } else { &[] };
                self.starts(read, picked, &mut over);
            }
        }
        match of {
            Of::Decal(d) => {
                let id = self.flat(cx.app, cx.gpu, d.bitmap, true);
                let ink = lines::between(d.colour_lower, d.colour_upper, d.opacity(self.time));
                if let (Some(id), Some(corners)) = (id, lines::flat(&view, lines::decal_radius(d))) {
                    faces.push(Over::Face { picture: id.texture_id(), corners, ink });
                }
                over.extend(lines::square(lines::decal_radius(d), t::DIM));
            }
            Of::Lens(l) => {
                let id = self.flat(cx.app, cx.gpu, l.bitmap, false);
                lines::flare(l, aspect, id.map(|id| id.texture_id()), &mut faces);
            }
            Of::Light(l) => over.extend(lines::light(l)),
            _ => {}
        }
        if self.show & GROUND != 0 && !matches!(of, Of::Particle(..) | Of::Lens(_) | Of::Decal(_)) {
            over.extend(lines::ground());
        }
        if self.show & FIGURE != 0 && !matches!(of, Of::Particle(..) | Of::Lens(_)) {
            over.extend(lines::figure());
        }
        if self.show & BOX != 0
            && let Some((_, Ok(thing))) = self.thing.as_ref().filter(|(of, _)| Some(*of) == self.from)
            && let Some((min, max)) = thing.bounds
        {
            over.extend(lines::boxed([min, max].into_iter(), t::DIM));
        }

        self.paint(cx.gpu, &camera, &draws, size);
        faces.extend(over.iter().filter_map(|seg| view.line(seg)));
        if let Some(spacing) = strip {
            faces.push(lines::strip_at(self.time, spacing, aspect));
        }
        let tip = Tip::new("The effect", "Drag to turn it, wheel to go nearer").key(Bound::Own("F"));
        let picture = self.face.as_ref().map(|f| f.id.texture_id());
        let stage = Stage { id: "effect-stage", tip, picture, icon: Icon::Effect, words: "", busy };
        // A particle alone and a flare are seen from one side.
        let flies = !matches!(of, Of::Particle(..) | Of::Lens(_));
        let Some(hit) = area.draw(ui, |area| {
            stage.show_as(ui, area.size(), &faces, flies.then_some(Does { slides: true, picked: Some("Frames it here") }))
        }) else { return };
        if hit.moved() {
            // Only the picture itself shows it.
            crate::ui::kit::touch::acted("turn");
            self.centre = view.slid(hit.slid.map(|v| v / room[1].max(1.0)));
            self.turn = [self.turn[0] - hit.turn[0], (self.turn[1] + hit.turn[1]).clamp(-STEEP, STEEP)];
            self.away = Some((away / hit.nearer).clamp(AWAY[0], AWAY[1]));
        }
        if hit.picked {
            crate::ui::kit::touch::acted("fit");
            self.fit();
        }
        self.keys(ui, length);
        self.said(cx, area, away, of, missing.as_deref(), refused);
        cx.studio.tags.keep_preview(RESTART, &Restart {
            turn: self.turn,
            away: self.away,
            centre: self.centre,
            time: self.time,
        });
    }

    /// The shape each source sends its particles from; those picked are
    /// brighter.
    fn starts(&self, read: &Effect, picked: &[ItemId], over: &mut Vec<Seg>) {
        for (n, event) in read.events.iter().enumerate() {
            for system in &event.systems {
                let ink = if picked.contains(&item_of(n, system.index as usize)) { t::LINK } else { t::DIM };
                let frame = self.frame(read, system);
                for emitter in &system.emitters {
                    over.extend(lines::shape(emitter).into_iter().map(|ends| {
                        let [from, to] = ends.map(|p| frame.map_or(p, |f| f.point(p)));
                        Seg { from, to, ink }
                    }));
                }
            }
        }
    }

    /// The keys over the picture; the Timeline has its own.
    fn keys(&mut self, ui: &Ui, length: f32) {
        if !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) || ui.io().want_text_input() {
            return;
        }
        if ui.is_key_pressed(Key::Space) {
            self.play(length);
        }
        if ui.is_key_pressed(Key::Home) {
            self.go(0.0);
        }
        if ui.is_key_pressed(Key::F) {
            self.fit();
        }
    }

    /// The time, the count and how far off it is, on glass at the foot; over
    /// them what keeps something from being seen. A decal and a light say how
    /// big they are, since the picture is framed to them when it opens.
    fn said(&mut self, cx: &mut Cx<'_, '_>, area: Area, away: f32, of: Of<'_>, missing: Option<&str>, refused: Option<(TagId, String)>) {
        let ui = cx.ui;
        let mut notes = Dock::new(ui, area.pad(Pad::all(space::EDGE)));
        notes.gap(space::ICON);
        let time = format!("{:.3} s", self.time);
        let count = if self.count == 1 { "1 particle".to_owned() } else { format!("{} particles", self.count) };
        let from = format!("Seen from {away:.1} units");
        let ink = if self.count >= MAX_PARTICLES { t::GOLD } else { t::DIM };
        let counts = matches!(of, Of::Effect { .. } | Of::Within(_));
        let big = match of {
            Of::Decal(d) => Some(d.radius[0].max(d.radius[1]))
                .filter(|r| r.is_finite() && *r > 0.0)
                .map(|r| format!("{:.2} units across", r * 2.0)),
            Of::Light(l) => Some(format!("Reaches {:.1} units", lines::light_reach(l))),
            _ => None,
        };
        let mut parts = vec![(time.as_str(), t::TEXT)];
        if let Some(big) = &big {
            parts.push((big.as_str(), t::DIM));
        }
        if counts {
            parts.extend([(count.as_str(), ink), (from.as_str(), t::DIM)]);
        }
        let facts = notes.cut(Edge::Bottom, Len::Is(size::TOOL));
        facts.overlay(ui, |area| on_glass(ui, "effect-facts", area.corners().0, None, &parts));
        let first = self.first.filter(|first| counts && self.count == 0 && !self.playing && self.time < *first);
        if let Some(first) = first {
            let words = format!("Starts after {first:.2} s");
            let note = notes.cut(Edge::Bottom, Len::Is(size::TOOL));
            let mut row = Dock::new(ui, note);
            row.gap(space::WORD);
            let width = ui.calc_text_size(&words)[0].ceil() + size::ICON + space::ICON + 2.0 * space::EDGE;
            let message = row.cut(Edge::Left, Len::Is(width));
            message.overlay(ui, |area| on_glass(ui, "effect-starts", area.corners().0, Some(Level::Info), &[(&words, t::TEXT)]));
            let go = Button::new("effect-go", "Go there", "Puts the clock where the first of it is seen");
            row.rest().stick(Stick::Left, [go.natural(ui), size::BUTTON]).overlay(ui, |area| {
                if go.width(area.width()).show(ui) {
                    self.go(first);
                }
            });
        }
        if let Some((tag, why)) = refused {
            let doc = cx.app.shown_tags();
            let name = doc.tag(tag).map_or_else(String::new, |t| leaf(&t.name).to_owned());
            let note = notes.cut(Edge::Bottom, Len::Is(size::TOOL));
            note.overlay(ui, |area| {
                on_glass(ui, "effect-refused", area.corners().0, Some(Level::Warning), &[(&format!("{name} is not drawn"), t::TEXT), (&why, t::DIM)]);
            });
        }
        if let Some(why) = missing {
            let note = notes.cut(Edge::Bottom, Len::Is(size::TOOL));
            note.overlay(ui, |area| {
                on_glass(ui, "effect-no-thing", area.corners().0, Some(Level::Warning), &[("What it is fired from does not open", t::TEXT), (why, t::DIM)]);
            });
        }
    }

    // ------------------------------------------------------------- the bars

    /// To the start, play and repeat, at the cursor. `on` names whose.
    pub(super) fn transport(&mut self, ui: &Ui, on: &str, length: f32, off: Option<&str>) {
        use crate::ui::kit::bar;
        if Tool::new(&format!("{on}-start"), Icon::ToStart, "To the start", "Puts the clock back at nought").key(Bound::Own("Home")).off(off).show(ui) {
            self.go(0.0);
        }
        bar::next(ui);
        let (icon, name) = if self.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if Tool::new(&format!("{on}-play"), icon, name, "Runs it from here").key(Bound::Own("Space")).off(off).show(ui) {
            self.play(length);
        }
        bar::next(ui);
        if Tool::new(&format!("{on}-repeat"), Icon::Repeat, "Repeat", "Starts it again at the end").switch(self.repeat).off(off).show(ui) {
            self.repeat = !self.repeat;
        }
    }

    /// What it is fired from, `width` wide at the cursor.
    pub(super) fn fired_from(&mut self, ui: &Ui, app: &App, width: f32) {
        let doc = app.shown_tags();
        let current = self.from.and_then(|id| doc.tag(id));
        let shown = current.map_or("Nothing", |t| leaf(&t.name));
        let icon = current.map_or(Icon::Crate, |t| crate::ui::tags::class::icon(t.group));
        let tip = Tip::new("Fired from", "The object it plays on: each part of it starts where the object has its marker");
        let (from, typed) = (&mut self.from, &mut self.typed);
        let mut to = None;
        Combo::new("effect-from", tip, shown, width).bar().icon(icon).list(ui, || {
            if MenuRow::new("effect-from-none", "Nothing").does("It plays in an empty place").check(from.is_none()).show(ui) {
                to = Some(None);
                ui.close_current_popup();
            }
            menu::group(ui, "An object of the level");
            to = objects(ui, app, typed, *from).map(Some).or(to);
        });
        if let Some(to) = to {
            self.from_manual = true;
            (*from, self.away, self.whole) = (to, None, true);
        }
    }

    /// What is drawn over it.
    pub(super) fn shows(&mut self, ui: &Ui, width: f32, more: impl FnOnce()) {
        let tip = Tip::new("Show", "What is drawn over the picture to help you see it");
        let show = &mut self.show;
        Combo::new("effect-show", tip, "Show", width).bar().list(ui, || {
            if MenuRow::from_label("Grid###effect-backdrop").does("Draw a perspective grid behind the effect").check(self.grid).show(ui) {
                self.grid = !self.grid;
            }
            if MenuRow::from_label("Light background###effect-ground").does("Show the effect against a light background").check(self.light).show(ui) {
                self.light = !self.light;
            }
            menu::rule(ui);
            for (n, (words, does)) in SHOW.into_iter().enumerate() {
                if MenuRow::new(&format!("effect-show-{n}"), words).does(does).check(*show & (1 << n) != 0).show(ui) {
                    *show ^= 1 << n;
                }
            }
            more();
        });
    }

    pub(super) fn speeds(&mut self, ui: &Ui, width: f32) {
        let names = SPEEDS.map(|(name, _)| name);
        let tip = Tip::new("Speed", "How fast the clock runs here. The game keeps its own");
        if let Some(n) = Combo::new("effect-speed", tip, names[self.speed.min(names.len() - 1)], width).bar().choose(ui, &names, self.speed) {
            self.speed = n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_keeps_its_size_while_an_edge_moves_a_point() {
        assert_eq!(texels([2.0; 2], [300.0, 240.0]), [608, 480]);
        assert_eq!(texels([2.0; 2], [300.4, 240.0]), texels([2.0; 2], [303.0, 240.0]));
        assert_eq!(texels([2.0; 2], [0.0, 3000.0]), [16, 4096]);
        assert_eq!(texels([0.0; 2], [320.0, 16.0]), [320, 16], "a screen that says nothing has one to a point");
    }

    #[test]
    fn the_clock_stops_or_starts_again_at_the_end() {
        let mut film = Film { repeat: false, speed: 3, ..Film::default() };
        film.play(1.0);
        for _ in 0..30 {
            film.step(0.05, 1.0);
        }
        assert_eq!((film.time, film.playing), (1.0, false));
        film.play(1.0);
        assert_eq!((film.time, film.playing), (0.0, true), "from the end it plays from the start");
        film.repeat = true;
        for _ in 0..30 {
            film.step(0.05, 1.0);
        }
        assert!(film.playing && film.time < 1.0);
        film.go(-1.0);
        assert_eq!((film.time, film.playing), (0.0, false));
    }

    const EMBER: TagId = TagId(0xe100_0001);

    /// A number that stays as it is, as an emitter keeps it.
    fn still(offset: u32, value: f32) -> fx::Prop {
        let mut data = vec![1u8, 0, 0, 0];
        data.extend([value, value].map(f32::to_le_bytes).concat());
        data.extend([0; 16]);
        let function = tags::effects::function::Function::parse(&data).map_err(|e| e.to_string());
        let record = tags::effects::Property { input: 0, range_input: 0, output_modifier: 0, modifier_input: -1, data };
        fx::Prop { element: Vec::new(), offset, name: "still", record, function }
    }

    /// A source of embers that go one way at `speed` for a second, one a
    /// tick while its event lasts.
    fn source(index: u32, speed: f32) -> fx::System {
        let props = [(0x08, 1.0), (0x18, 1.0), (0x28, speed), (0x7c, 0.0), (0x8c, 0.0)];
        let emitter = fx::Emitter {
            index: 0,
            element: Vec::new(),
            movement: TagId::NULL,
            shape: 0,
            offset: [0.0; 3],
            direction: [0.0; 2],
            props: props.map(|(offset, value)| still(offset, value)).to_vec(),
        };
        fx::System { index, element: Vec::new(), particle: EMBER, location: -1, environment: 0, emitters: vec![emitter] }
    }

    fn event(index: u32, systems: Vec<fx::System>) -> fx::Event {
        fx::Event {
            index,
            element: Vec::new(),
            skip_fraction: 0.0,
            delay: [0.0; 2],
            duration: [1.0; 2],
            parts: Vec::new(),
            beams: 0,
            accelerations: 0,
            systems,
        }
    }

    /// A film with the ember in, a tenth of a unit across from its middle.
    fn with_ember() -> Film {
        use native_render::particle_system::{Definition, Property};
        let definition = Definition {
            size_scale: 1.0,
            tint: [1.0; 4],
            alpha: Property::constant(1.0),
            size: Property::constant(0.1),
            ..Definition::blank()
        };
        let ember = render::System {
            particle: EMBER,
            definition,
            sprites: Vec::new(),
            blend: native_render::particle_compute::Blend::Additive,
            template: "",
            bitmap: TagId::NULL,
            image: native_render::gpu::Image::solid([255; 4]),
        };
        Film { systems: HashMap::from([(EMBER, (0, Ok(ember)))]), ..Film::default() }
    }

    #[test]
    fn an_effect_opens_with_all_of_it_in_the_picture_for_its_whole_life() {
        // A slow burst, then a jet that goes sixteen times as far.
        let read = Effect {
            locations: Vec::new(),
            loop_start_event: -1,
            looping_sound: TagId::NULL,
            events: vec![event(0, vec![source(0, 0.5)]), event(1, vec![source(0, 8.0)])],
        };
        let film = with_ember();
        let (none, length) = (BTreeSet::new(), 3.0);
        assert!(moments(&read, length).contains(&1.0), "the start of each event is one of them");
        assert_eq!(sent(&read), [EMBER]);

        let kept = |view: ([f32; 3], f32), turn: [f32; 2], aspect: f32| {
            let view = View { turn, centre: view.0, away: view.1, aspect };
            (0..=90).all(|tick| {
                dots(&read, tick as f32 * preview::TICK, &none).iter().all(|dot| {
                    let on = Seg { from: dot.position, to: dot.position, ink: t::DIM };
                    matches!(view.line(&on), Some(Over::Line { from, .. }) if from.iter().all(|v| (0.0..=1.0).contains(v)))
                })
            })
        };
        for aspect in [2.0, 1.0, 0.5] {
            let whole = film.over_its_life(&read, &none, &[], length, aspect).unwrap();
            for turn in [TURN, [0.0, 0.0], [std::f32::consts::FRAC_PI_2, 0.0], [2.5, -STEEP]] {
                assert!(kept(whole, turn, aspect), "{aspect} {turn:?}: {whole:?}");
            }
            // The first source alone is nearer, and the jet is not in it.
            let slow = film.over_its_life(&read, &none, &[item_of(0, 0)], length, aspect).unwrap();
            assert!(slow.1 < whole.1 * 0.25, "{slow:?} {whole:?}");
            assert!(!kept(slow, [std::f32::consts::FRAC_PI_2, 0.0], aspect));
        }
        // What is off is not made room for.
        let off = BTreeSet::from([item_of(1, 0)]);
        assert_eq!(
            film.over_its_life(&read, &off, &[], length, 1.0),
            film.over_its_life(&read, &none, &[item_of(0, 0)], length, 1.0),
        );
        // One the game would not draw holds nothing.
        assert_eq!(Film::default().over_its_life(&read, &none, &[], length, 1.0), None);
    }
}
