//! One game on its way to a device: each stage does what is stale and no
//! more, says how far it is, and leaves what it did for the next time. It is
//! stopped at any point and goes on from there when it is asked again.

use std::fmt::Display;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use device_link::client::{Client, NoLink, Stopped};
use device_link::pairing::{HOLD, PAIR, STATE, Where};
pub use device_link::wire::Bots;
use device_link::wire::{Set, Start, State, Status};
use serde_json::json;

use crate::board::{Device, Joins, Kind, Mend, Need, Reach, Run, Sends, Stage, Stands, Step, Trouble};
use crate::build::{App, Job, Places};
use crate::content::{Hashes, Much, Parcel, has, send, size_words, way_words};
use crate::driver::Driver;
use crate::kept::{Memory, Put, now};
use crate::remedy::trouble;
use crate::talk::Way;
use crate::tools::{Fail, Stop, Tools};

/// How long an app may take to listen after it was opened.
const OPENS: Duration = Duration::from_secs(45);
/// How long a game may take from there to its first frame. The first start
/// after a build reads the whole of its program.
const BOOTS: Duration = Duration::from_secs(240);
/// How long the app may take over one answer: it reads a file it did not
/// take in itself once, to know it.
const ANSWERS: Duration = Duration::from_secs(180);
/// How long it may take to say how it stands, which it has at hand.
const ASKED: Duration = Duration::from_secs(20);
/// Between two looks at a device that is not ready.
const LOOKS: Duration = Duration::from_millis(300);

/// What is left to do to a copy before it goes, on the run's own thread.
#[derive(Clone)]
pub struct Left {
    /// `Putting Night into the level`.
    pub words: String,
    /// Says why it can't, as a sentence.
    pub does: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// What the person does then.
    pub or: String,
}

impl std::fmt::Debug for Left {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Left").field(&self.words).finish()
    }
}

impl PartialEq for Left {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.does, &other.does)
    }
}

impl Eq for Left {}

/// The level that is open, as it is played.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Front {
    /// `Coagulation, Slayer`.
    pub words: String,
    /// The map's name.
    pub level: String,
    /// A copy of the map with the edits that are not saved, called as the
    /// game asks for it. Without one the disc's own is played. The mark
    /// beside it ([`MARK`]) goes with it.
    pub copy: Option<PathBuf>,
    pub left: Option<Left>,
    /// Settings of this game only.
    pub set: Vec<(String, String)>,
    /// The game type, as the text of its file; the level's own without one.
    pub variant: Option<String>,
    pub bots: Option<Bots>,
    /// The mission it is played as, as the text of one level of a
    /// `campaign.toml`.
    pub mission: Option<String>,
}

/// The file beside a copy that says it is played as it was written
/// (`workspace::serve::mark_preview_map`).
const MARK: &str = "studio-package-map";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Front(Front),
    /// The game from its own start, with everything of the disc.
    Game,
}

impl What {
    pub fn words(&self) -> &str {
        match self {
            Self::Front(front) => &front.words,
            Self::Game => "Halo 2",
        }
    }
}

/// What is asked for.
#[derive(Clone, Debug)]
pub struct Order {
    pub device: Device,
    pub sends: Sends,
    pub what: What,
    /// Nothing that was built or sent before counts.
    pub clean: bool,
}

/// What the work is done with.
pub struct With<'a> {
    pub tools: &'a dyn Tools,
    pub driver: &'a dyn Driver,
    pub places: &'a Places,
    pub hashes: &'a Hashes,
    pub memory: &'a Memory,
}

/// A game that answers.
#[derive(Clone, Debug)]
pub struct Reached {
    pub way: Way,
    pub app: App,
    pub status: Status,
}

struct Shown {
    run: Run,
    /// When the stage that is under way began.
    since: Instant,
    /// It said what it does, so there was something to do.
    said: bool,
}

/// A run as it is seen from outside, while another thread does it.
pub struct Progress {
    shown: Mutex<Shown>,
    pub stop: Stop,
}

/// Why a stage did not end well.
pub enum Wrong {
    Fail(Fail),
    Trouble(Trouble),
}

