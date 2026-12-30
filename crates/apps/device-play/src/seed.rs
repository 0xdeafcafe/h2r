//! What goes beside the disc: the Multiplayer Map Pack, and the levels of
//! Halo 1 and Halo 3 made from their own discs. They are sent as `h2data/`,
//! which the app puts in the game's folders at its next start.
//!
//! What was made stays where it was made, and only what goes is picked out of
//! it. So a making that was stopped goes on from there, another disc is added
//! to what there is, and the converters leave the levels alone that have not
//! changed.
//!
//! It is always made of the discs, never of the tags, saves or settings on
//! this computer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::build::{Job, image, key};
use crate::tools::{Call, Fail};

/// The title's folder of offers on the console's disk.
const OFFERS: &str = "disk/Partition1/TDATA/4D530064/$c";

/// What goes of the tags. Not the converters' logs, nor what they keep for
/// themselves.
const TAGS: &[&str] = &[
    "tags/tags",
    "tags/raw",
    "tags/maps",
    "tags/repo.txt",
    "tags/extract.toml",
    "tags/assets.idx",
    "tags/groups.txt",
    "tags/strings.txt",
    MARK,
];

const HALO1: &[&str] = &[
    "tags/halo1/levels",
    "tags/halo1/index",
    "tags/halo1/revision",
    "tags/halo1/converter",
    "tags/halo1/sources.txt",
    "h1/weapon-glyphs.h1wg",
    "campaigns/halo1",
    "game-variants/Halo 1 Rally.h2variant",
    "game-variants/Halo 1 Team Race.h2variant",
    "game-variants/Halo 1 Team Rally.h2variant",
];

const HALO3: &[&str] = &[
    "tags/halo3/levels",
    "tags/halo3/index",
    "tags/halo3/revision",
    "tags/halo3/converter",
    "tags/halo3/sources.txt",
    "h3/weapon-glyphs.h3wg",
    "materials",
    "lightmaps",
];

/// Says to the app which games' levels there are, and which making of them.
const MARK: &str = "device-imports";

/// Says which discs a folder is made of, and whether that ended.
const MADE: &str = "made.json";

/// The files and folders `names` of `dir`, those that are there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub dir: PathBuf,
    pub names: Vec<&'static str>,
}

/// What a folder was made of: each disc by its name, as [`image`] has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    of: BTreeMap<String, String>,
    whole: bool,
}

impl Made {
    fn read(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(dir.join(MADE)).ok()?).ok()
    }

    fn write(&self, dir: &Path) -> Result<(), Fail> {
        let text = serde_json::to_vec(self).map_err(|e| said(e.into()))?;
        fs::write(dir.join(MADE), text).map_err(said)
    }

    /// Whether a making of `now` can go on in it: it holds nothing of a disc
    /// that changed or no longer goes.
    fn goes_on(&self, now: &BTreeMap<String, String>) -> bool {
        self.of.iter().all(|(disc, is)| now.get(disc) == Some(is))
    }
}

/// The discs that go beside Halo 2's.
struct Discs {
    pack: Option<PathBuf>,
    halo1: Option<PathBuf>,
    halo3: Option<PathBuf>,
}

fn discs(job: &Job) -> Result<Discs, Fail> {
    let root = &job.places.root;
    let one = |set: &str, usual: Option<&str>| -> Result<Option<PathBuf>, Fail> {
        match set.trim() {
            "" => Ok(usual.map(|u| root.join(u)).filter(|p| p.is_file())),
            "off" | "no" | "false" | "0" => Ok(None),
            set => {
                let path = root.join(set);
                if path.is_file() {
                    Ok(Some(path))
                } else {
                    Err(Fail::Said(format!("no disc image at {}", path.display())))
                }
            }
        }
    };
    Ok(Discs {
        pack: one(&job.sends.mappack, Some("disc/mappack.iso"))?,
        halo1: one(&job.sends.halo1, None)?,
        halo3: one(&job.sends.halo3, None)?,
    })
}

impl Discs {
    /// What a person calls them.
    fn names(&self) -> Vec<String> {
        [(&self.halo1, "Halo 1"), (&self.halo3, "Halo 3"), (&self.pack, "the Map Pack")]
            .into_iter()
            .filter(|(disc, _)| disc.is_some())
            .map(|(_, name)| name.to_owned())
            .collect()
    }
}

/// What goes beside Halo 2, by name.
pub fn names(job: &Job) -> Result<Vec<String>, Fail> {
    Ok(discs(job)?.names())
}

