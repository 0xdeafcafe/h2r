//! Halo 1 campaign levels as Halo 2 tags for the tag store
//! (docs/games/h1/campaign/campaign.md, docs/games/h1/asset-store-levels.md).
//!
//! A level is converted onto a **retail Halo 2 campaign map** (the base,
//! [`BASE`]), whose tags stand in as the Halo 2 templates the level names.
//! On top of it:
//!
//! - [`structure`]: every Halo 1 structure BSP (collision, MOPP, render
//!   geometry, Halo 1's lightmap, generated AI pathfinding) in the base's
//!   BSP slots and new `sbsp`/`ltmp` tags past them, through `h1_convert`'s
//!   writer;
//! - [`scenario`]: the level's own scenario ([`scenario::fresh_root`]),
//!   with Halo 1's sky, player starts, object placements, AI and scripts;
//! - [`manifest`]: the level's scenario path.
//!
//! [`convert_set`] gives the level's tags as a set; `h1_convert::level`
//! turns it into the store's loose tags. No map is written.
//!
//! No game data is in this crate or its tests. The `#[ignore]` tests read
//! the owner's discs at run time.
#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod cutscenes;
mod actor_control;
mod ai_control_characters;
mod ai_control_roster;
pub mod manifest;
pub mod profiles;
pub mod recordings;
mod roster;
pub mod scenario;
mod squad_roster;
pub mod structure;

use std::collections::HashMap;
use std::io::{Read, Seek};

use h1_map::H1Map;
use h1_map::phase;
use map::Map;
use tags::repo::TagKey;

use map::build::{TagPayload, TagSet};

/// The retail Halo 2 level a converted campaign level is built on: Delta
/// Halo. Its sandbox is the closest to a30's (Covenant elites, grunts and
/// jackals against marines, outdoors on a ring), and it holds every Halo 2
/// template `h1_objects` needs for a30's weapons, equipment and vehicles
/// (warthog, ghost, banshee).
pub const BASE: &str = "05a_deltaapproach";

/// The base each Halo 1 campaign level is built on: [`BASE`] for all ten.
/// 05a is the only campaign base with the pelican, phantom, wraith and
/// Covenant turret templates next to the warthog, ghost, scorpion and
/// banshee (docs/games/h1/campaign/campaign.md §9).
pub fn base_for(_level: &str) -> &'static str {
    BASE
}

/// Why a conversion failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    H1(#[from] h1_map::Error),
    #[error(transparent)]
    Map(#[from] map::Error),
    #[error(transparent)]
    Convert(#[from] h1_convert::Error),
    #[error(transparent)]
    Models(#[from] h1_assets::models::Error),
    #[error("{0}")]
    Invalid(String),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(s: impl Into<String>) -> Error {
    Error::Invalid(s.into())
}

/// What the scripts layer needs besides the level: Halo 1's builtin table
/// (from its XBE) and the translation to Halo 2's.
pub struct Scripting {
    /// Halo 1's builtins and types.
    pub catalog: crate::scripts::Catalog,
    /// Halo 2's.
    pub target: crate::scripts::translate::Target,
    /// The mapping between them.
    pub table: crate::scripts::translate::Table,
}

impl Scripting {
    /// From Halo 1's XBE, Halo 2's, and every Halo 2 scenario (for the
    /// builtin names and external globals Halo 2's table leaves unnamed).
    pub fn new(h1_xbe: &[u8], h2_xbe: &[u8], h2_scenarios: &[hs::Scenario]) -> Result<Self> {
        // The converted scripts' marked calls validate through `hs`.
        h1_tags::register();
        let parse = |b| xbe::Xbe::parse(b).map_err(|e| invalid(format!("xbe: {e}")));
        let catalog = crate::scripts::Catalog::from_xbe(&parse(h1_xbe)?)
            .map_err(|e| invalid(format!("Halo 1 builtins: {e}")))?;
        let mut c = hs::Catalog::from_xbe(&parse(h2_xbe)?)
            .map_err(|e| invalid(format!("Halo 2 builtins: {e}")))?;
        for s in h2_scenarios {
            c.observe(s)
                .map_err(|e| invalid(format!("Halo 2 scripts: {e}")))?;
        }
        let mut target = crate::scripts::translate::Target::from_catalog(&c);
        for s in h2_scenarios {
            target.observe_externals(s);
        }
        let table = crate::scripts::translate::Table::build(&catalog, &target);
        Ok(Self {
            catalog,
            target,
            table,
        })
    }
}

/// Which layers to convert. Structure, sky and player starts are always
/// written.
pub struct Options<'a> {
    /// Weapons, equipment, vehicles and the player biped (h1_objects).
    pub objects: bool,
    /// Squads, zones, orders (h1ai).
    pub ai: bool,
    /// Scripts (h1scripts), with hooks resolved to what was placed.
    pub scripts: Option<&'a Scripting>,
    /// Halo 1's cinematics and the a10 tutorial: played or skipped. `None`
    /// (the default) plays all ten levels as authored
    /// ([`cutscenes::default_for`]; docs/games/h1/campaign/campaign.md, Cutscenes).
    pub cutscenes: Option<crate::scripts::compile::Cutscenes>,
    /// The animation graphs and recorded animations the scripts name
    /// ([`cutscenes`]); off measures what they cost.
    pub cutscene_data: bool,
    /// The animation graphs alone (their animation data is raw in the map
    /// file, which the campaign cache bounds).
    pub cutscene_graphs: bool,
    /// Which of Halo 1's devices are placed.
    pub devices: Devices,
}
/// Which of Halo 1's devices a conversion places.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Devices {
    /// Machines, controls and light fixtures (as machines).
    #[default]
    All,
    /// Machines and controls: no light fixtures (Halo 2 has no `lifi`, so
    /// they are lamp models that give no light).
    NoLightFixtures,
    /// None.
    None,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            objects: true,
            ai: true,
            scripts: None,
            cutscenes: None,
            cutscene_data: true,
            cutscene_graphs: true,
            devices: Devices::All,
        }
    }
}

