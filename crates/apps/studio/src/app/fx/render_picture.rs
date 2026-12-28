//! `fx.render`'s picture (docs/apps/studio/agent-api/agent-api-methods-assets.md, "`fx.render`";
//! docs/apps/studio/rich-editors.md, "Effects, particles,
//! decals and sky"): the Effect and Particle tabs' **Rendered** stage
//! without a window. The same steps: the tag read, Studio's particles at
//! the time ([`plan`]), each `prt3` built as the game builds it
//! ([`super::build`]) and drawn by the game's particle draw
//! ([`super::Stage`]), the picture read back.
//!
//! It reads a map, not the window's document: the shown map with the
//! document's edits laid over it ([`App::fx_render_shown`]), or a map of
//! the source by name as it is on disk ([`App::fx_render_other`]). Everything but the GPU draw is pure
//! over the read tags, so it is tested without a map or a device.

use std::cell::RefCell;
use std::io::{Read, Seek};

use frame_scene::RenderCamera;
use map::{FourCC, Map, TagId};

use super::{Batch, FOV, Look, Stage, births_by_particle, orbit_camera, particles, strip, strip_camera, uses};
#[cfg(feature = "native")]
use crate::App;
use crate::app::fx::{self, Bytes, Effect, Particle, preview};
#[cfg(feature = "native")]
use crate::app::tag_browse::{AnyMap, Locator};

/// The picture's size when none is asked for.
pub const DEFAULT_SIZE: [u32; 2] = [480, 320];
/// A particle drawn alone: this many births across one life of
/// [`ALONE_LIFE`] seconds (the Particle tab's strip).
pub const ALONE: usize = 8;
pub const ALONE_LIFE: f32 = 1.0;
/// The orbit when none is asked for: the tabs' (radians).
pub const YAW: f32 = 0.6;
pub const PITCH: f32 = 0.35;
/// The distance the tabs start at (a fitted camera comes no nearer than a
/// tenth of it).
pub const DISTANCE: f32 = 4.0;
/// How far into an effect to look for a burst.
pub const SEARCH: f32 = 20.0;
/// The stage's backgrounds (sRGB-encoded, as the picture): the tabs'.
pub const DARK: [f64; 3] = [0.07, 0.08, 0.1];
pub const LIGHT: [f64; 3] = [0.6, 0.62, 0.64];

/// What is drawn.
#[derive(Clone, Debug)]
pub enum Subject {
    Effect(Effect),
    /// A `prt3`, alone across one life, or played in an effect `within`.
    Particle {
        particle: TagId,
        read: Particle,
        within: Option<(TagId, Effect)>,
    },
}

/// How the picture is framed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Framing {
    /// The tabs' orbit camera, looking at the origin; `fitted` when the
    /// distance was chosen to hold every particle.
    Orbit { yaw: f32, pitch: f32, distance: f32, fitted: bool },
    /// A particle alone, side on: `n` births `spacing` apart, birth left.
    Alone { n: usize, spacing: f32 },
}

/// The camera asked for: radians, and a distance or none (fitted).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: Option<f32>,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { yaw: YAW, pitch: PITCH, distance: None }
    }
}

/// What the picture will draw: each batch of births and the camera,
/// with the clock and what an agent should know about the result.
#[derive(Clone, Debug)]
pub struct Plan {
    pub draws: Vec<Batch>,
    /// The clock in seconds (alone: the age, 0 to 1, the strip marks in
    /// the tab; the picture is the whole life).
    pub time: f32,
    /// The effect's length (alone: one life).
    pub length: f32,
    pub first_burst: Option<f32>,
    pub framing: Framing,
    pub camera: RenderCamera,
    /// The effect's parts that are not particle systems (sounds, decals,
    /// lights, objects): not drawn.
    pub parts: usize,
    pub warnings: Vec<String>,
}

impl Plan {
    /// The particles drawn.
    pub fn particles(&self) -> usize {
        self.draws.iter().map(|b| b.births.len()).sum()
    }
}

/// The first time `effect` has a particle, within its length (at most
/// [`SEARCH`] seconds of it): the render API's default time.
pub fn first_burst(effect: &Effect) -> Option<f32> {
    burst_times(effect).find(|&t| !preview::effect(effect, t).is_empty())
}