impl From<Fail> for Wrong {
    fn from(fail: Fail) -> Self {
        Self::Fail(fail)
    }
}

impl From<Trouble> for Wrong {
    fn from(trouble: Trouble) -> Self {
        Self::Trouble(trouble)
    }
}

impl From<anyhow::Error> for Wrong {
    fn from(e: anyhow::Error) -> Self {
        Self::Fail(if e.is::<Stopped>() {
            Fail::Stopped
        } else {
            Fail::Said(format!("{e:#}"))
        })
    }
}

impl Progress {
    pub fn new(order: &Order, memory: &Memory) -> Self {
        let id = &order.device.id;
        let steps = Stage::ALL.map(|stage| Step {
            stage,
            stands: Stands::Waits,
            now: String::new(),
            last_s: memory.took(id, stage),
        });
        Self {
            shown: Mutex::new(Shown {
                run: Run {
                    device: id.clone(),
                    plays: order.what.words().to_owned(),
                    steps: steps.into(),
                    trouble: None,
                    stopping: false,
                    log: std::sync::Arc::default(),
                },
                since: Instant::now(),
                said: false,
            }),
            stop: Stop::default(),
        }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The run as it stands now.
    pub fn run(&self) -> Run {
        let shown = self.shown();
        let mut run = shown.run.clone();
        for step in &mut run.steps {
            if let Stands::Now { since_s, .. } = &mut step.stands {
                *since_s = shown.since.elapsed().as_secs_f32();
            }
        }
        run
    }

    pub fn end(&self) {
        self.shown().run.stopping = true;
        self.stop.stop();
    }

    /// What happens now, and how much of it is done where that is counted.
    pub fn tell(&self, words: &str, share: Option<f32>) {
        let mut shown = self.shown();
        shown.said = true;
        for step in &mut shown.run.steps {
            if let Stands::Now { share: of, .. } = &mut step.stands {
                *of = share;
                words.clone_into(&mut step.now);
            }
        }
    }

    /// A line a tool said. The oldest go when there are very many.
    pub fn log(&self, line: &str) {
        const MOST: usize = 6000;
        let mut shown = self.shown();
        let log = std::sync::Arc::make_mut(&mut shown.run.log);
        if log.len() >= MOST {
            log.drain(..MOST / 4);
        }
        log.push(line.chars().take(600).collect::<String>().into());
    }

    fn stands(&self, stage: Stage, stands: Stands) {
        let mut shown = self.shown();
        for step in shown.run.steps.iter_mut().filter(|s| s.stage == stage) {
            step.stands = stands.clone();
            if !matches!(stands, Stands::Failed) {
                step.now.clear();
            }
        }
    }

    /// Does one stage. What it took is kept when it had something to do.
    pub fn stage<T>(
        &self,
        order: &Order,
        memory: &Memory,
        stage: Stage,
        does: impl FnOnce() -> Result<T, Wrong>,
    ) -> Result<T, Option<Trouble>> {
        let began = Instant::now();
        {
            let mut shown = self.shown();
            shown.since = began;
            shown.said = false;
        }
        self.stands(
            stage,
            Stands::Now {
                since_s: 0.0,
                share: None,
            },
        );
        let done = if self.stop.stopped() {
            Err(Wrong::Fail(Fail::Stopped))
        } else {
            does()
        };
        let device = &order.device;
        let trouble = match done {
            Ok(value) => {
                let took = began.elapsed().as_secs_f32();
                let worked = self.shown().said;
                self.stands(stage, Stands::Done(worked.then_some(took)));
                if worked {
                    let kept = memory.change(&device.id, |of| {
                        of.took.insert(stage.key().to_owned(), took);
                    });
                    if let Err(e) = kept {
                        eprintln!("devices: keeping how long it took: {e}");
                    }
                }
                return Ok(value);
            }
            Err(Wrong::Fail(Fail::Stopped)) => return Err(None),
            // What was under way fails when it is stopped, each in its words.
            Err(_) if self.stop.stopped() => return Err(None),
            Err(Wrong::Trouble(trouble)) => trouble,
            Err(Wrong::Fail(fail)) => trouble(device.kind, &device.name, stage, &fail),
        };
        self.stands(stage, Stands::Failed);
        self.shown().run.trouble = Some(trouble.clone());
        Err(Some(trouble))
    }
}

/// Waits a moment, unless it is stopped.
fn moment(stop: &Stop) -> Result<(), Fail> {
    if stop.stopped() {
        return Err(Fail::Stopped);
    }
    thread::sleep(LOOKS);
    Ok(())
}

/// Does all of `order`. Nothing in the error means that it was stopped.
pub fn go(progress: &Progress, order: &Order, with: &With) -> Result<Reached, Option<Trouble>> {
    let told = |words: &str, share: Option<f32>| progress.tell(words, share);
    let job = Job {
        tools: with.tools,
        stop: &progress.stop,
        places: with.places,
        hashes: with.hashes,
        device: &order.device,
        sends: &order.sends,
        clean: order.clean,
        told: &told,
        log: &|line| progress.log(line),
    };
    let does = Does {
        progress,
        order,
        with,
        job: &job,
    };
    let memory = with.memory;
    progress.stage(order, memory, Stage::Check, || does.check())?;
    let app = progress.stage(order, memory, Stage::Build, || {
        Ok(with.driver.build(&job)?)
    })?;
    let new = progress.stage(order, memory, Stage::Install, || does.install(&app))?;
    let (way, runs) = progress.stage(order, memory, Stage::Content, || does.content(&app, new))?;
    let status = progress.stage(order, memory, Stage::Start, || does.start(&way, runs))?;
    progress.stage(order, memory, Stage::Connect, || does.connect(&way))?;
    Ok(Reached { way, app, status })
}

/// A way to the app there without playing anything: the one that is open, or
/// with `opens` one that is opened and waits.
pub fn visit(progress: &Progress, order: &Order, with: &With, opens: bool) -> Result<Way, Trouble> {
    let told = |_: &str, _: Option<f32>| {};
    let job = Job {
        tools: with.tools,
        stop: &progress.stop,
        places: with.places,
        hashes: with.hashes,
        device: &order.device,
        sends: &order.sends,
        clean: false,
        told: &told,
        log: &|line| progress.log(line),
    };
    let does = Does {
        progress,
        order,
        with,
        job: &job,
    };
    let device = &order.device;
    let find = || -> Result<Way, Wrong> {
        if with.memory.of(&device.id).pairing.is_none() {
            return Err(unlinked(device).into());
        }
        let closed = || Trouble {
            what: format!("The game is not open on {}", device.name),
            todo: "Play on it. Then what is on it is shown here".into(),
            mend: None,
            said: String::new(),
        };
        let app = with.driver.known(&job)?.ok_or_else(closed)?;
        match does.there(&app)? {
            Some((way, ..)) => Ok(way),
            None if opens => Ok(does.open(&app)?.0),
            None => Err(closed().into()),
        }
    };
    find().map_err(|wrong| match wrong {
        Wrong::Trouble(trouble) => trouble,
        Wrong::Fail(fail) => trouble(device.kind, &device.name, Stage::Connect, &fail),
    })
}

/// What came of looking for a game that runs on a device already.
pub struct Came {
    /// How the device was reached, when it was.
    pub reach: Option<Reach>,
    pub found: There,
}

pub enum There {
    Runs(Box<Reached>),
    /// The game opens its level: it answers in a moment.
    Starts,
    /// None runs there, or nothing is known of the device to connect with.
    None,
    Not(Joins),
}

/// Connects to the game that runs there, whoever started it. The device is
/// woken, nothing is built, sent or ended, and one that isn't linked with
/// this computer is only woken. With `opens` the app is brought to the
/// device's screen when it doesn't answer.
pub fn join(progress: &Progress, order: &Order, with: &With, opens: bool) -> Came {
    let told = |_: &str, _: Option<f32>| {};
    let job = Job {
        tools: with.tools,
        stop: &progress.stop,
        places: with.places,
        hashes: with.hashes,
        device: &order.device,
        sends: &order.sends,
        clean: false,
        told: &told,
        log: &|line| progress.log(line),
    };
    let device = &order.device;
    let awake = match with.driver.wake(&job) {
        Ok(awake) => awake,
        Err(fail) => {
            return Came {
                reach: None,
                found: There::Not(Joins::Away(unreached(device, &fail))),
            };
        }
    };
    let does = Does {
        progress,
        order,
        with,
        job: &job,
    };
    let found = does.join(awake.tunnel, opens).unwrap_or_else(|wrong| {
        There::Not(match wrong {
            Wrong::Trouble(trouble) => Joins::Shut(trouble),
            // The tool lost the device in the middle of it.
            Wrong::Fail(fail) => Joins::Away(unreached(device, &fail)),
        })
    });
    Came {
        reach: Some(awake.reach),
        found,
    }
}

/// What a game that runs already is to do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Runs {
    /// It waits for its start.
    Held,
    /// It opens this file of [`Set::Play`].
    Opens(String),
}

