//! The room as a map: a fresh one-structure level cut over the tags of the
//! level that is open, with the player and the weapons it has.

use anyhow::{Context, Result, bail};
use content_kit::stage::kit::{Facts, Keys};
use content_kit::stage::map::{self as stage, Base, Over, Project};
use map::CacheType;
use scenario_core::MapSource as Source;
use scenario_core::geometry::shared_sources;
use tag_repo_build::{MapSource, SharedFiles};
use tags::repo::{Body, TagKey, TagSource};
use tags::schema::Schema;

use crate::{Colours, LEVEL, course};

/// What the room is made for.
pub struct Wish {
    /// The tag that has to be in it.
    pub subject: TagKey,
    /// A lane for a vehicle is left between the targets.
    pub driven: bool,
    pub colours: Colours,
}

/// A room that is laid out, and can be dressed before it is built.
pub struct Room {
    pub over: Over,
    /// The player's own body.
    pub biped: String,
    project: Project,
}

impl Room {
    pub fn plan(src: &mut dyn TagSource, base: &Base, wish: Wish) -> Result<Self> {
        let kind = match base.cache_type {
            CacheType::Campaign => starter_map::Kind::Campaign,
            CacheType::Multiplayer => starter_map::Kind::Multiplayer,
            _ => bail!("Open a campaign or multiplayer level to try this tag"),
        };
        let template = starter_map::Template::named("range")?;
        let common = template.common(kind);
        let facts = Facts::read_for(src, &base.globals, common.biped)?;
        let (layout, brushed) = course::build(facts.player, wish.driven, wish.colours).map_err(anyhow::Error::msg)?;
        let project = Project {
            name: LEVEL.into(),
            mode: "fresh".into(),
            base: base.map.clone(),
            scenario: common.scenario_path(LEVEL),
            kits: vec!["stage".into()],
        };
        let keys = Keys::new(&project.scenario);
        let mut original = src.read(&base.scenario)?.context("missing scenario")?;
        // Use the starter's list of script, encounter and AI blocks. The range
        // has no squads, so nothing needs pathfinding data.
        if kind == starter_map::Kind::Campaign {
            let Body::Tree(tree) = &mut original.body else { bail!("The scenario is an alias") };
            for block in &template.campaign.clear {
                let at = block.offset()?;
                tree.losses.retain(|line| stage::lost_block(line) != Some(at));
                stage::empty_block(tree, 0, at);
            }
        }
        let (scenario, scenario_edit) = stage::edit_scenario(original, base, &keys, &layout)?;
        // The scenario no longer places the subject. Keep it explicitly, and
        // keep the weapons there are to choose from.
        let mut roots = vec![wish.subject];
        roots.extend(base.keys.iter().filter(|k| &k.group.0 == b"weap").cloned());
        let biped = common.biped.to_owned();
        let over = Over {
            layout, facts, keys, scenario, scenario_edit, roots,
            key: LEVEL.into(),
            brushed: Some(brushed),
            sky: None,
            volume: None,
            live_surfaces: None,
        };
        Ok(Self { over, biped, project })
    }

    /// The whole map file.
    pub fn build(self, src: &mut dyn TagSource, base: &Base) -> Result<Vec<u8>> {
        Ok(stage::build_over(src, base, &self.project, self.over)?.bytes)
    }
}

/// Does `job` on the tags of the level `source`, whose shared maps stand
/// beside it.
pub fn over<T>(source: &Source, job: impl FnOnce(&mut dyn TagSource, &Base) -> Result<T>) -> Result<T> {
    let schema = Schema::builtin();
    let mut shared = SharedFiles::default();
    for (resource, other) in shared_sources(source) {
        shared.set(schema, resource, other.open()?)?;
    }
    let mut src = MapSource::new(schema, source.open()?, &mut shared)?;
    let base = Base::from_map(&mut src, "source")?;
    job(&mut src, &base)
}

/// The room for `wish` over the level `source`, as the level is.
pub fn plain(source: &Source, wish: Wish) -> Result<Vec<u8>> {
    over(source, |src, base| Room::plan(src, base, wish)?.build(src, base))
}