/// Whether [`make`] has nothing to do.
pub fn made(job: &Job) -> Result<bool, Fail> {
    if job.clean {
        return Ok(false);
    }
    let (discs, all) = (discs(job)?, job.places.work.join("seed"));
    let is = |dir: &str, of: BTreeMap<String, String>| {
        Made::read(&all.join(dir)).is_some_and(|m| m.whole && m.of == of)
    };
    let of = levels_of(job, &discs)?;
    let pack = match &discs.pack {
        Some(pack) => is("pack", BTreeMap::from([("pack".to_owned(), image(pack)?)])),
        None => true,
    };
    Ok(pack && (of.is_empty() || is("levels", of)))
}

/// The discs the levels of the other games are made of, Halo 2's too; none
/// when no other game goes.
fn levels_of(job: &Job, discs: &Discs) -> Result<BTreeMap<String, String>, Fail> {
    let mut of = BTreeMap::new();
    for (game, disc) in [("halo1", &discs.halo1), ("halo3", &discs.halo3)] {
        if let Some(disc) = disc {
            of.insert(game.to_owned(), image(disc)?);
        }
    }
    if !of.is_empty() {
        of.insert("halo2".to_owned(), image(&job.iso())?);
    }
    Ok(of)
}

fn said(e: std::io::Error) -> Fail {
    Fail::Said(format!("preparing the maps: {e}"))
}

/// Whether the converter left levels of `game`, and what says where they are
/// from.
fn whole(tags: &Path, game: &str) -> bool {
    let of = tags.join(game);
    ["index", "revision", "sources.txt"]
        .iter()
        .all(|f| fs::metadata(of.join(f)).is_ok_and(|m| m.len() > 0))
        && tags.join("tags").join(game).is_dir()
        && has_level(&of.join("levels"))
}

fn has_level(dir: &Path) -> bool {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let path = e.path();
        path.extension().is_some_and(|x| x == "toml") || (path.is_dir() && has_level(&path))
    })
}

/// What goes as `h2data/`, nothing when no other disc is picked. What was
/// made of the same discs before is used again. `clean` looks through all of
/// it, and the converters make again what is not as they would make it.
pub fn make(job: &Job) -> Result<Vec<Part>, Fail> {
    let discs = discs(job)?;
    let all = job.places.work.join("seed");
    let mut out = Vec::new();
    if let Some(pack) = &discs.pack {
        let dir = all.join("pack");
        let of = BTreeMap::from([("pack".to_owned(), image(pack)?)]);
        // It is quick to read, and its tool wants an empty folder.
        once(job, &dir, of, false, || map_pack(job, pack, &dir))?;
        out.push(Part {
            dir,
            names: vec![OFFERS],
        });
    }
    let of = levels_of(job, &discs)?;
    if !of.is_empty() {
        let dir = all.join("levels");
        let id = key(of.iter().flat_map(|(disc, is)| [disc.as_str(), is]));
        once(job, &dir, of, true, || {
            levels(job, &discs, &all.join("empty"), &dir)?;
            mark(&id, &discs, &dir)
        })?;
        let mut names = TAGS.to_vec();
        for (disc, own) in [(&discs.halo1, HALO1), (&discs.halo3, HALO3)] {
            if disc.is_some() {
                names.extend(own);
            }
        }
        out.push(Part { dir, names });
    }
    Ok(out)
}

/// Has `does` fill `dir` with what is made of the discs `of`, unless it holds
/// that. With `goes_on`, what a stopped one left stays.
fn once(
    job: &Job,
    dir: &Path,
    of: BTreeMap<String, String>,
    goes_on: bool,
    does: impl Fn() -> Result<(), Fail>,
) -> Result<(), Fail> {
    let had = Made::read(dir);
    if had.as_ref().is_some_and(|h| h.whole && h.of == of) && !job.clean {
        return Ok(());
    }
    if !goes_on || !had.is_some_and(|h| h.goes_on(&of)) {
        let _ = fs::remove_dir_all(dir);
    }
    fs::create_dir_all(dir).map_err(said)?;
    let mut made = Made { of, whole: false };
    made.write(dir)?;
    match does() {
        Ok(()) => {
            made.whole = true;
            made.write(dir)
        }
        Err(Fail::Stopped) => Err(Fail::Stopped),
        Err(e) => {
            // What it left may be why it failed.
            let _ = fs::remove_dir_all(dir);
            Err(e)
        }
    }
}

/// It takes the levels in once for each making of them
/// (`h2host::maps::imports`).
fn mark(id: &str, discs: &Discs, dir: &Path) -> Result<(), Fail> {
    let games: Vec<&str> = [("halo1", &discs.halo1), ("halo3", &discs.halo3)]
        .into_iter()
        .filter_map(|(game, disc)| disc.is_some().then_some(game))
        .collect();
    let mut parts = vec![id.to_owned()];
    for game in &games {
        let revision = dir.join("tags").join(game).join("revision");
        parts.push(fs::read_to_string(revision).map_err(said)?);
    }
    let making = key(parts.iter().map(String::as_str));
    let text = format!("v1 {} {}\n", &making[..32], games.join(" "));
    fs::write(dir.join(MARK), text).map_err(said)
}

