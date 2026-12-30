//! The device's end. [`begin`] is the first thing the app does; without a
//! pairing it makes nothing and nothing listens.
#![allow(unsafe_code)]

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use agent_proto::local_socket::{self, inside};
use anyhow::{Context, Result, ensure};
use paired_link::duplex::{Ends, Reads, Writes};
use paired_link::{AUTH, Key, challenge, duplex, read_array, tls};

use crate::pairing::{HOLD, Listens, PAIR, Pair, STATE, UNPAIR, Where};
use crate::store::{Places, Store, is_full};
use crate::tail::Tail;
use crate::wire::{
    Answer, Ask, Queue, Set, Start, State, Status, Want, Wishes, hear, say, size_words,
};
use crate::{PORT, SPEAKS, parts};

/// How many connections there are at once: a computer has a copy, the log
/// and a few of the agent API.
const MOST: usize = 16;

/// A held start goes on by itself when no computer has been there this long:
/// the person opened the app, and does not wait for a cable.
const ALONE: Duration = Duration::from_secs(45);

/// Whoever sends to a game that runs asks how it stands this often at least,
/// or nobody sends.
const WATCHED: Duration = Duration::from_secs(12);

/// Why a file the game has open is not touched.
const OPEN: &str = "the game runs: it has to end before its own files change";

/// Where the app is, and what it is.
#[derive(Clone, Debug)]
pub struct App {
    /// The folder the computer reaches with its system's own tool.
    pub shared: PathBuf,
    /// A folder only this app reads.
    pub private: PathBuf,
    pub places: Places,
    pub commit: String,
}

/// The device's end of the link, while the app runs.
#[derive(Clone)]
pub struct Host(Arc<Inner>);

struct Inner {
    app: App,
    store: Store,
    pair: Pair,
    key: Key,
    tail: Arc<Tail>,
    began: Instant,
    now: Mutex<Now>,
    open: AtomicUsize,
    /// How many there were, to tell them apart.
    came: AtomicUsize,
    /// The listener makes itself anew: a system that stopped the app took
    /// its socket away.
    renew: AtomicBool,
    unpaired: AtomicBool,
}

struct Now {
    state: State,
    start: Start,
    /// The last time a computer was connected, or the start.
    seen: Instant,
    /// Where the game's agent listens.
    agent: Option<PathBuf>,
    module: String,
    /// What the computer sends.
    coming: Option<Coming>,
    /// What it sends after the start, by name.
    after: Vec<String>,
    /// The maps that are still to come.
    queue: Queue,
    /// What the game wants of whoever sends them, and when that was asked.
    wishes: Wishes,
    watched: Option<Instant>,
    /// The open connections, to end them with the pairing.
    ends: Vec<(usize, Ends)>,
}

/// What a held game gets from the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coming {
    /// The computer's name.
    pub from: String,
    pub set: Set,
    /// The file under way, or the last one.
    pub path: String,
    pub came: u64,
    pub all: u64,
    /// The computer is still there.
    pub goes_on: bool,
    /// What it sends once the game plays, by name.
    pub after: Vec<String>,
}

/// What follows a game that runs, for the game to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Following {
    /// The computer's name.
    pub from: String,
    /// It is there, and sends when the game lets it.
    pub comes: bool,
    pub queue: Queue,
    /// The file that is under way: its path, how much of it is here, and its
    /// size.
    pub now: Option<(String, u64, u64)>,
}

/// What a held game says, in the parts a screen lays out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// What happens, in a line.
    pub title: String,
    /// The level under way, by name.
    pub level: Option<String>,
    /// How much is here.
    pub much: Option<String>,
    /// What the game waits for and what follows, a line each.
    pub notes: Vec<String>,
}

impl Said {
    /// `words` that are of no file under way: the first line and the rest.
    pub fn plain(words: &str) -> Self {
        let mut lines = words.lines().map(|line| line.trim().to_owned());
        Self { title: lines.next().unwrap_or_default(), notes: lines.collect(), ..Self::default() }
    }

