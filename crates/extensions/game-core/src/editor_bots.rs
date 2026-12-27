//! Bots by request: `bots.add` and `bots.remove` on a running game, and
//! Studio's own game with bots (`h2 play --editor --bots N
//! [--bot-difficulty X]`, docs/apps/studio/game-view.md, "Bots").
//!
//! Every bot is a phantom peer (docs/live/bots/bots.md, "1. Decision"): a
//! Clanker brain put on the books of [`bots::phantom::global`], which
//! seats it in the lobby or game this console hosts, as it seats the
//! Clankers page's bots. A local controller seat is a person's, never a
//! bot's.
//!
//! - [`Seater`] keeps the bots it seated: each a [`bots::Brain`] named
//!   from the host's roster draw (`live_proto::bots::names`), its
//!   personality the stable hash of that name
//!   (`Brain::with_name_profile`), its skill the difficulty's
//!   (`crate::clankers::skill`, Mixed in turn). Its xuids are host-made
//!   (`live_proto::bots::local_xuid`) from [`XUID_BASE`] up, apart from the
//!   Clankers page's.
//! - [`Look`] is a bot's own numbers and name, for a clanker trained in
//!   Studio (docs/apps/studio/design/training.md).
//! - [`hosts_game`] is `bots.add`'s gate: a multiplayer game or pregame
//!   lobby this console hosts on a distributed session (System Link or
//!   Xbox Live), or the game or lobby of a co-op campaign it hosts
//!   (docs/live/coop/live-coop-clankers.md). A level boot's local game,
//!   Split Screen, a campaign played alone and a game another console
//!   hosts are refused, with why.
//! - [`host`] is the editor-mode game with bots: a System Link lobby on
//!   loopback XNet, as `h2 sim`'s host opens one, in place of the level
//!   boot's local game, with controller 0's profile ([`profile`]) seated
//!   beside the bots.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use agent::Access;
use agent_proto::bot_seats::{self, AddParams, RemoveParams, Seated, SeatsResult};
use agent_proto::{RpcError, code};
use bots::mind::Skill;
use bots::phantom::session::{self, NotNow};
use bots::phantom::{Identity, MAX_PHANTOMS, PhantomHandle, Phantoms};
use guest_layout::memory::GuestMemory;

pub mod host;
mod local_incursion;
pub(crate) use local_incursion::install_local_round_policy;
pub use local_incursion::local_incursion_team;
pub mod profile;
#[cfg(test)]
mod tests;

/// The first xuid number of this module's bots (`local_xuid(XUID_BASE +
/// n)`): the Clankers page's are 1 to 15.
pub const XUID_BASE: u32 = 0x100;

/// Halo 2's team indices: 0 red to 7.
pub const TEAMS: u8 = 8;

/// How well the bots play: the Clankers page's Difficulty
/// (`crate::clankers::DIFFICULTY`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Difficulty {
    Easy,
    #[default]
    Normal,
    Heroic,
    Legendary,
    /// Normal, Heroic and Easy in turn.
    Mixed,
}

impl Difficulty {
    pub const ALL: [Difficulty; 5] = [
        Difficulty::Easy,
        Difficulty::Normal,
        Difficulty::Heroic,
        Difficulty::Legendary,
        Difficulty::Mixed,
    ];

    /// The flag's and the wire's name.
    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => "easy",
            Difficulty::Normal => "normal",
            Difficulty::Heroic => "heroic",
            Difficulty::Legendary => "legendary",
            Difficulty::Mixed => "mixed",
        }
    }

    /// What a menu shows.
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Normal => "Normal",
            Difficulty::Heroic => "Heroic",
            Difficulty::Legendary => "Legendary",
            Difficulty::Mixed => "Mixed",
        }
    }

    pub fn parse(s: &str) -> Result<Difficulty, String> {
        let s = s.trim();
        Difficulty::ALL
            .into_iter()
            .find(|d| d.name().eq_ignore_ascii_case(s))
            .ok_or_else(|| {
                format!("difficulty {s:?}: easy, normal, heroic, legendary or mixed")
            })
    }

    /// The Clankers page's value for it (`crate::clankers::DIFFICULTY`).
    fn value(self) -> i64 {
        match self {
            Difficulty::Easy => 0,
            Difficulty::Normal => 1,
            Difficulty::Heroic => 2,
            Difficulty::Legendary => 3,
            Difficulty::Mixed => crate::clankers::MIXED,
        }
    }
}

/// What Studio's own game was started with (`h2 play --editor --bots N`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// 1 to 15 from the CLI. Incursion starts with no phantoms.
    pub count: u8,
    pub difficulty: Difficulty,
}

