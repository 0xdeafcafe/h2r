//! The builds a Forge session in the browser asks for while it is played
//! (docs/apps/web-runtime/web-forge.md, "The builds of a session"): the AI
//! ground, the play copy of **Rebuild map** and the bots' nav, done in a
//! worker of the page's. Each is the desktop's (`boot::ground_builder`,
//! `boot::nav_builder`): `forge_build` over the disc's maps, and `forge_nav`
//! over the map that gives.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bots::cache::Stamp;
use firefight_kit::builtin::SHIP_DONORS;
use forge::jobs::{Donor, Made, Work};
use forge::{GroundClassCost, GroundProblem, GroundReceipt, GroundReport, NavLine, NavProblem, NavReport};
use forge_doc::{BlockKind, ForgeDoc, Limits, MapRef};
use scenario_edit::MapSource;
use tag_repo_build::extract::file_hash;

use crate::firefight_maps::extract_levels;
use crate::forge_maps::find;

/// Does `work` over the maps in the folder `maps`, with an empty tag tree at
/// `tree`, and answers with the built map's bytes, or the mesh's. An `Err` is
/// a sentence for the player.
pub fn run(work: Work, maps: &Path, tree: &Path, says: &dyn Fn(&str, usize, usize)) -> Result<(Made, Vec<u8>), String> {
    match work {
        Work::Donors { classes } => Ok((Made::Donors { classes: donors(&classes, maps, says)? }, Vec::new())),
        Work::Copy { document } => {
            let built = build(&read(&document)?, maps, tree, says)?;
            Ok((Made::Copy, built.map_bytes().to_vec()))
        }
        Work::Ground { document } => {
            let built = build(&read(&document)?, maps, tree, says)?;
            let report = built.ground.as_ref().map(ground_report).ok_or("The document asks for no AI ground.")?;
            Ok((Made::Ground { report }, built.map_bytes().to_vec()))
        }
        Work::Nav { document, base } => {
            let base = counts(&base)?;
            let built = build(&read(&document)?, maps, tree, says)?;
            says("Finding where bots can walk", 1, 2);
            let input = forge_nav::read::read(built.map_bytes(), |block, index| added(&base, block, index))?;
            let generated = forge_nav::generate(&input)?;
            // The mesh goes to a game of this same build, for this session.
            Ok((Made::Nav { report: nav_report(&generated) }, generated.data.to_bytes(Stamp::now(0))))
        }
    }
}

fn read(document: &str) -> Result<ForgeDoc, String> {
    ForgeDoc::from_bytes(document.as_bytes(), &Limits::default()).map_err(|e| format!("The map does not read: {e}"))
}

fn build(doc: &ForgeDoc, maps: &Path, tree: &Path, says: &dyn Fn(&str, usize, usize)) -> Result<forge_build::Built, String> {
    ground_tags(doc, maps, tree, says)?;
    says("Adding the pieces", 0, 2);
    forge_build::build_in(doc, tree, |name| find(maps, name).map(MapSource::file)).map_err(|e| e.to_string())
}

/// Puts the tags the AI ground of `doc` copies in the tag tree at `tree`: the
/// Elite's level and each class's donor. Nothing for a document without one.
pub(crate) fn ground_tags(doc: &ForgeDoc, maps: &Path, tree: &Path, says: &dyn Fn(&str, usize, usize)) -> Result<(), String> {
    let Some(recipe) = doc.ground_recipe().map_err(|e| e.to_string())? else {
        return Ok(());
    };
    says("Reading the campaign's enemies", 0, 2);
    let mut levels = BTreeSet::from([SHIP_DONORS[0].to_owned()]);
    levels.extend(recipe.classes.iter().map(|class| class.donor.map.to_ascii_lowercase()));
    let levels: Vec<String> = levels.into_iter().collect();
    extract_levels(maps, tree, &levels).map_err(|e| format!("The campaign's enemies were not read: {e}."))
}

/// The donor of each class `names` names: the first of its campaign maps
/// (`firefight_kit::retail::CLASSES`) the disc has, with its hash. Each donor
/// is hashed once.
fn donors(names: &[String], maps: &Path, says: &dyn Fn(&str, usize, usize)) -> Result<Vec<Donor>, String> {
    let mut hashed: Vec<MapRef> = Vec::new();
    let mut out = Vec::with_capacity(names.len());
    for (at, name) in names.iter().enumerate() {
        says("Finding the enemies on the disc", at, names.len());
        let class = firefight_kit::retail::CLASSES
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("{name} is no enemy class."))?;
        let (map, path) = class
            .donors
            .iter()
            .find_map(|&map| Some((map, find(maps, map)?)))
            .ok_or_else(|| format!("The {name} class needs one of {} on the disc.", class.donors.join(", ")))?;
        if let Some(donor) = hashed.iter().find(|d| d.map == map) {
            out.push(Donor { name: name.clone(), donor: donor.clone() });
            continue;
        }
        let unread = |e: String| format!("The donor {map} does not read ({e}).");
        let file = hostfs::File::open(path).map_err(|e| unread(e.to_string()))?;
        let hash = file_hash(file).map_err(|e| unread(e.to_string()))?;
        let donor = MapRef { map: map.to_owned(), sha256: hash.parse().map_err(|_| unread(format!("{hash} is no hash")))? };
        hashed.push(donor.clone());
        out.push(Donor { name: name.clone(), donor });
    }
    Ok(out)
}

