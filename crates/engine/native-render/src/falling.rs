//! What falls through a level's air: rain, snow and ash, and its lightning
//! (docs/engine/native-render/post/weather.md). The shader is `falling.wgsl`.
//!
//! Whoever loads a level puts its weather here ([`set`]), in this module's own
//! words, so the engine knows no file format. With none put, and always under
//! Retail, nothing is drawn and nothing is made ([`drawn_with`]). A frame that
//! draws this leaves the original's sheets out, whatever this has to draw
//! ([`stands_in`]): a level never has both.
//!
//! Nothing is stored for a drop. Where one is comes from its number, the clock
//! and the eye: a box round the eye is full of them, and one that leaves by a
//! side comes in at the other ([`place`]).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use frame_scene::SceneId;
use frame_types::{Mat4, RenderCamera};

use crate::frame_graph::targets::COLOUR_FORMAT;
use crate::lightning::{Storm, Strike};
use crate::mist::{Lamp, Light};

mod roofs;

pub use roofs::{Cover, Roofs};

/// The file that takes the place of `falling.wgsl` in the running game
/// ([`crate::native_reload`]).
pub const FILE: &str = "falling.wgsl";
/// The most drops, flakes and ashes a view draws, all together, and the most
/// where it is drawn the cheaper way ([`Falling::fast`]).
pub const MOST: u32 = 16_384;
pub const FAST_MOST: u32 = 8_192;
/// The share of them in the box next to the eye. The rest are in the wider one.
const NEXT: f32 = 0.4;
/// How wide the two boxes are, in world units.
pub const BOXES: [f32; 2] = [8.0, 24.0];
/// How far before the eye a box stands, of its width.
const AHEAD: f32 = 0.35;
/// Sheets each way over the ground past the boxes, and the cheaper way.
const SHEETS: u32 = 3;
const FAST_SHEETS: u32 = 2;
/// The most lamps that light what falls.
const LAMPS: usize = 8;
/// Things of one kind fall at so many speeds, so that they are no one sheet.
const PACES: [f32; 4] = [0.82, 0.94, 1.06, 1.2];
/// A sheet's pattern comes again after so many of its cells.
const REPEATS: f64 = 256.0;
/// A bolt is drawn for a strike this near.
const BOLT: f32 = 700.0;
/// Pieces of a bolt and of its branches (`falling.wgsl`).
const BOLT_PIECES: u32 = 24 + 4 * 8;
/// The stored depth from which a pixel is sky.
const SKY_DEPTH: f32 = 0.999;
/// A strike of full daylight, linear, on what is in the air near it.
const FLASH: [f32; 3] = [3.2, 3.5, 4.2];
/// The most it brightens what one sees of the level: this many times over.
const FLASH_ON_LEVEL: f32 = 1.4;
/// The game stands still when its tick has not moved for so long.
const STILL: f64 = 0.2;

/// The label of the pass, whose draws are blended over the scene.
pub const LABEL: &str = "Weather composite";

/// What falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rain,
    Snow,
    Ash,
}

pub const KINDS: [Kind; 3] = [Kind::Rain, Kind::Snow, Kind::Ash];

/// One kind of it at a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fall {
    /// 0 is none and 1 as heavy as it gets.
    pub amount: f32,
    /// World units a second down.
    pub speed: f32,
    /// How long a drop is drawn, or how wide a flake or an ash is.
    pub size: f32,
    /// How much of the wind's speed it takes, 0 to 1.
    pub taken: f32,
}

impl Fall {
    fn falls(&self) -> bool {
        self.amount > 0.0 && self.size > 0.0 && [self.amount, self.speed, self.size, self.taken].iter().all(|v| v.is_finite())
    }
}

/// The wind over the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wind {
    /// World units a second along x and y.
    pub blows: [f32; 2],
    /// How uneven it is, 0 to 1.
    pub gusts: f32,
}

impl Wind {
    /// How strong it is of its mean at a moment.
    pub fn gust(&self, seconds: f64) -> f32 {
        let thrown: f64 = GUSTS.iter().map(|(share, pace)| share * (seconds * pace).sin()).sum();
        1.0 + self.gusts.clamp(0.0, 1.0) * thrown as f32
    }