impl Request {
    pub fn new(count: u8, difficulty: Difficulty) -> Result<Request, String> {
        check_count(count)?;
        Ok(Request { count, difficulty })
    }
}

fn check_count(count: u8) -> Result<(), String> {
    if (1..=MAX_PHANTOMS as u8).contains(&count) {
        Ok(())
    } else {
        Err(format!("a bot count is 1 to {MAX_PHANTOMS}, not {count}"))
    }
}

static REQUESTED: OnceLock<Request> = OnceLock::new();

/// `h2 play --editor --bots N` asks for its game, before the boot: the
/// boot then hosts the level as a System Link lobby ([`host`]) and seats
/// these.
pub fn request(r: Request) -> Result<(), String> {
    REQUESTED
        .set(r)
        .map_err(|_| "the editor game's bots were already asked for".to_owned())
}

/// A private System Link host with controller zero alone at the start.
/// Only Incursion asks for this. The public --bots count stays 1 to 15.
pub fn request_incursion() -> Result<(), String> {
    request(Request { count: 0, difficulty: Difficulty::Normal })
}

/// What [`request`] asked for, if anything.
pub fn requested() -> Option<Request> {
    REQUESTED.get().copied()
}

/// The Mixed-difficulty slot of the `n`th bot (1 to 3 in turn), as the
/// Clankers page counts them.
fn mixed_slot(n: usize) -> u8 {
    (n.saturating_sub(1) % 3 + 1) as u8
}

pub fn skill_name(s: Skill) -> &'static str {
    match s {
        Skill::Easy => "easy",
        Skill::Normal => "normal",
        Skill::Heroic => "heroic",
        Skill::Legendary => "legendary",
    }
}

#[derive(Clone, Debug)]
struct Own {
    handle: PhantomHandle,
    name: String,
    skill: Skill,
    team: Option<u8>,
}

impl Own {
    fn seated(&self) -> Seated {
        Seated {
            handle: self.handle.0,
            name: self.name.clone(),
            skill: skill_name(self.skill).to_owned(),
            team: self.team,
        }
    }
}

/// What a bot is beside its skill.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// The numbers it plays by, over its skill's.
    pub tuning: Option<bots::tuning::Tuning>,
    /// The first's gamertag; the others have it with a number after it.
    pub name: Option<String>,
}

/// The most characters of a [`Look`]'s name: two more hold the number, and
/// the System Link roster keeps one of its 15 for the bot glyph.
const NAME_MAX: usize = 12;

impl Look {
    /// `bots.add`'s `tuning` and `name`, and the difficulty the tuning names.
    fn read(tuning: Option<serde_json::Value>, name: Option<String>) -> Result<(Look, Option<Difficulty>), String> {
        let mut skill = None;
        let tuning = match tuning {
            None => None,
            Some(v) => {
                let p: sim_bench::config::BotParams = serde_json::from_value(v).map_err(|e| format!("tuning: {e}"))?;
                let why = p.problems("tuning");
                if !why.is_empty() {
                    return Err(why.join("; "));
                }
                skill = p.skill.as_deref().map(Difficulty::parse).transpose()?;
                Some(crate::sim_glue::tuning(&p))
            }
        };
        let name = name.map(|n| n.trim().to_owned());
        if let Some(n) = &name
            && !((1..=NAME_MAX).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '))
        {
            return Err(format!("name {n:?}: 1 to {NAME_MAX} letters, digits and spaces"));
        }
        Ok((Look { tuning, name }, skill))
    }

    /// The gamertag of its `nth` bot, from 0: the first of the name and a
    /// number that no phantom has.
    fn tag(&self, nth: usize, used: &[String]) -> Option<String> {
        let name = self.name.as_deref()?;
        let free = |t: &String| !used.iter().any(|u| u.eq_ignore_ascii_case(t));
        let numbered = (nth.max(1) + 1..100).map(|i| format!("{name}{i}"));
        (nth == 0).then(|| name.to_owned()).into_iter().chain(numbered).find(free)
    }
}

/// The bots seated by request, over a phantom registry.
pub struct Seater {
    phantoms: Phantoms,
    seed: u64,
    /// The host's roster draw: the names tried first, in order.
    names: Vec<String>,
    own: Mutex<Vec<Own>>,
    /// The next bot's number, from 1: its xuid and its brain's seed.
    next: AtomicU32,
}

impl Seater {
    pub fn new(phantoms: Phantoms, seed: u64) -> Seater {
        Seater {
            phantoms,
            seed,
            names: live_proto::bots::names::Draw::new(seed).local_roster(),
            own: Mutex::new(Vec::new()),
            next: AtomicU32::new(1),
        }
    }