/// What a conversion wrote and left out, layer by layer.
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// Halo 1 level name.
    pub level: String,
    /// The Halo 2 map it was built on.
    pub base: String,
    /// Per converted BSP.
    pub bsps: Vec<structure::BspReport>,
    /// The scenario's layers.
    pub scenario: scenario::ScenarioReport,
    /// Everything left out, one line each, with the reason.
    pub dropped: Vec<String>,
    /// All Halo 1 looping definitions in the level and their local sample bytes.
    pub looping_sounds: usize,
    pub looping_bytes: u64,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} on {}: {} looping sounds ({:#x} sample bytes)",
            self.level, self.base, self.looping_sounds, self.looping_bytes
        )?;
        for b in &self.bsps {
            writeln!(f, "  {b}")?;
        }
        write!(f, "{}", self.scenario)?;
        for d in &self.dropped {
            writeln!(f, "  dropped: {d}")?;
        }
        Ok(())
    }
}

/// What a conversion has made when its scenario is written.
struct Assembled {
    level: String,
    set: TagSet,
    report: Report,
    /// The rows of each `unic` the level's text made, by its key in `set`:
    /// its payload in the store ([`h1_convert::level::LevelSet::payloads`]).
    payloads: HashMap<TagKey, Vec<u8>>,
}

/// The level's tags in a set: every BSP, the objects, the AI and the
/// scenario, written onto the base's set. Nothing is built.
fn assemble<R: Read + Seek>(h1: &H1Map, base: &mut Map<R>, opts: &Options) -> Result<Assembled> {
    let level = h1.header().name.to_ascii_lowercase();
    let mut report = Report {
        level: level.clone(),
        base: base.header().name.clone(),
        ..Report::default()
    };
    let scnr = scenario::BaseScenario::read(base)?;
    let ambience = h1_convert::ambience::read_campaign(h1)?;
    let bsps = &phase::time("bsp", || structure::prepare_all(h1, base, &ambience, &mut report))?;
    let objects_base = if opts.objects || opts.ai {
        let b = phase::time("base shader programs", || h1_objects::base::Base::read(base))
            .map_err(|e| invalid(format!("base: {e}")))?;
        Some(b)
    } else {
        None
    };
    let mut set = phase::time("tag set", || TagSet::from_map(base))?;
    let scenario_path = manifest::scenario_path(&level);
    set.name = level.clone();
    set.scenario_path = scenario_path.clone();
    let slot = set.scenario.index();
    set.slots[slot].name = Some(scenario_path.clone());

    // The level's background sounds and sound environments, which the
    // clusters and the scenario's palettes name.
    let raw_start = set.raw.len();
    let loops = phase::time("looping sounds", || h1_assets::sounds::looping::install_level_loops(h1, &mut set))
        .map_err(|e| invalid(format!("{}: looping sounds: {e}", level)))?;
    report.looping_sounds = loops.len();
    report.looping_bytes = set.raw[raw_start..].iter().map(|r| r.bytes.len() as u64).sum();
    let sounds = phase::time("ambience", || ambience.install(&mut set))?.bounded();

    // Halo 1's indoor fog, if the level has one, is the scenario's
    // atmosphere element 0, which every skyless cluster names
    // (`scenario::indoor_fog`).
    let indoor = scenario::indoor_fog(h1)?.map(|_| 0u8);

    // Every Halo 1 BSP: the base's slots first, then new sbsp/ltmp tags
    // under Halo 1's names.
    let mut slots = Vec::new();
    for (i, b) in bsps.iter().enumerate() {
        let (sbsp, ltmp) = match scnr.descriptors.get(i) {
            Some(d) => (d.sbsp, d.ltmp),
            None => (
                set.add_tag(map::FourCC(*b"sbsp"), &b.name, TagPayload::Empty)?,
                set.add_tag(map::FourCC(*b"ltmp"), &b.name, TagPayload::Empty)?,
            ),
        };
        let section = phase::time("bsp", || b.write(&mut set, sbsp, ltmp, &sounds, indoor))?;
        // The level's BSPs are Halo 1's, named so in every slot.
        for id in [sbsp, ltmp] {
            set.slots[id.index()].name = Some(b.name.clone());
        }
        slots.push(scenario::BspSlot {
            section,
            sbsp,
            ltmp,
            checksum: b.checksum,
            centroids: b.centroids(),
            sounds: b.sound_clusters.clone(),
        });
    }
    let pathfinding: Vec<_> = bsps.iter().map(|b| b.pathfinding.clone()).collect();
    // The native Sentinel behaviour style has no Halo 1 tag: a level with
    // Sentinels names Halo 2's by key (a template of the store, whichever
    // retail map holds it). The base may lack it; it is then an empty slot
    // of the set, which the store reads as that template.
    if opts.objects || opts.ai {
        let ai = crate::ai::h1::H1Ai::read(h1).map_err(|e| invalid(format!("ai: {e}")))?;
        let styl = map::FourCC(*b"styl");
        if ai.actors.iter().any(|(_, actor)| actor.kind.0 == 13)
            && set.find(styl, roster::SENTINEL_STYLE).is_none()
        {
            set.add_group(styl, None, None);
            set.add_tag(styl, roster::SENTINEL_STYLE, TagPayload::Empty)?;
        }
    }
    let mut locales = h1_assets::text::convert::Locales::from_map(base)
        .map_err(|e| invalid(format!("base text: {e}")))?;
    let base_rows = locales.len();
    let level_text = h1_assets::text::scenario::LevelText::install(h1, &mut set, &mut locales)
        .map_err(|e| invalid(format!("level text: {e}")))?;
    phase::time("scenario", || {
        scenario::write(
            h1,
            &mut set,
            &scnr,
            &slots,
            &pathfinding,
            bsps,
            &sounds,
            objects_base.as_ref(),
            opts,
            &level_text,
            &mut report,
        )
    })?;

    level_text.write_object_prompts(&mut set);
    let payloads: HashMap<_, _> = level_text
        .unic_payloads()
        .map(|(path, rows)| (TagKey::new(map::FourCC(*b"unic"), path), rows))
        .collect();
    if locales.len() != base_rows {
        locales.install_pinned(&mut set)
            .map_err(|e| invalid(format!("installing level text: {e}")))?;
    }

    Ok(Assembled {
        level,
        set,
        report,
        payloads,
    })
}