/// The first tick with the most particles alive, for the editor's opening
/// picture. A tie keeps the earlier burst so the view opens near its start.
pub(crate) fn peak_burst(effect: &Effect) -> Option<f32> {
    let mut peak = None;
    let mut count = 0;
    for t in burst_times(effect) {
        let alive = preview::effect(effect, t).len();
        if alive > count {
            peak = Some(t);
            count = alive;
            if count >= preview::MAX_PARTICLES {
                break;
            }
        }
    }
    peak
}

fn burst_times(effect: &Effect) -> impl Iterator<Item = f32> {
    effect.events.iter().any(|e| !e.systems.is_empty()).then(|| {
        let last = (effect.length().min(SEARCH) / preview::TICK).ceil() as u32;
        0..=last
    }).into_iter().flatten().map(|tick| tick as f32 * preview::TICK)
}

/// How far apart a particle alone is drawn: its quad is twice its size
/// across, so a little over twice the largest size its curve reaches.
pub fn alone_spacing(p: &Particle) -> f32 {
    let biggest = (0..12)
        .map(|i| {
            let dot = preview::Dot { age: i as f32 / 11.0, random: [0.5; 4], ..Default::default() };
            preview::look(Some(p), &dot).1
        })
        .fold(0.0f32, f32::max);
    (2.2 * biggest).clamp(0.02, 50.0)
}

/// The orbit distance that holds every birth of `draws` in the picture's
/// height (the tabs' [`DISTANCE`] when there are none), never nearer than
/// a tenth of it.
pub fn fit_distance(draws: &[Batch]) -> f32 {
    let reach = draws
        .iter()
        .flat_map(|b| &b.births)
        .map(|s| s.position.iter().map(|x| x * x).sum::<f32>().sqrt())
        .filter(|r| r.is_finite())
        .fold(0.0f32, f32::max);
    if reach == 0.0 {
        return DISTANCE;
    }
    // A margin for the quads themselves, then the half-height's angle.
    let largest = draws.iter().map(|b| b.look.size).fold(0.0f32, f32::max);
    let d = (reach * 1.15 + (0.5 * largest).max(0.05)) / (FOV / 2.0).tan() + reach;
    d.clamp(DISTANCE * 0.1, 10_000.0)
}

/// What `subject` draws at `time` (none: an effect's first burst, a
/// particle alone across its life) from `orbit`, for a `size` picture.
pub fn plan(subject: &Subject, time: Option<f32>, orbit: Orbit, size: [u32; 2]) -> Plan {
    let effect = match subject {
        Subject::Effect(e) => Some(e),
        Subject::Particle { within, .. } => within.as_ref().map(|(_, e)| e),
    };
    let Some(e) = effect else {
        let Subject::Particle { particle, read, .. } = subject else {
            unreachable!("an effect subject has an effect");
        };
        let spacing = alone_spacing(read);
        return Plan {
            draws: vec![Batch { particle: *particle, look: Look::ONE, births: strip(ALONE, ALONE_LIFE, spacing) }],
            time: time.unwrap_or(0.0).clamp(0.0, 1.0),
            length: ALONE_LIFE,
            first_burst: None,
            framing: Framing::Alone { n: ALONE, spacing },
            camera: strip_camera(ALONE, spacing, size),
            parts: 0,
            warnings: vec![format!(
                "drawn alone: {ALONE} particles across one life of {ALONE_LIFE} s, birth on the left; name `effect` to draw it where an effect emits it"
            )],
        };
    };
    let mut warnings = Vec::new();
    let length = e.length();
    let first = first_burst(e);
    let t = time.unwrap_or(first.unwrap_or(0.0));
    let dots = preview::effect(e, t);
    let draws = births_by_particle(e, &dots, t);
    let parts: usize = e.events.iter().map(|ev| ev.parts.len()).sum();
    if e.events.iter().all(|ev| ev.systems.is_empty()) {
        warnings.push("no particle systems: the picture is empty".to_owned());
    } else if dots.is_empty() {
        warnings.push(match first {
            Some(b) => format!("no particles at {t:.2} s: the first burst is at {b:.2} s"),
            None => format!("no particles in the first {SEARCH} s"),
        });
    }
    if dots.len() >= preview::MAX_PARTICLES {
        warnings.push(format!("capped at {} particles", preview::MAX_PARTICLES));
    }
    if t > length && length > 0.0 {
        warnings.push(format!("{t:.2} s is past the effect's {length:.2} s"));
    }
    if parts > 0 {
        warnings.push(format!(
            "{parts} {} (sounds, decals, lights, objects, damage) not drawn: only particle systems are",
            if parts == 1 { "part" } else { "parts" }
        ));
    }
    if let Subject::Particle { particle, within: Some((id, effect)), .. } = subject
        && uses(*particle, &[(*id, effect.clone())]).is_empty()
    {
        warnings.push("the effect named does not emit this particle: its own systems are drawn".to_owned());
    }
    let distance = orbit.distance.unwrap_or_else(|| fit_distance(&draws));
    Plan {
        camera: orbit_camera(orbit.yaw, orbit.pitch, distance, size),
        framing: Framing::Orbit { yaw: orbit.yaw, pitch: orbit.pitch, distance, fitted: orbit.distance.is_none() },
        draws,
        time: t,
        length,
        first_burst: first,
        parts,
        warnings,
    }
}

