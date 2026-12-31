//! One game on its way to a device: each stage does what is stale and no
//! more, says how far it is, and leaves what it did for the next time. It is
//! stopped at any point and goes on from there when it is asked again.

use std::fmt::Display;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use device_link::client::{Client, Full, Lost, NoLink, Stopped};
use device_link::pairing::{HOLD, PAIR, STATE, Where};
pub use device_link::wire::Bots;
use device_link::wire::{Level, Queue, Set, Start, State, Status};
use serde_json::json;

use crate::board::{Device, Joins, Kind, Mend, Need, Reach, Run, Sends, Stage, Stands, Step, Trouble};
use crate::build::{App, Job, Places};
use crate::content::{Hashes, Listed, Much, Parcel, has, listed, send_told, size_words, way_words};
use crate::driver::Driver;
use crate::kept::{Memory, Put, now};
use crate::order::{self, Turn};
use crate::remedy::{self, trouble};
use crate::route::{self, Pace, Route, Routes};
use crate::talk::Way;
use crate::tools::{Fail, Stop, Tools};
use crate::watch::Watch;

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
/// How long the other addresses of a device may take to answer.
const OTHERS: Duration = Duration::from_secs(3);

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
    /// The game from its own start. The rest of the disc follows while it
    /// runs.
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

/// How long the device may take none of what is sent to it before the
/// connection counts as lost.
const STUCK: Duration = Duration::from_secs(30);
/// A lost connection is made again this often without a byte more getting
/// there, each time a little later. The app is opened again from the third.
const TRIES: u32 = 7;
/// What follows while the game plays has longer: the person may have left the
/// game for a while.
const TRIES_AFTER: u32 = 40;
/// How often it may be lost in one copy at all.
const LOSSES: u32 = 60;
/// What a system's own tool does there is done again this often when the
/// device went away under it.
const TOOL_TRIES: u32 = 5;

/// A game that answers.
#[derive(Clone, Debug)]
pub struct Reached {
    pub way: Way,
    pub app: App,
    pub status: Status,
    /// What is still to be sent while it plays, by name ([`after`]).
    pub after: Vec<String>,
}

struct Shown {
    run: Run,
    /// When the stage that is under way began.
    since: Instant,
    /// It said what it does, so there was something to do.
    said: bool,
    route: Option<String>,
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
                route: None,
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

    /// How the files go, once that was found out: a line for the log of the
    /// game as well.
    pub fn route(&self) -> Option<String> {
        self.shown().route.clone()
    }

