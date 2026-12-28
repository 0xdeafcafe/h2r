//! A package built for Studio in the browser (docs/apps/studio-web/web-editor.md,
//! "A package built"): one level of the visitor's disc at a time, with the
//! code `h2studio` builds it with (`workspace::one_level`). The level is read
//! where it lies, and what the build changes of it is all that is held. The
//! page runs these in a worker of their own, puts the built level together out
//! of the disc's file and that, and never sends it anywhere.

use std::path::Path;

use content::disc_mark::{self, Way};
use content::patch::{FileSource, Overlay, OverlayView, Reader, Source};
use content::package::MapScope;
use serde::{Deserialize, Serialize};
use workspace::base::{Base, Shared};
use workspace::disc_assets::OfDisc;
use workspace::one_level::{LevelRow, build_level, ran, touches};
use workspace::{Loaded, Target, scope_of};

/// The package to build and what it builds with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    /// The folders of the packages the build applies, in load order: the
    /// package and what it requires.
    pub packages: Vec<String>,
    /// The levels to build, by their file names in small letters, else every
    /// one the package touches.
    #[serde(default)]
    pub maps: Vec<String>,
    /// The game's 256 directions of bumps, `R,G,B,A` each, else none: bumps
    /// are then kept whole.
    #[serde(default)]
    pub bumps: Vec<[u8; 4]>,
}

/// A level that is built, or why it is not.
#[derive(Debug)]
pub struct Level {
    pub row: LevelRow,
    /// What the build makes of the level's file.
    pub built: Option<Overlay>,
}

/// A run of a built level's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    /// Where it starts in the file of the disc, or none for one of the
    /// build's own bytes, which follow one another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    pub len: u64,
}

/// Builds the package of `ask` on the level in `file`, the disc's own, beside
/// the disc's other maps: a sky and a tag of another level are read from them.
/// `None` when the package has nothing for it.
pub fn level(ask: &Ask, file: &Path) -> Result<Option<Level>, String> {
    workspace::bumps::lend(ask.bumps.as_slice().try_into().ok());
    let packages = ask.packages.iter().map(|dir| Loaded::from_dir(Path::new(dir)).map_err(|e| e.to_string()));
    let packages = packages.collect::<Result<Vec<_>, _>>()?;
    let me = packages.iter().find(|p| p.package.name() == ask.id);
    let me = me.ok_or_else(|| format!("{} is not among the packages", ask.id))?;
    let name = file.file_stem().and_then(|n| n.to_str()).unwrap_or_default();

    let unread = |e: std::io::Error| format!("{name}: {e}");
    let mut source = FileSource::open(file).map_err(unread)?;
    let row = |scope: Option<MapScope>| LevelRow::new(name, scope);
    let scope = match map::Header::read_region(&mut hostfs::File::open(file).map_err(unread)?, 0, source.size()) {
        Ok(header) => scope_of(header.cache_type),
        // One that was asked for is told of; the others are other files.
        Err(e) if !ask.maps.is_empty() => return Ok(Some(Level { row: row(None).broken(format!("not a map: {e}")), built: None })),
        Err(_) => return Ok(None),
    };
    let target = Target { name, scope };
    if !touches(&me.package.manifest, &target) {
        return Ok(None);
    }
    let row = row(Some(scope));
    let shared = Shared::new(&mut source);
    let mut disc = OfDisc(file.parent().unwrap_or(Path::new("")).to_owned());
    Ok(match build_level(Base::Shared(&shared), &packages, &target, Some(&mut disc)) {
        Ok((_, report)) if !ran(&report, &ask.id) => None,
        Ok((built, report)) => {
            let mut row = row.built(&report, built.len());
            let export = packages.iter().filter(|loaded| ran(&report, loaded.package.name())).try_for_each(|loaded| {
                let files = loaded.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
                disc_mark::check_package(&loaded.package.manifest, files, Way::Export)
            }).map_err(|why| why.to_string()).and_then(|()| {
                let reader = Reader::new(OverlayView { overlay: &built, base: &mut source });
                if disc_mark::read_holds(reader).map_err(unread)? {
                    return Err(disc_mark::Refused { name: name.to_owned(), way: Way::Export }.to_string());
                }
                Ok(())
            });
            let built = match export {
                Ok(()) => Some(built),
                Err(why) => {
                    row.problems.push(why);
                    None
                }
            };
            Some(Level { row, built })
        }
        Err(why) => Some(Level { row: row.broken(why), built: None }),
    })
}

