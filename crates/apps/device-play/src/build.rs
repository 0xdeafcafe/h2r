//! What is stale of an app, and building that. An app is made of the runtime
//! (Rust), the game's module (made of the disc), and the project around them.
//! A [`Receipt`] says what each was last made of, so nothing starts at all
//! when nothing changed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use content_hash::{Hasher, Sha256};
use serde::{Deserialize, Serialize};

use crate::board::{Device, Sends};
use crate::content::Hashes;
use crate::tools::{Call, Fail, Stop, Tools};

/// What the runtime and the module are built of. The editor, the site and the
/// documents are not in it, so a change to them builds nothing for a device.
const SOURCES: &[&str] = &[
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    ".cargo",
    "crates",
    "content",
    "third_party",
    ":(exclude)crates/apps/studio",
    ":(exclude)crates/apps/studio-web",
    ":(exclude)crates/apps/device-play",
    ":(exclude)crates/apps/h2-lab",
    ":(exclude)crates/live/live-server",
];

/// The folders the work is done in.
#[derive(Clone, Debug)]
pub struct Places {
    /// The checkout.
    pub root: PathBuf,
    /// What can be made again: builds' receipts, hashes, imports.
    pub work: PathBuf,
    /// The person's maps, packages and saves.
    pub data: PathBuf,
}

/// One run's surroundings.
pub struct Job<'a> {
    pub tools: &'a dyn Tools,
    pub stop: &'a Stop,
    pub places: &'a Places,
    pub hashes: &'a Hashes,
    pub device: &'a Device,
    pub sends: &'a Sends,
    /// What was built before does not count.
    pub clean: bool,
    /// What happens now, and how much of it is done when that is known.
    pub told: &'a dyn Fn(&str, Option<f32>),
    /// Each whole line a tool says.
    pub log: &'a dyn Fn(&str),
}

impl Job<'_> {
    pub fn run(&self, call: &Call) -> Result<Vec<u8>, Fail> {
        self.tools.run(call, self.stop, &mut |_| {})
    }

    /// Runs it with its own words shown as it goes on.
    pub fn follow(&self, call: &Call) -> Result<Vec<u8>, Fail> {
        self.tools.run(call, self.stop, &mut |line| {
            let line = line.trim();
            if !line.is_empty() {
                (self.log)(line);
                (self.told)(&line.chars().take(90).collect::<String>(), None);
            }
        })
    }

    pub fn text(&self, call: &Call) -> Result<String, Fail> {
        Ok(String::from_utf8_lossy(&self.run(call)?).trim().to_owned())
    }

    /// Cargo in the checkout. On a Mac and Linux it takes its turn with other
    /// builds there, as every recipe's does.
    pub fn cargo(&self) -> Call {
        let turns = self.places.root.join("scripts/agent-build");
        let call = if cfg!(unix) && turns.is_file() {
            Call::new(turns).arg("cargo")
        } else {
            Call::new("cargo")
        };
        call.dir(&self.places.root)
            .env("CARGO_INCREMENTAL", "0")
            .env("H2_TIER", "clang")
            // The device works out its module's stamp with the defaults.
            .unset("H2_OPT")
    }

    pub fn iso(&self) -> PathBuf {
        let iso = self.sends.iso.trim();
        let iso = if iso.is_empty() { DISC } else { iso };
        self.places.root.join(iso)
    }
}

/// Where the disc image is in the checkout when no other was chosen.
pub const DISC: &str = "disc/halo2.iso";

/// An app that is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// What it is made of. An app with the same id is the same.
    pub id: String,
    pub commit: String,
    /// The `.app` folder or the APK.
    pub path: PathBuf,
    /// What the device calls it.
    pub bundle: String,
    /// The module and its stamp, where they go apart from the app.
    pub module: Option<(PathBuf, PathBuf)>,
    /// The first analysis of the game's program, sent with the content.
    pub cache: PathBuf,
}

/// What the parts of an app on this computer were made of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Receipt {
    pub runtime: String,
    pub module: String,
    pub app: String,
    pub commit: String,
    /// Everything the last app was made of, to know at once whether it is
    /// current.
    pub whole: String,
}

impl Receipt {
    fn path(places: &Places, kind: &str) -> PathBuf {
        places.work.join(format!("built-{kind}.json"))
    }

