//! A private play copy. Keep the document open, take its edits with the
//! normal play snapshot, and cut a fresh single-BSP level over its tags.
//! The new tag table belongs to this child alone.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use anyhow::{Context, Result, bail};
use content_kit::stage::kit::{Facts, Keys};
use content_kit::stage::map::{self as stage, Base, Over, Project};
use map::CacheType;
use scenario_edit::save::PreviewSnapshot;
use tag_repo_build::{MapSource, SharedFiles};
use tags::repo::{Body, TagKey, TagSource};
use tags::schema::Schema;

use super::{App, Effects, TagDoc, TagId, course, effects, tag_api};
use crate::app::play_package::{With, build_over_copy};
use crate::play::{launch::PackageMap, raw_sync, tag_sync::{TagBaseline, Write}};

pub(super) const LEVEL: &str = "ick_range";

pub(super) struct Building {
    pub done: mpsc::Receiver<Result<Built, String>>,
    pub base: TagBaseline,
    pub revision: u64,
    pub shape: u64,
    pub raw: u64,
}

pub(super) struct Built {
    pub package: PackageMap,
    pub tags: TagDoc,
    pub checksum: u32,
}

fn key(doc: &TagDoc, id: TagId) -> Result<TagKey, String> {
    let entry = doc.tag(id).ok_or("The tag is no longer in the open level")?;
    Ok(TagKey::new(entry.group, entry.name.clone()))
}

impl Built {
    pub fn id(&self, doc: &TagDoc, tag: TagId) -> Result<TagId, String> {
        let key = key(doc, tag)?;
        tag_api::find_key(&self.tags, &key).ok_or_else(|| format!("{key} is missing from the range"))
    }
}

pub(super) fn start(app: &mut App, subject: TagId, mode: Effects) -> Result<Building, String> {
    let root = key(&app.tags, subject)?;
    let source = app.session.source().ok_or("Open a level first")?.clone();
    app.sync_modeling();
    app.sync_play_tags();
    app.read_play_package();
    let additions = app.play_with().map(|with| (Arc::clone(with), app.tags_root()));
    let scenario = app.session.scenario().ok_or("Open a scenario first")?;
    let snapshot = PreviewSnapshot::showing(scenario, &app.geometry_writes(), &app.bitmap_changes());
    let (send, done) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("ick preview range".into())
        .spawn(move || {
            let result = build(source, snapshot, additions, root, mode).map_err(|why| format!("Making the range: {why:#}"));
            let _ = send.send(result);
        })
        .map_err(|why| format!("Starting the range build: {why}"))?;
    Ok(Building {
        done, base: TagBaseline::of(&app.tags), revision: app.tags.rev(),
        shape: app.tags.shape_rev(), raw: raw_sync::doc_rev(app),
    })
}

fn build(
    source: scenario_edit::MapSource,
    snapshot: PreviewSnapshot,
    additions: Option<(Arc<With>, PathBuf)>,
    subject: TagKey,
    mode: Effects,
) -> Result<Built> {
    let package = PackageMap::new(LEVEL)?;
    let file = package.dir().join(format!("{LEVEL}.map"));
    let bytes = {
        let copy = package.dir().join("source.map");
        snapshot.write(&source, &copy).context("writing the edited tags")?;
        // As in Play, include assets the package adds to the document.
        // Only the private input copy receives them. The range's own
        // materials enter the build later and have no path back to Saved.
        if let Some((with, tree)) = additions {
            build_over_copy(&copy, &with, &tree).map_err(anyhow::Error::msg)?;
        }
        let schema = Schema::builtin();
        let mut shared = SharedFiles::default();
        for (resource, other) in scenario_edit::geometry::shared_sources(&source) {
            shared.set(schema, resource, other.open()?)?;
        }
        let map = scenario_edit::MapSource::file(copy).open()?;
        let mut src = MapSource::new(schema, map, &mut shared)?;
        let base = Base::from_map(&mut src, "source")?;
        cut(&mut src, &base, subject, mode)?
    };
    std::fs::remove_file(package.dir().join("source.map"))?;
    std::fs::write(&file, bytes)?;
    let mut map = scenario_edit::MapSource::file(file).open()?;
    let checksum = map.header().checksum;
    let mut tags = TagDoc::default();
    tags.load(&mut map)?;
    Ok(Built { package, tags, checksum })
}

