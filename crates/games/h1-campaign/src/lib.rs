//! Halo 1 campaign levels as Halo 2 tags for the tag store
//! (docs/games/h1/campaign/campaign.md, docs/games/h1/asset-store-levels.md).
//!
//! The exported Halo 2 campaign gameplay tags provide the template keys.
//! Each level starts with a fresh tag set and owns its scenario and BSPs.
//!
//! - [`structure`]: every Halo 1 structure BSP (collision, MOPP, render
//!   geometry, Halo 1's lightmap, generated AI pathfinding) in a new
//!   `sbsp`/`ltmp` pair, through `h1_convert`'s writer;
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
mod store;
pub use store::exported_scripts;

use std::collections::HashMap;

use h1_map::{H1Map, phase};
use h1_objects::base::Base;
use map::FourCC;
use map::build::TagPayload;
use tags::repo::{TagKey, TagRepo};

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
    Repo(#[from] tags::repo::Error),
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
            "{}: {} looping sounds ({:#x} sample bytes)",
            self.level, self.looping_sounds, self.looping_bytes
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

/// The level's own tags, before the store resolves the scenario's references.
pub fn convert_set(
    h1: &H1Map,
    base: &Base,
    repo: &mut TagRepo,
    opts: &Options,
) -> Result<h1_convert::level::LevelSet> {
    Ok(convert_set_reported(h1, base, repo, opts)?.0)
}

/// [`convert_set`] with a breakdown of the scenario, scripts, AI and BSPs.
/// `base` must use the campaign gameplay keys indexed by `repo`.
pub fn convert_set_reported(
    h1: &H1Map,
    base: &Base,
    repo: &mut TagRepo,
    opts: &Options,
) -> Result<(h1_convert::level::LevelSet, Report)> {
    let level = h1.header().name.to_ascii_lowercase();
    let mut report = Report { level: level.clone(), ..Report::default() };
    let scenario = h1.scenario().name.to_ascii_lowercase();
    let ambience = h1_convert::ambience::read_campaign(h1)?;
    let bsps = &phase::time("bsp", || structure::prepare_all(h1, base, &ambience, &mut report))?;
    let mut set = h1_convert::level::new_set(
        map::CacheType::Campaign,
        &level,
        &scenario,
        &base.tags,
        scenario::fresh_root(),
    )?;
    set.strings = repo.strings()?;
    if opts.objects || opts.ai {
        store::template(repo, &mut set, *b"char", r"ai\generic")?;
        let ai = crate::ai::h1::H1Ai::read(h1).map_err(|e| invalid(format!("ai: {e}")))?;
        if ai.actors.iter().any(|(_, actor)| actor.kind.0 == 13) {
            store::template(repo, &mut set, *b"styl", roster::SENTINEL_STYLE)?;
        }
    }
    let first = set.slots.len();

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

    // Preserve source order for switch_bsp, trigger volumes and placements.
    let mut slots = Vec::new();
    for b in bsps {
        let sbsp = set.add_tag(FourCC(*b"sbsp"), &b.name, TagPayload::Empty)?;
        let ltmp = set.add_tag(FourCC(*b"ltmp"), &b.name, TagPayload::Empty)?;
        let section = phase::time("bsp", || b.write(&mut set, sbsp, ltmp, &sounds, indoor))?;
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
    let mut locales = store::locales(repo)?;
    let level_text = h1_assets::text::scenario::LevelText::install(h1, &mut set, &mut locales)
        .map_err(|e| invalid(format!("level text: {e}")))?;
    phase::time("scenario", || {
        scenario::write(
            h1,
            &mut set,
            &slots,
            &pathfinding,
            bsps,
            &sounds,
            base,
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
    // Only newly allocated keys are local. The builder places their locale
    // and sound rows after resolving the selected gameplay globals.
    let from_level = set.slots[first..]
        .iter()
        .filter_map(|slot| Some(TagKey::new(slot.tag.as_ref()?.group, slot.name.as_deref()?)))
        .collect();
    let level = h1_convert::level::LevelSet { set, from_level, scenario, payloads };
    Ok((level, report))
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
