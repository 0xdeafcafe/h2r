//! What this computer remembers of each device: the pairing, how long each
//! stage took, the app it last put there, what it was when it was here.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use device_link::pairing::Kept as Pairing;
use serde::{Deserialize, Serialize};

use crate::board::{Device, Holds, Kind, Need, Reach, Stage};

const FILE: &str = "devices.json";

/// The app this computer put on a device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Put {
    /// What it was built of ([`crate::build::App::id`]).
    pub app: String,
    pub commit: String,
    /// Seconds since 1970.
    pub at: u64,
}

/// A device as it was the last time it was here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub name: String,
    pub kind: String,
    pub model: String,
    pub code: String,
    pub os: String,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Of {
    pub seen: Seen,
    /// The person's own: made when they link the device, gone when they
    /// forget it.
    pub pairing: Option<Pairing>,
    pub put: Option<Put>,
    /// By the stage's key, in seconds.
    pub took: BTreeMap<String, f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct All {
    devices: BTreeMap<String, Of>,
    /// The Xbox's address.
    xbox: Option<String>,
    /// Needs the person said are done, as `kind/need`.
    said: Vec<String>,
}

/// The file, and what is in it.
#[derive(Clone, Debug)]
pub struct Memory {
    path: PathBuf,
    all: Arc<Mutex<All>>,
}

pub fn now() -> u64 {
    since_1970(SystemTime::now())
}

pub fn since_1970(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn at(secs: u64) -> Option<SystemTime> {
    (secs != 0).then(|| UNIX_EPOCH + Duration::from_secs(secs))
}

impl Memory {
    /// What is kept in `home`. A file that can't be read is left where it is,
    /// under another name, and nothing is known.
    pub fn open(home: &Path) -> Self {
        let path = home.join(FILE);
        let all = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                eprintln!("devices: {}: {e}", path.display());
                let _ = fs::rename(&path, path.with_extension("unread.json"));
                All::default()
            }),
            Err(_) => All::default(),
        };
        Self {
            path,
            all: Arc::new(Mutex::new(all)),
        }
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.all.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn of(&self, id: &str) -> Of {
        self.all().devices.get(id).cloned().unwrap_or_default()
    }

    /// Changes what is known of `id` and writes it down.
    pub fn change(&self, id: &str, change: impl FnOnce(&mut Of)) -> io::Result<()> {
        let mut all = self.all();
        change(all.devices.entry(id.to_owned()).or_default());
        self.write(&all)
    }

    pub fn forget(&self, id: &str) -> io::Result<()> {
        let mut all = self.all();
        all.devices.remove(id);
        self.write(&all)
    }

    pub fn xbox(&self) -> Option<String> {
        self.all().xbox.clone()
    }

    pub fn set_xbox(&self, address: Option<String>) -> io::Result<()> {
        let mut all = self.all();
        all.xbox = address;
        self.write(&all)
    }

    pub fn has_said(&self, kind: Kind, need: Need) -> bool {
        let key = format!("{}/{}", kind.key(), need.key());
        self.all().said.contains(&key)
    }

    pub fn say(&self, kind: Kind, need: Need) -> io::Result<()> {
        let key = format!("{}/{}", kind.key(), need.key());
        let mut all = self.all();
        if !all.said.contains(&key) {
            all.said.push(key);
        }
        self.write(&all)
    }

    /// How long `stage` took on `id` the last time it had something to do.
    pub fn took(&self, id: &str, stage: Stage) -> Option<f32> {
        let all = self.all();
        all.devices.get(id)?.took.get(stage.key()).copied()
    }

    /// Notes those that are here, and adds those that were.
    pub fn with_away(&self, mut here: Vec<Device>) -> Vec<Device> {
        let mut all = self.all();
        let before = serde_json::to_vec(&*all).unwrap_or_default();
        for device in &mut here {
            // An Apple TV that was never paired is only being offered: it may
            // be a neighbour's, and it is called something else once it is.
            if device.kind == Kind::AppleTv
                && device.reach == Reach::Untrusted
                && !all.devices.contains_key(&device.id)
            {
                continue;
            }
            let of = all.devices.entry(device.id.clone()).or_default();
            // One that a tool lists and can't reach was here when it was.
            let away = matches!(device.reach, Reach::Away(_));
            if away {
                device.reach = Reach::Away(self::at(of.seen.at));
            }
            // Now and then is enough to say when it was last here.
            let at = if away || now().saturating_sub(of.seen.at) < 60 {
                of.seen.at
            } else {
                now()
            };
            of.seen = Seen {
                name: device.name.clone(),
                kind: device.kind.key().to_owned(),
                model: device.model.clone(),
                code: device.code.clone(),
                os: device.os.clone(),
                at,
            };
        }
        for (id, of) in &all.devices {
            if here.iter().any(|d| d.id == *id) {
                continue;
            }
            let Some(kind) = Kind::of_key(&of.seen.kind) else {
                continue;
            };
            here.push(Device {
                id: id.clone(),
                name: of.seen.name.clone(),
                kind,
                model: of.seen.model.clone(),
                code: of.seen.code.clone(),
                os: of.seen.os.clone(),
                reach: Reach::Away(at(of.seen.at)),
                holds: of.holds(None),
                never: None,
            });
        }
        if serde_json::to_vec(&*all).unwrap_or_default() != before
            && let Err(e) = self.write(&all)
        {
            eprintln!("devices: {}: {e}", self.path.display());
        }
        here
    }

    /// The pairings are in it, so only this person reads it.
    fn write(&self, all: &All) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let new = self.path.with_extension("new");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(all)?)?;
        file.sync_all()?;
        fs::rename(new, &self.path)
    }
}