    pub fn read(places: &Places, kind: &str) -> Self {
        fs::read(Self::path(places, kind))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn write(&self, places: &Places, kind: &str) -> Result<(), Fail> {
        let write = || -> io::Result<()> {
            fs::create_dir_all(&places.work)?;
            fs::write(Self::path(places, kind), serde_json::to_vec(self)?)
        };
        write().map_err(|e| Fail::Said(format!("keeping what was built: {e}")))
    }
}

/// `parts`, hashed as one.
pub fn key<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut hash = Hasher::default();
    for part in parts {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finish().to_string()
}

fn git(job: &Job, args: &[&str], paths: &[&str]) -> Result<Vec<u8>, Fail> {
    job.run(
        &Call::new("git")
            .arg("-C")
            .arg(&job.places.root)
            .args(args)
            .arg("--")
            .args(paths),
    )
}

/// What the files of the checkout under `paths` hold, committed or not. A
/// checkout Git knows nothing of has no answer, and is built each time.
pub fn sources(job: &Job, paths: &[&str]) -> Result<Option<String>, Fail> {
    let gather = || -> Result<Sha256, Fail> {
        let mut hash = Hasher::default();
        hash.update(&git(job, &["ls-files", "-s"], paths)?);
        hash.update(&git(job, &["diff", "--no-ext-diff"], paths)?);
        let new = git(job, &["ls-files", "-o", "-z", "--exclude-standard"], paths)?;
        for path in new.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            hash.update(path);
            let path = String::from_utf8_lossy(path);
            if let Ok(bytes) = fs::read(job.places.root.join(&*path)) {
                hash.update(Sha256::of(&bytes).to_string().as_bytes());
            }
        }
        Ok(hash.finish())
    };
    match gather() {
        Ok(hash) => Ok(Some(hash.to_string())),
        Err(Fail::Stopped) => Err(Fail::Stopped),
        Err(_) => Ok(None),
    }
}

/// The last commit, short.
pub fn commit(job: &Job) -> String {
    job.text(&Call::new("git").arg("-C").arg(&job.places.root).args([
        "rev-parse",
        "--short",
        "HEAD",
    ]))
    .unwrap_or_default()
}

/// A part of the app, and what makes it.
pub struct Part<'a> {
    /// What it is made of; nothing builds it each time.
    pub key: Option<String>,
    /// The files it leaves.
    pub leaves: &'a [&'a Path],
    pub make: &'a dyn Fn() -> Result<(), Fail>,
}

/// Makes `part` unless what it was made of is what `had` says. Answers what it
/// is made of now.
pub fn make(job: &Job, had: &str, part: Part) -> Result<String, Fail> {
    let there = part
        .leaves
        .iter()
        .all(|p| fs::metadata(p).is_ok_and(|m| m.is_dir() || m.len() > 0));
    match part.key {
        Some(key) if key == had && there && !job.clean => Ok(key),
        key => {
            (part.make)()?;
            if let Some(gone) = part.leaves.iter().find(|p| !p.exists()) {
                return Err(Fail::Said(format!(
                    "the build ended and left no {}",
                    gone.display()
                )));
            }
            Ok(key.unwrap_or_default())
        }
    }
}

/// What the runtime and the module are made of.
pub fn game_sources(job: &Job) -> Result<Option<String>, Fail> {
    sources(job, SOURCES)
}

/// Which disc image a file is, without reading it.
pub fn image(path: &Path) -> Result<String, Fail> {
    let meta = fs::metadata(path)
        .map_err(|e| Fail::Said(format!("no disc image at {}: {e}", path.display())))?;
    let at = meta.modified().map_or(0, crate::kept::since_1970);
    Ok(format!("{} {} {at}", path.display(), meta.len()))
}

/// Copies one file, with the folders it goes in.
pub fn copy(from: &Path, to: &Path) -> Result<(), Fail> {
    let copy = || {
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::copy(from, to)
    };
    copy()
        .map(|_| ())
        .map_err(|e| Fail::Said(format!("{}: {e}", from.display())))
}

/// The hash of a file, kept until it changes.
pub fn file(job: &Job, path: &Path) -> Result<String, Fail> {
    job.hashes
        .file(path, "", &mut |_, _, _| !job.stop.stopped())
        .map(|p| p.want.id.to_string())
        .map_err(|e| Fail::Said(format!("{e:#}")))
}