    /// The seconds of even wind that `seconds` of this one blow things as far
    /// as: the sum of [`Self::gust`] from the start.
    fn blown(&self, seconds: f64) -> f64 {
        let gone: f64 = GUSTS.iter().map(|(share, pace)| share * (1.0 - (seconds * pace).cos()) / pace).sum();
        seconds + f64::from(self.gusts.clamp(0.0, 1.0)) * gone
    }
}

/// The gusts, each its share and how fast it comes and goes.
const GUSTS: [(f64, f64); 3] = [(0.5, 0.43), (0.3, 1.07), (0.2, 2.31)];

/// How far one sees, as the level's own fog has it: what falls is hidden by it
/// too.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Haze {
    pub starts: f32,
    pub full: f32,
    /// How much it hides there, 0 to 1.
    pub thickest: f32,
}

/// The weather of a level at a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub rain: Fall,
    pub snow: Fall,
    pub ash: Fall,
    pub wind: Wind,
    /// The colour what falls is lit, linear; none is as it is. A warm one
    /// makes embers of some of the ash.
    pub tint: Option<[f32; 3]>,
    pub storm: Option<Storm>,
    pub haze: Haze,
}

impl Weather {
    fn of(&self, kind: Kind) -> &Fall {
        match kind {
            Kind::Rain => &self.rain,
            Kind::Snow => &self.snow,
            Kind::Ash => &self.ash,
        }
    }

    /// Whether there is anything to draw of it, now or when it strikes.
    pub fn draws(&self) -> bool {
        KINDS.iter().any(|k| self.of(*k).falls()) || self.storm.is_some_and(|s| s.usable())
    }
}

/// What a view draws. An editor's view makes one; the game's is [`set`].
#[derive(Clone, Debug, Default)]
pub struct Level {
    pub weather: Weather,
    pub roofs: Option<Arc<Roofs>>,
    pub lamps: Arc<[Lamp]>,
    /// It falls only where the level's own weather does: a view with none of
    /// the original's sheets in its scene has none of this. For a weather
    /// taken from the level's own tag.
    pub by_place: bool,
    /// The seconds it is seen at, for an editor's picture; none is the game's
    /// own clock.
    pub seconds: Option<f64>,
    /// The frame of the game it is drawn in, whose own lights shine on it too.
    frame: Option<SceneId>,
}

impl Level {
    /// `weather` over a level with `roofs`, lit by its `lamps`.
    pub fn new(weather: Weather, roofs: Option<Arc<Roofs>>, lamps: impl IntoIterator<Item = Lamp>) -> Self {
        Self { weather, roofs, lamps: lamps.into_iter().filter(Lamp::usable).collect(), ..Self::default() }
    }

    /// The same that falls only where the level's own weather does.
    pub fn by_place(self) -> Self {
        Self { by_place: true, ..self }
    }

    /// The same as it is so many seconds in, for a picture with no game.
    pub fn at(self, seconds: f64) -> Self {
        Self { seconds: Some(seconds), ..self }
    }

    /// The light `light` of the view as its things have it. No light shines on
    /// the flakes of a level's own snow in the original, which are white; ours
    /// are as bright, or the hour's dim sky makes dark specks of them before
    /// the level's bright one.
    fn lit(&self, light: Light) -> Light {
        if !self.by_place || !self.weather.snow.falls() {
            return light;
        }
        Light { light: [0.0; 3], sky: OWN_SNOW, ground: OWN_SNOW, day: 1.0, ..light }
    }

    /// The clock its lightning goes by: the game's tick, the same for everyone
    /// in a game.
    fn clock(&self) -> f64 {
        self.seconds.unwrap_or_else(|| f64::from(crate::sun_live::noted_tick()) / f64::from(crate::sun_live::TICKS_PER_SECOND))
    }

    /// The strikes seen now, and how bright each is.
    fn struck(&self) -> Struck {
        let soft = softened();
        let seen = self.weather.storm.filter(Storm::usable).map(|s| s.seen(self.clock(), soft));
        Struck(seen.unwrap_or_default())
    }