    fn goes_by(&self, words: String) {
        self.log(&words);
        self.shown().route = Some(words);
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

/// Which levels of `queue` are there, in a sentence: `It has Lockout, Burial
/// Mounds and 2 levels of the campaign. `.
fn has_words(queue: &Queue) -> String {
    let ready = queue.levels.iter().filter(|l| !queue.lacks(&l.name));
    let (campaign, maps): (Vec<_>, Vec<_>) =
        ready.partition(|l| matches!(order::turn(&order::path(&l.name)), Turn::Campaign(_)));
    let mut names: Vec<String> = maps.iter().map(|l| order::title(&l.name)).collect();
    match campaign.len() {
        0 => {}
        1 => names.push("1 level of the campaign".into()),
        n => names.push(format!("{n} levels of the campaign")),
    }
    let Some(last) = names.pop() else {
        return "No map got there. ".into();
    };
    if names.is_empty() {
        return format!("It has {last}. ");
    }
    format!("It has {} and {last}. ", names.join(", "))
}

/// How much of `parcels` is not there. One that does not answer is found out
/// by what is sent to it next.
fn lacks(client: &mut Client, parcels: &[Parcel]) -> u64 {
    let of = |client: &mut Client, parcel: &Parcel| -> anyhow::Result<u64> {
        let (paths, _) = client.plan(parcel.set, &parcel.wants())?;
        let pieces = parcel.pieces.iter();
        let going = pieces.filter(|p| paths.contains(&p.want.path));
        Ok(going.map(|p| p.want.size).sum())
    };
    let each = parcels.iter().map(|parcel| of(client, parcel));
    each.sum::<anyhow::Result<u64>>().unwrap_or(0)
}

/// Those of `routes` that answer soon, each with a connection. One that
/// nothing answers on takes longer than the copy would gain by it.
fn answering(way: &Way, routes: Vec<Route>) -> Vec<(Route, Client)> {
    let (to, opened) = mpsc::channel();
    for route in routes {
        let (to, pairing) = (to.clone(), way.pairing.clone());
        let asks = move || {
            let client = Way::connect_by(&[route], &pairing).and_then(Does::timed);
            if let Ok(client) = client {
                let _ = to.send((route, client));
            }
        };
        let asks = thread::Builder::new()
            .name("device-route".to_owned())
            .spawn(asks);
        if let Err(e) = asks {
            eprintln!("devices: {e}");
        }
    }
    drop(to);
    let until = Instant::now() + OTHERS;
    let mut out = Vec::new();
    while let Ok(found) = opened.recv_timeout(until.saturating_duration_since(Instant::now())) {
        out.push(found);
    }
    out
}

/// Whether a tool says that the device went away while it was at work.
fn dropped(said: &str) -> bool {
    let said = said.to_lowercase();
    [
        "broken pipe",
        "connection reset",
        "connection was",
        "connection interrupted",
        "remote side was unexpectedly closed",
        "socket is not connected",
        "timed out",
    ]
    .iter()
    .any(|n| said.contains(n))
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
        routes: Routes::default(),
    };
    let memory = with.memory;
    progress.stage(order, memory, Stage::Check, || does.check())?;
    let app = progress.stage(order, memory, Stage::Build, || {
        Ok(with.driver.build(&job)?)
    })?;
    let new = progress.stage(order, memory, Stage::Install, || does.keeps_at(|| does.install(&app)))?;
    let Sent { way, runs, after } = progress.stage(order, memory, Stage::Content, || {
        does.keeps_at(|| does.content(&app, new))
    })?;
    let status = progress.stage(order, memory, Stage::Start, || does.start(&way, runs))?;
    progress.stage(order, memory, Stage::Connect, || does.connect(&way))?;
    Ok(Reached { way, app, status, after })
}

/// Sends the rest of Halo 2 while the game there runs, which has each map as
/// soon as it is there, and makes and sends what goes beside it, whose levels
/// are in the game from its next start on. Nothing is opened or ended
/// there, and what was sent when it ends counts the next time.
pub fn after(progress: &Progress, order: &Order, with: &With, app: &App) -> Result<(), Option<Trouble>> {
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
        routes: Routes::default(),
    };
    progress.stands(
        Stage::Content,
        Stands::Now {
            since_s: 0.0,
            share: None,
        },
    );
    does.follows(app).map_err(|wrong| match wrong {
        _ if progress.stop.stopped() => None,
        Wrong::Fail(Fail::Stopped) => None,
        Wrong::Trouble(trouble) => Some(trouble),
        Wrong::Fail(fail) => Some(trouble(
            order.device.kind,
            &order.device.name,
            Stage::Content,
            &fail,
        )),
    })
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
        routes: Routes::default(),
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
        routes: Routes::default(),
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

/// What follows of the disc itself, by name.
pub const REST: &str = "the rest of Halo 2";

/// How far a copy came.
enum Carried {
    All(Way, Client),
    /// The game is played, or wants another file first. What went is kept.
    Held(Way),
}

/// How one copy goes.
struct How<'a> {
    /// The app may be opened again: a game that plays is left alone.
    opens: bool,
    goes_on: &'a dyn Fn() -> bool,
    /// The copy is a part of a longer one: the bytes before it, and all.
    of: Option<(u64, u64)>,
}

impl How<'_> {
    /// All of it at once, to an app that waits for it.
    const HELD: How<'static> = How {
        opens: true,
        goes_on: &|| true,
        of: None,
    };
}

/// Everything the game needs is there.
struct Sent {
    way: Way,
    runs: Runs,
    /// What is not, by name.
    after: Vec<String>,
}

