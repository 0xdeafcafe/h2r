//! What goes beside the disc: the Multiplayer Map Pack, and the levels of
//! Halo 1 and Halo 3 made from their own discs. Made once from each disc, in
//! folders of their own, and sent as `h2data/`, which the app puts in the
//! game's folders at its next start.
//!
//! It is always made of the discs, never of the tags, saves or settings on
//! this computer.

use std::fs;
use std::path::{Path, PathBuf};

use crate::build::{Job, image, key};
use crate::tools::{Call, Fail};

/// The title's folder of offers on the console's disk.
const OFFERS: &str = "disk/Partition1/TDATA/4D530064/$c";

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
    let discs = discs(job)?;
    if discs.names().is_empty() {
        return Ok(true);
    }
    Ok(!job.clean && job.places.work.join("seed").join(id(job, &discs)?).is_dir())
}

/// What is made of `discs` is known by them.
fn id(job: &Job, discs: &Discs) -> Result<String, Fail> {
    let mut parts = Vec::new();
    for disc in [&discs.pack, &discs.halo1, &discs.halo3] {
        parts.push(match disc {
            Some(disc) => image(disc)?,
            None => String::new(),
        });
    }
    parts.push(image(&job.iso())?);
    Ok(key(parts.iter().map(String::as_str))[..16].to_owned())
}

fn said(e: std::io::Error) -> Fail {
    Fail::Said(format!("preparing the maps: {e}"))
}