    /// The light strikes give now to what is in the air, linear: the mist and
    /// the clouds near the ground take it as the sky's.
    pub fn flash(&self) -> [f32; 3] {
        self.struck().light()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Struck([Option<(Strike, f32)>; crate::lightning::AT_ONCE]);

impl Struck {
    /// How bright they are together where they are seen from, of daylight.
    fn bright(&self) -> f32 {
        self.0.iter().flatten().map(|(s, glow)| glow * s.reaches()).sum::<f32>().min(1.0)
    }

    fn light(&self) -> [f32; 3] {
        let bright = self.bright();
        FLASH.map(|v| v * bright)
    }

    /// The brightest.
    fn first(&self) -> Option<(Strike, f32)> {
        self.0.iter().flatten().copied().max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// The even light on a level's own snow, linear: a flake of it is shown at
/// three quarters of white and more.
const OWN_SNOW: [f32; 3] = [0.6; 3];

static LEVEL: Mutex<Option<Level>> = Mutex::new(None);
static STANDS_IN: AtomicBool = AtomicBool::new(false);
static SOFTENED: AtomicBool = AtomicBool::new(false);

/// Puts the game's weather in force; `None` leaves the level the original's.
pub fn set(level: Option<Level>) {
    *LEVEL.lock().unwrap_or_else(|e| e.into_inner()) = level;
}

/// Softens the flashes of lightning, for people who cannot take them: each
/// swells and goes once and is a quarter as bright.
pub fn soften_flashes(on: bool) {
    SOFTENED.store(on, Ordering::Relaxed);
}

pub fn softened() -> bool {
    SOFTENED.load(Ordering::Relaxed)
}

/// The game's weather for `frame` drawn with `options`: `None` when none is
/// put, and always under Retail, which draws the original's.
pub fn drawn_with(options: &crate::RenderOptions, frame: SceneId) -> Option<Level> {
    let level = drawn(options, LEVEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref())?;
    Some(Level { frame: Some(frame), ..level })
}

fn drawn(options: &crate::RenderOptions, level: Option<&Level>) -> Option<Level> {
    level.filter(|_| options.lighting != crate::lighting::Lighting::Retail).cloned()
}

/// Says whether the frame drawn now has this weather, for [`stands_in`].
pub fn note_drawn(on: bool) {
    STANDS_IN.store(on, Ordering::Relaxed);
}

/// Whether the frame drawn now has this weather in place of the original's
/// sheets, which are then left out.
pub fn stands_in() -> bool {
    STANDS_IN.load(Ordering::Relaxed)
}

/// Whether the original's sheets are drawn: the `pass.weather` toggle is on
/// and nothing stands in for them.
pub fn plates_drawn() -> bool {
    crate::passes::drawn(crate::passes::Pass::Weather) && !stands_in()
}

/// The clock on the wall in seconds, held for the stereo draw `draw` so that
/// both its eyes have one ([`crate::clouds::clock`] is held the same way).
pub fn wall(draw: Option<u64>) -> f64 {
    struct Held {
        start: Option<timeline::host_clock::Instant>,
        draw: Option<u64>,
        now: f64,
    }
    static HELD: Mutex<Held> = Mutex::new(Held { start: None, draw: None, now: 0.0 });
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if draw.is_some() && draw == held.draw {
        return held.now;
    }
    let now = timeline::host_clock::Instant::now();
    let start = *held.start.get_or_insert(now);
    held.now = now.saturating_duration_since(start).as_secs_f64();
    held.draw = draw;
    held.now
}

/// How far the air has carried each kind since the start.
type Moved = [[f64; 3]; 3];

/// The game's, from one frame to the next. Two eyes and four views of one
/// frame have one clock, so they see the same drops.
#[derive(Clone, Copy, Debug)]
struct Motion {
    moved: Moved,
    seconds: f64,
    tick: u32,
    /// How long the tick has stood.
    stood: f64,
}

static MOTION: Mutex<Motion> = Mutex::new(Motion { moved: [[0.0; 3]; 3], seconds: 0.0, tick: 0, stood: 0.0 });

impl Motion {
    /// On to `seconds` of the clock on the wall, the game at `tick`.
    fn step(&mut self, weather: &Weather, seconds: f64, tick: u32) -> Moved {
        let gone = seconds - self.seconds;
        self.seconds = seconds;
        self.stood = if tick == self.tick { self.stood + gone.max(0.0) } else { 0.0 };
        self.tick = tick;
        // A pause and a stall do not throw the air about.
        if gone <= 0.0 || gone > 0.5 || self.stood > STILL {
            return self.moved;
        }
        let gust = f64::from(weather.wind.gust(seconds));
        for (moved, kind) in self.moved.iter_mut().zip(KINDS) {
            let fall = weather.of(kind);
            for (moved, blows) in moved.iter_mut().zip(weather.wind.blows) {
                *moved += f64::from(blows * fall.taken) * gust * gone;
            }
            moved[2] -= f64::from(fall.speed) * gone;
        }
        self.moved
    }
}

/// The same for a picture that says its own seconds: the same seconds always
/// have the same drops.
fn moved_at(weather: &Weather, seconds: f64) -> Moved {
    let blown = weather.wind.blown(seconds);
    KINDS.map(|kind| {
        let fall = weather.of(kind);
        let [x, y] = weather.wind.blows.map(|v| f64::from(v * fall.taken) * blown);
        [x, y, -f64::from(fall.speed) * seconds]
    })
}

/// Where the thing thrown at `at` (0 to 1 each way) of a box is, as the shader
/// has it: `corner` is the box's lowest corner, `side` its width and `carried`
/// what [`carried`] gives for that corner. A place in the world stays where it
/// is as the box moves with the eye, until the box's side passes it.
pub fn place(at: [f32; 3], corner: [f32; 3], side: f32, carried: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| corner[i] + side * (at[i] + carried[i]).rem_euclid(1.0))
}

/// How far the air has carried things in a box of width `side` whose lowest
/// corner is `corner`, in boxes, 0 to 1.
pub fn carried(moved: [f64; 3], corner: [f32; 3], side: f32) -> [f32; 3] {
    let side = f64::from(side);
    std::array::from_fn(|i| ((moved[i] - f64::from(corner[i])).rem_euclid(side) / side) as f32)
}

/// The lowest corner of a box of width `side` for an eye.
pub fn corner(camera: &RenderCamera, side: f32) -> [f32; 3] {
    std::array::from_fn(|i| camera.position[i] + camera.forward[i] * AHEAD * side - side * 0.5)
}

/// A kind as the shader reads it (`falling.wgsl`, `Kind`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct KindRow {
    /// What is [`carried`] at each pace, in the near box and the wide one.
    carried: [[[f32; 4]; 4]; 2],
    /// The way it goes, world units a second; its size.
    goes: [f32; 4],
    /// The share of the light it gives back, linear; how much of it hides
    /// what is behind it.
    colour: [f32; 4],
    /// How far the sheets are carried, within their repeat.
    sheet: [f32; 4],
    /// A sheet's cell across and up; the amount; the share that are embers.
    cell: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct LampRow {
    at: [f32; 4],
    colour: [f32; 4],
}

/// The block the shader reads (`falling.wgsl`, `Params`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Params {
    clip: Mat4,
    eye: [f32; 4],
    ray0: [f32; 4],
    ray_x: [f32; 4],
    ray_y: [f32; 4],
    rect: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    sun: [f32; 4],
    light: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    flash: [f32; 4],
    strike: [f32; 4],
    bolt: [f32; 4],
    tint: [f32; 4],
    haze: [f32; 4],
    roof: [f32; 4],
    corners: [[f32; 4]; 2],
    kinds: [KindRow; 3],
    lamps: [LampRow; LAMPS],
}

fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.map(|x| x / l)
}

/// Whether a tint is that of a fire.
fn warm(tint: [f32; 3]) -> bool {
    tint[0] > 0.05 && tint[0] > 1.6 * tint[2]
}

/// How a kind looks: the light it gives back, how much of one hides what is
/// behind it, and a sheet's cell.
fn looks(kind: Kind) -> ([f32; 3], f32, [f32; 2]) {
    match kind {
        Kind::Rain => ([0.72, 0.76, 0.8], 0.4, [0.4, 1.6]),
        Kind::Snow => ([0.95, 0.96, 0.98], 0.9, [0.55, 0.55]),
        Kind::Ash => ([0.16, 0.15, 0.14], 0.85, [0.8, 0.8]),
    }
}

impl KindRow {
    fn of(weather: &Weather, kind: Kind, moved: [f64; 3], corners: &[[f32; 3]; 2], gust: f32) -> Self {
        let fall = weather.of(kind);
        let (colour, hides, cell) = looks(kind);
        let [x, y] = weather.wind.blows.map(|v| v * fall.taken * gust);
        let tint = weather.tint.unwrap_or([1.0; 3]);
        // Embers have the tint; the ash round them stays ash.
        let embers = if kind == Kind::Ash && warm(tint) { 0.12 } else { 0.0 };
        let taken = if embers > 0.0 { [1.0; 3] } else { tint };
        let repeat = [cell[0], cell[0], cell[1]].map(|v| f64::from(v) * REPEATS);
        let sheet: [f32; 3] = std::array::from_fn(|i| moved[i].rem_euclid(repeat[i]) as f32);
        Self {
            carried: std::array::from_fn(|b| {
                PACES.map(|pace| v4(carried(moved.map(|v| v * f64::from(pace)), corners[b], BOXES[b]), pace))
            }),
            goes: [x, y, -fall.speed, fall.size.clamp(1e-4, 10.0)],
            colour: v4(std::array::from_fn(|c| colour[c] * taken[c].max(0.0)), hides),
            sheet: v4(sheet, 0.0),
            cell: [cell[0], cell[1], if fall.falls() { fall.amount.clamp(0.0, 1.0) } else { 0.0 }, embers],
        }
    }
}

/// What a frame's block is made of besides the level.
struct Seen<'a> {
    camera: &'a RenderCamera,
    rect: [f32; 4],
    light: Light,
    moved: Moved,
    seconds: f64,
    struck: Struck,
    sheets: u32,
    /// How deep the mist's gathered cells go; 0 with no mist.
    mist: f32,
    moving: &'a [Lamp],
}