/// Builds the programs `which` that read the discs.
fn tools(job: &Job, which: &[&str]) -> Result<PathBuf, Fail> {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| job.places.root.join("target"), PathBuf::from);
    (job.told)("Making the tools that read the discs", None);
    job.follow(
        &job.cargo()
            .args(["build", "--locked", "--release", "--target-dir"])
            .arg(&target)
            .args(which),
    )?;
    Ok(target.join("release"))
}

/// One of them. Nothing is read from or written to the person's own folders.
fn tool(job: &Job, tools: &Path, name: &str, data: &Path) -> Call {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    Call::new(tools.join(file))
        .dir(&job.places.root)
        .env("H2_DATA", data)
        .env("H2_DISC", job.iso())
        .env("H2_TIER", "clang")
        .unset("H2_OPT")
}

fn map_pack(job: &Job, pack: &Path, dir: &Path) -> Result<(), Fail> {
    let tools = tools(job, &["-p", "map-pack", "--bin", "device-mappack"])?;
    (job.told)("Reading the map pack", None);
    // Its folder has to be empty.
    let _ = fs::remove_file(dir.join(MADE));
    job.follow(&tool(job, &tools, "device-mappack", dir).arg(pack).arg(dir))?;
    if !dir.join(OFFERS).is_dir() {
        return Err(Fail::Said(format!("{} has no maps", pack.display())));
    }
    Ok(())
}