struct Does<'a> {
    progress: &'a Progress,
    order: &'a Order,
    with: &'a With<'a>,
    job: &'a Job<'a>,
    routes: Routes,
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

    /// Does `what` again when the device went away under it. What was built
    /// and what is there already count, so it goes on more than it repeats.
    fn keeps_at<T>(&self, what: impl Fn() -> Result<T, Wrong>) -> Result<T, Wrong> {
        let name = self.name();
        for tries in 1..TOOL_TRIES {
            let why = match what() {
                Err(Wrong::Fail(Fail::Said(why))) if dropped(&why) && !self.stopped() => why,
                done => return done,
            };
            eprintln!("devices: {name}: {why}. Try {tries} of {TOOL_TRIES}");
            self.progress
                .tell(&format!("Lost the connection to {name}. Trying again"), None);
            self.rests(Duration::from_secs(1 << tries))?;
        }
        what()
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
        let mut at = self.with.driver.reach(self.job, at)?;
        self.routes.arrange(&mut at);
        Ok(Way { at, pairing })
    }

    fn client(&self, way: &Way) -> Result<Client, (NoLink, String)> {
        Self::timed(way.connect()?)
    }

    fn timed(client: Client) -> Result<Client, (NoLink, String)> {
        client
            .set_timeout(Some(ANSWERS))
            .and_then(|()| client.set_send_timeout(Some(STUCK)))
            .map_err(|e| (NoLink::Silent, e.to_string()))?;
        Ok(client)
    }

    /// Waits `long`, unless it is stopped.
    fn rests(&self, long: Duration) -> Result<(), Fail> {
        let began = Instant::now();
        while began.elapsed() < long {
            moment(self.job.stop)?;
        }
        Ok(())
    }

    /// The app after the connection to it was lost, and `why`. `opens` lets
    /// it be opened again: a game that plays is left alone.
    fn again(
        &self,
        app: &App,
        tries: &mut u32,
        opens: bool,
        mut why: String,
    ) -> Result<(Way, Client), Wrong> {
        let name = self.name();
        let most = if opens { TRIES } else { TRIES_AFTER };
        loop {
            *tries += 1;
            if *tries > most {
                return Err(Wrong::Trouble(Trouble {
                    what: format!("The connection to {name} was lost, and didn't come back"),
                    todo: format!(
                        "Wake {name} and see that it is on this computer's network, then try again. It goes on where it was"
                    ),
                    mend: Some(Mend::Again),
                    said: why,
                }));
            }
            eprintln!("devices: {name}: {why}. Try {tries} of {most}");
            self.progress
                .tell(&format!("Lost the connection to {name}. Trying again"), None);
            self.rests(Duration::from_secs(1 << (*tries - 1).min(4)))?;
            let found = match self.there(app) {
                Ok(Some((way, client, status))) => match status.state {
                    State::Held { .. } => return Ok((way, client)),
                    // The seed can't change while the game reads it.
                    State::Starting if !opens => Err(Fail::Said("the game starts".into()).into()),
                    _ if !opens => return Ok((way, client)),
                    _ => self.open(app),
                },
                Ok(None) if opens && *tries >= 3 => self.open(app),
                Ok(None) => continue,
                Err(e) => Err(e),
            };
            why = match found {
                Ok(found) => return Ok(found),
                Err(Wrong::Fail(Fail::Stopped)) => return Err(Fail::Stopped.into()),
                Err(Wrong::Trouble(t)) if t.mend == Some(Mend::Link) => return Err(t.into()),
                Err(Wrong::Trouble(t)) => format!("{}: {}", t.what, t.said),
                Err(Wrong::Fail(fail)) => fail.said(),
            };
        }
    }

    /// The connection to send `parcels` by. Where the device has more than one
    /// address and much is to go, some of it goes by each, and the one that
    /// took the most is used from then on.
    fn quickest(
        &self,
        (mut way, mut client): (Way, Client),
        parcels: &[Parcel],
        how: &How,
    ) -> Result<(Way, Client), (NoLink, String)> {
        let used = client.at();
        let others = self.routes.to_try(used);
        let Some(by) = self.routes.by(used).filter(|_| self.routes.untried()) else {
            return Ok((way, client));
        };
        if others.is_empty() || lacks(&mut client, parcels) < route::WORTH {
            return Ok((way, client));
        }
        self.progress.tell(
            &format!("Finding the quickest way to {}", self.name()),
            None,
        );
        let mut open = vec![(Route { at: used, by }, client)];
        open.extend(answering(&way, others));
        let mut rates = Vec::with_capacity(open.len());
        if open.len() == 1 {
            self.routes.found(&rates);
            return Ok((way, open.remove(0).1));
        }
        for (route, mut client) in open {
            rates.push((route, self.tries(&mut client, parcels, how)));
            if self.stopped() || !(how.goes_on)() {
                return Ok((way.clone(), self.client(&way)?));
            }
        }
        self.routes.found(&rates);
        self.routes.arrange(&mut way.at);
        let client = self.client(&way)?;
        if let Some(by) = self.routes.by(client.at()) {
            self.progress.goes_by(route::found_words(&rates, by));
        }
        Ok((way, client))
    }

    /// Sends some of `parcels` by one address: how many bytes a second it
    /// took, and none when it broke. The connection is over after it.
    fn tries(&self, client: &mut Client, parcels: &[Parcel], how: &How) -> f64 {
        let mut began = None;
        let sent = send_told(client, parcels, &mut |at| {
            let began: &mut Instant = began.get_or_insert_with(Instant::now);
            at.went < route::TRIED
                && began.elapsed() < route::TRIED_FOR
                && !self.stopped()
                && (how.goes_on)()
        });
        let broke = sent.is_err_and(|e| !e.is::<Stopped>());
        let took = began.map_or(0.0, |b| b.elapsed().as_secs_f64());
        if broke || took <= 0.0 {
            return 0.0;
        }
        client.sent() as f64 / took
    }

    /// Sends `parcels`. Where the connection is lost another is made, and goes
    /// on with what is missing.
    fn carry(
        &self,
        app: &App,
        (mut way, mut client): (Way, Client),
        parcels: &[Parcel],
        how: &How,
    ) -> Result<Carried, Wrong> {
        let mut tries = 0;
        for _ in 0..LOSSES {
            (way, client) = match self.quickest((way, client), parcels, how) {
                Ok(there) => there,
                Err((_, why)) => self.again(app, &mut tries, how.opens, why)?,
            };
            let at = client.at();
            let mut first = None;
            let mut went = 0;
            let sent = self.send(&mut client, parcels, how, &mut |n| {
                went = n - *first.get_or_insert(n);
            });
            let e = match sent {
                Ok(()) => return Ok(Carried::All(way, client)),
                Err(e) if self.stopped() => return Err(e.into()),
                Err(e) if e.is::<Stopped>() => return Ok(Carried::Held(way)),
                Err(e) if e.is::<Lost>() => e,
                Err(e) => {
                    let full = e.downcast_ref::<Full>().copied();
                    let full = full.map(|full| self.full(app, full.held, format!("{e:#}")));
                    return Err(full.map_or_else(|| e.into(), Wrong::Trouble));
                }
            };
            drop(client);
            self.routes.broke(at);
            if went > 0 {
                tries = 0;
            }
            (way, client) = self.again(app, &mut tries, how.opens, format!("{e:#}"))?;
        }
        Err(Fail::Said("it went away again and again".into()).into())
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
        let first = way
            .at
            .first()
            .filter(|r| Some(r.at.ip()) == tunnel)
            .copied();
        let connect = |at: &[Route]| Way::connect_by(at, &way.pairing);
        let client = match first {
            // It is this device for certain, so what it refuses there it
            // refuses at every address, and each may take seconds.
            Some(first) => connect(&[first]).or_else(|e| match e.0 {
                NoLink::Refused | NoLink::Version => Err(e),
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
                after: Vec::new(),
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
                    Err(e) if e.0 == NoLink::Version => return Err(no_link(device, e).into()),
                    Err(e) => why = e,
                }
            }
            moment(self.job.stop)?;
        }
        Err(no_link(device, why).into())
    }

    /// Tells how much of a long read is done.
    fn reads(&self, doing: &'static str) -> impl FnMut(u64, u64, &str) -> bool {
        move |n, all, _| {
            self.progress.tell(&way_words(doing, n, all), None);
            !self.stopped()
        }
    }

    /// All that is put in the game's folders at its next start: the first
    /// analysis, and what is made of the other discs.
    fn seed(&self, app: &App) -> Result<Parcel, Wrong> {
        let hashes = self.with.hashes;
        let mut seed = hashes.folder(&app.cache, &mut self.reads("Reading the first analysis"))?;
        for part in crate::seed::make(self.job)? {
            let mut told = self.reads("Reading the maps");
            seed.extend(hashes.some_in(&part.dir, &part.names, "h2data", &mut told)?);
        }
        Ok(Parcel::new(Set::Seed, seed, true))
    }

    /// The files of the disc that are not there and that the game starts
    /// without, in the order they go.
    fn left(&self, client: &mut Client) -> Result<Vec<Listed>, Wrong> {
        let there = client.files(Set::Disc)?;
        let is_there = |file: &Listed| {
            let mut same = there
                .iter()
                .filter(|h| h.path.eq_ignore_ascii_case(&file.path));
            same.any(|h| h.size == file.size)
        };
        let mut left = listed(&self.job.iso())?;
        left.retain(|f| order::turn(&f.path) != Turn::Start && !is_there(f));
        left.sort_by_cached_key(|f| (order::turn(&f.path), f.path.to_ascii_lowercase()));
        Ok(left)
    }

    /// Tells the game which maps are not there.
    fn queue(&self, client: &mut Client, left: &[Listed]) -> Result<(), Wrong> {
        client.queue(self.queue_of(left)?)?;
        Ok(())
    }

    /// There is no room on the device for more than the `held` bytes that are
    /// there: which maps those are. The game says it too.
    fn full(&self, app: &App, held: u64, said: String) -> Trouble {
        let name = self.name();
        let has = || -> Result<String, Wrong> {
            let Some((_, mut client, _)) = self.there(app)? else {
                return Ok(String::new());
            };
            let left = self.left(&mut client)?;
            let mut queue = self.queue_of(&left)?;
            queue.full = Some(held);
            let words = has_words(&queue);
            client.queue(queue)?;
            Ok(words)
        };
        let has = has().unwrap_or_default();
        Trouble {
            what: format!("{name} is full. It stopped at {}", size_words(held)),
            todo: format!("{has}Take something off it, then Play again. It goes on where it was"),
            mend: Some(Mend::MakeRoom),
            said,
        }
    }

    fn queue_of(&self, left: &[Listed]) -> Result<Queue, Wrong> {
        let all = listed(&self.job.iso())?;
        let maps = all.iter().filter_map(|f| order::map(&f.path));
        let levels = maps.filter(|m| order::is_level(m)).map(|name| Level {
            needs: order::needs(&name)
                .iter()
                .filter_map(|p| order::map(p))
                .collect(),
            name,
        });
        Ok(Queue {
            left: left.iter().filter_map(|f| order::map(&f.path)).collect(),
            levels: levels.collect(),
            full: None,
        })
    }

    /// Takes away what is there of another disc: a game that runs takes what
    /// is new, and nothing in place of what it has.
    fn drops_old(&self, client: &mut Client) -> Result<(), Wrong> {
        let there = client.files(Set::Disc)?;
        let follows = there.iter().filter(|f| order::turn(&f.path) != Turn::Start);
        let mut gone: Vec<String> = follows.map(|f| f.path.clone()).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let much = Much::These(gone.clone());
        let told = &mut self.reads("Reading the disc");
        let same = Parcel::new(
            Set::Disc,
            self.with.hashes.disc(&self.job.iso(), &much, told)?,
            false,
        );
        let wants = same.wants();
        let (lacks, _) = client.plan(Set::Disc, &wants)?;
        gone.retain(|path| lacks.contains(path) || !wants.iter().any(|w| w.path == *path));
        if !gone.is_empty() {
            client.remove(Set::Disc, gone)?;
        }
        Ok(())
    }

    /// Sends the rest of the disc and then what [`Self::seed`] has, to a game
    /// that runs. It waits while the game is played.
    fn follows(&self, app: &App) -> Result<(), Wrong> {
        let mut there = match self.there(app)? {
            Some((way, client, status)) if status.state != State::Starting => (way, client),
            _ => self.again(app, &mut 0, false, "it does not answer".into())?,
        };
        let watch = Watch::new(there.0.clone(), there.1.watch()?);
        thread::scope(|scope| {
            let _ends = watch.ends();
            scope.spawn(|| watch.looks());
            let way = self.rest(app, there, &watch)?;
            let seed = self.seed(app)?;
            let how = How {
                opens: false,
                goes_on: &|| !watch.seen().plays,
                of: None,
            };
            self.carries(app, way, &seed, &how, &watch)
        })
    }

    /// Waits while the game is played.
    fn waits(&self, watch: &Watch) -> Result<(), Fail> {
        while watch.seen().plays {
            self.progress.tell(
                &format!("Goes on once nobody plays on {}", self.name()),
                None,
            );
            moment(self.job.stop)?;
        }
        Ok(())
    }

    fn anew(&self, app: &App, way: Way) -> Result<(Way, Client), Wrong> {
        match self.client(&way) {
            Ok(client) => Ok((way, client)),
            Err((_, why)) => self.again(app, &mut 0, false, why),
        }
    }

    /// Sends all of `parcel`, however often it is held.
    fn carries(
        &self,
        app: &App,
        mut way: Way,
        parcel: &Parcel,
        how: &How,
        watch: &Watch,
    ) -> Result<(), Wrong> {
        loop {
            self.waits(watch)?;
            let there = self.anew(app, way)?;
            watch.by(&there.0);
            match self.carry(app, there, std::slice::from_ref(parcel), how)? {
                Carried::All(..) => return Ok(()),
                Carried::Held(at) => way = at,
            }
        }
    }

    /// Sends the rest of the disc, a file at a time. A map that the person
    /// picks in the game goes before the others.
    fn rest(
        &self,
        app: &App,
        (mut way, mut client): (Way, Client),
        watch: &Watch,
    ) -> Result<Way, Wrong> {
        let mut left = self.left(&mut client)?;
        self.queue(&mut client, &left)?;
        let mut there = Some(client);
        let all: u64 = left.iter().map(|f| f.size).sum();
        let mut before = 0;
        loop {
            self.waits(watch)?;
            let paths: Vec<String> = left.iter().map(|f| f.path.clone()).collect();
            let next = || order::next(&paths, &watch.seen().picked).cloned();
            let Some(path) = next() else {
                return Ok(way);
            };
            let much = Much::These(vec![path.clone()]);
            let told = &mut self.reads("Reading the disc");
            let pieces = self.with.hashes.disc(&self.job.iso(), &much, told)?;
            let parcel = Parcel::new(Set::Disc, pieces, false);
            let how = How {
                opens: false,
                goes_on: &|| !watch.seen().plays && next().as_deref() == Some(path.as_str()),
                of: Some((before, all)),
            };
            let link = match there.take() {
                Some(client) => (way, client),
                None => self.anew(app, way)?,
            };
            watch.by(&link.0);
            match self.carry(app, link, &[parcel], &how)? {
                Carried::All(at, client) => {
                    (way, there) = (at, Some(client));
                    left.retain(|f| {
                        f.path != path || {
                            before += f.size;
                            false
                        }
                    });
                }
                Carried::Held(at) => way = at,
            }
        }
    }

    /// The files to send, read here. The level itself is apart: it goes to a
    /// game that runs too.
    fn parcels(&self, app: &App) -> Result<(Vec<Parcel>, Option<Parcel>), Wrong> {
        let hashes = self.with.hashes;
        let told = |doing: &'static str| self.reads(doing);
        let mut out = Vec::new();
        if let Some((module, stamp)) = &app.module {
            let mut pieces = Vec::new();
            for path in [module, stamp] {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                pieces.push(hashes.file(path, &name, &mut told("Reading the game's program"))?);
            }
            out.push(Parcel::new(Set::Module, pieces, true));
        }
        let seed = hashes.folder(&app.cache, &mut told("Reading the first analysis"))?;
        out.push(Parcel::new(Set::Seed, seed, false));
        let (much, copy) = match &self.order.what {
            What::Game => (Much::Start, None),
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
        out.push(Parcel::new(Set::Disc, disc, false));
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

    /// Opens the app, once more when its system's tool lost it on the way.
    fn opened(&self, app: &App) -> Result<(Way, Client), Wrong> {
        match self.open(app) {
            Err(Wrong::Fail(Fail::Said(why))) if dropped(&why) => self.again(app, &mut 0, true, why),
            opened => opened,
        }
    }

    /// Whether what goes beside Halo 2 is there.
    fn seeded(&self, client: &mut Client, app: &App) -> Result<bool, Wrong> {
        if !crate::seed::made(self.job)? {
            return Ok(false);
        }
        // Reading all of it here takes long the first time.
        if !client
            .files(Set::Seed)?
            .iter()
            .any(|f| f.path.starts_with("h2data/"))
        {
            return Ok(false);
        }
        Ok(has(client, &[self.seed(app)?])?)
    }

    /// What waits until the game plays, by name: only what it needs to start
    /// keeps a person waiting.
    fn later(&self, client: &mut Client, app: &App) -> Result<Vec<String>, Wrong> {
        let mut names = Vec::new();
        if self.order.what != What::Game {
            return Ok(names);
        }
        if !self.left(client)?.is_empty() {
            names.push(REST.to_owned());
        }
        let beside = crate::seed::names(self.job)?;
        if !beside.is_empty() && !self.seeded(client, app)? {
            names.extend(beside);
        }
        client.after(names.clone())?;
        Ok(names)
    }

    fn content(&self, app: &App, new: bool) -> Result<Sent, Wrong> {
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
                        self.send(&mut client, &[play], &How::HELD, &mut |_| ())?;
                        return Ok(Sent { way, runs: Runs::Opens(opens), after: Vec::new() });
                    }
                    self.opened(app)?
                }
                _ => self.opened(app)?,
            },
            None => self.opened(app)?,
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
        if self.order.what == What::Game {
            self.drops_old(&mut client)?;
        }
        let after = self.later(&mut client, app)?;
        parcels.extend(play);
        let (way, mut client) = match self.carry(app, (way, client), &parcels, &How::HELD)? {
            Carried::All(way, client) => (way, client),
            Carried::Held(way) => self.anew(app, way)?,
        };
        let left = self.left(&mut client)?;
        self.queue(&mut client, &left)?;
        Ok(Sent { way, runs: Runs::Held, after })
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

    /// `counts` hears how many bytes are there.
    fn send(
        &self,
        client: &mut Client,
        parcels: &[Parcel],
        how: &How,
        counts: &mut dyn FnMut(u64),
    ) -> anyhow::Result<()> {
        let by = self.routes.by(client.at());
        let goes = |per_s: f64| {
            let by = by.map_or("the network", route::By::words);
            format!("{} over {by}", route::speed_words(per_s))
        };
        let began = Instant::now();
        let mut pace = Pace::default();
        let went = send_told(client, parcels, &mut |at| {
            counts(at.done);
            let (before, of) = how.of.unwrap_or((0, at.all));
            let share = if of == 0 {
                1.0
            } else {
                (before + at.done) as f32 / of as f32
            };
            pace.add(Instant::now(), at.went);
            let mut words = way_words(at.name, at.done, at.all);
            if let Some(per_s) = pace.per_s() {
                words = format!("{words}, {}", goes(per_s));
            }
            self.progress.tell(&words, Some(share));
            !self.stopped() && (how.goes_on)()
        })?;
        if went.files == 0 {
            return Ok(());
        }
        let per_s = went.bytes as f64 / began.elapsed().as_secs_f64().max(0.001);
        let words = format!(
            "{} files, {}, to {}, {}",
            went.files,
            size_words(went.bytes),
            self.name(),
            goes(per_s)
        );
        eprintln!("devices: {words}");
        self.progress.log(&words);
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
        let begins = || -> Result<(), Wrong> {
            match self.client(way).map_err(link)?.start(self.how()) {
                // Whether it was heard shows below.
                Err(e) if e.is::<Lost>() => Ok(()),
                done => Ok(done?),
            }
        };
        begins()?;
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
                        State::Starting => {}
                        State::Held { .. } => begins()?,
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
        (Fail::Said(said), _) if said.to_lowercase().contains(remedy::ASLEEP) => (
            format!("{name} is asleep"),
            "Wake it with its remote or its button. ick tries again by itself, and at once on Look again".into(),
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
        NoLink::Version => Trouble {
            what: format!("The app on {name} is from another version of ick"),
            todo: "Play on it, which puts the app of this one there".into(),
            mend: Some(Mend::Again),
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