impl Params {
    fn new(level: &Level, seen: &Seen<'_>) -> Self {
        let camera = seen.camera;
        let weather = &level.weather;
        let [r0, rx, ry] = crate::clouds::rays(camera);
        let right = unit(cross(camera.forward, camera.up));
        let up = cross(right, unit(camera.forward));
        let corners = BOXES.map(|side| corner(camera, side));
        let gust = weather.wind.gust(seen.seconds);
        let mut near: Vec<&Lamp> = level.lamps.iter().chain(seen.moving).collect();
        near.sort_by(|a, b| b.weight(camera.position).total_cmp(&a.weight(camera.position)));
        let mut lamps = [LampRow::default(); LAMPS];
        for (row, lamp) in lamps.iter_mut().zip(&near) {
            *row = LampRow { at: v4(lamp.at, 1.0 / lamp.reach), colour: v4(lamp.colour, 0.0) };
        }
        let bright = seen.struck.bright();
        let first = seen.struck.first();
        let strike = first.map_or([0.0; 4], |(s, glow)| {
            let [x, y] = s.way();
            [camera.position[0] + x * s.distance, camera.position[1] + y * s.distance, s.distance, glow]
        });
        Self {
            clip: camera.view_projection(),
            eye: v4(camera.position, camera.far),
            ray0: v4(r0, seen.mist),
            ray_x: v4(rx, seen.sheets as f32),
            // The world units a texel is across, a unit off.
            ray_y: v4(ry, 2.0 * ry.iter().map(|v| v * v).sum::<f32>().sqrt() / seen.rect[3].max(1.0)),
            rect: seen.rect,
            right: v4(right, (seen.seconds % 4096.0) as f32),
            up: v4(up, seen.light.day),
            sun: v4(seen.light.to_light, SKY_DEPTH),
            light: v4(seen.light.light, near.len().min(LAMPS) as f32),
            sky: v4(seen.light.sky, 0.0),
            ground: v4(seen.light.ground, 0.0),
            flash: v4(FLASH.map(|v| v * bright), FLASH_ON_LEVEL * bright),
            strike,
            bolt: [f32::from_bits(first.map_or(0, |(s, _)| s.shape) >> 9 | 0x3f80_0000), 0.0, 0.0, 0.0],
            tint: v4(weather.tint.unwrap_or([1.0; 3]), 0.0),
            haze: [weather.haze.starts, weather.haze.full, weather.haze.thickest.clamp(0.0, 1.0), 0.0],
            roof: level.roofs.as_ref().map_or([0.0; 4], |r| [r.low[0], r.low[1], 1.0 / r.cell, 1.0]),
            corners: std::array::from_fn(|b| v4(corners[b], BOXES[b])),
            kinds: std::array::from_fn(|k| KindRow::of(weather, KINDS[k], seen.moved[k], &corners, gust)),
            lamps,
        }
    }
}

