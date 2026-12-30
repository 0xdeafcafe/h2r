//! Everything together, for a window, a server without one and a command:
//! what is asked goes to a thread of its own, and [`Machine::poll`] puts
//! what came of it in the [`Board`]. Neither waits for a device.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::board::{
    Ask, Board, Code, Crash, Device, Follows, Joins, Kind, Level, Line, Live, Mend, Met, Need, Reach, Run, Sends, SetUp, Stage,
    Stands, Store, Trouble,
};
use crate::apple::Listed;
use crate::build::{App, Places};
use crate::content::Hashes;
use crate::driver::{self, Driver};
use crate::find::{self, Found};
use crate::joining::{After, Due, Joining};
use crate::kept::Memory;
use crate::live::Following;
use crate::remedy;
use crate::run::{self, Came, Order, Progress, Reached, There, What, With};
use crate::talk::Way;
use crate::tools::{Fail, Real, Stop, Tools};
use crate::{apple_pair, crashes, debugger, items, relay, setup, xbox};

/// While a set-up is open, what it needs is looked at this often.
const SET_UP: Duration = Duration::from_secs(3);

/// Which driver a kind of device has.
pub type Drivers = fn(Kind) -> Option<Box<dyn Driver>>;

pub struct Config {
    pub places: Places,
    /// Where the pairings and what is remembered of each device are.
    pub home: PathBuf,
    /// Where the sockets of the games there are here.
    pub agents: PathBuf,
    pub tools: Arc<dyn Tools>,
    pub drivers: Drivers,
    /// Called from any thread when there is something new.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Config {
    /// This computer's own, for the checkout `root` and the person's `data`.
    pub fn here(root: PathBuf, data: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let work = host_dirs::cache().unwrap_or_else(|| root.join("target"));
        Self {
            home: host_dirs::config().unwrap_or_else(|| data.clone()),
            places: Places {
                root,
                work: work.join("devices"),
                data,
            },
            agents: agent_proto::discover::dir(),
            tools: Arc::new(Real::default()),
            drivers: driver::of,
            wake,
        }
    }
}

struct Inner {
    config: Config,
    memory: Memory,
    hashes: Hashes,
}

impl Inner {
    /// What a step for the picked device is done with.
    fn with<'a>(&'a self, sends: &'a Sends, found: &'a Found, picked: &'a str, stop: &'a Stop) -> setup::With<'a> {
        setup::With {
            tools: &*self.config.tools,
            stop,
            places: &self.config.places,
            memory: &self.memory,
            sends,
            found,
            picked: Some(picked),
        }
    }
}

enum News {
    Found(Found),
    /// What a look for a game that runs already found.
    Came(Device, Came),
    Forgotten(String),
    Crashes(String, Vec<Crash>),
    Store(String, Store),
    /// A copy of these ended.
    Moved(String, Option<Trouble>),
    /// By the step that does it, or by nothing but a look.
    SetUp(Option<u64>, SetUp),
    /// What Apple's tool calls the device that was paired from now on.
    Paired(u64, String),
    /// Words for the log of the game there.
    Said(String, String),
}

enum Outcome {
    Runs(Box<Reached>),
    /// It is there, and nothing follows it.
    Sent,
    Stopped,
    Failed,
}

struct Going {
    order: Order,
    progress: Arc<Progress>,
    does: JoinHandle<Outcome>,
}

/// What is sent to a game that plays already ([`run::after`]).
struct Later {
    device: String,
    names: String,
    /// Nothing beside Halo 2 itself is among them.
    only_disc: bool,
    /// What the game's log has of how it goes.
    said: Option<String>,
    progress: Arc<Progress>,
    does: JoinHandle<Result<(), Option<Trouble>>>,
}

impl Later {
    /// As the board has it.
    fn stands(&self) -> Follows {
        let run = self.progress.run();
        let at = run.at();
        let share = match at.map(|s| &s.stands) {
            Some(Stands::Now { share, .. }) => *share,
            _ => None,
        };
        Follows {
            names: self.names.clone(),
            now: at.map(|s| s.now.clone()).unwrap_or_default(),
            share,
        }
    }
}

