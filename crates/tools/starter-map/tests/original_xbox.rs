//! New maps written for the original Xbox (docs/apps/studio/xbox-export.md),
//! put through the original's own loading code (`lifted::map_load`). Opt-in:
//! `H2_DISC` names the ISO and `H2_XBE` its `default.xbe`. The maps are
//! written to a temporary directory, deleted afterwards.
//!
//! ```sh
//! H2_DISC=disc/halo2.iso H2_XBE=disc/default.xbe cargo xtask test -p starter-map --disc -E 'binary(original_xbox)'
//! ```

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};

use lifted::image::Image;
use lifted::map_load::{LEANS_ON, Loader, names_its_maps};
use map::target::is_retail_group;
use map::{CacheTarget, Map};
use starter_map::{Kind, Request, Template, build_with, package_map, write};
use workspace::xbox::{self, Project};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Disc {
    /// Each map's name, and where it is in the ISO.
    maps: Vec<(String, u64, u64)>,
    loader: Loader,
    /// The headers of the maps every level leans on.
    others: [Vec<u8>; 3],
}

impl Disc {
    fn open() -> Res<Disc> {
        let file = std::env::var_os("H2_DISC").ok_or("set H2_DISC")?;
        let mut iso = xiso::Xiso::open(BufReader::new(File::open(file)?))?;
        let mut maps = Vec::new();
        for e in iso.entries()? {
            let name = e.path.rsplit(['/', '\\']).next().unwrap_or("");
            if let Some(stem) = name.strip_suffix(".map")
                && !e.is_dir
            {
                let at = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
                maps.push((stem.to_owned(), at, u64::from(e.size)));
            }
        }
        let mut disc = Disc { maps, loader: Loader::new(Image::require()), others: Default::default() };
        for (n, name) in LEANS_ON.into_iter().enumerate() {
            disc.others[n] = disc.read(name, 0x800)?;
        }
        Ok(disc)
    }

    /// The first `most` bytes of the map `name`.
    fn read(&self, name: &str, most: u64) -> Result<Vec<u8>, String> {
        let (_, at, size) =
            self.maps.iter().find(|(n, ..)| n == name).ok_or_else(|| format!("no {name}.map on the disc"))?;
        let read = || -> std::io::Result<Vec<u8>> {
            let mut file = File::open(std::env::var_os("H2_DISC").unwrap_or_default())?;
            file.seek(SeekFrom::Start(*at))?;
            let mut bytes = vec![0; most.min(*size) as usize];
            file.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        read().map_err(|e| format!("{name}.map: {e}"))
    }

    /// Through the original's loader, with what it took said as `what`.
    fn loads(&mut self, what: &str, file: &[u8]) -> Result<BTreeSet<u32>, String> {
        let [menu, shared, campaign] = &self.others;
        names_its_maps(file, [menu, shared, campaign])?;
        let took = self.loader.load(file)?;
        eprintln!(
            "{what}: {} bytes; {} tags in {} groups, {} without data, {} empty slots, {} structures; {:#x} of {:#x} of tag memory",
            file.len(),
            took.tags,
            took.groups,
            took.without_data.len(),
            took.empty,
            took.bsps,
            took.memory,
            took.room
        );
        Ok(took.without_data.into_iter().collect())
    }

    /// `source`, a map with nothing after its end, written for the original:
    /// nothing of ours is in the file, it is within what the original has,
    /// and the original's loader takes it.
    fn exports(&mut self, what: &str, source: &[u8]) -> Result<(), String> {
        let made = xbox::make(source, &Project { map: what, ..Project::default() })?;
        for line in made.check.lines() {
            eprintln!("{what}: {line}");
        }
        let over: Vec<_> =
            made.check.gauges.iter().filter(|g| g.over()).map(|g| format!("{}: {}", g.what, g.told())).collect();
        if !over.is_empty() {
            return Err(format!("over what the original has: {}", over.join(", ")));
        }
        let bytes = made.bytes.ok_or("something stops it")?;
        let survey = tags::cache_export::survey_map(&bytes, CacheTarget::Xbox).map_err(|e| e.to_string())?;
        if !survey.is_clean() || !survey.refused.is_empty() {
            return Err(format!("something of ours is left: {survey:?}"));
        }
        if content::disc_mark::holds(&bytes) {
            return Err("our mark is in the file".into());
        }
        let map = Map::from_reader(Cursor::new(&bytes[..])).map_err(|e| e.to_string())?;
        let ours: Vec<_> =
            map.groups().iter().filter(|g| !is_retail_group(g.class)).map(|g| g.class.to_string()).collect();
        if !ours.is_empty() {
            return Err(format!("groups the original has not: {ours:?}"));
        }
        // A tag had its data before the export if it has none after it.
        let had = Map::from_reader(Cursor::new(source)).map_err(|e| e.to_string())?;
        let had: BTreeSet<u32> = had.tags().iter().filter(|t| t.location.is_some()).map(|t| t.id.0).collect();
        let lost: Vec<_> = self.loads(what, &bytes)?.intersection(&had).map(|t| format!("{t:08x}")).collect();
        if !lost.is_empty() {
            return Err(format!("tags that lost their data: {lost:?}"));
        }
        Ok(())
    }
}

/// Says every failure, not the first alone.
fn all_well(failed: Vec<String>) {
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The loader here is right about what it takes: the disc's own maps, as
/// they are and written again.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn the_originals_loader_takes_the_discs_maps_as_they_are_and_written_again() -> Res<()> {
    let mut disc = Disc::open()?;
    let mut failed = Vec::new();
    for name in ["ascension", "coagulation", "01a_tutorial", "mainmenu"] {
        let bytes = disc.read(name, u64::MAX)?;
        if let Err(why) = disc.loads(name, &bytes) {
            failed.push(format!("{name}: {why}"));
        }
        if name != "mainmenu"
            && let Err(why) = disc.exports(name, &bytes)
        {
            failed.push(format!("{name}, written again: {why}"));
        }
    }
    all_well(failed);
    Ok(())
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn the_originals_loader_takes_each_kind_of_new_map() -> Res<()> {
    let mut disc = Disc::open()?;
    let mut failed = Vec::new();
    let campaign = [(starter_map::FIRST, Kind::Campaign), ("courtyard", Kind::Campaign)];
    for (template, kind) in
        starter_map::TEMPLATES.map(|(name, _)| (name, Kind::Multiplayer)).into_iter().chain(campaign)
    {
        let what = format!("{template}, {}", kind.name());
        let data = tempfile::tempdir()?;
        let mut run = || -> Res<()> {
            let built = {
                let read = |name: &str| disc.read(name, u64::MAX);
                build_with(&Template::named(template)?, &Request::new("Old Console", kind)?, &read, None)?
            };
            let written = write(&built, data.path(), false)?;
            let mut level = package_map(data.path(), &written.name)?;
            // The areas of the flags follow the map, as they do for Studio.
            let tail = scenario_edit::marker_view::game_markers::record::tail_len(
                &mut Cursor::new(&level),
                level.len() as u64,
            );
            level.truncate(level.len() - tail as usize);
            Ok(disc.exports(&what, &level)?)
        };
        if let Err(why) = run() {
            failed.push(format!("{what}: {why}"));
        }
    }
    all_well(failed);
    Ok(())
}