/// The things drawn of each kind in each box: the most there may be shared
/// among the kinds that fall, each as heavy as it is.
fn counts(weather: &Weather, most: u32) -> [[u32; 2]; 3] {
    let falling = KINDS.iter().filter(|k| weather.of(**k).falls()).count() as f32;
    KINDS.map(|k| {
        let fall = weather.of(k);
        if !fall.falls() {
            return [0; 2];
        }
        let all = most as f32 / falling * fall.amount.clamp(0.0, 1.0);
        [NEXT, 1.0 - NEXT].map(|share| (all * share) as u32)
    })
}

/// The first number of a kind's things in a box: the shader reads both from it.
fn first(kind: usize, which: usize) -> u32 {
    (kind as u32) << 20 | (which as u32) << 19
}

fn module_of(text: Option<&str>) -> String {
    [include_str!("clouds_noise.wgsl"), crate::air_shown::WGSL, text.unwrap_or(include_str!("falling.wgsl"))].join("\n")
}

/// The module the build carries.
pub fn source() -> String {
    module_of(None)
}

struct Pipes {
    /// The flash on the level (times what is there) and on the sky (added).
    flash: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
    bolt: wgpu::RenderPipeline,
    sheets: wgpu::RenderPipeline,
    things: wgpu::RenderPipeline,
}

