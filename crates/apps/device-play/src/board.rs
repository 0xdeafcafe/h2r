//! The devices a person has, and the game on them, as the window and the API
//! say it (docs/apps/studio/design/devices.md). Plain data: [`Board`] is what
//! is known, [`Ask`] what can be asked for. What finds the devices, sends the
//! game and follows it fills the one and answers the other; nothing here
//! touches a device.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// What a device is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Phone,
    Tablet,
    AppleTv,
    Quest,
    Xbox,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Phone, Self::Tablet, Self::AppleTv, Self::Quest, Self::Xbox];

    pub fn key(self) -> &'static str {
        match self {
            Self::Phone => "iphone",
            Self::Tablet => "ipad",
            Self::AppleTv => "apple-tv",
            Self::Quest => "quest",
            Self::Xbox => "xbox",
        }
    }

    pub fn of_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Phone => "iPhone",
            Self::Tablet => "iPad",
            Self::AppleTv => "Apple TV",
            Self::Quest => "Quest",
            Self::Xbox => "Xbox",
        }
    }

    /// Only a Mac can build for it.
    pub fn apple(self) -> bool {
        matches!(self, Self::Phone | Self::Tablet | Self::AppleTv)
    }
}

/// Whether a device can be reached now, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Usb,
    Network,
    /// It answers once it is woken.
    Asleep,
    /// It has to be unlocked first.
    Locked,
    /// It is seen, and has not agreed to this computer yet.
    Untrusted,
    /// It was here before, last at this time.
    Away(Option<SystemTime>),
}

impl Reach {
    /// The game can be sent to it as it is.
    pub fn here(self) -> bool {
        matches!(self, Self::Usb | Self::Network)
    }
}

/// The game on a device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    /// It was not looked at yet.
    #[default]
    Unknown,
    Nothing,
    Game {
        /// The commit it was built from, short, when it says.
        commit: Option<String>,
        /// When it was put there.
        at: Option<SystemTime>,
        /// Playing would change nothing on it.
        current: bool,
    },
}

/// One device of the person's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Stays the same when it is renamed, and the next time it is here.
    pub id: String,
    /// The name its owner gave it.
    pub name: String,
    pub kind: Kind,
    /// `iPhone 18 Pro`, `Quest 3`; empty when it doesn't say.
    pub model: String,
    /// The model's exact code, as its maker has it: `AppleTV14,1`,
    /// `Quest 3S`, `Xbox Series X`. A picture of it is found by this; empty
    /// when the device doesn't say.
    pub code: String,
    /// `iOS 27.1`.
    pub os: String,
    pub reach: Reach,
    pub holds: Holds,
    /// Why it can't be played on whatever is done to it: `Windows can't build
    /// for Apple's devices`. A thing the set-up mends is in `reach`.
    pub never: Option<String>,
}

/// A part of getting the game to a device, in the order they are done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// What is needed is there: the tools, the disc, the device.
    Check,
    Build,
    /// Signed and put on the device.
    Install,
    /// The maps and packages it lacks, by what they hold. The app takes them
    /// itself, so it is there before them.
    Content,
    Start,
    /// The game answers.
    Connect,
}

impl Stage {
    pub const ALL: [Self; 6] = [Self::Check, Self::Build, Self::Install, Self::Content, Self::Start, Self::Connect];

    pub fn key(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Build => "build",
            Self::Content => "content",
            Self::Install => "install",
            Self::Start => "start",
            Self::Connect => "connect",
        }
    }
}

/// How a stage of a run stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stands {
    #[default]
    Waits,
    /// It is under way, `share` of it done when that is known.
    Now { since_s: f32, share: Option<f32> },
    /// It took this long; nothing when there was nothing to do.
    Done(Option<f32>),
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub stage: Stage,
    pub stands: Stands,
    /// What is happening in it: `Coagulation, 41 of 180 MB`.
    pub now: String,
    /// How long it took last time on this device, in seconds.
    pub last_s: Option<f32>,
}

/// What puts a failure right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mend {
    /// The same again.
    Again,
    /// A step of the set-up for a kind of device.
    SetUp(Kind, Need),
    /// The person links the device with this computer, and it goes on.
    Link,
    /// The disc image is asked for.
    ChooseDisc,
    /// Room is made on the device: what is on it.
    MakeRoom,
    /// Who signs the app is picked.
    Signing,
    /// The app is brought to the device's screen ([`Ask::Open`]).
    Open,
}

