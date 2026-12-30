//! The maps that a person's computer still sends to a game that runs
//! already (docs/apps/device-play/device-play.md, "What the game waits for").
//!
//! The app that has the link tells what is on its way ([`tell`]) and asks what
//! the game wants of it ([`wants`]). Both are in this process: there is no
//! file and no socket. In any other game nobody tells, and everything here
//! answers that nothing is missing.
//!
//! What the game does with it:
//!
//! - The copy machine holds before it opens a level that lacks something
//!   ([`holds`]), so the menu's loading widget or the loading screen waits.
//!   The level the person waits for is asked for first.
//! - The files that levels have in common are never held: the game asks for
//!   them ahead of time, and a held one would keep every level out. It gives
//!   up on a file after three tries, so what has arrived since is taken off
//!   its list of those ([`arrived`]).
//! - The lobby refuses Start Game for a level that lacks something
//!   (`crate::lobby_mode::start_refusal`).
//! - Nothing goes over while a match or a level is played ([`plays`]).
//! - The main menu has a small panel of what is still to come ([`panel`]),
//!   which the native renderer draws (`hud_overlay/maps_coming.rs` in
//!   `game-render`).
//!
//! All of it is about this device, not about the game: a snapshot has none of
//! it, and one that is loaded finds the maps as they are here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;

/// A level and the maps it can't open without, itself among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    pub name: String,
    pub needs: Vec<String>,
}

/// The file that is on its way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// A map's name, or the file's own where it is none.
    pub name: String,
    /// The same as the person knows it: `Outskirts`.
    pub title: String,
    pub came: u64,
    pub all: u64,
}

/// What the app says is on its way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coming {
    /// The computer is there, and sends when it may.
    pub comes: bool,
    /// The maps that are not here, in the order they come.
    pub left: Vec<String>,
    /// Every level a person can pick, here or not.
    pub levels: Vec<Level>,
    /// The device has no room for the rest: how many bytes of files it holds.
    pub full: Option<u64>,
    pub now: Option<Now>,
}

impl Coming {
    fn waits(&self, level: &Level) -> bool {
        level.needs.iter().any(|n| self.left.contains(n))
    }

    /// Whether `name` is a level that lacks something.
    pub fn lacks(&self, name: &str) -> bool {
        self.levels
            .iter()
            .any(|l| l.name.eq_ignore_ascii_case(name) && self.waits(l))
    }

    /// How many levels can be played.
    pub fn ready(&self) -> usize {
        self.levels.iter().filter(|l| !self.waits(l)).count()
    }
}

/// `41 MB`, `7.2 GB`.
fn size_words(bytes: u64) -> String {
    if bytes < 1_000_000_000 {
        return format!("{} MB", bytes / 1_000_000);
    }
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// What the main menu says of the maps that are still to come.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub title: &'static str,
    /// The one that comes, or what to do for it.
    pub now: String,
    /// How much of that one is here.
    pub share: Option<f32>,
    pub count: String,
}

impl Coming {
    fn panel(&self) -> Panel {
        let count = format!("{} of {} maps are here", self.ready(), self.levels.len());
        if let Some(held) = self.full {
            return Panel {
                title: "This device is full",
                now: format!("It stopped at {}", size_words(held)),
                share: None,
                count,
            };
        }
        if !self.comes {
            return Panel {
                title: "Some maps are not here yet",
                now: "Press Play in ick to go on".to_owned(),
                share: None,
                count,
            };
        }
        let share = self.now.as_ref().filter(|now| now.all > 0);
        let share = share.map(|now| (now.came as f32 / now.all as f32).clamp(0.0, 1.0));
        let now = match (&self.now, share) {
            (Some(now), Some(_)) => format!("{}, {}%", now.title, now.came * 100 / now.all),
            _ => "The next one comes soon".to_owned(),
        };
        Panel {
            title: "These maps are still downloading",
            now,
            share,
            count,
        }
    }
}

/// What the game wants of whoever sends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    /// A match or a level is played.
    pub plays: bool,
    /// The levels the person waits for, the last one last.
    pub picked: Vec<String>,
}