fn blend(src: wgpu::BlendFactor, dst: wgpu::BlendFactor) -> wgpu::BlendState {
    use wgpu::{BlendComponent, BlendFactor, BlendOperation::Add};
    wgpu::BlendState {
        color: BlendComponent { src_factor: src, dst_factor: dst, operation: Add },
        // The scene's own alpha is kept.
        alpha: BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: Add },
    }
}

impl Pipes {
    fn new(device: &wgpu::Device, group: &wgpu::BindGroupLayout, source: &str) -> Self {
        use wgpu::BlendFactor as F;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Weather"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Weather"),
            bind_group_layouts: &[Some(group)],
            immediate_size: 0,
        });
        let pipe = |vertex: &str, fragment: &str, blend: wgpu::BlendState, strip: bool| {
            let topology = if strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: COLOUR_FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = blend(F::One, F::OneMinusSrcAlpha);
        Self {
            flash: pipe("vs_view", "fs_flash", blend(F::Dst, F::One), false),
            glow: pipe("vs_view", "fs_glow", blend(F::One, F::One), false),
            bolt: pipe("vs_bolt", "fs_bolt", blend(F::One, F::One), true),
            sheets: pipe("vs_view", "fs_sheets", over, false),
            things: pipe("vs_thing", "fs_thing", over, true),
        }
    }
}

fn group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    use wgpu::{BindingType as T, TextureSampleType as S, TextureViewDimension as D};
    let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let texture = |sample_type, view_dimension| T::Texture { sample_type, view_dimension, multisampled: false };
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: both, ty, count: None };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Weather"),
        entries: &[
            entry(0, T::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            entry(1, texture(S::Depth, D::D2)),
            entry(2, texture(S::Float { filterable: false }, D::D2)),
            entry(3, texture(S::Float { filterable: true }, D::D3)),
            entry(4, T::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
    })
}

/// The roofs on the GPU: the same while their `Arc` is.
struct SentRoofs {
    heights: Option<Arc<[f32]>>,
    view: wgpu::TextureView,
    bytes: u64,
}

impl SentRoofs {
    fn holds(&self, roofs: Option<&Roofs>) -> bool {
        match (&self.heights, roofs) {
            (Some(held), Some(now)) => Arc::ptr_eq(held, &now.heights),
            (None, None) => true,
            _ => false,
        }
    }

    fn new(device: &wgpu::Device, queue: &wgpu::Queue, roofs: Option<&Roofs>) -> Self {
        let [width, height] = roofs.map_or([1, 1], |r| r.size);
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
            label: Some("weather roofs"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if let Some(roofs) = roofs {
            queue.write_texture(
                texture.as_image_copy(),
                bytemuck::cast_slice(&roofs.heights),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: Some(height) },
                size,
            );
        }
        Self { heights: roofs.map(|r| r.heights.clone()), view: texture.create_view(&Default::default()), bytes: 4 * u64::from(width * height) }
    }
}