/// `built` as runs of the level's file, which starts at `begins` in the file
/// of the disc, and the build's own bytes.
pub fn parts(built: &Overlay, begins: u64) -> (Vec<Part>, Vec<u8>) {
    let (mut parts, mut own) = (Vec::new(), Vec::new());
    let mut at = 0;
    let between = |from: u64, to: u64, parts: &mut Vec<Part>, own: &mut Vec<u8>| {
        let shown = built.base_visible().clamp(from, to);
        if shown > from {
            parts.push(Part { at: Some(begins + from), len: shown - from });
        }
        if to > shown {
            parts.push(Part { at: None, len: to - shown });
            own.resize(own.len() + (to - shown) as usize, 0);
        }
    };
    for run in built.runs() {
        between(at, run.offset, &mut parts, &mut own);
        parts.push(Part { at: None, len: run.bytes.len() as u64 });
        own.extend_from_slice(&run.bytes);
        at = run.end();
    }
    between(at, built.len(), &mut parts, &mut own);
    (parts, own)
}

#[cfg(test)]
mod tests {
    use map::build::{Block, TagPayload, TagSet};
    use map::{CacheType, FourCC};

    use super::*;

    const PACKAGE: &str = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n\n[[item]]\nkind = \"tag\"\nsource = \"a.jpt!.yaml\"\ntag = 'invented\\dmg\\a'\nmaps = [\"tiny\"]\n";

    /// A level of invented tags.
    fn tiny() -> Vec<u8> {
        let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
        for group in [b"matg", b"jpt!"] {
            set.add_group(FourCC(*group), None, None);
        }
        set.add_tag(FourCC(*b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
        set.build().unwrap().0
    }

    fn folder() -> (tempfile::TempDir, Ask) {
        let dir = tempfile::tempdir().unwrap();
        let mine = dir.path().join("mine");
        std::fs::create_dir(&mine).unwrap();
        std::fs::write(mine.join("package.toml"), PACKAGE).unwrap();
        std::fs::write(mine.join("a.jpt!.yaml"), "fields:\n  damage_lower_bound: 5.0\n").unwrap();
        for name in ["tiny.map", "other.map"] {
            std::fs::write(dir.path().join(name), tiny()).unwrap();
        }
        std::fs::write(dir.path().join("words.map"), "no map").unwrap();
        let ask = Ask { id: "mine".into(), packages: vec![mine.to_str().unwrap().into()], maps: Vec::new(), bumps: Vec::new() };
        (dir, ask)
    }

    /// The level put together as the page does it.
    fn put_together(disc: &[u8], (parts, own): (Vec<Part>, Vec<u8>)) -> Vec<u8> {
        let (mut out, mut used) = (Vec::new(), 0);
        for Part { at, len } in parts {
            let from = at.map_or(used, |at| at as usize);
            out.extend_from_slice(&if at.is_some() { disc } else { own.as_slice() }[from..from + len as usize]);
            used += if at.is_none() { len as usize } else { 0 };
        }
        out
    }

    #[test]
    fn a_level_is_built_as_h2studio_builds_it() {
        let (dir, ask) = folder();
        let Level { row, built } = level(&ask, &dir.path().join("tiny.map")).unwrap().unwrap();
        assert_eq!((row.map.as_str(), row.touched, row.added, row.problems.len()), ("tiny", true, 1, 0));
        let packages = [Loaded::from_dir(Path::new(&ask.packages[0])).unwrap()];
        let target = Target { name: "tiny", scope: MapScope::Multiplayer };
        let native = workspace::build_map(&tiny(), &packages, &target).unwrap().0;
        assert_eq!(row.bytes, native.len() as u64);
        // As it lies in an image of a disc, after other files.
        let disc = [vec![7; 100], tiny()].concat();
        assert!(put_together(&disc, parts(&built.unwrap(), 100)) == native);
    }

    #[test]
    fn a_level_it_has_nothing_for_is_left_out() {
        let (dir, mut ask) = folder();
        assert!(level(&ask, &dir.path().join("other.map")).unwrap().is_none());
        assert!(level(&ask, &dir.path().join("words.map")).unwrap().is_none());
        ask.maps = vec!["words.map".into()];
        let told = level(&ask, &dir.path().join("words.map")).unwrap().unwrap();
        assert!(told.built.is_none() && told.row.problems[0].starts_with("not a map"));
    }

    #[test]
    fn a_level_of_a_marked_package_has_no_download() {
        let (dir, ask) = folder();
        let manifest = dir.path().join("mine/package.toml");
        let marked = PACKAGE.replace("name = \"Mine\"", "name = \"Mine\"\nbuilt_from_disc = true");
        std::fs::write(manifest, marked).unwrap();
        let level = level(&ask, &dir.path().join("tiny.map")).unwrap().unwrap();
        assert!(level.built.is_none());
        assert!(level.row.problems[0].contains("Mine is built from your own disc"));
    }

    #[test]
    fn what_is_cut_and_grown_is_zeros_and_the_build_s_own() {
        let mut built = Overlay::new(8);
        built.set_len(4);
        built.set_len(6);
        built.write(1, &[9]);
        built.write(8, &[5, 6]);
        let disc = [0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(put_together(&disc, parts(&built, 2)), [1, 9, 3, 4, 0, 0, 0, 0, 5, 6]);
    }
}