fn counts(base: &BTreeMap<String, u32>) -> Result<BTreeMap<BlockKind, u32>, String> {
    base.iter()
        .map(|(name, &count)| Ok((BlockKind::from_name(name).ok_or_else(|| format!("{name} is no block of a map."))?, count)))
        .collect()
}

/// Whether entry `index` of `block` is one the document adds: at or past the
/// loaded map's own count.
fn added(base: &BTreeMap<BlockKind, u32>, block: BlockKind, index: usize) -> bool {
    base.get(&block).is_none_or(|&count| index >= count as usize)
}

/// The session's report of an AI ground build.
fn ground_report(report: &forge_build::GroundReport) -> GroundReport {
    GroundReport {
        classes: forge_doc::waves::GROUND_CLASSES
            .iter()
            .map(|c| (*c).to_owned())
            .chain(report.classes.iter().map(|c| c.name.clone()))
            .collect(),
        cut: report.cut.clone(),
        costs: report
            .classes
            .iter()
            .map(|c| GroundClassCost { name: c.name.clone(), tags: c.tags, bytes: c.bytes })
            .collect(),
        zones: report.zones,
        squads: report.squads,
        sectors: report.sectors.clone(),
        problems: report
            .problems
            .iter()
            .map(|p| GroundProblem { label: p.label.to_owned(), position: p.position, reason: p.reason.to_owned() })
            .collect(),
        receipt: Some(GroundReceipt {
            base: report.receipt.base.to_string(),
            labels: report.receipt.labels.to_string(),
            kit_version: report.receipt.recipe.kit_version,
        }),
    }
}

/// The session's report of a nav generation.
fn nav_report(made: &forge_nav::Generated) -> NavReport {
    let mut links = BTreeMap::new();
    for edge in &made.data.nav.edges {
        *links.entry(forge_nav::link_name(edge.kind).to_owned()).or_insert(0) += 1;
    }
    NavReport {
        sectors: made.sectors(),
        links,
        out_of_map: made.out_of_map(),
        solids: made.solids,
        problems: made
            .problems
            .iter()
            .map(|p| NavProblem { kind: p.kind.name().into(), what: p.what.clone(), position: p.position, reason: p.reason.clone() })
            .collect(),
        lines: made
            .overlay()
            .into_iter()
            .map(|l| NavLine { kind: l.kind.name().into(), a: l.a, b: l.b })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_hash::Sha256;

    fn quiet(_: &str, _: usize, _: usize) {}

    #[test]
    fn a_class_takes_its_first_donor_the_disc_has() {
        let maps = tempfile::tempdir().unwrap();
        std::fs::write(maps.path().join("01b_SpaceStation.map"), b"a level").unwrap();
        let names = ["grunt".to_owned(), "drone".to_owned()];
        let got = donors(&names, maps.path(), &quiet).unwrap();
        let donor = MapRef { map: "01b_spacestation".into(), sha256: Sha256::of(b"a level") };
        assert_eq!(got, names.map(|name| Donor { name, donor: donor.clone() }));

        let none = donors(&["brute".into()], maps.path(), &quiet).unwrap_err();
        assert!(none.starts_with("The brute class needs one of"), "{none}");
        assert_eq!(donors(&["cow".into()], maps.path(), &quiet).unwrap_err(), "cow is no enemy class.");
    }

    #[test]
    fn only_the_entries_the_document_adds_are_solids() {
        let base = counts(&BTreeMap::from([(BlockKind::Scenery.name().to_owned(), 4)])).unwrap();
        assert!(!added(&base, BlockKind::Scenery, 3));
        assert!(added(&base, BlockKind::Scenery, 4));
        assert!(added(&base, BlockKind::Crates, 0));
        assert!(counts(&BTreeMap::from([("cows".to_owned(), 1)])).is_err());
    }

    #[test]
    fn a_document_that_does_not_read_is_a_sentence() {
        let maps = tempfile::tempdir().unwrap();
        let why = run(Work::Copy { document: "{".into() }, maps.path(), maps.path(), &quiet).unwrap_err();
        assert!(why.starts_with("The map does not read"), "{why}");
    }
}
