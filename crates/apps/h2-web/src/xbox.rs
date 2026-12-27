//! A level for Halo 2 on the original Xbox, made for Studio in the browser
//! (docs/apps/studio/xbox-export.md, "In the browser"): the level as this
//! browser keeps it, through the code `h2studio` exports with
//! (`workspace::xbox`). It is laid out whole, so the page runs it in a worker
//! of its own, whose memory goes with it. The file stays in the page until the
//! visitor saves it, and is never sent anywhere.

use std::io::Cursor;
use std::path::Path;

use content::disc_mark;
use scenario_edit::marker_view::game_markers::record::tail_len;
use serde::{Deserialize, Serialize};
use workspace::base::Base;
use workspace::disc_assets::OfDisc;
use workspace::one_level::{build_level, touches};
use workspace::xbox::{self, Check, Project, STEPS, Swap};
use workspace::{Loaded, Target, scope_of};

use crate::{made_maps, scenario};

/// Where the patch of the level's geometry is among Studio's files.
pub const GEOMETRY: &str = "xbox/geometry";

/// The level to make a file of, and what is saved of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// The level's file name in small letters, `lockout.map`.
    pub map: String,
    /// The package of the level when it was made here, and not on the disc.
    pub own: Option<String>,
    /// The SHA-256 of the map that the patch at [`GEOMETRY`] was made for, when
    /// the level's geometry was changed.
    pub geometry: Option<String>,
    /// The folders of the packages that go in, in load order.
    pub packages: Vec<String>,
    /// The game's 256 directions of bumps, as [`crate::package_build::Ask`]
    /// has them.
    pub bumps: Vec<[u8; 4]>,
}

/// What came of it.
#[derive(Debug)]
pub struct Made {
    pub check: Check,
    /// The file, unless something stops it.
    pub bytes: Option<Vec<u8>>,
    /// It holds something built from the visitor's own disc.
    pub of_disc: bool,
}

/// Asks the browser for the memory at once, before anything is begun. It stays
/// the module's, so what follows has it.
fn room(level: u64) -> Result<(), String> {
    let bytes = xbox::memory(level);
    let none = || {
        format!(
            "it takes about {} MB of memory, and this browser gives the page less. Close other tabs or use a computer with more, or export it with h2studio",
            bytes >> 20
        )
    };
    let mut all = Vec::<u8>::new();
    all.try_reserve_exact(usize::try_from(bytes).map_err(|_| none())?).map_err(|_| none())?;
    // Else the compiler may leave out memory that nothing uses.
    std::hint::black_box(&mut all);
    Ok(())
}

/// Makes the file of `ask`, with Studio's files under `data` and the disc's
/// maps in `maps`. `says` hears each step and how many of how many are done.
pub fn make(ask: &Ask, data: &Path, maps: &Path, mut says: impl FnMut(&str, usize, usize)) -> Result<Made, String> {
    let of = 2 + STEPS.len();
    let name = ask.map.strip_suffix(".map").unwrap_or(&ask.map);
    let unread = |e: std::io::Error| format!("{name}: {e}");
    let own = ask.own.as_ref().map(|own| data.join("maps").join(own));
    let file = own.as_ref().zip(ask.own.as_ref()).map_or_else(|| maps.join(&ask.map), |(dir, own)| dir.join(format!("{own}.map")));
    says("Asking the browser for the memory", 0, of);
    room(hostfs::metadata(&file).map_err(unread)?.len())?;

    says("Reading the level", 0, of);
    workspace::bumps::lend(ask.bumps.as_slice().try_into().ok());
    let mut level = match &ask.own {
        Some(own) => made_maps::whole(data, own)?,
        None => hostfs::read(&file).map_err(unread)?,
    };
    if let Some(sum) = &ask.geometry {
        let patch = hostfs::read(data.join(GEOMETRY)).map_err(unread)?;
        level = scenario::lay(level, sum, &patch).map_err(|e| format!("the geometry saved of it does not go on it: {e}"))?;
    }
    // The areas of its flags come after a map, and the original has none.
    let mut flag_areas = cut_tail(&mut level);

    says("Putting your changes in it", 1, of);
    let packages = ask.packages.iter().map(|dir| Loaded::from_dir(Path::new(dir)).map_err(|e| e.to_string()));
    let packages = packages.collect::<Result<Vec<_>, _>>()?;
    let header = map::Header::read_region(&mut Cursor::new(&level[..]), 0, level.len() as u64).map_err(|e| format!("{name}: {e}"))?;
    let target = Target { name, scope: scope_of(header.cache_type) };
    let mut lacks = Vec::new();
    if packages.iter().any(|p| touches(&p.package.manifest, &target)) {
        let mut disc = OfDisc(maps.to_owned());
        let (built, report) = build_level(Base::Bytes(&level), &packages, &target, Some(&mut disc))?;
        level = built.materialise(level);
        lacks = report.skipped;
        flag_areas |= cut_tail(&mut level);
    }

    let sources = own.zip(ask.own.as_ref()).map(|(dir, own)| dir.join("sources").join(own));
    let painted = sources.as_deref().map(starter_map::sky::with_clouds_painted).transpose().map_err(|e| e.to_string())?;
    let skies: Vec<_> = painted.flatten().into_iter().map(|[was, now]| Swap { was, now }).collect();
    let items: Vec<_> = packages
        .iter()
        .flat_map(|p| p.package.manifest.items.iter().enumerate().map(|(n, item)| (p.package.name(), n, item)))
        .collect();
    let project = Project { items: &items, map: name, skies: &skies, flag_areas, lacks: &lacks };
    let of_disc = disc_mark::holds(&level);
    let made = xbox::make_step(&level, &project, &mut |step| says(STEPS[step], 2 + step, of))?;
    Ok(Made { check: made.check, bytes: made.bytes, of_disc })
}