    /// All of it, a line each.
    pub fn words(self) -> String {
        let lines = [self.title].into_iter().chain(self.level).chain(self.much).chain(self.notes);
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The parts, a tab between each: the title, the level, how much, and the
    /// notes a line each.
    pub fn parts(&self) -> String {
        let part = |of: &Option<String>| of.clone().unwrap_or_default();
        format!("{}\t{}\t{}\t{}", self.title, part(&self.level), part(&self.much), self.notes.join("\n"))
    }

    /// The device has no room for more than `held` bytes.
    pub fn full(held: u64) -> Self {
        Self {
            title: format!("This device is full at {}", size_words(held)),
            notes: vec!["Make room on it, then press Play in ick again".to_owned()],
            ..Self::default()
        }
    }
}

impl Coming {
    /// Up to five short lines: what is coming, which one, how much is here, and
    /// what follows. The headset's card has room for five of 47 letters.
    /// `title` is a level's name from its file's stem.
    pub fn words(&self, title: impl Fn(&str) -> String) -> String {
        self.said(title).words()
    }

    /// The same in its parts.
    pub fn said(&self, title: impl Fn(&str) -> String) -> Said {
        let from = &self.from;
        let path = self.path.to_ascii_lowercase();
        let file = path.rsplit('/').next().unwrap_or_default();
        let level = file.strip_suffix(".map").map(title);
        let what = match (&level, self.set) {
            (Some(_), Set::Play) => "the level",
            _ if path.contains("/halo1/") => "Halo 1's maps",
            _ if path.contains("/halo3/") => "Halo 3's maps",
            _ => "Halo 2",
        };
        let whole = self.came >= self.all;
        let size = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
        let much = if self.all >= 100_000_000 {
            format!("{} of {}", size(self.came), size(self.all))
        } else {
            format!("{}%", self.came * 100 / self.all.max(1))
        };
        let mut said = Said::default();
        if whole {
            said.title = "Everything needed is here. Starting soon.".to_owned();
        } else if self.goes_on {
            said.title = format!("Receiving {what} from {from}");
            said.level = level;
            said.much = Some(much);
            if self.set != Set::Play {
                said.notes
                    .push("The game starts once this is here".to_owned());
            }
        } else {
            said.title = format!("Lost {from}. Waiting for it to go on.");
            let needed = if self.set == Set::Play { "The level" } else { "Halo 2" };
            said.notes.push(format!("{needed} is needed: {much} is here"));
            said.notes.push("If ick has stopped too, press Play there again".to_owned());
        }
        if self.goes_on && !self.after.is_empty() {
            said.notes.push(format!("After that: {}", self.after.join(", ")));
        }
        said
    }
}

/// The files one connection said it would send, by what this device lacks.
#[derive(Default)]
struct Lot {
    lacks: Vec<(Set, Want)>,
    all: u64,
    /// The bytes of the files that are whole.
    done: u64,
    sends: bool,
}

impl Lot {
    /// The computer asks for each set before it sends the first file.
    fn plan(&mut self, set: Set, files: Vec<Want>, paths: &[String]) {
        if self.sends {
            *self = Self::default();
        }
        let paths: HashSet<&String> = paths.iter().collect();
        let lacks = files.into_iter().filter(|f| paths.contains(&f.path));
        self.lacks.extend(lacks.map(|f| (set, f)));
        self.all = self.lacks.iter().map(|(_, f)| f.size).sum();
    }

    /// The set `file` goes to, if it is one of them.
    fn begins(&mut self, file: &Want) -> Option<Set> {
        let (set, _) = self
            .lacks
            .iter()
            .find(|(_, f)| f.id == file.id && f.path == file.path)?;
        self.sends = true;
        Some(*set)
    }
}

/// What the app does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// It shows these words and asks again.
    Wait(String),
    Go(Start),
}