/// Why something with a device failed, in words for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    /// `Living Room is locked`.
    pub what: String,
    /// What to do about it: `Unlock it with your remote, then try again`.
    pub todo: String,
    pub mend: Option<Mend>,
    /// The tool's own words, for Details.
    pub said: String,
}

/// How it stands with connecting to a game that runs on a device already,
/// whoever started it. A device that has none is on no list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joins {
    /// It is being looked for, for the first time or because it was asked.
    Tries,
    /// The device can't be reached.
    Away(Trouble),
    /// The app is open there behind another, where its system lets it answer
    /// nobody.
    Behind(Trouble),
    /// The app is open and doesn't let this computer in.
    Shut(Trouble),
}

impl Joins {
    pub fn trouble(&self) -> Option<&Trouble> {
        match self {
            Self::Tries => None,
            Self::Away(trouble) | Self::Behind(trouble) | Self::Shut(trouble) => Some(trouble),
        }
    }
}

/// The game on its way to a device, until it answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The device's id.
    pub device: String,
    /// What plays there: `Coagulation, Slayer`.
    pub plays: String,
    pub steps: Vec<Step>,
    pub trouble: Option<Trouble>,
    /// It is being ended.
    pub stopping: bool,
    /// What the tools said, a line at a time, the newest last.
    pub log: std::sync::Arc<Vec<std::sync::Arc<str>>>,
}

impl Run {
    /// The step that is under way or that failed.
    pub fn at(&self) -> Option<&Step> {
        self.steps.iter().find(|s| matches!(s.stands, Stands::Now { .. } | Stands::Failed))
    }

    /// Seconds left by how long each took last time. Nothing while one of
    /// those left was never timed.
    pub fn left_s(&self) -> Option<f32> {
        let mut left = 0.0;
        for step in &self.steps {
            left += match step.stands {
                Stands::Done(_) => 0.0,
                Stands::Failed => return None,
                Stands::Waits => step.last_s?,
                Stands::Now { since_s, share: Some(share) } if share > 0.05 => since_s / share - since_s,
                Stands::Now { since_s, .. } => (step.last_s? - since_s).max(0.0),
            };
        }
        Some(left)
    }

    pub fn failed(&self) -> bool {
        self.trouble.is_some()
    }
}

/// How serious a line of the log is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Debug,
    #[default]
    Info,
    Warning,
    Error,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Debug, Self::Info, Self::Warning, Self::Error];

    pub fn key(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Seconds since the game started.
    pub at_s: f32,
    pub level: Level,
    /// The part of the game it is from: `render`, `net`.
    pub from: String,
    pub words: String,
}

/// What can be seen of the game that runs on a device.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum View {
    /// No picture comes from it, with why.
    None(String),
    #[default]
    Waits,
    /// The last picture, this many seconds old: nobody looked since, or the
    /// game drew nothing new.
    Stills { age_s: f32 },
    /// Small pictures as the game draws them, `per_s` a second. `held` while
    /// they are fewer than could come, so that the game keeps its speed.
    Live { per_s: f32, held: bool },
}

/// A picture as large as the game draws, which is taken when it is asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Still {
    #[default]
    Unasked,
    Waits,
    Here(Shot),
    /// None came, with why.
    Not(String),
}

/// A picture of the game: RGBA, tight. `serial` goes up with each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    pub size: [u32; 2],
    pub rgba: std::sync::Arc<Vec<u8>>,
    pub serial: u64,
}

/// One second of the performance chart, on the clock used by the game log.
/// A missed second has no readings; neither measurement implies the other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// Elapsed run time at the reading, or the start of an empty second.
    pub at_s: f32,
    /// Mean duration derived from the game's reported frame rate.
    pub frame_ms: Option<f32>,
    pub memory_mb: Option<f32>,
}

/// What goes to a game that runs already.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Follows {
    /// `Halo 1 and Halo 3`.
    pub names: String,
    /// What is happening: `a30.map, 1.2 of 5.4 GB`.
    pub now: String,
    /// How much of it is there, when that is known.
    pub share: Option<f32>,
}

impl Follows {
    /// `Halo 3 comes too, 22%`.
    pub fn words(&self) -> String {
        let comes = if self.names.contains(" and ") { "come" } else { "comes" };
        match self.share {
            Some(share) => format!("{} {comes} too, {}%", self.names, (share * 100.0) as u32),
            None => format!("{} {comes} too", self.names),
        }
    }
}