/// The groups kept, one for each depth and mist they were made with.
const GROUPS: usize = 4;

/// The pipelines, the level's roofs and how far each view's weather has come
/// in.
pub struct Falling {
    layout: wgpu::BindGroupLayout,
    pipes: Pipes,
    watched: crate::native_reload::Watched,
    params: wgpu::Buffer,
    edge: wgpu::Sampler,
    /// What a view with no mist reads for it: all of what is behind.
    clear: wgpu::TextureView,
    roofs: Option<SentRoofs>,
    groups: Vec<((wgpu::Texture, Option<wgpu::TextureView>), wgpu::BindGroup)>,
    /// By game view: how much of the weather it has, 0 to 1, and when that
    /// was ([`Level::by_place`]).
    come: Vec<(u8, f32, f64)>,
    fast: bool,
}

/// Where a view draws its weather.
pub struct View<'a> {
    /// The scene's colour and its size in texels, and its W-buffer depth.
    pub scene: &'a wgpu::TextureView,
    pub size: (u32, u32),
    pub depth: &'a wgpu::Texture,
    /// The game view, the texels it draws and its camera.
    pub view: u8,
    pub rect: [f32; 4],
    pub camera: &'a RenderCamera,
    /// What the mist gathered in this view this frame
    /// ([`crate::mist::Mists::gathered`]), when it drew.
    pub mist: Option<&'a wgpu::TextureView>,
    /// Whether the level's own weather is on in this view.
    pub here: bool,
    /// The clock on the wall, in seconds ([`wall`]).
    pub seconds: f64,
}

impl Falling {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let layout = group_layout(device);
        let clear = gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
            label: Some("weather no mist"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            clear.as_image_copy(),
            &[0, 0, 0, 255],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            clear.size(),
        );
        Self {
            pipes: Pipes::new(device, &layout, &source()),
            layout,
            watched: crate::native_reload::Watched::new(FILE),
            params: gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some("weather params"),
                size: size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            edge: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("weather mist"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            clear: clear.create_view(&Default::default()),
            roofs: None,
            groups: Vec::new(),
            come: Vec::new(),
            fast: false,
        }
    }

    /// Draws it the cheaper way from the next draw while `on`: half the
    /// things and a sheet less.
    pub fn fast(&mut self, on: bool) -> &mut Self {
        self.fast = on;
        self
    }

    /// What it holds on the GPU besides its pipelines.
    pub(crate) fn bytes(&self) -> u64 {
        size_of::<Params>() as u64 + self.roofs.as_ref().map_or(0, |r| r.bytes)
    }

    fn reload(&mut self, device: &wgpu::Device) {
        let layout = &self.layout;
        let pipes = self.watched.take(hot_render::global(), module_of, |source| {
            gfx::program::validated_resource(device, || Pipes::new(device, layout, source))
        });
        if let Some(pipes) = pipes {
            self.pipes = pipes;
        }
    }

    /// How much of the weather a view has: it comes in and goes over half a
    /// second where a level's own weather begins and ends.
    fn come(&mut self, level: &Level, view: &View<'_>) -> f32 {
        if !level.by_place {
            return 1.0;
        }
        let to = if view.here { 1.0 } else { 0.0 };
        let Some(n) = self.come.iter().position(|(v, ..)| *v == view.view) else {
            self.come.push((view.view, to, view.seconds));
            return to;
        };
        let (_, share, at) = &mut self.come[n];
        let step = ((view.seconds - *at) * 2.0).clamp(0.0, 1.0) as f32;
        *at = view.seconds;
        *share += (to - *share).clamp(-step, step);
        *share
    }