// ---- reading a map ---------------------------------------------------

/// A map read by virtual address as the effects readers take it.
struct MapBytes<'a, R: Read + Seek>(RefCell<&'a mut Map<R>>);

impl<R: Read + Seek> Bytes for MapBytes<'_, R> {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        let mut m = self.0.try_borrow_mut().ok()?;
        tags::effects::Memory::read(&mut **m, at, n as usize).ok()
    }
}

/// Why a `group` tag has no picture from `fx.render`, and for one that is
/// drawn as it is laid out, where it is seen.
pub fn not_drawn(group: FourCC) -> String {
    let what = tags::defs::fourcc_text(group);
    match &group.0 {
        b"deca" | b"lens" | b"ligh" => format!(
            "fx.render draws effects and particles (effe and prt3). A {what} is drawn on its own page: open it (tag.open) and capture the page (shell.capture)"
        ),
        _ => format!("{what} tags have no rendered preview (effe and prt3 do)"),
    }
}

/// `tag`'s effect or particle as the tabs read it, from `map`.
pub fn read_tag<R: Read + Seek>(map: &mut Map<R>, tag: TagId) -> Result<fx::Read, String> {
    let t = map.tag(tag).map_err(|e| format!("{e}"))?.clone();
    let root = t.location.ok_or("the tag has no data in this map")?.address;
    let m = MapBytes(RefCell::new(map));
    match &t.group.0 {
        b"effe" => Ok(fx::Read::Effect(fx::effect(&m, root))),
        b"prt3" => Ok(fx::Read::Particle(fx::particle(&m, root))),
        _ => Err(not_drawn(t.group)),
    }
}

/// A group as an agent writes it: four characters, a shorter one padded
/// with spaces (`sky`), or the eight hex digits the files use.
fn group(text: &str) -> Option<FourCC> {
    if text.len() < 4 && !text.is_empty() {
        return tags::defs::parse_fourcc(&format!("{text:<4}"));
    }
    tags::defs::parse_fourcc(text)
}

/// `want` as `group` and path, when it says both: `group:path` or
/// `path.group` (`/` read as `\`).
pub fn key(want: &str) -> Option<tags::repo::TagKey> {
    let path = |p: &str| p.replace('/', "\\");
    if let Some((g, p)) = want.split_once(':')
        && let Some(g) = group(g)
    {
        return Some(tags::repo::TagKey::new(g, path(p)));
    }
    let (p, g) = want.rsplit_once('.')?;
    Some(tags::repo::TagKey::new(group(g)?, path(p)))
}

/// The map `fx.render` drew from.
#[cfg(feature = "native")]
pub struct Opened {
    pub map: AnyMap,
    pub files: assets::ResourceFiles,
    /// Its name in the source.
    pub name: String,
    /// The window's document edits are laid over it (the shown map).
    pub edited: bool,
}

#[cfg(feature = "native")]
impl App {
    /// Whether `map` (none: the shown one) is the map the Tags tool shows.
    pub(crate) fn fx_render_is_shown(&self, map: Option<&str>) -> bool {
        match (map, self.shown_map_name()) {
            (None, _) => true,
            (Some(m), Some(s)) => m.eq_ignore_ascii_case(s),
            (Some(_), None) => false,
        }
    }