/// The game that runs on a device, as long as it answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// The device's id.
    pub device: String,
    pub plays: String,
    /// Where the game answers on this computer, for the rest of ick to
    /// connect to; nothing when its socket could not be made.
    pub socket: Option<std::path::PathBuf>,
    /// How long it has run.
    pub for_s: f32,
    pub view: View,
    pub shot: Shot,
    /// What [`Ask::Picture`] brought. Whoever takes it leaves
    /// [`Still::Unasked`].
    pub still: Still,
    pub paused: bool,
    /// Edits made here show there.
    pub edits: bool,
    /// Newest last. `first` is the number of the first that is kept.
    pub log: Vec<Line>,
    pub first: u64,
    /// Last two minutes, one slot per second, oldest first, including gaps.
    pub samples: Vec<Sample>,
    /// The last frame times in milliseconds, and memory in MB, a sample a
    /// second each, newest last.
    pub frame_ms: Vec<f32>,
    pub memory_mb: Vec<f32>,
    /// The most memory the device lets the game have, in MB.
    pub memory_most: Option<f32>,
    /// What is on its way there while it plays.
    pub follows: Option<Follows>,
    /// Why the rest of it did not get there, and what mends that, until more
    /// is sent.
    pub stopped: Option<Trouble>,
    /// It can be paused and stepped from here; else why not.
    pub steps_off: Option<String>,
    /// The debugger can be opened on it; else why not.
    pub debugger_off: Option<String>,
}

/// One place of a crash's call stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The function's name, or its address where it has none.
    pub name: String,
    /// `crates/…/file.rs:120`, when it is known.
    pub place: String,
    /// It is the game's or ick's own, and not the system's.
    pub ours: bool,
}

/// A time the game ended by itself on a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub id: String,
    pub at: Option<SystemTime>,
    /// What happened, in words: `The game used more memory than the device
    /// gives it`.
    pub what: String,
    /// The signal or the exception, as the system says it.
    pub said: String,
    pub commit: Option<String>,
    pub frames: Vec<Frame>,
    /// Its names were looked up; else why they are addresses.
    pub unnamed: Option<String>,
}

/// What a file on a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    Map,
    Package,
    Save,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Map, Self::Package, Self::Save];

    pub fn key(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Package => "package",
            Self::Save => "save",
        }
    }
}

/// How what is on a device stands beside what this computer has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Beside {
    #[default]
    Same,
    /// This computer has a newer one.
    Behind,
    /// The device's is newer: a save.
    Ahead,
    /// Only the device has it.
    There,
    /// Only this computer has it.
    Here,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub sort: Sort,
    pub name: String,
    pub bytes: u64,
    pub at: Option<SystemTime>,
    pub beside: Beside,
    /// It is on its way, to the device or from it.
    pub moves: bool,
    /// Why it can't be taken off the device or put on it.
    pub off: Option<String>,
}

/// What is on a device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Store {
    pub items: Vec<Item>,
    pub free: Option<u64>,
    pub whole: Option<u64>,
    /// It is being read.
    pub reads: bool,
    pub trouble: Option<Trouble>,
}

/// Something a device or this computer needs before the first game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Need {
    /// Xcode, or the Android platform tools, on this computer.
    Tools,
    /// The device is plugged in, or on the same network.
    Connect,
    /// An Apple TV is asked to pair. It shows a code then, which is typed
    /// here.
    PairCode,
    /// Trust This Computer.
    Trust,
    /// Developer Mode on the device.
    DeveloperMode,
    /// A developer account that signs the app.
    Signing,
    /// USB debugging allowed in the headset.
    UsbDebugging,
    /// The person lets this computer follow the game on the device: it sends
    /// levels there, reads the log and stops the game. Nothing on a device
    /// listens before.
    Link,
    /// The console's address.
    Address,
    /// The Halo 2 disc image.
    Disc,
}