struct Does<'a> {
    progress: &'a Progress,
    order: &'a Order,
    with: &'a With<'a>,
    job: &'a Job<'a>,
}

impl Does<'_> {
    fn name(&self) -> &str {
        &self.order.device.name
    }

    fn stopped(&self) -> bool {
        self.job.stop.stopped()
    }

    fn check(&self) -> Result<(), Wrong> {
        let device = &self.order.device;
        if self.with.memory.of(&device.id).pairing.is_none() {
            return Err(unlinked(device).into());
        }
        if let Some(trouble) = no_sources(self.with.places) {
            return Err(trouble.into());
        }
        let iso = self.job.iso();
        if !iso.is_file() {
            return Err(no_disc(format!("no disc image at {}", iso.display())).into());
        }
        self.with.driver.check(self.job)?;
        Ok(())
    }

    /// Whether the app was put there now.
    fn install(&self, app: &App) -> Result<bool, Wrong> {
        let driver = self.with.driver;
        if !self.order.clean && driver.has(self.job, app)? {
            return Ok(false);
        }
        self.progress
            .tell(&format!("Putting the app on {}", self.name()), None);
        driver.install(self.job, app)?;
        let put = Put {
            app: app.id.clone(),
            commit: app.commit.clone(),
            at: now(),
        };
        let kept = self
            .with
            .memory
            .change(&self.order.device.id, |of| of.put = Some(put));
        kept.map_err(|e| Fail::Said(format!("keeping what was put there: {e}")))?;
        Ok(true)
    }

    /// Where the app says it listens, if it does.
    fn listens(&self, app: &App) -> Result<Option<Where>, Fail> {
        match self.with.driver.take(self.job, app, STATE) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            // It has not been opened, or has no pairing.
            Err(Fail::Said(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn way(&self, at: &Where) -> Result<Way, Wrong> {
        let device = &self.order.device;
        let pairing = self
            .with
            .memory
            .of(&device.id)
            .pairing
            .ok_or_else(|| Wrong::Trouble(unlinked(device)))?;
        Ok(Way {
            at: self.with.driver.reach(self.job, at)?,
            pairing,
        })
    }

    fn client(&self, way: &Way) -> Result<Client, (NoLink, String)> {
        let client = way.connect()?;
        client
            .set_timeout(Some(ANSWERS))
            .map_err(|e| (NoLink::Silent, e.to_string()))?;
        Ok(client)
    }

    /// The app that is open there, if it is and answers.
    fn there(&self, app: &App) -> Result<Option<(Way, Client, Status)>, Wrong> {
        let Some(at) = self.listens(app)? else {
            return Ok(None);
        };
        let way = self.way(&at)?;
        let Ok(mut client) = self.client(&way) else {
            return Ok(None);
        };
        Ok(client.status().ok().map(|status| (way, client, status)))
    }

    fn join(&self, tunnel: Option<IpAddr>, opens: bool) -> Result<There, Wrong> {
        let device = &self.order.device;
        if self.with.memory.of(&device.id).pairing.is_none() {
            return Ok(There::None);
        }
        // Without the app that was built here it isn't known by name.
        let Some(app) = self.with.driver.known(self.job)? else {
            return Ok(There::None);
        };
        let mut why = match self.answers(&app, tunnel)? {
            Ok(there) => return Ok(there),
            Err(why) => why,
        };
        if opens {
            self.with.driver.bring(self.job, &app)?;
            let began = Instant::now();
            while began.elapsed() < OPENS {
                moment(self.job.stop)?;
                why = match self.answers(&app, tunnel)? {
                    Ok(There::None) => continue,
                    Ok(there) => return Ok(there),
                    Err(why) => why,
                };
            }
        }
        let Some(why) = why else {
            return Ok(There::None);
        };
        if why.0 == NoLink::Strange {
            return Err(no_link(device, why).into());
        }
        // What it said is from an earlier start when it isn't open.
        if !self.with.driver.runs(self.job, &app)? {
            return Ok(There::None);
        }
        Ok(There::Not(if why.0 == NoLink::Refused {
            Joins::Behind(no_link(device, why))
        } else {
            Joins::Shut(no_link(device, why))
        }))
    }

    /// Asks the app how it stands, by the tunnel before any address of the
    /// device's own. The error is why it doesn't answer, and nothing when it
    /// has not said where it would.
    #[allow(clippy::type_complexity)]
    fn answers(&self, app: &App, tunnel: Option<IpAddr>) -> Result<Result<There, Option<(NoLink, String)>>, Wrong> {
        let Some(at) = self.listens(app)? else {
            return Ok(Err(None));
        };
        let way = self.way(&at)?;
        let first = way.at.first().filter(|a| Some(a.ip()) == tunnel).copied();
        let connect = |at: &[SocketAddr]| Client::connect(at, &way.pairing);
        let client = match first {
            // It is this device for certain, so what it refuses there it
            // refuses at every address, and each may take seconds.
            Some(first) => connect(&[first]).or_else(|e| match e.0 {
                NoLink::Refused => Err(e),
                _ => connect(&way.at[1..]),
            }),
            None => connect(&way.at),
        };
        let mut client = match client {
            Ok(client) => client,
            Err(why) => return Ok(Err(Some(why))),
        };
        let silent = |e: String| Ok(Err(Some((NoLink::Silent, e))));
        if let Err(e) = client.set_timeout(Some(ASKED)) {
            return silent(e.to_string());
        }
        let status = match client.status() {
            Ok(status) => status,
            Err(e) => return silent(format!("{e:#}")),
        };
        drop(client);
        Ok(Ok(match status.state {
            State::Runs => There::Runs(Box::new(Reached {
                way,
                app: app.clone(),
                status,
            })),
            State::Starting => There::Starts,
            State::Held { .. } | State::Ended { .. } => There::None,
        }))
    }

    /// Opens the app so that it waits for this computer, and connects to it.
    fn open(&self, app: &App) -> Result<(Way, Client), Wrong> {
        let driver = self.with.driver;
        let device = &self.order.device;
        self.progress
            .tell(&format!("Opening the app on {}", self.name()), None);
        let before = self.listens(app)?;
        let pairing = self.with.memory.of(&device.id).pairing;
        let pairing = pairing.ok_or_else(|| Wrong::Trouble(unlinked(device)))?;
        // Its system may have cleared the folder, and it takes the same one
        // twice.
        let half = serde_json::to_vec(&pairing.pair).map_err(anyhow::Error::from)?;
        driver.give(self.job, app, PAIR, &half)?;
        driver.give(self.job, app, HOLD, b"")?;
        driver.start(self.job, app)?;
        let began = Instant::now();
        let mut why = (
            NoLink::Silent,
            "it has not said where it listens".to_owned(),
        );
        while began.elapsed() < OPENS {
            // What an earlier start left is not it.
            if let Some(at) = self.listens(app)?.filter(|at| Some(at) != before.as_ref()) {
                let way = self.way(&at)?;
                match self.client(&way) {
                    Ok(client) => return Ok((way, client)),
                    Err(e) => why = e,
                }
            }
            moment(self.job.stop)?;
        }
        Err(no_link(device, why).into())
    }

    /// The files to send, read here. The level itself is apart: it goes to a
    /// game that runs too.
    fn parcels(&self, app: &App) -> Result<(Vec<Parcel>, Option<Parcel>), Wrong> {
        let hashes = self.with.hashes;
        let told = |doing: &'static str| {
            move |n: u64, all: u64, _: &str| {
                self.progress.tell(&way_words(doing, n, all), None);
                !self.stopped()
            }
        };
        let mut out = Vec::new();
        let whole = self.order.what == What::Game;
        if let Some((module, stamp)) = &app.module {
            let mut pieces = Vec::new();
            for path in [module, stamp] {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                pieces.push(hashes.file(path, &name, &mut told("Reading the game's program"))?);
            }
            out.push(Parcel::new(Set::Module, pieces, true));
        }
        let mut seed = hashes.folder(&app.cache, &mut told("Reading the first analysis"))?;
        if whole {
            for part in crate::seed::make(self.job)? {
                let mut told = told("Reading the maps");
                seed.extend(hashes.some_in(&part.dir, &part.names, "h2data", &mut told)?);
            }
        }
        out.push(Parcel::new(Set::Seed, seed, whole));
        let (much, copy) = match &self.order.what {
            What::Game => (Much::All, None),
            What::Front(front) => (Much::Maps(vec![front.level.clone()]), Some(front)),
        };
        let disc = hashes.disc(&self.job.iso(), &much, &mut told("Reading the disc"));
        let disc = disc.map_err(|e| {
            if e.is::<Stopped>() {
                Wrong::from(e)
            } else {
                Wrong::Trouble(no_disc(format!("{e:#}")))
            }
        })?;
        out.push(Parcel::new(Set::Disc, disc, whole));
        let play = match copy.and_then(|f| Some((f, f.copy.as_ref()?))) {
            Some((front, copy)) => {
                if let Some(left) = &front.left {
                    self.progress.tell(&left.words, None);
                    (left.does)().map_err(|what| Trouble {
                        what,
                        todo: left.or.clone(),
                        mend: Some(Mend::Again),
                        said: String::new(),
                    })?;
                }
                // The map is the first of them.
                let mut pieces = Vec::new();
                for path in [copy.clone(), copy.with_file_name(MARK)] {
                    if path == *copy || path.is_file() {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        pieces.push(hashes.file(&path, &name, &mut told("Reading the level"))?);
                    }
                }
                Some(Parcel::new(Set::Play, pieces, true))
            }
            None => None,
        };
        Ok((out, play))
    }

    fn content(&self, app: &App, new: bool) -> Result<(Way, Runs), Wrong> {
        let (mut parcels, play) = self.parcels(app)?;
        let there = if new || self.order.clean {
            None
        } else {
            self.there(app)?
        };
        let (way, mut client) = match there {
            Some((way, mut client, status)) => match status.state {
                State::Held { .. } => (way, client),
                State::Runs if self.goes_on(&way, &mut client, &parcels)? => {
                    if let Some(mut play) = play {
                        let opens = beside(&mut client, &mut play)?;
                        self.send(&mut client, &[play])?;
                        return Ok((way, Runs::Opens(opens)));
                    }
                    self.open(app)?
                }
                _ => self.open(app)?,
            },
            None => self.open(app)?,
        };
        if self.order.clean {
            for set in [Set::Module, Set::Seed, Set::Disc, Set::Play] {
                // One without a folder of its own there has nothing in it.
                let Ok(files) = client.files(set) else {
                    continue;
                };
                client.remove(set, files.into_iter().map(|f| f.path).collect())?;
            }
        }
        parcels.extend(play);
        self.send(&mut client, &parcels)?;
        Ok((way, Runs::Held))
    }

    /// Whether the game that runs there only needs the level: it plays the
    /// same one, and nothing under it changed.
    fn goes_on(&self, way: &Way, client: &mut Client, parcels: &[Parcel]) -> Result<bool, Wrong> {
        let What::Front(front) = &self.order.what else {
            return Ok(false);
        };
        let Ok(status) = way.call("session.status", json!({}), Duration::from_secs(5)) else {
            return Ok(false);
        };
        let map = status.pointer("/at/map").and_then(|m| m.as_str());
        Ok(map.is_some_and(|m| m.eq_ignore_ascii_case(&front.level))
            && client.status()?.start == self.how()
            && has(client, parcels)?)
    }

    fn send(&self, client: &mut Client, parcels: &[Parcel]) -> Result<(), Wrong> {
        let went = send(client, parcels, &mut |n, all, name| {
            let share = if all == 0 { 1.0 } else { n as f32 / all as f32 };
            self.progress.tell(&way_words(name, n, all), Some(share));
            !self.stopped()
        })?;
        if went.files > 0 {
            eprintln!(
                "devices: {} files, {}, to {}",
                went.files,
                size_words(went.bytes),
                self.name()
            );
        }
        Ok(())
    }

    /// How the game is started.
    fn how(&self) -> Start {
        match &self.order.what {
            What::Game => Start::default(),
            What::Front(front) => Start {
                level: Some(front.level.clone()),
                play: front.copy.is_some(),
                set: front.set.clone(),
                variant: front.variant.clone(),
                bots: front.bots.clone(),
                mission: front.mission.clone(),
            },
        }
    }

    fn start(&self, way: &Way, runs: Runs) -> Result<Status, Wrong> {
        let link = |e| Wrong::Trouble(no_link(&self.order.device, e));
        if let Runs::Opens(file) = runs {
            self.progress.tell("Opening the level", None);
            let status = self.client(way).map_err(link)?.status()?;
            self.reload(way, &status, &file)
                .map_err(|e| Fail::Said(format!("opening the level: {e}")))?;
            return Ok(status);
        }
        self.progress.tell("Starting the game", None);
        self.client(way).map_err(link)?.start(self.how())?;
        let began = Instant::now();
        let mut missed = 0;
        loop {
            let status = self
                .client(way)
                .and_then(|mut c| c.status().map_err(|e| (NoLink::Silent, format!("{e:#}"))));
            match status {
                Ok(status) => {
                    missed = 0;
                    match &status.state {
                        State::Runs => return Ok(status),
                        State::Ended { why } => return Err(self.ended(why).into()),
                        State::Held { .. } | State::Starting => {}
                    }
                }
                // One connection may be lost. An app that ended is gone.
                Err((_, why)) => {
                    missed += 1;
                    if missed == 5 {
                        return Err(self.ended(&why).into());
                    }
                }
            }
            if began.elapsed() > BOOTS {
                return Err(Fail::Said("it was still starting after 4 minutes".into()).into());
            }
            moment(self.job.stop)?;
        }
    }

    /// Has the game that runs open the level again, from `file` of the ones
    /// that were sent.
    fn reload(&self, way: &Way, status: &Status, file: &str) -> Result<(), String> {
        let mut game = way.game(Duration::from_secs(90))?;
        let file = status.play.join(file);
        let queued = game.call("map.reload", json!({ "file": file }))?;
        let until = json!({
            "activation": queued["activation"], "map": queued["map"],
            "phase": "gameplay", "map_ticks": 1,
        });
        game.call(
            "session.wait",
            json!({ "until": until, "timeout_ms": 80_000 }),
        )?;
        Ok(())
    }

    fn ended(&self, said: &str) -> Trouble {
        Trouble {
            what: format!("The game ended while it started on {}", self.name()),
            todo: "Crashes says what happened. What was built and sent is kept".into(),
            mend: Some(Mend::Again),
            said: said.to_owned(),
        }
    }

    fn connect(&self, way: &Way) -> Result<(), Wrong> {
        self.progress.tell("Waiting for its first frame", None);
        let began = Instant::now();
        loop {
            let said = match way.call("session.status", json!({}), Duration::from_secs(10)) {
                Ok(_) => return Ok(()),
                Err(e) => e,
            };
            if began.elapsed() > OPENS {
                return Err(Fail::Said(said).into());
            }
            moment(self.job.stop)?;
        }
    }
}

/// Gives the level a name of its own beside the one the game has open: a map
/// that is being read is not replaced. Those before the last one go.
fn beside(client: &mut Client, play: &mut Parcel) -> Result<String, Wrong> {
    play.only = false;
    // It is opened by its path: no mark says which it is.
    play.pieces.truncate(1);
    let Some(piece) = play.pieces.first_mut() else {
        return Ok(String::new());
    };
    let folder = &piece.want.id.to_string()[..12];
    let name = format!("{folder}/{}", piece.want.path);
    let mut older = client.files(Set::Play)?;
    older.retain(|f| f.path.contains('/') && f.path != name);
    older.sort_by_key(|f| std::cmp::Reverse(f.at));
    let gone: Vec<String> = older.into_iter().skip(1).map(|f| f.path).collect();
    if !gone.is_empty() {
        client.remove(Set::Play, gone)?;
    }
    piece.want.path.clone_from(&name);
    Ok(name)
}

/// The game is built here, from the project's own sources.
pub fn no_sources(places: &Places) -> Option<Trouble> {
    (!places.root.join("Cargo.toml").is_file()).then(|| Trouble {
        what: "The game's sources are not on this computer".into(),
        todo: "Get the project from its page and open ick from that folder. Each player builds the game for their own devices".into(),
        mend: None,
        said: format!("no Cargo.toml in {}", places.root.display()),
    })
}

pub fn unlinked(device: &Device) -> Trouble {
    Trouble {
        what: format!("{} is not linked with this computer yet", device.name),
        todo: "ick then sends levels there, reads the log and stops the game. Only this computer can, and only games you build here".into(),
        mend: Some(Mend::Link),
        said: String::new(),
    }
}

fn no_disc(said: impl Display) -> Trouble {
    Trouble {
        what: "There is no Halo 2 disc image to play from".into(),
        todo: "Choose the image of your own disc".into(),
        mend: Some(Mend::ChooseDisc),
        said: said.to_string(),
    }
}

/// The device itself doesn't answer its tool.
fn unreached(device: &Device, fail: &Fail) -> Trouble {
    let name = &device.name;
    let (what, todo) = match (fail, device.kind) {
        (Fail::Missing(program), _) => (
            format!("ick can't look for the game on {name}"),
            format!("{program} is not on this computer. The set-up gets what is missing"),
        ),
        (_, Kind::Quest) => (
            format!("{name} can't be reached"),
            "Put it on, and see that it is on its cable or on the same network as this computer. ick tries again by itself".into(),
        ),
        _ => (
            format!("{name} can't be reached"),
            "Wake it, and see that it is on the same network as this computer. ick tries again by itself, and at once on Look again".into(),
        ),
    };
    Trouble {
        what,
        todo,
        mend: None,
        said: fail.said(),
    }
}

/// The app is open there and can't be reached, or is another's by now.
pub fn no_link(device: &Device, (why, said): (NoLink, String)) -> Trouble {
    let name = &device.name;
    match why {
        NoLink::Strange => Trouble {
            what: format!("{name} is linked with another computer by now"),
            todo: "Link it with this one again".into(),
            mend: Some(Mend::Link),
            said,
        },
        NoLink::Refused => Trouble {
            what: format!("The game on {name} is not on its screen"),
            todo: "Its system lets a game answer only while it is in front. Open it on the device, or from here".into(),
            mend: Some(Mend::Open),
            said,
        },
        NoLink::Silent => Trouble {
            what: format!("The app on {name} doesn't answer"),
            todo: if device.kind.apple() {
                "Wake the device and open the app on its screen: one that sleeps pauses it. If it is awake, see that both are on one network and that ick may find devices there: System Settings, Privacy & Security, Local Network".into()
            } else {
                "Put the headset on, so that the app is open in it, then try again".into()
            },
            mend: Some(Mend::Again),
            said,
        },
    }
}