    fn own(&self) -> std::sync::MutexGuard<'_, Vec<Own>> {
        self.own.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A gamertag no phantom has: the roster's next, else a fresh draw
    /// (14 units at most: the System Link roster keeps one for the bot
    /// glyph).
    fn name(&self, n: u32, used: &[String]) -> Option<String> {
        let free = |t: &str| !used.iter().any(|u| u.eq_ignore_ascii_case(t));
        if let Some(t) = self.names.iter().find(|t| free(t)) {
            return Some(t.clone());
        }
        let mut draw = live_proto::bots::names::Draw::new(self.seed ^ u64::from(n).rotate_left(32));
        (0..64)
            .map(|attempt| draw.gamertag(attempt).to_string())
            .find(|t| t.len() <= 14 && free(t))
    }

    /// Seats `count` Clankers at `difficulty`, on `team` (none: the host
    /// balances them). They are on the books at once and join the hosted
    /// lobby or game on the game thread. The bots it seated, or why none
    /// or not all could be.
    pub fn add(
        &self,
        count: u8,
        difficulty: Difficulty,
        team: Option<u8>,
    ) -> Result<Vec<Seated>, String> {
        self.add_like(count, difficulty, team, &Look::default())
    }

    /// [`Self::add`], each playing and named as `look` says.
    pub fn add_like(
        &self,
        count: u8,
        difficulty: Difficulty,
        team: Option<u8>,
        look: &Look,
    ) -> Result<Vec<Seated>, String> {
        check_count(count)?;
        if let Some(t) = team.filter(|t| *t >= TEAMS) {
            return Err(format!("team {t}: a team is 0 to {}", TEAMS - 1));
        }
        let listed = self.phantoms.list();
        let room = MAX_PHANTOMS.saturating_sub(listed.len());
        if usize::from(count) > room {
            return Err(format!(
                "room for {room} more bots: {} of {MAX_PHANTOMS} phantom seats are taken",
                listed.len()
            ));
        }
        let mut used: Vec<String> = listed.into_iter().map(|p| p.identity.gamertag).collect();
        let mut own = self.own();
        let mut out = Vec::new();
        for nth in 0..usize::from(count) {
            let n = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(name) = look.tag(nth, &used).or_else(|| self.name(n, &used)) else {
                return Err(format!("{} seated, then no free bot name", out.len()));
            };
            let skill = crate::clankers::skill(difficulty.value(), mixed_slot(own.len() + 1));
            let mut brain =
                bots::Brain::new(skill, self.seed ^ u64::from(n)).with_name_profile(&name);
            if let Some(t) = look.tuning {
                brain = brain.with_tuning(t);
            }
            let identity = Identity {
                xuid: live_proto::bots::local_xuid(XUID_BASE + n).0,
                gamertag: name.clone(),
            };
            let handle = self
                .phantoms
                .add(identity, team, Box::new(brain))
                .map_err(|e| format!("{} seated, then {name}: {e}", out.len()))?;
            used.push(name.clone());
            let o = Own { handle, name, skill, team };
            out.push(o.seated());
            own.push(o);
        }
        Ok(out)
    }

    /// Takes off the bots `which` names, of those [`Seater::add`] seated.
    pub fn remove(&self, which: &RemoveParams) -> Result<Vec<Seated>, String> {
        let picked = [which.all, which.count.is_some(), !which.bots.is_empty()]
            .iter()
            .filter(|b| **b)
            .count();
        if picked != 1 {
            return Err("name one of all, count or bots".into());
        }
        self.forget_gone();
        let mut own = self.own();
        let take: Vec<usize> = if which.all {
            (0..own.len()).collect()
        } else if let Some(n) = which.count {
            let n = usize::from(n);
            if n == 0 || n > own.len() {
                return Err(format!("count {n}: {} bots are seated by bots.add", own.len()));
            }
            (own.len() - n..own.len()).collect()
        } else {
            let mut take = Vec::new();
            for b in &which.bots {
                let at = own
                    .iter()
                    .position(|o| o.name.eq_ignore_ascii_case(b.trim()) || o.handle.0.to_string() == b.trim())
                    .ok_or_else(|| format!("no bot {b:?} seated by bots.add"))?;
                if !take.contains(&at) {
                    take.push(at);
                }
            }
            take.sort_unstable();
            take
        };
        let mut out = Vec::new();
        for at in take.into_iter().rev() {
            let o = own.remove(at);
            // One the game already took off is gone all the same.
            match self.phantoms.remove(o.handle) {
                Ok(()) | Err(bots::phantom::Error::NoSuchPhantom(_)) => {}
                Err(e) => return Err(format!("{}: {e}", o.name)),
            }
            out.push(o.seated());
        }
        out.reverse();
        Ok(out)
    }