/// Takes a pairing the computer left, and listens if there is one. `held`
/// says why the game can't start yet by itself, if it can't.
pub fn begin(app: App, held: Option<String>) -> Result<Option<Host>> {
    fs::create_dir_all(&app.shared).context("making the folder a computer reaches")?;
    let _ = fs::remove_file(app.shared.join(STATE));
    let Some(pair) = pairing(&app)? else {
        return Ok(None);
    };
    let (_, tls) = tls::identity(SPEAKS, pair.identity.clone())?;
    let asked = fs::remove_file(app.shared.join(HOLD)).is_ok();
    let state = match held {
        Some(why) => State::Held { why },
        None if asked => State::Held {
            why: format!("Waiting for {}", pair.computer),
        },
        None => State::Starting,
    };
    let store = Store::new(app.places.clone());
    let queue = store.queue();
    let host = Host(Arc::new(Inner {
        store,
        key: pair.key()?,
        pair,
        app,
        tail: Arc::default(),
        began: Instant::now(),
        now: Mutex::new(Now {
            state,
            start: Start::default(),
            seen: Instant::now(),
            agent: None,
            module: String::new(),
            coming: None,
            after: Vec::new(),
            queue,
            wishes: Wishes::default(),
            watched: None,
            ends: Vec::new(),
        }),
        open: AtomicUsize::new(0),
        came: AtomicUsize::new(0),
        renew: AtomicBool::new(false),
        unpaired: AtomicBool::new(false),
    }));
    host.0.store.tidy();
    let listener = host.listen()?;
    let of = host.clone();
    thread::Builder::new()
        .name("device-link".into())
        .spawn(move || of.accept(listener, tls))?;
    Ok(Some(host))
}