impl Need {
    pub const ALL: [Self; 10] = [
        Self::Tools,
        Self::Connect,
        Self::PairCode,
        Self::Trust,
        Self::DeveloperMode,
        Self::Signing,
        Self::UsbDebugging,
        Self::Link,
        Self::Address,
        Self::Disc,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::Connect => "connect",
            Self::PairCode => "pair-code",
            Self::Trust => "trust",
            Self::DeveloperMode => "developer-mode",
            Self::Signing => "signing",
            Self::UsbDebugging => "usb-debugging",
            Self::Link => "link",
            Self::Address => "address",
            Self::Disc => "disc",
        }
    }

    pub fn of_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.key() == key)
    }

    /// What `kind` needs, in the order it is done.
    pub fn of(kind: Kind) -> &'static [Self] {
        match kind {
            Kind::Phone | Kind::Tablet => {
                &[Self::Tools, Self::Connect, Self::Trust, Self::DeveloperMode, Self::Signing, Self::Link, Self::Disc]
            }
            Kind::AppleTv => {
                &[Self::Tools, Self::Connect, Self::PairCode, Self::DeveloperMode, Self::Signing, Self::Link, Self::Disc]
            }
            Kind::Quest => &[Self::Tools, Self::DeveloperMode, Self::Connect, Self::UsbDebugging, Self::Link, Self::Disc],
            Kind::Xbox => &[Self::DeveloperMode, Self::Address, Self::Disc],
        }
    }

    /// It is done by typing something here. An Apple TV's code is typed only
    /// once it is asked for: [`Met::Asks`].
    pub fn typed(self) -> bool {
        self == Self::Address
    }
}

/// How a need of a set-up stands. What can't be seen from here is never
/// ticked by a guess: it is [`Met::Unseen`] until the person says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Met {
    /// It is being looked at.
    #[default]
    Looking,
    No,
    /// It is under way: `Installing the Android tools, 40%`.
    Doing(String),
    /// It is under way and waits for what the device shows to be typed here
    /// ([`Ask::Code`]): `Living Room shows a code`.
    Asks(String),
    /// It can't be seen from here.
    Unseen,
    /// Seen to be done: `Xcode 27.1`.
    Yes(String),
    /// It can't be done, with why.
    Never(String),
}

/// The set-up of one kind of device, as it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetUp {
    pub kind: Kind,
    pub needs: Vec<(Need, Met)>,
    /// The device it is about, when that is certain: the one that was picked,
    /// or the only one there is.
    pub about: Option<String>,
    /// The device that came of it, once it can be played on.
    pub device: Option<String>,
    pub trouble: Option<Trouble>,
}

impl SetUp {
    pub fn met(&self, need: Need) -> Option<&Met> {
        self.needs.iter().find(|(of, _)| *of == need).map(|(_, met)| met)
    }

    /// An Apple TV is being paired: it was asked for its code.
    pub fn pairs(&self) -> bool {
        matches!(self.met(Need::PairCode), Some(Met::Doing(_) | Met::Asks(_)))
    }

    /// The first that is not done.
    pub fn next(&self) -> Option<Need> {
        self.needs.iter().find(|(_, met)| !matches!(met, Met::Yes(_))).map(|(need, _)| *need)
    }
}

/// Everything that is known of the person's devices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub devices: Vec<Device>,
    /// Those of them, by id, that the person has not linked with this
    /// computer yet.
    pub unlinked: Vec<String>,
    /// Last measured duration per stage, when there was work to do.
    pub timings: std::collections::BTreeMap<String, Vec<(Stage, f32)>>,
    /// They are being looked for.
    pub looks: bool,
    /// At least one look has ended.
    pub looked: bool,
    /// What a look could not do: `Xcode is not installed, so Apple's devices
    /// are not found`, with what installs it.
    pub blind: Vec<(Kind, Trouble)>,
    /// The games on their way, one to a device.
    pub runs: Vec<Run>,
    /// Those that run and answer.
    pub live: Vec<Live>,
    /// Why no game is connected, by the device's id, where one may run.
    pub joins: Vec<(String, Joins)>,
    /// Last ended game per device. Never used as a control target.
    pub ended: Vec<Live>,
    /// By the device's id, newest first.
    pub crashes: Vec<(String, Vec<Crash>)>,
    pub stores: Vec<(String, Store)>,
    pub set_up: Option<SetUp>,
}