    /// Forgets bots the registry no longer lists (taken off elsewhere).
    fn forget_gone(&self) {
        let listed: Vec<PhantomHandle> = self.phantoms.list().iter().map(|p| p.handle).collect();
        self.own().retain(|o| listed.contains(&o.handle));
    }

    /// Every bot [`Seater::add`] seated that is still on the books.
    pub fn seated(&self) -> Vec<Seated> {
        self.forget_gone();
        self.own().iter().map(Own::seated).collect()
    }
}

/// The process's seater, over [`bots::phantom::global`].
pub fn global() -> &'static Seater {
    static SEATER: OnceLock<Seater> = OnceLock::new();
    SEATER.get_or_init(|| {
        let seed = timeline::host_clock::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        Seater::new(bots::phantom::global().clone(), seed ^ 0xb075_5ea7)
    })
}

/// `bots.add`'s gate: a multiplayer game or a pregame lobby this console
/// hosts on a distributed session, or a co-op campaign's game or lobby
/// this console hosts on the synchronous one
/// (docs/live/coop/live-coop-clankers.md), else why not.
pub fn hosts_game(m: &dyn GuestMemory) -> Result<(), String> {
    admit(
        session::coop_session(m).or_else(|_| session::host_session(m)),
        session::coop_lobby(m).or_else(|_| session::host_lobby(m)),
    )
}

/// [`hosts_game`] from the two checks: the running game's host session,
/// and the pregame lobby's. Each takes a multiplayer's or a co-op
/// campaign's.
pub fn admit(game: Result<u32, NotNow>, lobby: Result<u32, NotNow>) -> Result<(), String> {
    let why = match (game, lobby) {
        (Ok(_), _) | (_, Ok(_)) => return Ok(()),
        (Err(NotNow::NotHost(why)), _) | (_, Err(NotNow::NotHost(why))) => why,
        (Err(NotNow::Full), _) | (_, Err(NotNow::Full)) => "the session has no room".into(),
        (Err(NotNow::Wait), Err(NotNow::Wait)) => {
            "no multiplayer game or pregame lobby is running".into()
        }
    };
    Err(format!(
        "bots join a multiplayer game or lobby this console hosts (System Link or Xbox Live), or a \
         co-op campaign it hosts: {why}"
    ))
}

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}

fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}

fn params<T: serde::de::DeserializeOwned>(v: serde_json::Value, method: &str) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(|e| invalid(format!("{method}: {e}")))
}

fn reply(changed: Vec<Seated>, seater: &Seater) -> Result<serde_json::Value, RpcError> {
    serde_json::to_value(SeatsResult { changed, seated: seater.seated() })
        .map_err(|e| unavailable(e.to_string()))
}

/// [`add_methods`]'s `bots.add`, over `seater` and the gate's answer.
pub fn add_call(
    v: serde_json::Value,
    gate: Result<(), String>,
    seater: &Seater,
) -> Result<serde_json::Value, RpcError> {
    let p: AddParams = params(v, bot_seats::ADD)?;
    let difficulty = p
        .difficulty
        .as_deref()
        .map(Difficulty::parse)
        .transpose()
        .map_err(invalid)?;
    let (look, tuned) = Look::read(p.tuning, p.name).map_err(invalid)?;
    let difficulty = difficulty.or(tuned).unwrap_or_default();
    check_count(p.count).map_err(invalid)?;
    if let Some(t) = p.team.filter(|t| *t >= TEAMS) {
        return Err(invalid(format!("team {t}: a team is 0 to {}", TEAMS - 1)));
    }
    gate.map_err(unavailable)?;
    let changed = seater.add_like(p.count, difficulty, p.team, &look).map_err(unavailable)?;
    reply(changed, seater)
}

/// [`add_methods`]'s `bots.remove`.
pub fn remove_call(v: serde_json::Value, seater: &Seater) -> Result<serde_json::Value, RpcError> {
    let p: RemoveParams = params(v, bot_seats::REMOVE)?;
    let changed = seater.remove(&p).map_err(invalid)?;
    reply(changed, seater)
}

/// Registers `bots.add` and `bots.remove` (docs/extensions/agent/agent-api-sim.md,
/// "Seating bots").
pub fn add_methods(agent: &agent::Agent) {
    agent.add_game_method(bot_seats::ADD, Access::Act, |v, ctx| {
        let gate = ctx.read_guest(hosts_game)?;
        add_call(v, gate, global())
    });
    agent.add_game_method(bot_seats::REMOVE, Access::Act, |v, _| remove_call(v, global()));
}