/// The level's own tags as a set for the tag store
/// ([`h1_convert::level::to_loose`]): no tag memory or file bound applies,
/// so nothing is left out for size. The Halo 1 assets are the level's own.
pub fn convert_set<R: Read + Seek>(
    h1: &H1Map,
    base: &mut Map<R>,
    opts: &Options,
) -> Result<h1_convert::level::LevelSet> {
    Ok(convert_set_reported(h1, base, opts)?.0)
}

/// [`convert_set`] with what the conversion wrote and left out, layer by
/// layer: the scripts' missing builtins, globals and hooks left `none`,
/// the AI's squads, zones and orders.
pub fn convert_set_reported<R: Read + Seek>(
    h1: &H1Map,
    base: &mut Map<R>,
    opts: &Options,
) -> Result<(h1_convert::level::LevelSet, Report)> {
    let a = assemble(h1, base, opts)?;
    let from_level = h1_convert::scratch::changed(base, &a.set);
    let scenario = h1
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"scnr"))
        .map(|t| t.name.to_ascii_lowercase())
        .ok_or_else(|| invalid(format!("{}: the map holds no scenario", a.level)))?;
    let set = h1_convert::level::LevelSet {
        set: a.set,
        from_level,
        scenario,
        payloads: a.payloads,
    };
    Ok((set, a.report))
}

/// Whether `p` stands on one of `pf`'s sectors: inside a sector's outline
/// seen from above, with the sector's plane at most `below` under `p` and
/// at most `above` over it.
pub fn on_sector(
    pf: &tags::pathfinding::PathfindingData,
    p: [f32; 3],
    below: f32,
    above: f32,
) -> bool {
    use pathfind::geom::{contains_xy, newell};
    (0..pf.sectors.len()).any(|k| {
        let Some(ring) = pf.sector_polygon(k) else {
            return false;
        };
        let poly: Vec<[f32; 3]> = ring.into_iter().map(|i| pf.vertices[i]).collect();
        if poly.len() < 3 || !contains_xy(&poly, p[0], p[1]) {
            return false;
        }
        let n = newell(&poly);
        if n[2].abs() < 1e-6 {
            return false;
        }
        let d = n[0] * poly[0][0] + n[1] * poly[0][1] + n[2] * poly[0][2];
        let z = (d - n[0] * p[0] - n[1] * p[1]) / n[2];
        z <= p[2] + above && p[2] - z <= below
    })
}

#[cfg(test)]
mod tests;

pub mod ai;
pub mod scripts;