impl Board {
    /// Move the final readings, picture and log together, without copying
    /// them or keeping a second, full-resolution capture.
    pub fn finish_live(&mut self, device: &str) {
        if let Some(at) = self.live.iter().position(|l| l.device == device) {
            let mut last = self.live.remove(at);
            last.still = Still::Unasked;
            last.edits = false;
            self.ended.retain(|l| l.device != device);
            self.ended.push(last);
        }
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn run(&self, id: &str) -> Option<&Run> {
        self.runs.iter().find(|r| r.device == id)
    }

    pub fn live(&self, id: &str) -> Option<&Live> {
        self.live.iter().find(|l| l.device == id)
    }

    pub fn joins(&self, id: &str) -> Option<&Joins> {
        self.joins.iter().find(|(device, _)| device == id).map(|(_, joins)| joins)
    }

    pub fn crashes(&self, id: &str) -> &[Crash] {
        self.crashes.iter().find(|(d, _)| d == id).map_or(&[], |(_, c)| c)
    }

    pub fn store(&self, id: &str) -> Option<&Store> {
        self.stores.iter().find(|(d, _)| d == id).map(|(_, s)| s)
    }
}

/// What goes to a kind of device beside the level that is played, and who
/// signs it. It is kept for each kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sends {
    /// The folder the discs are looked for in, blank for the one that has
    /// the Halo 2 disc.
    pub discs: String,
    /// The disc images, blank for the usual ones and none.
    pub iso: String,
    pub mappack: String,
    pub halo1: String,
    pub halo3: String,
    /// The app has no maps inside, and gets them beside it.
    pub external: bool,
    /// The Apple team that signs it.
    pub team: String,
    /// The folder with the Xbox signing key.
    pub xbox_keys: String,
}

/// What is played on a device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Play {
    /// The level that is open, with its edits, as Play here would start it.
    #[default]
    Front,
    /// The game from its own start.
    Game,
    /// One tag that is open: a menu, a HUD, a form. The game that runs there
    /// shows it.
    Tag(u32),
}

/// A code to pair with. It is in no log and no error, so it is never written
/// out.
#[derive(Clone, PartialEq, Eq)]
pub struct Code(String);

impl Code {
    /// What was typed, without the room between; or why it can't be one.
    pub fn typed(typed: &str) -> Result<Self, String> {
        let code: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        if code.is_empty() {
            return Err("Type the code the Apple TV shows".to_owned());
        }
        if code.len() > 16 || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("That is no code. Type it as the Apple TV shows it".to_owned());
        }
        Ok(Self(code))
    }

    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Code(not shown)")
    }
}

/// What is asked of the machinery. The answer is in the next [`Board`]; what
/// can't be asked at all is refused at once, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Looks for devices again.
    Look,
    /// Builds what is not current, sends what is missing, starts it and
    /// connects to it.
    Play { device: String, play: Play },
    /// Brings the game to the device's screen as it is there, and connects
    /// to it. Nothing is built or sent.
    Open { device: String },
    /// Ends the run, or the game that runs.
    Stop { device: String },
    Pause { device: String },
    Resume { device: String },
    /// One tick of the game.
    Step { device: String },
    /// One picture as large as the game draws, for [`Live::still`].
    Picture { device: String },
    Debugger { device: String },
    /// Reads what is on it.
    Read { device: String },
    /// Puts these of [`Store::items`] there.
    Send { device: String, items: Vec<String> },
    Remove { device: String, items: Vec<String> },
    /// Copies these saves to this computer.
    Bring { device: String, items: Vec<String> },
    /// Starts, or goes on with, the set-up of a kind.
    SetUp { kind: Kind },
    /// Does what this computer can do of a need: installs the tools, opens
    /// the page that has it, sends the typed address.
    Need { kind: Kind, need: Need, typed: String },
    /// Asks this Apple TV to pair, which has it show a code. It then waits
    /// for [`Ask::Code`], and always ends by itself.
    Pair { device: String },
    /// The code that the Apple TV shows.
    Code { code: Code },
    /// Ends the pairing that is under way.
    StopPair,
    /// Opens the app of Xcode that pairs an Apple TV, to do it there.
    PairInXcode,
    /// The person says a need that can't be seen is done.
    Said { kind: Kind, need: Need },
    LeaveSetUp,
    /// The person links this device with this computer: the next game sent
    /// there lets this computer, and no other, follow it.
    Link { device: String },
    /// What stopped the last run there was put right, so its failure goes.
    Mended { device: String },
    /// It is not listed any more until it is here again.
    Forget { device: String },
    /// Lets the next run build and send everything anew.
    Clean { device: String },
}