impl Of {
    /// What this computer put there. `current` is the id of the app a build
    /// made of the sources as they are now, when there is one.
    pub fn holds(&self, current: Option<&str>) -> Holds {
        match &self.put {
            None => Holds::Unknown,
            Some(put) => Holds::Game {
                commit: (!put.commit.is_empty()).then(|| put.commit.clone()),
                at: at(put.at),
                current: current == Some(put.app.as_str()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    fn tv() -> Device {
        Device {
            id: "tv".into(),
            name: "Living Room".into(),
            kind: Kind::AppleTv,
            model: "Apple TV 4K".into(),
            code: "AppleTV14,1".into(),
            os: "tvOS 27.1".into(),
            reach: Reach::Network,
            holds: Holds::Unknown,
            never: None,
        }
    }

    #[test]
    fn a_device_that_was_here_is_listed_away_with_what_is_on_it() {
        let temp = Temp::new("kept");
        let memory = Memory::open(&temp.0);
        assert_eq!(memory.with_away(vec![tv()]), [tv()]);
        memory
            .change("tv", |of| {
                of.put = Some(Put {
                    app: "app1".into(),
                    commit: "abc1234".into(),
                    at: 5,
                });
                of.took.insert("build".into(), 80.0);
            })
            .unwrap();
        // The next start of the computer's program.
        let memory = Memory::open(&temp.0);
        let away = memory.with_away(Vec::new());
        assert_eq!((away.len(), away[0].code.as_str()), (1, "AppleTV14,1"));
        assert!(matches!(away[0].reach, Reach::Away(Some(_))));
        assert_eq!(
            away[0].holds,
            Holds::Game {
                commit: Some("abc1234".into()),
                at: at(5),
                current: false
            }
        );
        assert_eq!(memory.took("tv", Stage::Build), Some(80.0));
        assert_eq!(memory.took("tv", Stage::Install), None);
        memory.forget("tv").unwrap();
        assert!(memory.with_away(Vec::new()).is_empty());
    }

    #[test]
    fn an_apple_tv_that_is_only_offered_is_not_remembered() {
        let temp = Temp::new("kept-offered");
        let memory = Memory::open(&temp.0);
        let offered = Device { reach: Reach::Untrusted, ..tv() };
        assert_eq!(memory.with_away(vec![offered.clone()]), [offered]);
        assert!(memory.with_away(Vec::new()).is_empty());
    }

    #[test]
    fn a_device_a_tool_lists_as_away_was_not_seen_now() {
        let temp = Temp::new("kept-away");
        let memory = Memory::open(&temp.0);
        memory.change("tv", |of| of.seen.at = 5).unwrap();
        let listed = Device { reach: Reach::Away(None), ..tv() };
        let away = memory.with_away(vec![listed]);
        assert_eq!((away.len(), away[0].reach), (1, Reach::Away(at(5))));
        assert_eq!(memory.of("tv").seen.at, 5);
        assert_eq!(memory.of("tv").seen.name, "Living Room");
    }

    #[test]
    fn a_file_that_does_not_read_is_kept_beside() {
        let temp = Temp::new("kept-bad");
        fs::write(temp.0.join(FILE), b"{ not json").unwrap();
        let memory = Memory::open(&temp.0);
        assert!(memory.with_away(Vec::new()).is_empty());
        assert!(temp.0.join("devices.unread.json").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_reads_the_pairings() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("kept-mode");
        let memory = Memory::open(&temp.0);
        memory.say(Kind::Quest, Need::DeveloperMode).unwrap();
        assert!(memory.has_said(Kind::Quest, Need::DeveloperMode));
        assert!(!memory.has_said(Kind::Xbox, Need::DeveloperMode));
        let mode = fs::metadata(temp.0.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