    /// The shown map with the document's edits laid over it.
    pub(crate) fn fx_render_shown(&self) -> Result<Opened, String> {
        Ok(Opened {
            map: self.open_shown_map_edited()?,
            files: self.shown_raw_files()?,
            name: self.shown_map_name().unwrap_or("the open map").to_owned(),
            edited: !self.shown_tags().patches().is_empty(),
        })
    }

    /// Map `name` of the open source as it is on disk, and tag `key` in it.
    pub(crate) fn fx_render_other(&self, name: &str, key: &tags::repo::TagKey) -> Result<(Opened, TagId), String> {
        let source = self.source.as_ref().ok_or("open a disc, map or folder first")?;
        let (map, files, id) = Locator::new(source, &[name.to_owned()])
            .open(key)
            .map_err(|e| format!("{name}: {e}"))?;
        Ok((Opened { map, files, name: name.to_owned(), edited: false }, id))
    }
}

/// A tag's `group:path` in `map`, or its id in hex.
pub fn label<R: Read + Seek>(map: &Map<R>, id: TagId) -> String {
    match map.tag(id) {
        Ok(t) => match &t.name {
            Some(n) => format!("{}:{n}", tags::defs::fourcc_text(t.group)),
            None => format!("{}:{:#010x}", tags::defs::fourcc_text(t.group), id.0),
        },
        Err(_) => format!("{:#010x}", id.0),
    }
}

// ---- the picture -----------------------------------------------------

/// A system the picture drew.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub particle: TagId,
    pub births: usize,
    /// The shader template's path and the blend it draws with.
    pub template: &'static str,
    pub blend: String,
    pub bitmap: TagId,
    pub sprites: usize,
}

/// What [`render`] made: the picture (none without a device), each system
/// drawn, each the game would not draw and why.
pub struct Picture {
    pub rgba: Option<Vec<u8>>,
    pub size: [u32; 2],
    /// Pixels that differ from the background.
    pub covered: usize,
    pub drawn: Vec<Drawn>,
    pub refused: Vec<(TagId, String)>,
}

/// `plan` drawn from `map` over `background` into a `size` picture: each
/// particle built as the game builds it, then, with a device, the game's
/// particle draw read back as RGBA. Without one the systems are still
/// built, so what would draw and what is refused still answer.
#[cfg(feature = "native")]
pub fn render<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    plan: &Plan,
    size: [u32; 2],
    background: [f64; 3],
    gpu: Option<(&wgpu::Device, &wgpu::Queue)>,
) -> Result<Picture, String> {
    let mut built = Vec::new();
    let mut refused = Vec::new();
    for t in particles(&plan.draws) {
        match super::build(map, files, t) {
            Ok(s) => built.push(s),
            Err(why) => refused.push((t, why)),
        }
    }
    let mut stage = gpu.map(|(device, _)| Stage::new(device, size));
    let mut drawn = Vec::new();
    for s in &built {
        if let (Some(stage), Some((device, queue))) = (stage.as_mut(), gpu)
            && let Err(why) = stage.prepare(device, queue, 0, s)
        {
            refused.push((s.particle, why));
            continue;
        }
        drawn.push(Drawn {
            particle: s.particle,
            births: plan.draws.iter().filter(|b| b.particle == s.particle).map(|b| b.births.len()).sum(),
            template: s.template,
            blend: format!("{:?}", s.blend).to_lowercase(),
            bitmap: s.bitmap,
            sprites: s.sprites.len(),
        });
    }
    let (rgba, size, covered) = match (stage.as_mut(), gpu) {
        (Some(stage), Some((device, queue))) => {
            stage.draw(device, queue, &plan.camera, background, &plan.draws);
            let rgba = crate::headless::read_texture(device, queue, stage.colour()).map_err(|e| format!("{e:#}"))?;
            let covered = scenario_edit::native_view::preview::covered(&rgba, background);
            (Some(rgba), stage.size(), covered)
        }
        _ => (None, size, 0),
    };
    Ok(Picture { rgba, size, covered, drawn, refused })
}

#[cfg(test)]
#[path = "render_picture_tests.rs"]
mod tests;