    /// Records `level`'s weather over a view under `light`; the draws it
    /// recorded, all in one pass, none when there is nothing to see.
    pub fn apply(&mut self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &View<'_>, level: &Level, light: &Light) -> u64 {
        if !level.weather.draws() || !view.depth.format().has_depth_aspect() || !crate::passes::drawn(crate::passes::Pass::Weather) {
            return 0;
        }
        let (rect, size) = (view.rect, view.size);
        let x0 = (rect[0].floor().max(0.0) as u32).min(size.0);
        let y0 = (rect[1].floor().max(0.0) as u32).min(size.1);
        let x1 = ((rect[0] + rect[2]).ceil().max(0.0) as u32).min(size.0);
        let y1 = ((rect[1] + rect[3]).ceil().max(0.0) as u32).min(size.1);
        if x1 <= x0 || y1 <= y0 {
            return 0;
        }
        let come = self.come(level, view);
        let mut weather = level.weather.clone();
        for fall in [&mut weather.rain, &mut weather.snow, &mut weather.ash] {
            fall.amount *= come;
        }
        let struck = level.struck();
        let falls = KINDS.iter().any(|k| weather.of(*k).falls());
        if !falls && struck.bright() <= 0.0 {
            return 0;
        }
        let (device, queue) = (uploads.device, uploads.queue);
        self.reload(device);
        let (moved, seconds) = match level.seconds {
            Some(seconds) => (moved_at(&weather, seconds), seconds),
            None => {
                let mut motion = MOTION.lock().unwrap_or_else(|e| e.into_inner());
                (motion.step(&weather, view.seconds, crate::sun_live::noted_tick()), view.seconds)
            }
        };
        let moving = level.frame.map(|frame| crate::mist::shone(frame, view.view)).unwrap_or_default();
        let (most, sheets) = if self.fast { (FAST_MOST, FAST_SHEETS) } else { (MOST, SHEETS) };
        let counts = counts(&weather, most);
        let now = Level { weather, ..level.clone() };
        let seen = Seen {
            camera: view.camera,
            rect,
            light: level.lit(*light),
            moved,
            seconds,
            struck,
            sheets,
            mist: view.mist.map_or(0.0, |_| crate::mist::REACH.min(view.camera.far)),
            moving: &moving,
        };
        uploads.write(&self.params, 0, bytemuck::bytes_of(&Params::new(&now, &seen)));
        if !self.roofs.as_ref().is_some_and(|r| r.holds(level.roofs.as_deref())) {
            self.roofs = Some(SentRoofs::new(device, queue, level.roofs.as_deref()));
            self.groups.clear();
        }
        let group = self.group(device, view);
        let mut pass = uploads.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: view.scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: gfx::timing::pass_stamps(LABEL).render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(rect[0], rect[1], rect[2], rect[3], 0.0, 1.0);
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.set_bind_group(0, &group, &[]);
        let mut draws = 0;
        let mut draw = |pipeline: &wgpu::RenderPipeline, vertices: u32, things: std::ops::Range<u32>| {
            pass.set_pipeline(pipeline);
            pass.draw(0..vertices, things);
            draws += 1;
        };
        if struck.bright() > 0.0 {
            draw(&self.pipes.flash, 3, 0..1);
            draw(&self.pipes.glow, 3, 0..1);
            if struck.first().is_some_and(|(s, _)| s.distance <= BOLT) {
                draw(&self.pipes.bolt, 4, 0..BOLT_PIECES);
            }
        }
        if falls {
            draw(&self.pipes.sheets, 3, 0..1);
        }
        // The far ones first.
        for which in [1, 0] {
            for (kind, count) in counts.iter().enumerate().filter(|(_, c)| c[which] > 0) {
                let start = first(kind, which);
                draw(&self.pipes.things, 4, start..start + count[which]);
            }
        }
        draws
    }

    fn group(&mut self, device: &wgpu::Device, view: &View<'_>) -> wgpu::BindGroup {
        let key = (view.depth.clone(), view.mist.cloned());
        if let Some((_, group)) = self.groups.iter().find(|(k, _)| *k == key) {
            return group.clone();
        }
        use wgpu::BindingResource as R;
        let depth = view.depth.create_view(&wgpu::TextureViewDescriptor {
            label: Some("weather depth"),
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let roofs = &self.roofs.as_ref().expect("sent first").view;
        let at = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("Weather"),
            layout: &self.layout,
            entries: &[
                at(0, self.params.as_entire_binding()),
                at(1, R::TextureView(&depth)),
                at(2, R::TextureView(roofs)),
                at(3, R::TextureView(view.mist.unwrap_or(&self.clear))),
                at(4, R::Sampler(&self.edge)),
            ],
        });
        if self.groups.len() == GROUPS {
            self.groups.remove(0);
        }
        self.groups.push((key, group.clone()));
        group
    }
}

#[cfg(test)]
#[path = "falling/tests.rs"]
mod tests;
