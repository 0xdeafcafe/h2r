//! The lines of the connection: one JSON value each, an [`Ask`] from the
//! computer and an [`Answer`] from the device. A failure is an answer too,
//! and the connection goes on after it.

use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::parts::Id;

/// The longest line: the blocks of a 4 GiB file are named in 270 kB.
pub const MAX_LINE: u64 = 4 << 20;

/// A kind of thing a device holds, with a folder of its own there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    /// The files of the disc the game is played from.
    Disc,
    /// What is put in the game's own folders at its next start: the map
    /// pack, imported levels, the first analysis.
    Seed,
    /// The game's module, where the system lets it be apart from the app.
    Module,
    /// The level that is open here, with its edits, to be played there.
    Play,
    /// Map packages.
    Maps,
    /// Other packages.
    Packages,
    /// Baked light.
    Lightmaps,
    /// The player's saves.
    Saves,
    /// Pictures the game took for this computer.
    Shots,
}

impl Set {
    pub const ALL: [Self; 9] = [
        Self::Disc,
        Self::Seed,
        Self::Module,
        Self::Play,
        Self::Maps,
        Self::Packages,
        Self::Lightmaps,
        Self::Saves,
        Self::Shots,
    ];
}

/// A file of a [`Set`]: its path there with `/`, and what it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Want {
    pub path: String,
    pub size: u64,
    pub id: Id,
}

/// A file a device has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Has {
    pub path: String,
    pub size: u64,
    /// What it holds, when it came over this connection and is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    /// When it was written, in seconds since 1970.
    #[serde(default)]
    pub at: u64,
}

/// How the game is to start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    /// A level it opens at once, by its map's name; its own menu otherwise.
    pub level: Option<String>,
    /// Maps of [`Set::Play`] are read before those of the disc.
    pub play: bool,
    /// Settings of this run only, as `h2 play --set` takes them.
    pub set: Vec<(String, String)>,
    /// The game type a multiplayer level is played with, as the text of its
    /// file (`.h2variant`); the level's own without one.
    pub variant: Option<String>,
    /// Bots that play a multiplayer level with the person.
    pub bots: Option<Bots>,
    /// The mission a campaign level is played as: one level of a
    /// `campaign.toml`, as text.
    pub mission: Option<String>,
}

/// The maps of the disc that are still to come to a game that can run without
/// them, by the names the game has for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    /// Every one that is not there, in the order they come. What the levels
    /// have in common (`shared`) is among them.
    pub left: Vec<String>,
    /// Every level a person can pick, there or not.
    pub levels: Vec<Level>,
    /// The device has no room for the rest: how many bytes of files it holds.
    pub full: Option<u64>,
}

/// A level and the maps it can't open without, itself among them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    pub name: String,
    pub needs: Vec<String>,
}

/// `41 MB`, `7.2 GB`: as the systems of the devices say it, in thousands.
pub fn size_words(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{} kB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

impl Queue {
    /// Whether `name` is a level that lacks something yet.
    pub fn lacks(&self, name: &str) -> bool {
        self.levels
            .iter()
            .any(|l| l.name.eq_ignore_ascii_case(name) && self.waits(l))
    }

    fn waits(&self, level: &Level) -> bool {
        level.needs.iter().any(|n| self.left.contains(n))
    }

    /// How many levels can be played.
    pub fn ready(&self) -> usize {
        self.levels.iter().filter(|l| !self.waits(l)).count()
    }
}

/// What a game that runs wants of whoever sends to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wishes {
    /// A match or a level is played: nothing is sent meanwhile.
    pub plays: bool,
    /// The maps the person picked that are not there, the last one last.
    pub picked: Vec<String>,
}

/// As `h2 play --bots` and `--bot-difficulty` have them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bots {
    pub count: u8,
    pub difficulty: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    Status,
    Files {
        set: Set,
    },
    /// Which of `files` it lacks.
    Plan {
        set: Set,
        files: Vec<Want>,
    },
    /// One file, by its blocks. It answers with those it needs; they follow
    /// as `index, length, bytes` (little-endian `u32`s; the top bit of the
    /// length says that the bytes are packed), and it answers again.
    Put {
        file: Want,
        blocks: Vec<Id>,
    },
    /// `files` are what `set` holds from now on; `only` takes the rest away.
    Commit {
        set: Set,
        files: Vec<Want>,
        only: bool,
    },
    Remove {
        set: Set,
        paths: Vec<String>,
    },
    /// One file from there. Its bytes follow the answer.
    Get {
        set: Set,
        path: String,
    },
    /// What the computer sends once the game plays, by name: `Halo 1`. A held
    /// game shows it.
    After {
        names: Vec<String>,
    },
    /// What of the disc is not there yet. The device keeps it, for a start
    /// without this computer too.
    Queue {
        queue: Queue,
    },
    /// How the game there stands beside what is sent to it. Whoever sends to
    /// a game that runs asks it every second or so, and the game says that
    /// its maps come for as long as it is asked.
    Watch,
    /// Lets the game that was held begin.
    Start {
        how: Start,
    },
    /// Ends the app.
    Quit,
    /// Takes the pairing back: nothing listens there after this.
    Unpair,
    /// The connection is the game's agent API from here on.
    Agent,
    /// The log from line `from` on, a [`Line`] at a time, until either ends.
    Log {
        from: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Answer {
    Done,
    Status(Box<Status>),
    Files { files: Vec<Has> },
    /// `free` is `u64::MAX` where the system does not tell it.
    Lacks { paths: Vec<String>, free: u64 },
    Needs { blocks: Vec<u32> },
    Sends { size: u64 },
    Game(Wishes),
    No { why: String },
    /// Its disk is full, with `held` bytes of files on it. What came whole
    /// stays, and the rest of what is sent is not kept.
    Full {
        held: u64,
    },
}

/// What the app on the device is doing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum State {
    /// It waits for this computer to send what it needs and say `Start`.
    Held {
        why: String,
    },
    Starting,
    Runs,
    /// The game ended, with why.
    Ended {
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The commit the app was built from.
    pub commit: String,
    /// Where [`Set::Play`] and [`Set::Shots`] are there, to name a file of
    /// them to the game's agent.
    pub play: PathBuf,
    pub shots: PathBuf,
    pub pid: u32,
    pub state: State,
    /// Seconds since the app started.
    pub for_s: f32,
    /// The room on its disk, both 0 where the system does not tell it.
    pub free: u64,
    pub whole: u64,
    /// The number the next line of the log gets.
    pub log: u64,
    /// Whether the game's agent API answers.
    pub agent: bool,
    /// The game's stamp of the module it runs, or would.
    #[serde(default)]
    pub module: String,
    /// What the game that runs was started with.
    #[serde(default)]
    pub start: Start,
}

/// One line of the app's log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub n: u64,
    /// Seconds since the app started.
    pub at_s: f32,
    pub text: String,
}

/// Writes one line.
pub fn say(to: &mut impl Write, value: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()?;
    Ok(())
}

/// Reads one line; nothing when the other end is done.
pub fn hear<T: for<'a> Deserialize<'a>>(from: &mut impl BufRead) -> Result<Option<T>> {
    let mut line = Vec::new();
    from.take(MAX_LINE).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        bail!("the connection ended in the middle of a line");
    }
    serde_json::from_slice(&line)
        .map(Some)
        .context("a line that is not understood")
}