/// `The Map Pack`, `Halo 1 and Halo 3`, `Halo 1, Halo 3 and the Map Pack`.
fn listed(names: &[String]) -> String {
    let all = match names {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    };
    let mut letters = all.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// A step of a set-up that is under way.
struct Doing {
    serial: u64,
    stop: Stop,
    pairs: Option<Pairs>,
}

/// An Apple TV that is being paired.
struct Pairs {
    codes: Sender<Code>,
    /// It shows its code, and none was typed since.
    asks: bool,
    /// Has an end once the tool that waits for the code has.
    ended: Receiver<()>,
}

pub struct Machine {
    inner: Arc<Inner>,
    to: Sender<News>,
    from: Receiver<News>,
    runs: Vec<Going>,
    live: Vec<(Following, u32)>,
    found: Arc<Found>,
    looks: bool,
    /// The devices whose next run is from nothing.
    clean: BTreeSet<String>,
    set_up: Option<Kind>,
    /// What a set-up does now, and how to stop it.
    doing: Option<Doing>,
    /// How many steps were begun.
    serial: u64,
    /// The device that was picked to be set up, as Apple's tool calls it.
    picked: Option<String>,
    set_up_at: Instant,
    /// What is sent to the games that play.
    follows: Vec<Later>,
    /// Failed runs, until they are tried again or left.
    failed: Vec<Run>,
    /// Devices whose content is being read.
    reads: BTreeSet<String>,
    /// What is on its way, by the device.
    moving: Vec<(String, Vec<String>)>,
    joining: Joining,
}

type AllSends = BTreeMap<&'static str, Sends>;

impl Machine {
    pub fn new(config: Config) -> Self {
        let (to, from) = channel();
        Self {
            inner: Arc::new(Inner {
                memory: Memory::open(&config.home),
                hashes: Hashes::open(&config.places.work),
                config,
            }),
            to,
            from,
            runs: Vec::new(),
            live: Vec::new(),
            found: Arc::default(),
            looks: false,
            clean: BTreeSet::new(),
            set_up: None,
            doing: None,
            serial: 0,
            picked: None,
            set_up_at: Instant::now(),
            follows: Vec::new(),
            failed: Vec::new(),
            reads: BTreeSet::new(),
            moving: Vec::new(),
            joining: Joining::default(),
        }
    }

    /// From here on it connects by itself to a game that runs on a device
    /// that is linked with this computer, whoever started it: now, and every
    /// few minutes for as long as this is polled.
    pub fn joins(&mut self) {
        self.joining.on = true;
        self.joining.known = self.inner.memory.with_away(Vec::new());
        self.list(Instant::now());
    }

    /// Has the devices that can have a game looked at. One that was away and
    /// is here now is looked at at once.
    fn list(&mut self, now: Instant) {
        let can = |d: &&Device| d.never.is_none() && d.reach != Reach::Untrusted && (self.inner.config.drivers)(d.kind).is_some();
        for device in self.found.devices.iter().chain(&self.joining.known.clone()).filter(can) {
            self.joining.add(&device.id, now);
        }
    }

    /// Does `does` on a thread of its own; what it answers is new.
    fn later(
        &self,
        name: &str,
        does: impl FnOnce(&Inner, &Sender<News>) + Send + 'static,
    ) -> Result<(), String> {
        let (inner, to) = (Arc::clone(&self.inner), self.to.clone());
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                does(&inner, &to);
                (inner.config.wake)();
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn device(&self, id: &str) -> Result<Device, String> {
        let all = &self.found.devices;
        all.iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or_else(|| "That device is not listed any more".to_owned())
    }

    fn following(&self, id: &str) -> Result<&Following, String> {
        self.live
            .iter()
            .map(|(f, _)| f)
            .find(|f| f.device == id)
            .ok_or_else(|| "The game doesn't run there".to_owned())
    }

    /// The socket on this computer that is the agent API of the game there.
    pub fn socket(&self, device: &str) -> Option<PathBuf> {
        self.following(device).ok()?.socket()
    }

    /// Somebody looks at the game on `of`, and at no other: pictures come
    /// only then.
    pub fn pictures(&self, of: Option<&str>) {
        for (following, _) in &self.live {
            following.pictures(of == Some(following.device.as_str()));
        }
    }

    /// The checkout and the person's data, when they were chosen anew.
    pub fn places(&self) -> &Places {
        &self.inner.config.places
    }

    pub fn memory(&self) -> &Memory {
        &self.inner.memory
    }

    /// Begins what is asked, or says why it can't. `what` is what
    /// [`Ask::Play`] plays, which the caller has at hand.
    pub fn ask(
        &mut self,
        ask: &Ask,
        what: Option<What>,
        sends: &dyn Fn(Kind) -> Sends,
    ) -> Result<(), String> {
        match ask {
            Ask::Look => {
                self.joining.again(Instant::now());
                self.look(sends)
            }
            Ask::Open { device } => {
                let of = self.device(device)?;
                if (self.inner.config.drivers)(of.kind).is_none() {
                    return Err(format!("A game on {} can't be opened from here", of.name));
                }
                if self.runs.iter().any(|g| g.order.device.id == *device) {
                    return Err(format!("The game is on its way to {}", of.name));
                }
                if self.following(device).is_ok() {
                    return Err(format!("The game on {} is connected already", of.name));
                }
                self.joining.open(device, Instant::now());
                Ok(())
            }
            Ask::Play { device, .. } => {
                let device = self.device(device)?;
                let what = what.ok_or("There is nothing open to play")?;
                let clean = self.clean.contains(&device.id);
                self.play(Order {
                    sends: sends(device.kind),
                    device,
                    what,
                    clean,
                })
            }
            Ask::Stop { device } => {
                if let Some(going) = self.runs.iter().find(|g| g.order.device.id == *device) {
                    going.progress.end();
                    return Ok(());
                }
                let before = self.failed.len();
                self.failed.retain(|r| r.device != *device);
                for follows in self.follows.iter().filter(|f| f.device == *device) {
                    follows.progress.end();
                }
                match self.following(device) {
                    Ok(following) => following.quit(),
                    Err(why) if self.failed.len() == before => return Err(why),
                    Err(_) => {}
                }
                Ok(())
            }
            Ask::Pause { device } => self.following(device).map(Following::pause),
            Ask::Resume { device } => self.following(device).map(Following::resume),
            Ask::Step { device } => self.following(device).map(Following::step),
            Ask::Picture { device } => self.following(device).map(Following::still),
            Ask::Debugger { device } => {
                let of = self.device(device)?;
                if let Some(why) = debugger::off(of.kind) {
                    return Err(why);
                }
                let at = self.live.iter().find(|(f, _)| f.device == *device);
                let pid = at.ok_or("The game doesn't run there")?.1;
                self.later("device-debugger", move |inner, to| {
                    let config = &inner.config;
                    if let Err(e) = debugger::open(&*config.tools, &config.places, &of, pid) {
                        let _ = to.send(News::Said(of.id, format!("The debugger: {e}")));
                    }
                })
            }
            Ask::Read { device } => self.read(device, sends),
            Ask::Send { device, items } => self.moves(device, items, sends, Moves::Send),
            Ask::Remove { device, items } => self.moves(device, items, sends, Moves::Remove),
            Ask::Bring { device, items } => self.moves(device, items, sends, Moves::Bring),
            Ask::SetUp { kind } => {
                if self.set_up != Some(*kind) {
                    self.leave_step();
                }
                self.set_up = Some(*kind);
                self.look(sends)
            }
            Ask::Need { kind, need, typed } => {
                self.free_step()?;
                if (*kind, *need) == (Kind::AppleTv, Need::PairCode) {
                    let tv = self.unpaired(None, &sends(*kind))?;
                    return self.pair(tv, sends);
                }
                let (kind, need, typed) = (*kind, *need, typed.clone());
                self.set_up = Some(kind);
                let (serial, stop) = self.begin(None);
                let picked = self.picked.clone();
                let (sends, found) = (sends(kind), Arc::clone(&self.found));
                self.later("device-set-up", move |inner, to| {
                    let config = &inner.config;
                    let with = setup::With {
                        tools: &*config.tools,
                        stop: &stop,
                        places: &config.places,
                        memory: &inner.memory,
                        sends: &sends,
                        found: &found,
                        picked: picked.as_deref(),
                    };
                    let mut now = setup::look(&with, kind, None);
                    let doing = |words: &str| {
                        let mut now = now.clone();
                        for (of, met) in &mut now.needs {
                            if *of == need {
                                *met = Met::Doing(words.to_owned());
                            }
                        }
                        let _ = to.send(News::SetUp(Some(serial), now));
                        (config.wake)();
                    };
                    let done = setup::act(&with, kind, need, &typed, &doing);
                    now = setup::look(&with, kind, done.err());
                    let _ = to.send(News::SetUp(Some(serial), now));
                })
            }
            Ask::Pair { device } => {
                self.free_step()?;
                let tv = self.unpaired(Some(device), &sends(Kind::AppleTv))?;
                self.pair(tv, sends)
            }
            Ask::Code { code } => {
                let pairs = self.doing.as_mut().and_then(|d| d.pairs.as_mut());
                let pairs = pairs.ok_or("No Apple TV is being paired. Ask it to pair first")?;
                if !std::mem::take(&mut pairs.asks) {
                    return Err("The Apple TV has not asked for its code yet".to_owned());
                }
                pairs.codes.send(code.clone()).map_err(|_| "The Apple TV does not wait for a code any more".to_owned())
            }
            Ask::StopPair => {
                let doing = self.doing.as_ref().filter(|d| d.pairs.is_some());
                doing.ok_or("No Apple TV is being paired")?.stop.stop();
                Ok(())
            }
            Ask::PairInXcode => crate::apple_pair::in_xcode(&*self.inner.config.tools),
            Ask::Said { kind, need } => {
                let said = self.inner.memory.say(*kind, *need);
                said.map_err(|e| format!("It is not kept: {e}"))?;
                self.look(sends)
            }
            Ask::LeaveSetUp => {
                self.set_up = None;
                self.picked = None;
                self.leave_step();
                Ok(())
            }
            Ask::Link { device } => {
                let of = self.device(device)?;
                setup::link_to(&self.inner.memory, &of.id, of.kind)?;
                self.failed.retain(|r| r.device != *device);
                self.joining.soon(device, Instant::now());
                Ok(())
            }
            Ask::Mended { device } => {
                self.failed.retain(|r| r.device != *device);
                Ok(())
            }
            Ask::Forget { device } => self.forget(device),
            Ask::Clean { device } => {
                self.device(device)?;
                self.clean.insert(device.clone());
                Ok(())
            }
        }
    }

    fn free_step(&self) -> Result<(), String> {
        match &self.doing {
            Some(Doing { pairs: Some(_), .. }) => Err("An Apple TV is being paired already. Stop that first".to_owned()),
            Some(_) => Err("One step of the set-up is still under way".to_owned()),
            None => Ok(()),
        }
    }

    fn begin(&mut self, pairs: Option<Pairs>) -> (u64, Stop) {
        self.serial += 1;
        let stop = Stop::default();
        self.doing = Some(Doing { serial: self.serial, stop: stop.clone(), pairs });
        (self.serial, stop)
    }

    /// Ends the step that is under way. A tool that waits for a code is gone
    /// when this comes back, or a second later at the most.
    fn leave_step(&mut self) {
        let Some(doing) = self.doing.take() else { return };
        doing.stop.stop();
        if let Some(pairs) = doing.pairs {
            let _ = pairs.ended.recv_timeout(Duration::from_secs(1));
        }
    }

    /// The Apple TV that is asked to pair: `device`, or the only one there is.
    fn unpaired(&self, device: Option<&str>, sends: &Sends) -> Result<Listed, String> {
        if let Some(id) = device {
            let of = self.device(id)?;
            if of.kind != Kind::AppleTv {
                return Err(format!("{} shows no code. It asks whether it trusts this computer", of.name));
            }
            let listed = self.found.apple.iter().find(|l| l.device.id == id);
            return match listed {
                Some(l) if l.paired => Err(format!("{} is paired already", of.name)),
                Some(l) => Ok(l.clone()),
                None => Err(format!("{} is not here. Open {} on it, and leave that page open", of.name, apple_pair::PAGE)),
            };
        }
        let config = &self.inner.config;
        let with = setup::With {
            tools: &*config.tools,
            stop: &Stop::default(),
            places: &config.places,
            memory: &self.inner.memory,
            sends,
            found: &self.found,
            picked: self.picked.as_deref(),
        };
        setup::unpaired(&with).map_err(|t| format!("{}. {}", t.what, t.todo))
    }

    /// Asks `tv` to pair, and waits for the code it shows on a thread of its
    /// own. What comes of it is looked at at once, so the set-up goes on.
    fn pair(&mut self, tv: Listed, sends: &dyn Fn(Kind) -> Sends) -> Result<(), String> {
        let kind = Kind::AppleTv;
        let sends: AllSends = Kind::ALL.iter().map(|k| (k.key(), sends(*k))).collect();
        let (codes, typed) = channel();
        let (ends, ended) = channel::<()>();
        self.set_up = Some(kind);
        self.picked = Some(tv.own.clone());
        let (serial, stop) = self.begin(Some(Pairs { codes, asks: false, ended }));
        let found = Arc::clone(&self.found);
        let began = self.later("device-pair", move |inner, to| {
            let config = &inner.config;
            let of = |kind: Kind| sends.get(kind.key()).cloned().unwrap_or_default();
            // What was stopped still looks at how the rest stands.
            let (its, quiet) = (of(kind), Stop::default());
            let before = setup::look(&inner.with(&its, &found, &tv.own, &quiet), kind, None);
            let tells = |stands: Met| {
                let mut now = before.clone();
                for (_, met) in now.needs.iter_mut().filter(|(need, _)| *need == Need::PairCode) {
                    met.clone_from(&stands);
                }
                let _ = to.send(News::SetUp(Some(serial), now));
                (config.wake)();
            };
            let done = apple_pair::pair(&inner.with(&its, &found, &tv.own, &stop), &tv, &typed, &tells);
            drop(ends);
            if stop.stopped() {
                let now = setup::look(&inner.with(&its, &found, &tv.own, &quiet), kind, done.err());
                let _ = to.send(News::SetUp(Some(serial), now));
                return;
            }
            let (own, trouble) = match done {
                Ok(own) => (own, None),
                Err(trouble) => (tv.own.clone(), Some(trouble)),
            };
            let new = find::look(&*config.tools, &quiet, &config.places, &inner.hashes, &inner.memory, &of);
            let now = setup::look(&inner.with(&its, &new, &own, &quiet), kind, trouble);
            let _ = to.send(News::Paired(serial, own));
            let _ = to.send(News::SetUp(Some(serial), now));
            let _ = to.send(News::Found(new));
        });
        if began.is_err() {
            self.doing = None;
        }
        began
    }

    fn look(&mut self, sends: &dyn Fn(Kind) -> Sends) -> Result<(), String> {
        if self.looks {
            return Ok(());
        }
        let sends: AllSends = Kind::ALL.iter().map(|k| (k.key(), sends(*k))).collect();
        let (kind, picked) = (self.set_up, self.picked.clone());
        self.later("device-look", move |inner, to| {
            let config = &inner.config;
            let stop = Stop::default();
            let of = |kind: Kind| sends.get(kind.key()).cloned().unwrap_or_default();
            let found = find::look(
                &*config.tools,
                &stop,
                &config.places,
                &inner.hashes,
                &inner.memory,
                &of,
            );
            if let Some(kind) = kind {
                let with = setup::With {
                    tools: &*config.tools,
                    stop: &stop,
                    places: &config.places,
                    memory: &inner.memory,
                    sends: &of(kind),
                    found: &found,
                    picked: picked.as_deref(),
                };
                let _ = to.send(News::SetUp(None, setup::look(&with, kind, None)));
            }
            let _ = to.send(News::Found(found));
        })?;
        self.looks = true;
        Ok(())
    }

    fn play(&mut self, order: Order) -> Result<(), String> {
        let id = order.device.id.clone();
        if self.runs.iter().any(|g| g.order.device.id == id) {
            return Err(format!("The game is on its way to {}", order.device.name));
        }
        if let Ok(following) = self.following(&id) {
            // A game that is held from here opens no level.
            following.let_go();
        }
        self.failed.retain(|r| r.device != id);
        // It is stopped, and what it sent counts. Two would make the same
        // levels in one folder.
        let before: Vec<Later> = self.follows.extract_if(.., |f| f.device == id).collect();
        before.iter().for_each(|f| f.progress.end());
        let progress = Arc::new(Progress::new(&order, &self.inner.memory));
        let (inner, of, to) = (
            Arc::clone(&self.inner),
            Arc::clone(&progress),
            order.clone(),
        );
        let does = thread::Builder::new()
            .name("device-play".to_owned())
            .spawn(move || {
                for later in before {
                    let _ = later.does.join();
                }
                let outcome = goes(&inner, &of, &to);
                (inner.config.wake)();
                outcome
            })
            .map_err(|e| e.to_string())?;
        self.runs.push(Going {
            order,
            progress,
            does,
        });
        Ok(())
    }

    fn forget(&mut self, device: &str) -> Result<(), String> {
        let way = self
            .live
            .iter()
            .position(|(f, _)| f.device == device)
            .map(|at| self.live.remove(at).0.way());
        let forgot = self.inner.memory.forget(device);
        forgot.map_err(|e| format!("It is not kept: {e}"))?;
        self.joining.forget(device);
        let _ = self.to.send(News::Forgotten(device.to_owned()));
        let mut found = (*self.found).clone();
        found.devices.retain(|d| d.id != device);
        self.found = Arc::new(found);
        match way {
            // It stops listening too, while it can still be told.
            Some(way) => self.later("device-forget", move |_, _| {
                if let Ok(client) = way.connect().as_mut()
                    && let Err(e) = client.unpair()
                {
                    eprintln!("devices: taking the pairing back: {e:#}");
                }
            }),
            None => Ok(()),
        }
    }

    fn read(&mut self, id: &str, sends: &dyn Fn(Kind) -> Sends) -> Result<(), String> {
        let device = self.device(id)?;
        let way = self.following(id).ok().map(Following::way);
        let sends = sends(device.kind);
        self.later("device-read", move |inner, to| {
            let config = &inner.config;
            let store = match store(inner, &device, &sends, way) {
                Ok(store) => store,
                Err(trouble) => Store {
                    trouble: Some(trouble),
                    ..Store::default()
                },
            };
            let _ = to.send(News::Store(device.id.clone(), store));
            (config.wake)();
            tell_crashes(inner, to, &device);
        })?;
        self.reads.insert(id.to_owned());
        Ok(())
    }

    fn moves(
        &mut self,
        id: &str,
        picked: &[String],
        sends: &dyn Fn(Kind) -> Sends,
        moves: Moves,
    ) -> Result<(), String> {
        let device = self.device(id)?;
        if device.kind == Kind::Xbox {
            return Err("The Xbox lets no other computer near what the game keeps there".into());
        }
        if let Some(bad) = picked.iter().find(|i| items::of_id(i).is_none()) {
            return Err(format!("{bad} is not listed there"));
        }
        let way = self.following(id).ok().map(Following::way);
        let runs = way.is_some();
        if runs && picked.iter().any(|i| i.starts_with("save/")) && moves != Moves::Bring {
            return Err("The game has its saves open. End it there first".into());
        }
        if self.moving.iter().any(|(d, _)| d == id) {
            return Err("Something is on its way there already".into());
        }
        let (sends, picked) = (sends(device.kind), picked.to_vec());
        let goes = (id.to_owned(), picked.clone());
        self.later("device-move", move |inner, to| {
            let data = &inner.config.places.data;
            let done = opened(inner, &device, &sends, way, true).and_then(|way| {
                let mut client = way.connect().map_err(|e| run::no_link(&device, e))?;
                let mut told = |_: u64, _: u64, _: &str| true;
                let done = match moves {
                    Moves::Send => {
                        items::give(&mut client, &inner.hashes, data, &picked, &mut told)
                    }
                    Moves::Remove => items::remove(&mut client, &picked),
                    Moves::Bring => items::bring(&mut client, data, &picked),
                };
                done.map_err(|e| {
                    let fail = Fail::Said(format!("{e:#}"));
                    remedy::trouble(device.kind, &device.name, Stage::Content, &fail)
                })?;
                // The game lists a new map at once; one that is not up to it
                // does at its next start.
                if runs && moves != Moves::Bring {
                    let _ = way.call("maps.rescan", json!({}), Duration::from_secs(20));
                }
                Ok(way)
            });
            let (way, trouble) = match done {
                Ok(way) => (Some(way), None),
                Err(trouble) => (None, Some(trouble)),
            };
            let _ = to.send(News::Moved(device.id.clone(), trouble));
            if let Some(way) = way
                && let Ok(store) = store(inner, &device, &sends, Some(way))
            {
                let _ = to.send(News::Store(device.id.clone(), store));
            }
        })?;
        self.moving.push(goes);
        Ok(())
    }

    /// Puts all that is new in `board`.
    pub fn poll(&mut self, board: &mut Board, sends: &dyn Fn(Kind) -> Sends) {
        while let Ok(news) = self.from.try_recv() {
            self.take(news, board);
        }
        self.finish(board);
        self.follow(board);
        self.follow_after(board);
        self.join();
        board.joins = self.joining.stands();
        board.runs = self.runs.iter().map(|g| g.progress.run()).collect();
        board.runs.extend(self.failed.iter().cloned());
        board.looks = self.looks;
        board.unlinked = board
            .devices
            .iter()
            .filter(|d| d.never.is_none() && crate::driver::of(d.kind).is_some())
            .filter(|d| self.inner.memory.of(&d.id).pairing.is_none())
            .map(|d| d.id.clone())
            .collect();
        for id in &self.reads {
            match board.stores.iter_mut().find(|(d, _)| d == id) {
                Some((_, store)) => store.reads = true,
                None => {
                    let store = Store {
                        reads: true,
                        ..Store::default()
                    };
                    board.stores.push((id.clone(), store));
                }
            }
        }
        for (id, items) in &self.moving {
            let store = board.stores.iter_mut().find(|(d, _)| d == id);
            for item in store.into_iter().flat_map(|(_, s)| &mut s.items) {
                item.moves = items.contains(&item.id);
            }
        }
        if self.set_up.is_none() {
            board.set_up = None;
        } else if board.set_up.is_none() {
            board.set_up = self.set_up.map(|kind| SetUp {
                kind,
                needs: Need::of(kind)
                    .iter()
                    .map(|n| (*n, Met::Looking))
                    .collect(),
                ..SetUp::default()
            });
        }
        // It is under way before its thread has a word to say.
        if self.doing.as_ref().is_some_and(|d| d.pairs.is_some())
            && let Some(up) = board.set_up.as_mut().filter(|up| !up.pairs())
        {
            for (_, met) in up.needs.iter_mut().filter(|(need, _)| *need == Need::PairCode) {
                *met = Met::Doing("Asking it to pair".to_owned());
            }
            up.trouble = None;
        }
        // A step that is done on the device is seen here a moment later.
        let again = self.set_up.is_some() && self.doing.is_none() && !self.looks;
        if again && self.set_up_at.elapsed() > SET_UP {
            self.set_up_at = Instant::now();
            if let Err(e) = self.look(sends) {
                eprintln!("devices: {e}");
            }
        }
    }

    fn take(&mut self, news: News, board: &mut Board) {
        match news {
            News::Forgotten(id) => {
                board.ended.retain(|l| l.device != id);
                board.timings.remove(&id);
            }
            News::Came(device, came) => self.came(device, came, board),
            News::Found(mut found) => {
                self.looks = false;
                // The list is older than what a device said meanwhile.
                for device in &mut found.devices {
                    let plays = self.live.iter().any(|(f, _)| f.device == device.id);
                    let before = self.found.devices.iter().find(|d| d.id == device.id);
                    if plays && matches!(device.reach, Reach::Away(_)) {
                        device.reach = before.map_or(Reach::Network, |d| d.reach);
                    }
                }
                board.looked = true;
                // One that is back needs no word about how it was away.
                self.failed.retain(|run| {
                    let mend = run.trouble.as_ref().and_then(|t| t.mend.as_ref());
                    let here = |all: &[Device]| all.iter().any(|d| d.id == run.device && d.reach.here());
                    !(matches!(mend, Some(Mend::SetUp(..))) && here(&found.devices) && !here(&board.devices))
                });
                board.devices.clone_from(&found.devices);
                board.timings = found.devices.iter()
                    .map(|d| (d.id.clone(), self.timings(&d.id)))
                    .collect();
                board.blind.clone_from(&found.blind);
                let now = Instant::now();
                for device in found.devices.iter().filter(|d| d.reach.here()) {
                    let was = self.found.devices.iter().find(|d| d.id == device.id);
                    // One that came is looked at now, not when its turn is.
                    if was.is_some_and(|d| !d.reach.here()) && self.joining.on {
                        self.joining.soon(&device.id, now);
                    }
                }
                self.joining.known.retain(|d| !found.devices.iter().any(|f| f.id == d.id));
                self.found = Arc::new(found);
                self.list(now);
            }
            News::Crashes(device, crashes) => {
                board.crashes.retain(|(d, _)| *d != device);
                board.crashes.push((device, crashes));
            }
            News::Store(device, store) => {
                self.reads.remove(&device);
                board.stores.retain(|(d, _)| *d != device);
                board.stores.push((device, store));
            }
            News::Moved(device, trouble) => {
                self.moving.retain(|(d, _)| *d != device);
                for (_, store) in board.stores.iter_mut().filter(|(d, _)| *d == device) {
                    store.items.iter_mut().for_each(|i| i.moves = false);
                    store.trouble.clone_from(&trouble);
                }
            }
            News::Paired(serial, own) => {
                if self.doing.as_ref().is_some_and(|d| d.serial == serial) {
                    self.picked = Some(own);
                }
            }
            News::SetUp(by, mut up) => {
                // One step at a time says how it goes, and a look says
                // nothing of a step that is under way.
                if self.set_up != Some(up.kind) || self.doing.as_ref().map(|d| d.serial) != by {
                    return;
                }
                // A failure goes once the step it asked for is seen done.
                self.failed.retain(|run| {
                    let mend = run.trouble.as_ref().and_then(|t| t.mend.as_ref());
                    !up.needs.iter().any(|(need, met)| {
                        matches!(met, Met::Yes(_)) && mend == Some(&Mend::SetUp(up.kind, *need))
                    })
                });
                if let Some(pairs) = self.doing.as_mut().and_then(|d| d.pairs.as_mut()) {
                    pairs.asks = matches!(up.met(Need::PairCode), Some(Met::Asks(_)));
                }
                let doing = up
                    .needs
                    .iter()
                    .any(|(_, m)| matches!(m, Met::Doing(_) | Met::Asks(_)));
                if self.doing.is_some() && !doing {
                    self.doing = None;
                    self.set_up_at = Instant::now();
                } else if self.doing.is_none()
                    && up.trouble.is_none()
                    && let Some(old) = &board.set_up
                    && done(old) >= done(&up)
                {
                    // What went wrong stays until something else is done, or
                    // it was put right elsewhere.
                    up.trouble.clone_from(&old.trouble);
                }
                board.set_up = Some(up);
            }
            News::Said(device, words) => {
                for live in board.live.iter_mut().filter(|l| l.device == device) {
                    say(live, Level::Error, words.clone());
                }
            }
        }
    }

    /// Takes the runs that ended.
    fn finish(&mut self, board: &mut Board) {
        let (done, going): (Vec<_>, Vec<_>) =
            self.runs.drain(..).partition(|g| g.does.is_finished());
        self.runs = going;
        for going in done {
            let device = going.order.device.clone();
            let id = device.id.clone();
            let run = going.progress.run();
            match going.does.join() {
                Ok(Outcome::Runs(reached)) => {
                    self.clean.remove(&id);
                    self.has(&id, board);
                    self.followed(&id, going.order.what.words(), &reached, board);
                    if !reached.after.is_empty() {
                        self.sends_after(going.order, &reached);
                    }
                }
                Ok(Outcome::Sent) => {
                    self.clean.remove(&id);
                    self.has(&id, board);
                }
                Ok(Outcome::Stopped) => {}
                Ok(Outcome::Failed) => {
                    let step = run.at().map(|s| s.stage);
                    self.failed.push(run);
                    if matches!(step, Some(Stage::Start | Stage::Connect)) {
                        // All of it was built and sent anew by then.
                        self.clean.remove(&id);
                        self.crashed(&device);
                    }
                }
                Err(_) => {
                    let mut run = run;
                    run.trouble = Some(Trouble {
                        what: "ick stopped in the middle of it".to_owned(),
                        todo: "Try again. What was done is kept".to_owned(),
                        mend: Some(Mend::Again),
                        said: "the thread that did it panicked".to_owned(),
                    });
                    self.failed.push(run);
                }
            }
        }
    }

    /// Sends what follows while the game plays.
    fn sends_after(&mut self, order: Order, reached: &Reached) {
        let progress = Arc::new(Progress::new(&order, &self.inner.memory));
        let (inner, of, app) = (Arc::clone(&self.inner), Arc::clone(&progress), reached.app.clone());
        let device = order.device.id.clone();
        let does = thread::Builder::new()
            .name("device-after".to_owned())
            .spawn(move || {
                let done = follows(&inner, &of, &order, &app);
                (inner.config.wake)();
                done
            });
        match does {
            Ok(does) => self.follows.push(Later {
                device,
                names: listed(&reached.after),
                only_disc: reached.after.iter().all(|name| name == run::REST),
                said: None,
                progress,
                does,
            }),
            Err(e) => eprintln!("devices: {e}"),
        }
    }

    /// Says how what follows a game gets on, and how it ended.
    fn follow_after(&mut self, board: &mut Board) {
        for done in self.follows.extract_if(.., |f| f.does.is_finished()).collect::<Vec<_>>() {
            let names = done.names;
            let mut level = Level::Error;
            let mut stopped = None;
            let words = match done.does.join() {
                Ok(Ok(())) => {
                    level = Level::Info;
                    // The disc's own maps are in the game as soon as they are there.
                    if done.only_disc {
                        format!("{names} is there")
                    } else {
                        format!(
                            "{names} got there. The game has the levels of other games from its next start on"
                        )
                    }
                }
                Ok(Err(None)) => continue,
                Ok(Err(Some(t))) => {
                    let words = format!("{names} didn't all get there. {}. {}", t.what, t.todo);
                    stopped = Some(t);
                    words
                }
                Err(_) => format!("{names} didn't all get there: ick stopped in the middle of it. Play again"),
            };
            eprintln!("devices: {words}");
            if let Some(live) = board.live.iter_mut().find(|l| l.device == done.device) {
                say(live, level, words);
                live.stopped = stopped;
            }
        }
        for live in &mut board.live {
            let of = self.follows.iter().find(|f| f.device == live.device);
            live.follows = of.map(Later::stands);
            if live.follows.is_some() {
                live.stopped = None;
            }
        }
        for of in &mut self.follows {
            let route = of.progress.route();
            if route == of.said {
                continue;
            }
            let Some(live) = board.live.iter_mut().find(|l| l.device == of.device) else {
                continue;
            };
            of.said.clone_from(&route);
            say(live, Level::Info, route.unwrap_or_default());
        }
    }

    /// Follows the game there from now on.
    fn followed(&mut self, id: &str, plays: &str, reached: &Reached, board: &mut Board) {
        let pid = reached.status.pid;
        let same = self.live.iter_mut().find(|(f, p)| f.device == id && *p == pid);
        if let Some((following, _)) = same {
            following.plays(plays);
            return;
        }
        self.live.retain(|(f, _)| f.device != id);
        board.live.retain(|l| l.device != id);
        board.ended.retain(|l| l.device != id);
        let relay = relay::Relay::open_in(&self.inner.config.agents, id, reached.way.clone())
            .inspect_err(|e| eprintln!("devices: no socket here for the game: {e}"))
            .ok();
        let wake = Arc::clone(&self.inner.config.wake);
        let following = Following::with(id, plays, reached, relay, wake);
        self.live.push((following, pid));
    }

    /// Whether nothing of ick's own is with the game on `id`.
    fn free(&self, id: &str) -> bool {
        !self.runs.iter().any(|g| g.order.device.id == id) && self.following(id).is_err()
    }

    /// Looks for the games that run already, where it is time.
    fn join(&mut self) {
        let now = Instant::now();
        let busy: Vec<String> = self.joining.ids().filter(|id| !self.free(id)).map(str::to_owned).collect();
        for due in self.joining.due(now, |id| !busy.iter().any(|b| b == id)) {
            self.look_at(&due, now);
        }
        self.joining.waits(&self.inner.config.wake);
    }

    fn look_at(&mut self, due: &Due, now: Instant) {
        let mut all = self.found.devices.iter().chain(&self.joining.known);
        let Some(device) = all.find(|d| d.id == due.id).cloned() else {
            self.joining.forget(&due.id);
            return;
        };
        // One that isn't linked has no game that lets this computer in. It is
        // only woken, when somebody looks for it.
        let linked = self.inner.memory.of(&device.id).pairing.is_some();
        if !linked && !(due.asked && matches!(device.reach, Reach::Away(_))) {
            let stands = due.opens.then(|| Joins::Shut(run::unlinked(&device)));
            self.joining.done(&due.id, now, After::Away, stands);
            return;
        }
        let opens = due.opens;
        let looks = self.later("device-join", move |inner, to| {
            let came = joined(inner, &device, opens);
            let _ = to.send(News::Came(device, came));
        });
        if let Err(e) = looks {
            eprintln!("devices: {e}");
            self.joining.done(&due.id, now, After::Away, None);
        }
    }

    /// What a look for a game found.
    fn came(&mut self, device: Device, came: Came, board: &mut Board) {
        let id = device.id.clone();
        if let Some(reach) = came.reach {
            self.answers(device, reach, board);
        }
        let after = match (&came.found, came.reach) {
            (There::Runs(_), _) => After::Runs,
            (There::Starts, _) => After::Starts,
            (_, Some(_)) => After::Here,
            (_, None) => After::Away,
        };
        // A run that began meanwhile says all there is to say.
        let free = self.free(&id);
        let mut stands = None;
        match came.found {
            There::Runs(reached) if free => {
                self.lost(&id);
                let plays = level(reached.status.start.level.as_deref());
                self.followed(&id, &plays, &reached, board);
            }
            There::Not(why) if free => {
                self.lost(&id);
                stands = Some(why);
            }
            _ => {}
        }
        self.joining.done(&id, Instant::now(), after, stands);
    }

    /// What was said of a game that was lost sight of goes: more is known now.
    fn lost(&mut self, id: &str) {
        self.failed.retain(|run| run.device != id || run.at().is_none_or(|s| s.stage != Stage::Connect));
    }

    /// The device answered, which a list from before may not know.
    fn answers(&mut self, mut device: Device, reach: Reach, board: &mut Board) {
        let mut found = (*self.found).clone();
        for all in [&mut found.devices, &mut board.devices] {
            match all.iter_mut().find(|d| d.id == device.id) {
                Some(listed) if matches!(listed.reach, Reach::Away(_)) => listed.reach = reach,
                Some(_) => {}
                None => {
                    device.reach = reach;
                    all.push(device.clone());
                }
            }
        }
        self.joining.known.retain(|d| d.id != device.id);
        self.found = Arc::new(found);
    }

    fn timings(&self, id: &str) -> Vec<(Stage, f32)> {
        Stage::ALL.into_iter().filter_map(|stage| {
            self.inner.memory.took(id, stage).map(|seconds| (stage, seconds))
        }).collect()
    }

    /// The device has the app that was built last.
    fn has(&mut self, id: &str, board: &mut Board) {
        board.timings.insert(id.to_owned(), self.timings(id));
        let of = self.inner.memory.of(id);
        let current = of.put.as_ref().map(|p| p.app.clone());
        let holds = of.holds(current.as_deref());
        let mut found = (*self.found).clone();
        for device in found.devices.iter_mut().chain(&mut board.devices) {
            if device.id == id {
                device.holds = holds.clone();
                if matches!(device.reach, Reach::Asleep | Reach::Locked) {
                    device.reach = Reach::Network;
                }
            }
        }
        self.found = Arc::new(found);
    }

    fn crashed(&self, device: &Device) {
        let device = device.clone();
        let later = self.later("device-crashes", move |inner, to| {
            // The system writes the report a moment after.
            thread::sleep(Duration::from_secs(3));
            tell_crashes(inner, to, &device);
        });
        if let Err(e) = later {
            eprintln!("devices: {e}");
        }
    }

    fn follow(&mut self, board: &mut Board) {
        let going = |id: &str| self.runs.iter().any(|g| g.order.device.id == id);
        let mut gone = Vec::new();
        self.live.retain_mut(|(f, _)| match f.gone() {
            Some(asked) => {
                // Include any lines and measurements queued just before exit.
                if let Some(live) = board.live.iter_mut().find(|l| l.device == f.device) {
                    f.fill(live);
                }
                gone.push((f.device.clone(), asked || going(&f.device)));
                false
            }
            None => true,
        });
        for (id, asked) in gone {
            let plays = board.live(&id).map(|l| l.plays.clone());
            board.finish_live(&id);
            let Some(device) = self.found.devices.iter().find(|d| d.id == id).cloned() else {
                continue;
            };
            if !asked {
                self.failed.push(ended(&device, plays.unwrap_or_default()));
                // It may only be behind another app, or the tunnel to it gone.
                self.joining.soon(&id, Instant::now());
                self.crashed(&device);
            }
        }
        for (following, _) in &mut self.live {
            let at = board
                .live
                .iter()
                .position(|l| l.device == following.device)
                .unwrap_or_else(|| {
                    board.live.push(Live::default());
                    board.live.len() - 1
                });
            let live = &mut board.live[at];
            following.fill(live);
            if let Some(words) = following.trouble() {
                say(live, Level::Error, words);
            }
            let kind = self.found.devices.iter().find(|d| d.id == following.device);
            live.debugger_off = kind.and_then(|d| debugger::off(d.kind));
        }
        let live = &self.live;
        board
            .live
            .retain(|l| live.iter().any(|(f, _)| f.device == l.device));
    }
}

impl Drop for Machine {
    /// No tool waits for a code that nobody can type any more, and nothing is
    /// made or sent for nobody.
    fn drop(&mut self) {
        self.follows.iter().for_each(|f| f.progress.end());
        self.leave_step();
    }
}

/// How many steps of a set-up are done before the first that isn't.
fn done(up: &SetUp) -> usize {
    up.needs.iter().take_while(|(_, met)| matches!(met, Met::Yes(_))).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Moves {
    Send,
    Remove,
    Bring,
}

/// Words of this computer's in the log of the game there.
fn say(live: &mut Live, level: Level, words: String) {
    live.log.push(Line {
        at_s: live.for_s,
        level,
        from: "ick".to_owned(),
        words,
    });
}

/// A game that ran and is gone, as a run that failed in its last stage.
fn ended(device: &Device, plays: String) -> Run {
    let steps = Stage::ALL.map(|stage| crate::board::Step {
        stage,
        stands: if stage == Stage::Connect {
            Stands::Failed
        } else {
            Stands::Done(None)
        },
        now: String::new(),
        last_s: None,
    });
    Run {
        device: device.id.clone(),
        plays,
        steps: steps.into(),
        trouble: Some(Trouble {
            what: format!("The game on {} ended, or can't be reached", device.name),
            todo: "Crashes says what happened, if it ended by itself. Play again to go on"
                .to_owned(),
            mend: Some(Mend::Again),
            said: String::new(),
        }),
        stopping: false,
        log: Arc::default(),
    }
}

fn goes(inner: &Inner, progress: &Progress, order: &Order) -> Outcome {
    let config = &inner.config;
    let driver = (config.drivers)(order.device.kind);
    let of = |driver: &dyn Driver, does: &dyn Fn(&With) -> Outcome| {
        does(&With {
            tools: &*config.tools,
            driver,
            places: &config.places,
            hashes: &inner.hashes,
            memory: &inner.memory,
        })
    };
    let failed = |trouble: Option<Trouble>| match trouble {
        Some(_) => Outcome::Failed,
        None => Outcome::Stopped,
    };
    match driver {
        Some(driver) => of(&*driver, &|with| match run::go(progress, order, with) {
            Ok(reached) => Outcome::Runs(Box::new(reached)),
            Err(e) => failed(e),
        }),
        None => of(
            &crate::quest::Quest,
            &|with| match xbox::go(progress, order, with) {
                Ok(()) => Outcome::Sent,
                Err(e) => failed(e),
            },
        ),
    }
}

/// [`run::after`] with this machine's tools.
fn follows(inner: &Inner, progress: &Progress, order: &Order, app: &App) -> Result<(), Option<Trouble>> {
    let config = &inner.config;
    let Some(driver) = (config.drivers)(order.device.kind) else {
        return Ok(());
    };
    let with = With {
        tools: &*config.tools,
        driver: &*driver,
        places: &config.places,
        hashes: &inner.hashes,
        memory: &inner.memory,
    };
    run::after(progress, order, &with, app)
}

/// What plays, by the level it was started with. A game that opened its own
/// menu says no more here.
fn level(name: Option<&str>) -> String {
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return What::Game.words().to_owned();
    };
    let name = name.replace('_', " ");
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn joined(inner: &Inner, device: &Device, opens: bool) -> Came {
    let config = &inner.config;
    let Some(driver) = (config.drivers)(device.kind) else {
        return Came { reach: None, found: There::None };
    };
    let order = Order {
        device: device.clone(),
        sends: Sends::default(),
        what: What::Game,
        clean: false,
    };
    let with = With {
        tools: &*config.tools,
        driver: &*driver,
        places: &config.places,
        hashes: &inner.hashes,
        memory: &inner.memory,
    };
    run::join(&Progress::new(&order, &inner.memory), &order, &with, opens)
}

/// A way to the app on `device`: the one it is followed on, or that of an app
/// which is open. `opens` opens it when it is not.
fn opened(
    inner: &Inner,
    device: &Device,
    sends: &Sends,
    way: Option<Way>,
    opens: bool,
) -> Result<Way, Trouble> {
    if let Some(way) = way {
        return Ok(way);
    }
    let config = &inner.config;
    let Some(driver) = (config.drivers)(device.kind) else {
        return Err(Trouble {
            what: "What is on an Xbox can't be read from here".to_owned(),
            todo: "The console lets no other computer near it".to_owned(),
            mend: None,
            said: String::new(),
        });
    };
    let order = Order {
        device: device.clone(),
        sends: sends.clone(),
        what: What::Game,
        clean: false,
    };
    let progress = Progress::new(&order, &inner.memory);
    let with = With {
        tools: &*config.tools,
        driver: &*driver,
        places: &config.places,
        hashes: &inner.hashes,
        memory: &inner.memory,
    };
    run::visit(&progress, &order, &with, opens)
}

fn store(
    inner: &Inner,
    device: &Device,
    sends: &Sends,
    way: Option<Way>,
) -> Result<Store, Trouble> {
    let way = opened(inner, device, sends, way, false)?;
    let mut client = way.connect().map_err(|e| run::no_link(device, e))?;
    let data = &inner.config.places.data;
    items::read(&mut client, &inner.hashes, data, &mut |_, _, _| true).map_err(|e| {
        let fail = Fail::Said(format!("{e:#}"));
        remedy::trouble(device.kind, &device.name, Stage::Connect, &fail)
    })
}

fn tell_crashes(inner: &Inner, to: &Sender<News>, device: &Device) {
    if !device.reach.here() {
        return;
    }
    let config = &inner.config;
    match crashes::of(&*config.tools, &Stop::default(), &config.places, device) {
        Ok(all) => {
            let _ = to.send(News::Crashes(device.id.clone(), all));
        }
        Err(fail) => eprintln!("devices: crash reports of {}: {}", device.name, fail.said()),
    }
}