pub(super) fn cut(src: &mut dyn TagSource, base: &Base, subject: TagKey, mode: Effects) -> Result<Vec<u8>> {
    let kind = match base.cache_type {
        CacheType::Campaign => starter_map::Kind::Campaign,
        CacheType::Multiplayer => starter_map::Kind::Multiplayer,
        _ => bail!("Open a campaign or multiplayer level to try this tag"),
    };
    let template = starter_map::Template::named("range")?;
    let common = template.common(kind);
    let mut facts = Facts::read_for(src, &base.globals, common.biped)?;
    let (layout, brushed) = course::build(facts.player).map_err(anyhow::Error::msg)?;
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
    let mut layer = effects::Layer::new(src);
    layer.install(mode, &base.globals, &mut facts, common.biped, &subject)
        .context("Ground and Chief effects (turn them off in Range options to try without them)")?;
    // The scenario no longer places the subject. Keep it explicitly, and
    // keep the weapons available to the pane's weapon picker.
    let mut roots = vec![subject];
    roots.extend(base.keys.iter().filter(|k| &k.group.0 == b"weap").cloned());
    let over = Over {
        layout, facts, keys, scenario, scenario_edit, roots,
        key: LEVEL.into(),
        brushed: Some(brushed),
        sky: None,
        volume: None,
        live_surfaces: None,
    };
    Ok(stage::build_over(&mut layer, base, &project, over)?.bytes)
}

pub(super) struct Running {
    pub built: Built,
    pub base: TagBaseline,
    pub revision: u64,
    pub shape: u64,
    pub raw: u64,
    pub sent: Vec<Write>,
}

impl super::On {
    pub(super) fn in_game(&self, doc: &TagDoc, tag: TagId) -> Result<TagId, String> {
        match &self.range {
            Some(range) => range.built.id(doc, tag),
            None => Ok(tag),
        }
    }
}

impl super::Play {
    pub(super) fn try_launch_range(&mut self, app: &mut App) -> Result<super::Went, String> {
        let building = self.trying.on.as_ref().and_then(|on| on.building.as_ref()).ok_or("No range build")?;
        let built = match building.done.try_recv() {
            Ok(built) => built?,
            Err(mpsc::TryRecvError::Empty) => return Ok(super::Went::Waits),
            Err(mpsc::TryRecvError::Disconnected) => return Err("The range build stopped".into()),
        };
        if self.is_paired() && !self.own_game() {
            return Err("Disconnect from the other game before trying the range".into());
        }
        let mut launch = self.prepare_launch(app, None, Some(&built.package))?;
        launch.hold = false;
        launch.bots = None;
        self.run_preview(app, launch, Some(built.package.clone()))?;
        app.pairing.start_failure = None;
        app.pairing.exited = None;
        app.pairing.view.choose(super::camera::Mode::Player, None);
        let on = self.trying.on.as_mut().expect("the range being started");
        let building = on.building.take().expect("the completed range build");
        on.pairing = self.pairing_id;
        on.range = Some(Running {
            built, base: building.base, revision: building.revision,
            shape: building.shape, raw: building.raw, sent: Vec::new(),
        });
        Ok(super::Went::Done)
    }

    pub(super) fn close_range(&mut self, app: &mut App, on: &super::On) {
        if let Some(range) = &on.range
            && self.package_preview.as_ref() == Some(&range.built.package)
        {
            self.stop_game(app);
            self.rest_tried = None;
            app.pairing.view.choose(on.before.view, None);
        }
    }
}