/// Has `device-pack` make the module and the first analysis in `out`.
pub fn pack(job: &Job, platform: &str, out: &Path, more: &[(&str, &Path)]) -> Result<(), Fail> {
    (job.told)("Making the tool that translates the game", None);
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| job.places.root.join("target"), PathBuf::from);
    job.follow(
        &job.cargo()
            .args(["build", "--locked", "--release", "-p", "device-pack"])
            .arg("--target-dir")
            .arg(&target),
    )?;
    let tool = target
        .join("release")
        .join(format!("device-pack{}", std::env::consts::EXE_SUFFIX));
    (job.told)("Translating the game for the device", None);
    let mut call = Call::new(tool)
        .arg(job.iso())
        .arg(out)
        .args(["--platform", platform, "--no-disc"])
        .dir(&job.places.root)
        .env("H2_TIER", "clang")
        .unset("H2_OPT");
    if std::env::var_os("H2_OBJ_CACHE").is_none()
        && let Some(cache) = host_dirs::cache()
    {
        call = call.env("H2_OBJ_CACHE", cache.join("obj"));
    }
    for (key, value) in more {
        call = call.env(key, value);
    }
    job.follow(&call).map(|_| ())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::board::{Holds, Kind, Reach};
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    pub fn device(kind: Kind) -> Device {
        Device {
            id: "00008110-001".into(),
            name: "Living Room".into(),
            kind,
            model: String::new(),
            code: String::new(),
            os: String::new(),
            reach: Reach::Usb,
            holds: Holds::Unknown,
            never: None,
        }
    }

    pub fn places(temp: &Temp) -> Places {
        Places {
            root: temp.0.join("checkout"),
            work: temp.0.join("work"),
            data: temp.0.join("data"),
        }
    }

    /// `does` with a job on `kind` whose tools are `tools`.
    pub fn with_job<T>(temp: &Temp, tools: &Acted, kind: Kind, does: impl Fn(&Job) -> T) -> T {
        let (places, stop) = (places(temp), Stop::default());
        fs::create_dir_all(&places.root).unwrap();
        does(&Job {
            tools,
            stop: &stop,
            places: &places,
            hashes: &Hashes::open(&places.work),
            device: &device(kind),
            sends: &Sends::default(),
            clean: false,
            told: &|_, _| {},
            log: &|_| {},
        })
    }

    #[test]
    fn a_part_is_made_when_what_it_is_made_of_changed_or_it_is_gone() {
        let temp = Temp::new("build-part");
        let lib = temp.0.join("lib.a");
        let made = Cell::new(0);
        with_job(&temp, &Acted::default(), Kind::Phone, |job| {
            let part = |key: Option<&str>, had: &str| {
                let part = Part {
                    key: key.map(str::to_owned),
                    leaves: &[&lib],
                    make: &|| {
                        made.set(made.get() + 1);
                        fs::write(&lib, b"lib").unwrap();
                        Ok(())
                    },
                };
                make(job, had, part).unwrap()
            };
            let had = part(Some("a"), "");
            assert_eq!((had.as_str(), made.get()), ("a", 1));
            part(Some("a"), &had);
            assert_eq!(made.get(), 1, "nothing changed");
            part(Some("b"), &had);
            fs::remove_file(&lib).unwrap();
            part(Some("a"), "a");
            assert_eq!(made.get(), 3);
            part(None, "");
            part(None, "");
            assert_eq!(made.get(), 5, "without Git it is Cargo that knows");
        });
    }

    #[test]
    fn a_change_that_is_not_committed_counts() {
        let temp = Temp::new("build-sources");
        let of = |tools: Acted| {
            with_job(&temp, &tools, Kind::Phone, |job| {
                sources(job, SOURCES).unwrap()
            })
        };
        let clean = of(Acted::default().says("ls-files -s", "100644 aa 0\tcrates/a.rs"));
        assert!(clean.is_some());
        let edited = || {
            Acted::default()
                .says("ls-files -s", "100644 aa 0\tcrates/a.rs")
                .says(" diff ", "+let x = 1;")
        };
        assert_ne!(of(edited()), clean);
        assert_eq!(of(edited()), of(edited()));
        fs::create_dir_all(temp.0.join("checkout/crates")).unwrap();
        fs::write(temp.0.join("checkout/crates/new.rs"), b"one").unwrap();
        let new = || {
            Acted::default()
                .says("ls-files -s", "100644 aa 0\tcrates/a.rs")
                .says("ls-files -o", "crates/new.rs\0")
        };
        let one = of(new());
        fs::write(temp.0.join("checkout/crates/new.rs"), b"two").unwrap();
        assert_ne!(of(new()), one);
        assert_eq!(of(Acted::default().fails("git", "not a repository")), None);
    }

    #[test]
    fn the_editor_is_not_a_part_of_the_game() {
        assert!(SOURCES.contains(&":(exclude)crates/apps/studio"));
        assert!(!SOURCES.contains(&"docs"));
    }
}