#[derive(Default)]
struct State {
    coming: Coming,
    wants: Wants,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// An app has told something.
static LINKED: AtomicBool = AtomicBool::new(false);
/// Something is not here. Read before the lock, on every frame.
static ON: AtomicBool = AtomicBool::new(false);
/// Something arrived that the game may have given up on.
static ARRIVED: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether an app tells what comes at all: a computer may send to this game.
pub fn linked() -> bool {
    LINKED.load(Ordering::Relaxed)
}

/// Whether any map is still to come.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// What the app knows, a few times a second.
pub fn tell(coming: Coming) {
    LINKED.store(true, Ordering::Relaxed);
    let mut state = state();
    let state = state.get_or_insert_default();
    if state.coming.left.iter().any(|m| !coming.left.contains(m)) {
        ARRIVED.store(true, Ordering::Relaxed);
    }
    state.wants.picked.retain(|m| coming.lacks(m));
    ON.store(!coming.left.is_empty(), Ordering::Relaxed);
    state.coming = coming;
}

/// What the game wants now.
pub fn wants() -> Wants {
    state()
        .as_ref()
        .map(|s| s.wants.clone())
        .unwrap_or_default()
}

/// What is on its way, when something is.
pub fn coming() -> Option<Coming> {
    if !on() {
        return None;
    }
    state().as_ref().map(|s| s.coming.clone())
}

/// What the panel in the main menu says, while a map is still to come and
/// nothing is played.
pub fn panel() -> Option<Panel> {
    if !on() {
        return None;
    }
    let state = state();
    let state = state.as_ref().filter(|s| !s.wants.plays)?;
    Some(state.coming.panel())
}

/// The main menu has the panel in the frame that was drawn last.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// The renderer drew the panel in this frame, or did not.
pub fn drew(shown: bool) {
    SHOWN.store(shown, Ordering::Relaxed);
}

/// Everything here, as `game.coming` answers it.
pub fn answer() -> agent_proto::game_load::Coming {
    let state = state();
    let mut out = agent_proto::game_load::Coming {
        linked: linked(),
        shown: SHOWN.load(Ordering::Relaxed),
        ..Default::default()
    };
    let Some(State { coming, wants }) = state.as_ref() else {
        return out;
    };
    out.comes = coming.comes;
    out.ready = coming.ready();
    out.levels = coming.levels.len();
    out.left.clone_from(&coming.left);
    out.full = coming.full;
    out.now = coming.now.as_ref().map(|now| agent_proto::game_load::Now {
        name: now.name.clone(),
        came: now.came,
        all: now.all,
    });
    out.plays = wants.plays;
    out.picked.clone_from(&wants.picked);
    out
}

/// A match or a level is played, or no longer.
pub fn plays(plays: bool) {
    let mut state = state();
    if let Some(state) = state.as_mut() {
        state.wants.plays = plays;
    }
}

/// The person waits for `level`.
fn pick(state: &mut State, level: &str) {
    let picked = &mut state.wants.picked;
    if picked.last().is_some_and(|last| last == level) {
        return;
    }
    picked.retain(|p| p != level);
    picked.push(level.to_owned());
}

/// Whether the level `name` lacks something, and whether that is on its way.
/// The person picked it, so it goes before the others.
pub fn refused(name: &str) -> Option<bool> {
    if !on() {
        return None;
    }
    let mut state = state();
    let state = state.as_mut()?;
    if !state.coming.lacks(name) {
        return None;
    }
    pick(state, &name.to_ascii_lowercase());
    Some(state.coming.comes)
}

/// The name of the map at the guest path `path` (`d:\maps\lockout.map`).
fn name_of(path: &str) -> Option<String> {
    let name = path.rsplit('\\').next()?.to_ascii_lowercase();
    name.strip_suffix(".map").map(str::to_owned)
}

/// Whether the copy machine waits before it opens `path`, at priority
/// `priority` ([`crate::map_copy`]). A copy that nobody waits for yet, which
/// the game makes at priority 0, moves nothing to the front.
pub fn holds(path: &str, priority: u32) -> bool {
    if !on() {
        return false;
    }
    let Some(name) = name_of(path) else {
        return false;
    };
    let mut state = state();
    let Some(state) = state.as_mut().filter(|s| s.coming.lacks(&name)) else {
        return false;
    };
    if priority > 0 {
        pick(state, &name);
    }
    true
}

/// The files whose copy failed: eight of `0x108` bytes, the path first and how
/// often it failed at `+0x104`. After three times the map cache's status
/// `0x213f10` says 4, and nobody asks for that map again (`0x214060` finds
/// one, `0x214100` adds one, `0x2141b0` clears one).
const FAILED: u32 = 0x0055_acac;
const FAILED_SIZE: u32 = 0x108;
const FAILED_MOST: u32 = 8;
const FAILED_PATH: usize = 0x100;

/// Takes the maps that are here now off the game's list of those it gave up
/// on, as its own `0x2141b0` does after a copy that went well.
pub fn arrived(m: &mut dyn GuestMemory) {
    if !ARRIVED.swap(false, Ordering::Relaxed) {
        return;
    }
    let state = state();
    let Some(state) = state.as_ref() else {
        return;
    };
    for entry in (0..FAILED_MOST).map(|i| FAILED + i * FAILED_SIZE) {
        let mut path = [0u8; FAILED_PATH];
        if m.read(entry, &mut path).is_err() || path[0] == 0 {
            continue;
        }
        let end = path.iter().position(|&c| c == 0).unwrap_or(FAILED_PATH);
        let name = std::str::from_utf8(&path[..end]).ok().and_then(name_of);
        if name.is_none_or(|n| state.coming.left.contains(&n)) {
            continue;
        }
        if let Err(e) = m.write(entry, &[0; FAILED_SIZE as usize]) {
            logging::warn!(target: "maps_coming", "a map that came: {e:?}");
        }
    }
}

/// `H2_MAPS_COMING=DISC=zanzibar,lockout`: a computer that sends these levels
/// to the disc folder DISC, played by whoever puts the files there. A game on
/// this machine then shows what one on a device does.
pub const REHEARSAL: &str = "H2_MAPS_COMING";

/// The multiplayer levels' own shared map.
const SHARED: &str = "shared";

/// What is still to come of `levels` to the disc in `disc`.
fn rehearsed(disc: &std::path::Path, levels: &[String]) -> Coming {
    let maps = disc.join("maps");
    let part = |name: &str| std::fs::metadata(maps.join(format!("{name}.map.new"))).map_or(0, |m| m.len());
    let named = std::iter::once(SHARED).chain(levels.iter().map(String::as_str));
    let left: Vec<String> = named.filter(|n| !maps.join(format!("{n}.map")).is_file()).map(str::to_owned).collect();
    let now = left.iter().find(|n| part(n) > 0).map(|name| Now {
        name: name.clone(),
        title: name.clone(),
        came: part(name),
        all: part(name).max(50_000_000),
    });
    let level = |name: &String| Level { name: name.clone(), needs: vec![SHARED.to_owned(), name.clone()] };
    Coming { comes: true, left, levels: levels.iter().map(level).collect(), full: None, now }
}

/// Plays the computer that [`REHEARSAL`] asks for, once.
pub(crate) fn rehearse() {
    static BEGUN: AtomicBool = AtomicBool::new(false);
    let Ok(asked) = std::env::var(REHEARSAL) else {
        return;
    };
    if BEGUN.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some((disc, levels)) = asked.rsplit_once('=') else {
        logging::warn!(target: "maps_coming", "{REHEARSAL}={asked}: it is DISC=LEVEL,LEVEL");
        return;
    };
    let disc = std::path::PathBuf::from(disc);
    let levels: Vec<String> = levels.split(',').map(|l| l.trim().to_ascii_lowercase()).collect();
    tell(rehearsed(&disc, &levels));
    let told = std::thread::Builder::new().name("maps-coming".into()).spawn(move || {
        while on() {
            std::thread::sleep(std::time::Duration::from_millis(250));
            tell(rehearsed(&disc, &levels));
        }
    });
    if let Err(why) = told {
        logging::warn!(target: "maps_coming", "{REHEARSAL}: {why}");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// One test at a time has the state.
    static ONE: Mutex<()> = Mutex::new(());

    /// Nobody told anything, until this goes.
    pub(crate) struct Alone(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for Alone {
        fn drop(&mut self) {
            clear();
        }
    }

    fn clear() {
        *state() = None;
        LINKED.store(false, Ordering::Relaxed);
        ON.store(false, Ordering::Relaxed);
        ARRIVED.store(false, Ordering::Relaxed);
        SHOWN.store(false, Ordering::Relaxed);
    }

    pub(crate) fn alone() -> Alone {
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        Alone(one)
    }

    pub(crate) fn coming(left: &[&str]) -> Coming {
        let level = |name: &str, needs: &[&str]| Level {
            name: name.into(),
            needs: needs
                .iter()
                .chain(&[name])
                .map(|n| (*n).to_owned())
                .collect(),
        };
        Coming {
            comes: true,
            left: left.iter().map(|n| (*n).to_owned()).collect(),
            levels: vec![
                level("lockout", &["shared"]),
                level("zanzibar", &["shared"]),
                level("03a_oldmombasa", &["shared", "single_player_shared"]),
            ],
            full: None,
            now: None,
        }
    }

    #[test]
    fn a_game_nobody_sends_to_lacks_nothing() {
        let _alone = alone();
        assert!(!linked() && !on() && super::coming().is_none());
        assert!(!holds("d:\\maps\\lockout.map", 1));
        assert_eq!(refused("lockout"), None);
        plays(true);
        assert_eq!(wants(), Wants::default());
    }

    #[test]
    fn the_menu_says_what_comes_and_how_much_is_here() {
        let _alone = alone();
        assert_eq!(panel(), None, "nobody sends to this game");
        assert_eq!(answer(), Default::default());
        let mut of = coming(&["zanzibar", "single_player_shared"]);
        tell(of.clone());
        assert_eq!(panel().unwrap().now, "The next one comes soon");
        of.now = Some(Now {
            name: "zanzibar".into(),
            title: "Zanzibar".into(),
            came: 41,
            all: 100,
        });
        tell(of.clone());
        let said = panel().unwrap();
        assert_eq!(said.title, "These maps are still downloading");
        assert_eq!(
            (said.now.as_str(), said.share),
            ("Zanzibar, 41%", Some(0.41))
        );
        assert_eq!(said.count, "1 of 3 maps are here");
        drew(true);
        let read = answer();
        assert!(read.linked && read.comes && read.shown && !read.plays);
        assert_eq!((read.ready, read.levels), (1, 3));
        assert_eq!(read.now.unwrap().came, 41);

        plays(true);
        assert_eq!(panel(), None, "not over a match");
        plays(false);
        of.comes = false;
        tell(of.clone());
        assert_eq!(panel().unwrap().now, "Press Play in ick to go on");
        of.full = Some(2_140_000_000);
        tell(of);
        let said = panel().unwrap();
        assert_eq!(said.title, "This device is full");
        assert_eq!(said.now, "It stopped at 2.1 GB");
        assert_eq!(said.count, "1 of 3 maps are here");
        assert_eq!(answer().full, Some(2_140_000_000));
        tell(coming(&[]));
        assert_eq!(panel(), None, "all of them are here");
    }

    #[test]
    fn a_level_waits_for_what_it_needs_and_is_asked_for() {
        let _alone = alone();
        tell(coming(&["zanzibar", "single_player_shared"]));
        assert_eq!(super::coming().unwrap().ready(), 1);
        assert!(!holds("d:\\maps\\Lockout.map", 1), "it is here");
        assert!(
            holds("d:\\maps\\03a_oldmombasa.map", 1),
            "what it needs is not"
        );
        assert!(
            !holds("d:\\maps\\single_player_shared.map", 5),
            "never what levels share"
        );
        assert!(holds("d:\\maps\\zanzibar.map", 0));
        assert_eq!(
            wants().picked,
            ["03a_oldmombasa"],
            "nobody waits for the last"
        );
        assert_eq!(refused("Zanzibar"), Some(true));
        assert_eq!(wants().picked, ["03a_oldmombasa", "zanzibar"]);
        assert!(holds("d:\\maps\\03a_oldmombasa.map", 2));
        assert_eq!(
            wants().picked,
            ["zanzibar", "03a_oldmombasa"],
            "the last pick is last"
        );
        tell(coming(&["single_player_shared"]));
        assert_eq!(
            wants().picked,
            ["03a_oldmombasa"],
            "what came is not asked for"
        );
        tell(coming(&[]));
        assert!(linked() && !on() && !holds("d:\\maps\\zanzibar.map", 1));
        assert_eq!(wants(), Wants::default());
    }

    #[test]
    fn the_game_tries_a_map_again_once_it_is_here() {
        let _alone = alone();
        let mut g = FakeGuest::new();
        g.put(FAILED, &[0u8; (FAILED_SIZE * FAILED_MOST) as usize]);
        let entry = |i: u32| FAILED + i * FAILED_SIZE;
        for (i, path) in ["d:\\maps\\shared.map", "d:\\maps\\single_player_shared.map"]
            .iter()
            .enumerate()
        {
            g.put(entry(i as u32), path.as_bytes());
            g.put_u32(entry(i as u32) + 0x104, 3);
        }
        tell(coming(&["shared", "single_player_shared"]));
        arrived(&mut g);
        assert_eq!(g.u32(entry(0) + 0x104).unwrap(), 3, "it is not here");
        tell(coming(&["single_player_shared"]));
        arrived(&mut g);
        assert_eq!(g.u32(entry(0) + 0x104).unwrap(), 0);
        assert_eq!(g.u8(entry(0)).unwrap(), 0);
        assert_eq!(g.u32(entry(1) + 0x104).unwrap(), 3);
        assert_eq!(g.u8(entry(1)).unwrap(), b'd');
    }

    #[test]
    fn a_rehearsal_says_what_the_disc_lacks() {
        let disc = std::env::temp_dir().join(format!("h2-maps-coming-{}", std::process::id()));
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        let put = |name: &str| std::fs::write(disc.join("maps").join(name), b"map").unwrap();
        let levels = ["zanzibar".to_owned(), "lockout".to_owned()];
        put("zanzibar.map");
        put("shared.map.new");
        let coming = rehearsed(&disc, &levels);
        assert_eq!(coming.left, ["shared", "lockout"]);
        assert_eq!((coming.ready(), coming.now.unwrap().name.as_str()), (0, "shared"));
        put("shared.map");
        assert_eq!(rehearsed(&disc, &levels).ready(), 1);
        std::fs::remove_dir_all(&disc).unwrap();
    }
}