/// Moves `names` that are there from one folder to another.
fn bring(from: &Path, to: &Path, names: &[&str]) -> Result<(), Fail> {
    for name in names {
        if from.join(name).exists() {
            let to = to.join(name);
            if let Some(dir) = to.parent() {
                fs::create_dir_all(dir).map_err(said)?;
            }
            fs::rename(from.join(name), to).map_err(said)?;
        }
    }
    Ok(())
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

/// The folder whose files go as `h2data/`, or nothing when no other disc is
/// picked. What was made of the same discs before is used again; `clean`
/// makes it anew.
pub fn make(job: &Job) -> Result<Option<PathBuf>, Fail> {
    let discs = discs(job)?;
    if discs.names().is_empty() {
        return Ok(None);
    }
    let id = &id(job, &discs)?[..];
    let all = job.places.work.join("seed");
    let done = all.join(id);
    if done.is_dir() && !job.clean {
        return Ok(Some(done));
    }
    let work = all.join(format!("{id}.making"));
    let _ = fs::remove_dir_all(&work);
    let (data, stage) = (work.join("data"), work.join("stage"));
    for dir in [&data, &stage] {
        fs::create_dir_all(dir).map_err(said)?;
    }
    let made = fill(job, &discs, &work, &data, &stage).and_then(|()| mark(id, &discs, &stage));
    if made.is_ok() {
        let _ = fs::remove_dir_all(&done);
        fs::rename(&stage, &done).map_err(said)?;
        // What another choice of discs left is made again when it is asked for.
        for old in fs::read_dir(&all).into_iter().flatten().flatten() {
            if old.path() != done && old.path() != work {
                let _ = fs::remove_dir_all(old.path());
            }
        }
    }
    let _ = fs::remove_dir_all(&work);
    made.map(|()| Some(done))
}

/// Says to the app which games' levels are in it, and which making of them
/// this is: it takes them in once for each (`h2host::maps::imports`).
fn mark(id: &str, discs: &Discs, stage: &Path) -> Result<(), Fail> {
    let games: Vec<&str> = [("halo1", &discs.halo1), ("halo3", &discs.halo3)]
        .into_iter()
        .filter_map(|(game, disc)| disc.is_some().then_some(game))
        .collect();
    if games.is_empty() {
        return Ok(());
    }
    let mut parts = vec![id.to_owned()];
    for game in &games {
        parts.push(
            fs::read_to_string(stage.join("tags").join(game).join("revision")).map_err(said)?,
        );
    }
    let making = key(parts.iter().map(String::as_str));
    let text = format!("v1 {} {}\n", &making[..32], games.join(" "));
    fs::write(stage.join("device-imports"), text).map_err(said)
}

fn fill(job: &Job, discs: &Discs, work: &Path, data: &Path, stage: &Path) -> Result<(), Fail> {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| job.places.root.join("target"), PathBuf::from);
    let mut cargo = job
        .cargo()
        .args(["build", "--locked", "--release", "--target-dir"])
        .arg(&target);
    if discs.pack.is_some() {
        cargo = cargo.args(["-p", "map-pack", "--bin", "device-mappack"]);
    }
    let other = discs.halo1.is_some() || discs.halo3.is_some();
    if other {
        cargo = cargo.args([
            "-p", "cli", "--bin", "h2", "-p", "h2-tools", "--bin", "h2-tools",
        ]);
    }
    (job.told)("Making the tools that read the discs", None);
    job.follow(&cargo)?;
    let tool = |name: &str| {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        Call::new(target.join("release").join(file))
            .dir(&job.places.root)
            // Nothing is read from or written to the person's own folders.
            .env("H2_DATA", data)
            .env("H2_DISC", job.iso())
            .env("H2_TIER", "clang")
            .unset("H2_OPT")
    };
    if let Some(pack) = &discs.pack {
        (job.told)("Reading the map pack", None);
        job.follow(&tool("device-mappack").arg(pack).arg(data))?;
        if !data.join(OFFERS).is_dir() {
            return Err(Fail::Said(format!("{} has no maps", pack.display())));
        }
        bring(data, stage, &[OFFERS])?;
    }
    if !other {
        return Ok(());
    }
    let tags = data.join("tags");
    (job.told)("Reading what Halo 2 lends the other games' levels", None);
    job.follow(
        &tool("h2")
            .args(["tags", "extract"])
            .arg(job.iso())
            .args(["--no-h2x", "--out"])
            .arg(&tags),
    )?;
    if let Some(halo1) = &discs.halo1 {
        (job.told)("Making Halo 1's levels", None);
        // An empty folder of Custom Edition maps: none beside the disc are
        // taken that nobody chose.
        let empty = work.join("empty");
        fs::create_dir_all(&empty).map_err(said)?;
        job.follow(
            &tool("h2")
                .args(["import", "halo1"])
                .arg(halo1)
                .arg("--data")
                .arg(data)
                .arg("--disc")
                .arg(job.iso())
                .arg("--ce")
                .arg(&empty)
                .arg("--no-cards"),
        )?;
    }
    if let Some(halo3) = &discs.halo3 {
        (job.told)("Making Halo 3's levels", None);
        job.follow(
            &tool("h2")
                .args(["import", "halo3"])
                .arg(halo3)
                .arg("--data")
                .arg(data),
        )?;
    }
    for (game, picked) in [("halo1", &discs.halo1), ("halo3", &discs.halo3)] {
        if picked.is_none() {
            continue;
        }
        if !whole(&tags, game) {
            return Err(Fail::Said(format!(
                "no levels were made of the {game} disc"
            )));
        }
        let own = ["levels", "index", "revision", "converter", "sources.txt"];
        bring(&tags.join(game), &stage.join("tags").join(game), &own)?;
    }
    // Not the converter's logs, nor what it keeps for itself.
    bring(
        &tags,
        &stage.join("tags"),
        &[
            "tags",
            "raw",
            "maps",
            "repo.txt",
            "extract.toml",
            "assets.idx",
            "groups.txt",
            "strings.txt",
        ],
    )?;
    if discs.halo1.is_some() {
        bring(
            data,
            stage,
            &[
                "h1/weapon-glyphs.h1wg",
                "campaigns/halo1",
                "game-variants/Halo 1 Rally.h2variant",
                "game-variants/Halo 1 Team Race.h2variant",
                "game-variants/Halo 1 Team Rally.h2variant",
            ],
        )?;
    }
    if discs.halo3.is_some() {
        bring(
            data,
            stage,
            &["h3/weapon-glyphs.h3wg", "materials", "lightmaps"],
        )?;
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

    fn with_discs(temp: &Temp, sends: &Sends, tools: &Acted) -> Result<Option<PathBuf>, Fail> {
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
        assert_eq!(with_discs(&temp, &Sends::default(), &tools), Ok(None));
        assert_eq!(tools.asked(""), 0, "and starts nothing");
        let gone = Sends {
            halo1: "disc/gone.iso".into(),
            ..Sends::default()
        };
        assert!(with_discs(&temp, &gone, &tools).is_err());
    }

    #[test]
    fn the_levels_of_a_disc_are_made_once_and_only_they_go() {
        let temp = Temp::new("seed-made");
        let disc = temp.0.join("halo1.iso");
        let pack = temp.0.join("pack.iso");
        fs::write(&disc, b"halo 1").unwrap();
        fs::write(&pack, b"pack").unwrap();
        let sends = Sends {
            halo1: disc.display().to_string(),
            mappack: pack.display().to_string(),
            ..Sends::default()
        };
        let tools = converters();
        let made = with_discs(&temp, &sends, &tools).unwrap().unwrap();
        for file in [
            "disk/Partition1/TDATA/4D530064/$c/offer/extra.map",
            "tags/halo1/levels/a30.toml",
            "tags/tags/halo1/a.scenario",
            "tags/repo.txt",
            "campaigns/halo1/a30.toml",
        ] {
            assert!(made.join(file).is_file(), "{file}");
        }
        let mark = fs::read_to_string(made.join("device-imports")).unwrap();
        assert!(mark.starts_with("v1 ") && mark.ends_with(" halo1\n"));
        assert_eq!(mark.split(' ').nth(1).unwrap().len(), 32);
        assert!(!made.join("settings.toml").exists());
        assert!(!made.join("tags/halo1/log.txt").exists());
        assert_eq!(with_discs(&temp, &sends, &tools), Ok(Some(made.clone())));
        assert_eq!(tools.asked("import halo1"), 1, "made once");
        // Without the pack it is another choice.
        let less = Sends {
            mappack: "off".into(),
            ..sends
        };
        let other = with_discs(&temp, &less, &tools).unwrap().unwrap();
        assert!(other != made && !made.exists());
    }
}