/// The pairing that holds: a new one from the computer first, moved to where
/// only this app reads it.
fn pairing(app: &App) -> Result<Option<Pair>> {
    let kept = app.private.join(PAIR);
    if fs::remove_file(app.shared.join(UNPAIR)).is_ok() {
        let _ = fs::remove_file(&kept);
    }
    let given = app.shared.join(PAIR);
    if let Ok(bytes) = fs::read(&given) {
        fs::remove_file(&given)?;
        Pair::read(&bytes)?;
        fs::create_dir_all(&app.private)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&kept)?;
        file.write_all(&bytes)?;
    }
    match fs::read(&kept) {
        Ok(bytes) => match Pair::read(&bytes) {
            Ok(pair) => Ok(Some(pair)),
            Err(e) => {
                eprintln!("device link: {e:#}; pair this device again");
                Ok(None)
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("reading the pairing"),
    }
}

impl Host {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The app's log. Its owner lets it take what the app prints
    /// ([`Tail::catch`]).
    pub fn tail(&self) -> &Arc<Tail> {
        &self.0.tail
    }

    /// Whether the game is held, and how it starts when it is not. `ready` is
    /// asked once no computer has been there for a while: whether there is
    /// enough to play. The game waits on for as long as there is not.
    pub fn next(&self, ready: impl FnOnce() -> bool) -> Next {
        let mut now = self.now();
        if self.0.open.load(Ordering::Relaxed) > 0 {
            now.seen = Instant::now();
        }
        match &now.state {
            State::Held { why } => {
                if now.seen.elapsed() < ALONE || !ready() {
                    return Next::Wait(why.clone());
                }
                now.state = State::Starting;
            }
            State::Starting | State::Runs | State::Ended { .. } => {}
        }
        Next::Go(now.start.clone())
    }

    /// What is on its way here, once the computer began to send it to a game
    /// that is held.
    pub fn coming(&self) -> Option<Coming> {
        let now = self.now();
        if !matches!(now.state, State::Held { .. }) {
            return None;
        }
        let mut coming = now.coming.clone()?;
        coming.goes_on = self.0.open.load(Ordering::Relaxed) > 0;
        coming.after.clone_from(&now.after);
        Some(coming)
    }

    /// What follows the game that runs.
    pub fn following(&self) -> Following {
        let now = self.now();
        let under_way = now
            .coming
            .as_ref()
            .filter(|c| c.set == Set::Disc && c.came < c.all);
        Following {
            from: self.0.pair.computer.clone(),
            comes: now.watched.is_some_and(|at| at.elapsed() < WATCHED),
            queue: now.queue.clone(),
            now: under_way.map(|c| (c.path.clone(), c.came, c.all)),
        }
    }

    /// What the game that runs wants of whoever sends to it.
    pub fn wishes(&self, wishes: Wishes) {
        self.now().wishes = wishes;
    }

    /// The game can't start: `why`, until the computer has sent what lacks.
    pub fn hold(&self, why: &str) {
        let mut now = self.now();
        now.state = State::Held {
            why: why.to_owned(),
        };
        now.seen = Instant::now();
    }

    /// The game runs, with its agent at `agent` and the module `module`.
    pub fn runs(&self, agent: PathBuf, module: String) {
        let mut now = self.now();
        now.state = State::Runs;
        now.agent = Some(agent);
        now.module = module;
    }

    pub fn ended(&self, why: &str) {
        let mut now = self.now();
        now.state = State::Ended {
            why: why.to_owned(),
        };
        now.agent = None;
    }

    /// The app is on the screen again: its system may have taken the socket.
    pub fn woke(&self) {
        self.0.renew.store(true, Ordering::Relaxed);
        // The listener waits for a connection; this is one.
        let port = Where::read(&self.0.app.shared.join(STATE)).map_or(PORT, |w| w.port);
        let _ = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_millis(200),
        );
    }

    pub fn status(&self) -> Status {
        let now = self.now();
        let (free, whole) = room(&self.0.app.places.content).unwrap_or_default();
        Status {
            commit: self.0.app.commit.clone(),
            play: self.0.app.places.content.join("play"),
            shots: self.0.app.places.content.join("shots"),
            pid: std::process::id(),
            state: now.state.clone(),
            for_s: self.0.began.elapsed().as_secs_f32(),
            free,
            whole,
            log: self.0.tail.next(),
            agent: now.agent.as_ref().is_some_and(|p| inside::is_open(p) || p.exists()),
            module: now.module.clone(),
            start: now.start.clone(),
        }
    }

    fn listen(&self) -> Result<TcpListener> {
        let on = |port| match self.0.pair.listens {
            Listens::Inside => TcpListener::bind((Ipv4Addr::LOCALHOST, port)),
            // Both kinds of address: Apple's own cable has the newer.
            Listens::Network => TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)),
        };
        let listener = on(PORT)
            .or_else(|_| on(0))
            .context("listening for the computer")?;
        let at = match self.0.pair.listens {
            Listens::Inside => vec![Ipv4Addr::LOCALHOST.to_string()],
            Listens::Network => addresses().iter().map(ToString::to_string).collect(),
        };
        let here = Where {
            port: listener.local_addr()?.port(),
            at,
            pid: std::process::id(),
        };
        let path = self.0.app.shared.join(STATE);
        let new = path.with_extension("new");
        fs::write(&new, serde_json::to_vec(&here)?)?;
        fs::rename(new, path)?;
        Ok(listener)
    }

    fn accept(&self, mut listener: TcpListener, tls: Arc<paired_link::tls::Listener>) {
        loop {
            let came = listener.accept();
            if self.0.unpaired.load(Ordering::Relaxed) {
                return;
            }
            // Asked for by [`Self::woke`], whose connection this is.
            if self.0.renew.swap(false, Ordering::Relaxed) || came.is_err() {
                drop(listener);
                listener = loop {
                    match self.listen() {
                        Ok(listener) => break listener,
                        Err(e) => {
                            eprintln!("device link: {e:#}");
                            thread::sleep(Duration::from_secs(2));
                        }
                    }
                };
                continue;
            }
            let Ok((socket, from)) = came else { continue };
            if self.0.open.fetch_add(1, Ordering::Relaxed) >= MOST {
                self.0.open.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (of, tls) = (self.clone(), Arc::clone(&tls));
            let served = thread::Builder::new()
                .name("device-link-in".into())
                .spawn(move || {
                    if let Err(e) = of.serve(socket, tls) {
                        // What is not the paired computer learns nothing, and
                        // the log says that it was there.
                        if !of.0.unpaired.load(Ordering::Relaxed) {
                            eprintln!("device link: {from}: {e:#}");
                        }
                    }
                    of.0.open.fetch_sub(1, Ordering::Relaxed);
                    of.now().seen = Instant::now();
                });
            if served.is_err() {
                self.0.open.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn serve(&self, socket: TcpStream, tls: Arc<paired_link::tls::Listener>) -> Result<()> {
        let mut stream = tls::accept(SPEAKS, tls, socket)?;
        ensure!(
            read_array::<1>(&mut stream)?[0] == AUTH,
            "it did not say who it is"
        );
        ensure!(
            challenge(&mut stream, &self.0.key)?,
            "it is not the paired computer"
        );
        // A computer that sleeps is gone after a while; a log or a paused
        // game is quiet for longer than that, and says so itself.
        stream.sock.authenticated(None)?;
        let (reads, writes, ends) = duplex::of_server(stream)?;
        let id = self.0.came.fetch_add(1, Ordering::Relaxed);
        self.now().ends.push((id, ends.clone()));
        let done = self.answer(BufReader::new(reads), writes, &ends);
        ends.end();
        self.now().ends.retain(|(other, _)| *other != id);
        done
    }

    fn answer(&self, mut reads: BufReader<Reads>, mut writes: Writes, ends: &Ends) -> Result<()> {
        let mut lot = Lot::default();
        while let Some(ask) = hear::<Ask>(&mut reads)? {
            ensure!(
                !self.0.unpaired.load(Ordering::Relaxed),
                "the pairing was taken back"
            );
            match ask {
                Ask::Agent => {
                    let at = self.now().agent.clone();
                    let game = at
                        .context("the game does not run")
                        .and_then(|at| Ok(local_socket::connect(&at)?));
                    match game {
                        Err(e) => say(&mut writes, &no(&e))?,
                        Ok(game) => {
                            say(&mut writes, &Answer::Done)?;
                            return both(reads, writes, game, ends);
                        }
                    }
                }
                Ask::Log { from } => {
                    say(&mut writes, &Answer::Done)?;
                    return self.log(from, &mut writes);
                }
                Ask::Put { file, blocks } => match self.0.store.begin(&file, blocks) {
                    Err(e) => say(&mut writes, &self.refuses(&e))?,
                    Ok(part) => {
                        let set = lot.begins(&file);
                        let (before, all) = (lot.done, lot.all);
                        let refuses = |e: &anyhow::Error| self.refuses(e);
                        take(part, &mut reads, &mut writes, refuses, |left| {
                            let Some(set) = set else { return };
                            self.now().coming = Some(Coming {
                                from: self.0.pair.computer.clone(),
                                set,
                                path: file.path.clone(),
                                came: before + file.size.saturating_sub(left),
                                all,
                                goes_on: true,
                                after: Vec::new(),
                            });
                        })?;
                        if set.is_some() {
                            lot.done += file.size;
                        }
                    }
                },
                Ask::Plan { set, files } => {
                    let plan = Ask::Plan {
                        set,
                        files: files.clone(),
                    };
                    let answer = self.at_once(plan).unwrap_or_else(|e| no(&e));
                    if let Answer::Lacks { paths, .. } = &answer {
                        lot.plan(set, files, paths);
                    }
                    say(&mut writes, &answer)?;
                }
                Ask::Get { set, path } => match self.0.store.open(set, &path) {
                    Err(e) => say(&mut writes, &no(&e))?,
                    Ok((size, file)) => {
                        say(&mut writes, &Answer::Sends { size })?;
                        send(file, size, &mut writes)?;
                    }
                },
                Ask::Quit => {
                    say(&mut writes, &Answer::Done)?;
                    writes.close();
                    eprintln!("device link: the computer ended the app");
                    std::process::exit(0);
                }
                Ask::Unpair => {
                    self.0.unpaired.store(true, Ordering::Relaxed);
                    let _ = fs::remove_file(self.0.app.private.join(PAIR));
                    // The listener hears of it by a connection.
                    self.woke();
                    let _ = fs::remove_file(self.0.app.shared.join(STATE));
                    say(&mut writes, &Answer::Done)?;
                    let all = std::mem::take(&mut self.now().ends);
                    for (_, other) in all {
                        other.end();
                    }
                    return Ok(());
                }
                ask => {
                    let answer = self.at_once(ask).unwrap_or_else(|e| self.refuses(&e));
                    say(&mut writes, &answer)?;
                }
            }
        }
        Ok(())
    }

    fn at_once(&self, ask: Ask) -> Result<Answer> {
        let store = &self.0.store;
        Ok(match ask {
            Ask::Status => Answer::Status(Box::new(self.status())),
            Ask::Files { set } => Answer::Files {
                files: store.files(set)?,
            },
            Ask::Plan { set, files } => Answer::Lacks {
                paths: store.lacks(set, &files)?,
                free: room(&self.0.app.places.content).map_or(u64::MAX, |(free, _)| free),
            },
            Ask::Commit { set, files, only } => {
                // The game has the disc's files open and reads on in them. It
                // takes new ones, each of them whole. The seed it reads only
                // while it starts.
                let state = self.now().state.clone();
                let runs = matches!(state, State::Starting | State::Runs);
                let refused = match set {
                    Set::Disc => runs && (only || !store.only_adds(set, &files)?),
                    Set::Module => runs,
                    Set::Seed => state == State::Starting,
                    _ => false,
                };
                ensure!(!refused, OPEN);
                store.commit(set, &files, only)?;
                if set == Set::Disc {
                    self.came(&files)?;
                }
                Answer::Done
            }
            Ask::Remove { set, paths } => {
                let runs = matches!(self.now().state, State::Starting | State::Runs);
                ensure!(!runs || !matches!(set, Set::Disc | Set::Module), OPEN);
                store.remove(set, &paths)?;
                Answer::Done
            }
            Ask::After { names } => {
                self.now().after = names;
                Answer::Done
            }
            Ask::Queue { queue } => {
                self.now().queue = queue.clone();
                store.keep_queue(&queue)?;
                Answer::Done
            }
            Ask::Watch => {
                let mut now = self.now();
                now.watched = Some(Instant::now());
                Answer::Game(now.wishes.clone())
            }
            Ask::Start { how } => {
                let mut now = self.now();
                ensure!(
                    matches!(now.state, State::Held { .. }),
                    "the game has started already"
                );
                now.start = how;
                now.state = State::Starting;
                Answer::Done
            }
            Ask::Put { .. }
            | Ask::Get { .. }
            | Ask::Quit
            | Ask::Unpair
            | Ask::Agent
            | Ask::Log { .. } => {
                unreachable!("answered where the connection is")
            }
        })
    }

    /// The answer to what went wrong. A disk with no room is kept in mind, for
    /// the game to say until a computer sends again.
    fn refuses(&self, e: &anyhow::Error) -> Answer {
        if !is_full(e) {
            return no(e);
        }
        let held = self.0.store.held();
        eprintln!("device link: no room for more than the {held} bytes that are here");
        let mut now = self.now();
        now.queue.full = Some(held);
        now.coming = None;
        Answer::Full { held }
    }

    /// Nothing is written after `bytes` more, as on a full disk.
    #[doc(hidden)]
    pub fn takes_at_most(&self, bytes: u64) {
        self.0.store.takes_at_most(bytes);
    }

    /// These files of the disc are there now.
    fn came(&self, files: &[Want]) -> Result<()> {
        let queue = {
            let mut now = self.now();
            let left = now.queue.left.len();
            now.queue.left.retain(|name| {
                let path = format!("maps/{name}.map");
                !files.iter().any(|f| f.path.eq_ignore_ascii_case(&path))
            });
            if now.queue.left.len() == left {
                return Ok(());
            }
            now.queue.clone()
        };
        self.0.store.keep_queue(&queue)
    }

    fn log(&self, mut from: u64, writes: &mut Writes) -> Result<()> {
        while !self.0.unpaired.load(Ordering::Relaxed) {
            let lines = self.0.tail.after(from, Duration::from_secs(5));
            for line in &lines {
                say(writes, line)?;
                from = line.n + 1;
            }
            // A line nobody reads finds out that nobody is there.
            if lines.is_empty() {
                writes.write_all(b"\n")?;
                writes.flush()?;
            }
        }
        Ok(())
    }
}

fn no(e: &anyhow::Error) -> Answer {
    Answer::No {
        why: format!("{e:#}"),
    }
}

/// The blocks of one file. `left` hears how many bytes are still to come. A
/// disk with no room is answered at once: the computer stops when it hears it,
/// and what it sent until then is read and not kept.
fn take(
    mut part: crate::store::Part,
    reads: &mut impl BufRead,
    writes: &mut Writes,
    refuses: impl Fn(&anyhow::Error) -> Answer,
    left: impl Fn(u64),
) -> Result<()> {
    let needs = part.needs.clone();
    let made_in = part.at().to_owned();
    left(part.to_come());
    say(
        writes,
        &Answer::Needs {
            blocks: needs.clone(),
        },
    )?;
    let mut bytes = Vec::new();
    // A block that is refused does not stop the others from being read, or
    // what follows them would be taken for a line.
    let mut wrong = None;
    let mut full = false;
    for _ in &needs {
        // A sender can stop at a block boundary and leave the partial file.
        if reads.fill_buf()?.is_empty() {
            return Ok(());
        }
        let [n, len] = [read_array::<4>(reads)?, read_array::<4>(reads)?].map(u32::from_le_bytes);
        let packed = len & parts::PACKED != 0;
        let len = len & !parts::PACKED;
        ensure!(u64::from(len) <= parts::BLOCK, "a block that is too long");
        bytes.resize(len as usize, 0);
        reads.read_exact(&mut bytes)?;
        if full {
            continue;
        }
        let took = if packed {
            let block = parts::unpack(&bytes).context("a block came damaged");
            block.and_then(|block| part.take(n, &block))
        } else {
            part.take(n, &bytes)
        };
        match took {
            Err(e) if is_full(&e) => {
                full = true;
                // A part of a file is of no use, and the game needs room.
                let _ = fs::remove_file(&made_in);
                say(writes, &refuses(&e))?;
                continue;
            }
            Err(e) => _ = wrong.get_or_insert(e),
            Ok(()) => {}
        }
        left(part.to_come());
    }
    if full {
        return Ok(());
    }
    let done = wrong.map_or_else(|| part.finish(), Err);
    if done.as_ref().is_err_and(is_full) {
        let _ = fs::remove_file(&made_in);
    }
    say(
        writes,
        &done.map_or_else(|e| refuses(&e), |()| Answer::Done),
    )
}

fn send(file: File, size: u64, writes: &mut Writes) -> Result<()> {
    let mut left = file.take(size);
    let sent = io::copy(&mut left, writes)?;
    // The size was said: a file that got shorter ends the connection.
    ensure!(sent == size, "the file changed while it was read");
    writes.flush()?;
    Ok(())
}

/// The game's agent and the computer, until either is done.
fn both(
    mut reads: BufReader<Reads>,
    mut writes: Writes,
    game: UnixStream,
    ends: &Ends,
) -> Result<()> {
    let mut to = game.try_clone()?;
    let mut from = game;
    let ends = ends.clone();
    let out = thread::Builder::new()
        .name("device-agent-out".into())
        .spawn(move || {
            let mut bytes = vec![0; 1 << 16];
            while let Ok(n) = from.read(&mut bytes) {
                if n == 0
                    || writes
                        .write_all(&bytes[..n])
                        .and_then(|()| writes.flush())
                        .is_err()
                {
                    break;
                }
            }
            writes.close();
            ends.end();
        })?;
    let _ = io::copy(&mut reads, &mut to);
    let _ = to.shutdown(Shutdown::Both);
    let _ = out.join();
    Ok(())
}

/// The free room and the size of the disk `at` is on, where the system tells
/// it: tvOS refuses apps the question.
fn room(at: &Path) -> Option<(u64, u64)> {
    let there = at
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or(Path::new("/"));
    let path = std::ffi::CString::new(there.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: all zeroes is a `statvfs`, which the call fills in.
    let mut disk: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a C string and a record that live through the call.
    if unsafe { libc::statvfs(path.as_ptr(), &mut disk) } != 0 {
        return None;
    }
    let block = disk.f_frsize as u64;
    let whole = disk.f_blocks as u64 * block;
    (whole > 0).then_some((disk.f_bavail as u64 * block, whole))
}

/// This device's addresses: those of a network first, then the ones only its
/// cable has. Loopback is none.
fn addresses() -> Vec<IpAddr> {
    let mut first = std::ptr::null_mut();
    // SAFETY: the list is made by the call and freed below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = first;
    // SAFETY: each entry is one of the list, which lives until it is freed;
    // an address is read as the kind it says it is.
    unsafe {
        while let Some(entry) = at.as_ref() {
            at = entry.ifa_next;
            let Some(address) = entry.ifa_addr.as_ref() else {
                continue;
            };
            let ip: IpAddr = match i32::from(address.sa_family) {
                libc::AF_INET => {
                    let v4 = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                    Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr)).into()
                }
                libc::AF_INET6 => {
                    let v6 = entry.ifa_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                    Ipv6Addr::from(v6.sin6_addr.s6_addr).into()
                }
                _ => continue,
            };
            // One of a single link needs the computer's own name for it.
            let link = matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local());
            if !ip.is_loopback() && !ip.is_unspecified() && !link {
                out.push(ip);
            }
        }
        libc::freeifaddrs(first);
    }
    out.sort_by_key(|ip: &IpAddr| ip.is_ipv6());
    out.dedup();
    out
}