/// Takes what follows the map out of `level`. Whether there was anything.
fn cut_tail(level: &mut Vec<u8>) -> bool {
    let tail = tail_len(&mut Cursor::new(&level[..]), level.len() as u64) as usize;
    level.truncate(level.len() - tail);
    tail > 0
}

#[cfg(test)]
mod tests {
    use map::build::{Block, TagPayload, TagSet};
    use map::target::retail_groups;
    use map::{CacheType, FourCC};
    use workspace::xbox::Fate;

    use super::*;

    const PACKAGE: &str = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n\n[[item]]\nkind = \"tag\"\nsource = \"a.jpt!.yaml\"\ntag = 'invented\\dmg\\a'\nmaps = [\"tiny\"]\n";

    /// A level of invented tags.
    fn tiny() -> Vec<u8> {
        let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
        set.groups = retail_groups();
        set.strings = vec![Some(String::new())];
        set.globals = set.add_tag(FourCC(*b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
        set.scenario = set.add_tag(FourCC(*b"scnr"), "invented\\scenarios\\tiny", TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
        set.build().unwrap().0
    }

    #[test]
    fn a_level_has_what_its_package_adds_and_says_each_step() {
        let dir = tempfile::tempdir().unwrap();
        let mine = dir.path().join("mine");
        std::fs::create_dir(&mine).unwrap();
        std::fs::write(mine.join("package.toml"), PACKAGE).unwrap();
        std::fs::write(mine.join("a.jpt!.yaml"), "fields:\n  damage_lower_bound: 5.0\n").unwrap();
        std::fs::write(dir.path().join("tiny.map"), tiny()).unwrap();
        let ask = Ask { map: "tiny.map".into(), packages: vec![mine.to_str().unwrap().into()], ..Ask::default() };
        let mut heard = Vec::new();
        let made = make(&ask, dir.path(), dir.path(), |_, done, of| heard.push((done, of))).unwrap();
        assert!(made.check.of(Fate::Stops).next().is_none() && !made.of_disc);
        let bytes = made.bytes.expect("a file");
        let map = map::Map::from_reader(Cursor::new(&bytes[..])).unwrap();
        assert!(map.tags().iter().any(|t| t.name.as_deref() == Some("invented\\dmg\\a")));
        assert_eq!(heard, [(0, 6), (0, 6), (1, 6), (2, 6), (3, 6), (4, 6), (5, 6)]);
    }

    #[test]
    fn an_ask_is_read_as_the_page_writes_it() {
        let read: Ask = serde_json::from_str(r#"{"map":"tiny.map","own":null,"geometry":null,"packages":["/data/packages/mine"],"bumps":[]}"#).unwrap();
        assert_eq!(read, Ask { map: "tiny.map".into(), packages: vec!["/data/packages/mine".into()], ..Ask::default() });
    }

    #[test]
    fn a_level_that_is_not_there_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let ask = Ask { map: "none.map".into(), ..Ask::default() };
        assert!(make(&ask, dir.path(), dir.path(), |_, _, _| {}).unwrap_err().starts_with("none: "));
    }
}
