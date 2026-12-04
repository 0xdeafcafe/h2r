//! The render census (docs/rewrites/native-render/world/render-census.md,
//! `h2 render-census`): the content of a map file the native renderer
//! refuses, found without a game or a GPU device.
//!
//! The acceptance is the game's own code, not a copy of it:
//!
//! | class | what is asked | the code that answers |
//! |---|---|---|
//! | `bsp-opaque` | each cluster and instanced-geometry part: a layer-3 program | `native_world_glue::census` (`material_programs`) |
//! | `bsp-fog` | each part: the layer-16 passes | `native_fog_glue::load` |
//! | `particle` | each `prt3`: the system the walk would build | `native_particle_systems::admit` |
//!
//! The `prt3`'s tag and bitmap are read from the map through a
//! [`TagMemory`], a read-only `GuestMemory` of the map's tag data at the
//! addresses the guest has them.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::BufReader;

use assets::ResourceFiles;
use guest_layout::memory::{GuestMemory, MemFault};
use map::{FourCC, Map};
use native_render::particle_mirror::{self as nm, Key};
use tags::effects::Memory;
use tags::effects::particle::Particle;

/// One content item the renderer refuses, and how many of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub class: &'static str,
    pub reason: String,
    pub tag: String,
    pub count: usize,
}

/// A map's census: what was asked, and what was refused.
#[derive(Debug, Default)]
pub struct MapCensus {
    pub map: String,
    /// Per class: items asked, items refused.
    pub totals: BTreeMap<&'static str, (usize, usize)>,
    pub findings: Vec<Finding>,
    /// A step that could not run (a BSP that did not load).
    pub errors: Vec<String>,
}

impl MapCensus {
    fn asked(&mut self, class: &'static str, refused: usize, total: usize) {
        let t = self.totals.entry(class).or_default();
        t.0 += total;
        t.1 += refused;
    }

    fn refuse(&mut self, class: &'static str, reason: String, tag: String, count: usize) {
        match self.findings.iter_mut().find(|f| f.class == class && f.reason == reason && f.tag == tag) {
            Some(f) => f.count += count,
            None => self.findings.push(Finding { class, reason, tag, count }),
        }
    }
}

/// How a census opens its map: a fresh parse each call.
pub type Open<'a> = &'a dyn Fn() -> Result<(Map<BufReader<File>>, ResourceFiles), String>;

/// The map's tag data as the guest has it, read-only. The four engine
/// constants the particle callback reads sit at the retail addresses.
struct TagMemory(RefCell<Map<BufReader<File>>>);

impl TagMemory {
    fn constant(addr: u32) -> Option<f32> {
        use engine::function_eval::constant::BYTE;
        use engine::particle_emission::constant::{ANGLE, SPIN, TINT};
        match addr {
            ANGLE => Some(std::f32::consts::TAU),
            SPIN => Some(std::f32::consts::FRAC_PI_2),
            BYTE => Some(1.0 / 255.0),
            TINT => Some(2.0),
            _ => None,
        }
    }
}

impl GuestMemory for TagMemory {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        if let (Some(v), 4) = (Self::constant(addr), buf.len()) {
            buf.copy_from_slice(&v.to_le_bytes());
            return Ok(());
        }
        let bytes = self
            .0
            .borrow_mut()
            .read(addr, buf.len())
            .map_err(|_| MemFault { addr, len: buf.len() as u32, write: false })?;
        buf.copy_from_slice(&bytes);
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, len: data.len() as u32, write: true })
    }
}

/// The tag's name, or its datum.
fn name_of<R: std::io::Read + std::io::Seek>(map: &Map<R>, id: map::TagId) -> String {
    map.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("{id}"))
}

/// Every census over `name`'s map file. `bsps` limits the BSP half to the
/// first n BSPs (a campaign level has several).
pub fn run(name: &str, open: Open<'_>) -> MapCensus {
    let mut out = MapCensus { map: name.to_owned(), ..Default::default() };
    if let Err(e) = bsps(&mut out, open) {
        out.errors.push(format!("bsp: {e}"));
    }
    if let Err(e) = particles(&mut out, open) {
        out.errors.push(format!("particle: {e}"));
    }
    out
}

fn bsps(out: &mut MapCensus, open: Open<'_>) -> Result<(), String> {
    let (mut map, _) = open()?;
    let count = crate::native_world_glue::census::bsp_count(&mut map);
    for index in 0..count {
        let (mut map, files) = open()?;
        let c = match crate::native_world_glue::census::bsp(&mut map, files, index) {
            Ok(c) => c,
            Err(e) => {
                out.errors.push(format!("bsp {index}: {e}"));
                continue;
            }
        };
        let (opaque, fog) = c.refused.iter().fold((0, 0), |(o, f), r| match r.class {
            "bsp-opaque" => (o + 1, f),
            _ => (o, f + 1),
        });
        out.asked("bsp-opaque", opaque, c.parts);
        out.asked("bsp-fog", fog, c.parts);
        if c.failed_sections != 0 {
            out.refuse("bsp-section", "geometry section does not decode".into(), format!("bsp {index}"), c.failed_sections as usize);
            out.asked("bsp-section", c.failed_sections as usize, c.failed_sections as usize);
        }
        for r in &c.refused {
            let tag = r.shader.map_or_else(|| "<no shader>".to_owned(), |id| name_of(&map, id));
            out.refuse(r.class, format!("{} ({})", r.reason, r.owner), tag, 1);
        }
    }
    Ok(())
}

fn particles(out: &mut MapCensus, open: Open<'_>) -> Result<(), String> {
    let (map, files) = open()?;
    let (second, _) = open()?;
    let mem = TagMemory(RefCell::new(second));
    let mut opened = crate::native_particle_systems::Opened {
        generation: 0,
        map,
        files,
        bitmaps: HashMap::new(),
        shaders: None,
    };
    let prt3 = FourCC(*b"prt3");
    let systems: Vec<(map::TagId, String, u32)> = opened
        .map
        .tags()
        .iter()
        .filter(|t| t.group == prt3)
        .filter_map(|t| Some((t.id, t.name.clone().unwrap_or_default(), t.location?.address)))
        .collect();
    out.asked("particle", 0, systems.len());
    for (id, name, definition) in systems {
        let tag = match tags::effects::read::<Particle, _>(&mut opened.map, id) {
            Ok(tag) => tag,
            Err(_) => {
                out.asked("particle", 1, 0);
                out.refuse("particle", "tag_unread".into(), name, 1);
                continue;
            }
        };
        // The walk's key: the definition and the bitmap the system draws
        // (the first bitmap its parameters name).
        let bitmap = tag
            .parameters
            .iter()
            .find(|p| !p.bitmap.is_null())
            .and_then(|p| opened.map.tag(p.bitmap.id).ok())
            .and_then(|t| t.location)
            .map_or(0, |l| l.address);
        let key = Key { definition, bitmap, tint: [1f32.to_bits(); 4], size: 1f32.to_bits() };
        let verdict = nm::check(tag.unknown_04 as u16)
            .map_err(nm::Refused::name)
            .and_then(|()| crate::native_particle_systems::admit(&mem, &mut opened, &key).map(|_| ()));
        if let Err(why) = verdict {
            out.asked("particle", 1, 0);
            out.refuse("particle", why.to_owned(), name, 1);
        }
    }
    Ok(())
}