fn levels(job: &Job, discs: &Discs, empty: &Path, data: &Path) -> Result<(), Fail> {
    let tools = tools(
        job,
        &[
            "-p", "cli", "--bin", "h2", "-p", "h2-tools", "--bin", "h2-tools",
        ],
    )?;
    let h2 = || tool(job, &tools, "h2", data);
    let tags = data.join("tags");
    (job.told)("Reading what Halo 2 lends the other games' levels", None);
    job.follow(
        &h2()
            .args(["tags", "extract"])
            .arg(job.iso())
            .args(["--no-h2x", "--update", "--out"])
            .arg(&tags),
    )?;
    if let Some(halo1) = &discs.halo1 {
        (job.told)("Making Halo 1's levels", None);
        // An empty folder of Custom Edition maps: none beside the disc are
        // taken that nobody chose.
        fs::create_dir_all(empty).map_err(said)?;
        job.follow(
            &h2()
                .args(["import", "halo1"])
                .arg(halo1)
                .arg("--data")
                .arg(data)
                .arg("--disc")
                .arg(job.iso())
                .arg("--ce")
                .arg(empty)
                .arg("--no-cards"),
        )?;
    }
    if let Some(halo3) = &discs.halo3 {
        (job.told)("Making Halo 3's levels", None);
        job.follow(
            &h2()
                .args(["import", "halo3"])
                .arg(halo3)
                .arg("--data")
                .arg(data),
        )?;
    }
    for (game, picked) in [("halo1", &discs.halo1), ("halo3", &discs.halo3)] {
        if picked.is_some() && !whole(&tags, game) {
            return Err(Fail::Said(format!(
                "no levels were made of the {game} disc"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Kind, Sends};
    use crate::build::Job;
    use crate::build::tests::with_job;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    fn with_discs(temp: &Temp, sends: &Sends, tools: &Acted) -> Result<Vec<Part>, Fail> {
        with_job(temp, tools, Kind::Quest, |job| {
            fs::create_dir_all(job.places.root.join("disc")).unwrap();
            fs::write(job.iso(), b"halo 2").unwrap();
            make(&Job {
                tools: job.tools,
                stop: job.stop,
                places: job.places,
                hashes: job.hashes,
                device: job.device,
                sends,
                clean: false,
                told: job.told,
                log: job.log,
            })
        })
    }

    /// A converter that leaves what the real one does, by name.
    fn converters() -> Acted {
        Acted::default().does(|call| {
            let words = call.words();
            let data = call.env.iter().find(|(k, _)| k == "H2_DATA")?;
            let data = Path::new(&data.1);
            let put = |path: &str| {
                let path = data.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, b"x").unwrap();
            };
            if words.starts_with("device-mappack") {
                put("disk/Partition1/TDATA/4D530064/$c/offer/extra.map");
                put("settings.toml");
            }
            if words.contains("import halo1") {
                for file in [
                    "tags/halo1/index",
                    "tags/halo1/revision",
                    "tags/halo1/sources.txt",
                    "tags/halo1/levels/a30.toml",
                    "tags/halo1/log.txt",
                    "tags/tags/halo1/a.scenario",
                    "tags/repo.txt",
                    "campaigns/halo1/a30.toml",
                ] {
                    put(file);
                }
            }
            Some(Ok(Vec::new()))
        })
    }

    #[test]
    fn no_other_disc_makes_nothing() {
        let temp = Temp::new("seed-none");
        let tools = converters();
        assert_eq!(with_discs(&temp, &Sends::default(), &tools), Ok(Vec::new()));
        assert_eq!(tools.asked(""), 0, "and starts nothing");
        let gone = Sends {
            halo1: "disc/gone.iso".into(),
            ..Sends::default()
        };
        assert!(with_discs(&temp, &gone, &tools).is_err());
    }

    /// The files that go, by where they are there.
    fn goes(temp: &Temp, parts: &[Part]) -> Vec<String> {
        let hashes = crate::content::Hashes::open(&temp.0);
        let mut out = Vec::new();
        for part in parts {
            let all = hashes.some_in(&part.dir, &part.names, "h2data", &mut |_, _, _| true);
            out.extend(all.unwrap().into_iter().map(|p| p.want.path));
        }
        out
    }

    fn both(temp: &Temp) -> Sends {
        let disc = temp.0.join("halo1.iso");
        let pack = temp.0.join("pack.iso");
        fs::write(&disc, b"halo 1").unwrap();
        fs::write(&pack, b"pack").unwrap();
        Sends {
            halo1: disc.display().to_string(),
            mappack: pack.display().to_string(),
            ..Sends::default()
        }
    }

    #[test]
    fn the_levels_of_a_disc_are_made_once_and_only_they_go() {
        let temp = Temp::new("seed-made");
        let sends = both(&temp);
        let tools = converters();
        let made = with_discs(&temp, &sends, &tools).unwrap();
        assert_eq!(
            goes(&temp, &made),
            [
                "h2data/disk/Partition1/TDATA/4D530064/$c/offer/extra.map",
                "h2data/tags/tags/halo1/a.scenario",
                "h2data/tags/repo.txt",
                "h2data/device-imports",
                "h2data/tags/halo1/levels/a30.toml",
                "h2data/tags/halo1/index",
                "h2data/tags/halo1/revision",
                "h2data/tags/halo1/sources.txt",
                "h2data/campaigns/halo1/a30.toml",
            ],
            "no settings and no logs"
        );
        let mark = fs::read_to_string(made[1].dir.join(MARK)).unwrap();
        assert!(mark.starts_with("v1 ") && mark.ends_with(" halo1\n"));
        assert_eq!(mark.split(' ').nth(1).unwrap().len(), 32);
        assert_eq!(with_discs(&temp, &sends, &tools), Ok(made));
        assert_eq!(tools.asked("import halo1"), 1, "made once");
        // Without the pack the levels are the same.
        let less = Sends {
            mappack: "off".into(),
            ..sends
        };
        assert_eq!(with_discs(&temp, &less, &tools).unwrap().len(), 1);
        assert_eq!(tools.asked("import halo1"), 1);
    }

    #[test]
    fn a_stopped_making_goes_on_and_a_failed_one_begins_again() {
        let temp = Temp::new("seed-stopped");
        let sends = both(&temp);
        let levels = temp.0.join("work/seed/levels");
        let ends = |how: Fail| {
            let half = levels.join("tags/half");
            Acted::default().does(move |call| {
                if call.words().starts_with("device-mappack") {
                    let data = PathBuf::from(&call.env.iter().find(|(k, _)| k == "H2_DATA")?.1);
                    fs::create_dir_all(data.join(OFFERS)).unwrap();
                }
                call.words().contains("import halo1").then(|| {
                    fs::create_dir_all(half.parent().unwrap()).unwrap();
                    fs::write(&half, b"x").unwrap();
                    Err(how.clone())
                })
            })
        };
        let half = levels.join("tags/half");
        assert_eq!(with_discs(&temp, &sends, &ends(Fail::Stopped)), Err(Fail::Stopped));
        assert!(half.is_file());
        with_discs(&temp, &sends, &converters()).unwrap();
        assert!(half.is_file(), "it went on from there");
        // Another image of the disc: nothing of the old one stays.
        fs::write(temp.0.join("halo1.iso"), b"another halo 1").unwrap();
        with_discs(&temp, &sends, &converters()).unwrap();
        assert!(!half.exists());
        fs::write(temp.0.join("halo1.iso"), b"a third one").unwrap();
        assert!(with_discs(&temp, &sends, &ends(Fail::Said("no".into()))).is_err());
        assert!(!half.exists());
    }
}
