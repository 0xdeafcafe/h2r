//! The film of a match that is watched (docs/apps/studio/playtest.md,
//! "Watching a match"): everything of the level at every tick, out of the
//! state track `h2 sim` writes beside the trace when it is asked to. A thread
//! reads the part the World is at. A match that is still being played is
//! read as far as its film goes, a few seconds behind it.
//!
//! ```text
//!  match.h2film ─> state blocks of 5 s ─> Shots (two blocks in hand) ─> level.bodies
//!       ^ grows while the match is played: read on, its bots and kills gathered
//! ```

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ::level_view::wire::Body;
use film::file::FilmReader;
use film::state::{Event, Frame};
use sim_bench::spatial::{SAMPLE_EVERY, V3};

use crate::play::bodies::{NONE, Thing, bodies, matrix};

/// How often a film that grows is read on.
const AGAIN: Duration = Duration::from_secs(1);
/// How many times it is read on once the match has left its trace: the last
/// of the film is written after that.
const ENDING: u32 = 30;
/// How much of the trace is laid against the film, ticks.
const LAID: u32 = 300;
/// How far the two may be from where their first bots stand, ticks.
const EITHER_WAY: i64 = 300;
/// How far off the bots may be on average once they fit, world units.
const FITS: f32 = 0.1;

/// A player of a match at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Cast {
    pub player: u8,
    pub name: String,
    /// Below 0 in a match of each for itself.
    pub team: i8,
    /// What they control, [`NONE`] while they are dead.
    pub unit: u32,
    pub at: Option<V3>,
    /// The way they aim, radians.
    pub yaw: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Killed {
    pub killer: Option<u8>,
    pub victim: u8,
    pub place: Option<V3>,
}

/// One tick of the film.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub tick: u32,
    pub bodies: Vec<Body>,
    pub players: Vec<Cast>,
    pub kills: Vec<Killed>,
}

fn seat(id: u32) -> Option<u8> {
    (id != NONE).then(|| (id & 0xffff) as u8)
}

impl Shot {
    pub fn of(frame: Frame) -> Shot {
        let players = frame.players.iter().filter_map(|p| {
            let unit = frame.object(p.unit);
            let aim = unit.and_then(|o| o.unit).map_or([1.0, 0.0, 0.0], |u| u.aim);
            let at = unit.map(|o| if o.parent == NONE { o.transform.position } else { [o.sphere[0], o.sphere[1], o.sphere[2]] });
            Some(Cast { player: seat(p.id)?, name: p.name.clone(), team: p.team, unit: p.unit, at, yaw: aim[1].atan2(aim[0]) })
        });
        let players = players.collect();
        let kills = frame.events.iter().filter_map(|e| match e {
            Event::Kill { attacker, victim, position, .. } => Some(Killed { killer: seat(*attacker), victim: seat(*victim)?, place: *position }),
            _ => None,
        });
        let kills = kills.collect();
        let things = frame.objects.into_iter().map(|o| Thing {
            id: o.id,
            kind: o.kind,
            tag: o.tag,
            parent: o.parent,
            at: matrix(o.transform.position, o.transform.forward, o.transform.up, o.transform.scale),
            nodes: o.nodes.iter().map(|n| n.0).collect(),
            weapon: o.unit.map(|u| u.weapon),
        });
        Shot { tick: frame.tick, bodies: bodies(things.collect()), players, kills }
    }
}

/// Where a bot stood, out of the trace or the film.
pub type Stood = (u32, u8, V3);

/// How many ticks later the film has what the trace has: its ticks count
/// from the start of the game, the trace's from the start of the match. Of
/// the offsets around the first bot, the one whose bots are where the trace
/// says; `None` when none is.
pub fn fit(film: &[Stood], trace: &[Stood]) -> Option<i64> {
    let (first_film, first) = (film.first()?.0, trace.first()?.0);
    let at: BTreeMap<(i64, u8), V3> = film.iter().map(|(t, p, at)| ((i64::from(*t), *p), *at)).collect();
    let trace: Vec<&Stood> = trace.iter().take_while(|(t, ..)| t - first < LAID).collect();
    let off = |by: i64| {
        let far = trace.iter().filter_map(|(t, p, at_trace)| {
            let there = at.get(&(i64::from(*t) + by, *p))?;
            Some((0..3).map(|i| (there[i] - at_trace[i]).powi(2)).sum::<f32>().sqrt())
        });
        let (n, sum) = far.fold((0usize, 0.0), |(n, sum), d| (n + 1, sum + d));
        (n * 2 >= trace.len()).then(|| sum / n.max(1) as f32)
    };
    let around = i64::from(first_film) - i64::from(first);
    let best = (around - EITHER_WAY..=around + EITHER_WAY).filter_map(|by| Some((off(by)?, by)));
    best.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(far, _)| *far <= FITS).map(|(_, by)| by)
}

/// What a match that is still played has come to, for its rows and trails.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gathered {
    /// Name and team of each, as last seen.
    pub players: BTreeMap<u8, (String, i8)>,
    pub stood: Vec<(Stood, f32)>,
    pub killed: Vec<(u32, Killed)>,
}

impl Gathered {
    fn take(&mut self, shot: &Shot) {
        for p in &shot.players {
            self.players.insert(p.player, (p.name.clone(), p.team));
            if let Some(at) = p.at.filter(|_| shot.tick % SAMPLE_EVERY == 0) {
                self.stood.push(((shot.tick, p.player, at), p.yaw));
            }
        }
        self.killed.extend(shot.kills.iter().map(|k| (shot.tick, k.clone())));
    }

    fn is_empty(&self) -> bool {
        self.players.is_empty() && self.stood.is_empty() && self.killed.is_empty()
    }
}

#[derive(Debug, Default)]
struct State {
    want: Option<u32>,
    /// The blocks in hand by their first tick.
    blocks: BTreeMap<u32, Arc<Vec<Arc<Shot>>>>,
    /// [`fit`]'s answer, 0 with no trace.
    later: Option<i64>,
    /// The first tick somebody is alive in, and the tick after the last.
    first: Option<u32>,
    end: u32,
    /// It is written no further.
    whole: bool,
    gathered: Gathered,
    why: Option<String>,
    closed: bool,
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A film and the thread that reads it. Dropping it ends the thread.
#[derive(Debug)]
pub struct Reel {
    id: u64,
    path: PathBuf,
    shared: Arc<Shared>,
}

impl Drop for Reel {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

impl Reel {
    /// The film at `path`, laid against `trace`. With no trace the match is
    /// still played: its ticks are the film's own.
    pub fn open(path: PathBuf, trace: Vec<Stood>) -> Result<Reel, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let shared = Arc::new(Shared::default());
        let (its, at) = (Arc::clone(&shared), path.clone());
        std::thread::Builder::new()
            .name("h2studio-reel".into())
            .spawn(move || {
                if let Err(why) = read(&at, &trace, &its) {
                    its.lock().why = Some(why);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Reel { id: NEXT.fetch_add(1, Ordering::Relaxed), path, shared })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Why nothing more comes of it.
    pub fn why(&self) -> Option<String> {
        self.shared.lock().why.clone()
    }

    /// The film's tick for the match's `tick`, once that is known, and as
    /// far as the film goes.
    pub fn tick(&self, tick: u32) -> Option<u32> {
        let s = self.shared.lock();
        let at = u32::try_from(i64::from(tick) + s.later?).unwrap_or(0);
        Some(at.min(s.end.checked_sub(1)?))
    }

    /// The World is at `tick` of the film.
    pub fn want(&self, tick: u32) {
        let mut s = self.shared.lock();
        if s.want != Some(tick) {
            s.want = Some(tick);
            let first = s.blocks.range(..=tick).next_back().map(|(first, block)| *first + block.len() as u32);
            // The block and the one after it are in hand: nothing to read.
            if !first.is_some_and(|next| next > tick && (next >= s.end || s.blocks.contains_key(&next))) {
                self.shared.wake.notify_all();
            }
        }
    }

    pub fn shot(&self, tick: u32) -> Option<Arc<Shot>> {
        let s = self.shared.lock();
        let (first, block) = s.blocks.range(..=tick).next_back()?;
        block.get((tick - first) as usize).cloned()
    }

    /// What the match has come to since the last call, its first tick, the
    /// tick after its last so far, and whether that is the end.
    pub fn gathered(&self) -> Option<(Gathered, u32, u32, bool)> {
        let mut s = self.shared.lock();
        let first = s.first?;
        let gathered = std::mem::take(&mut s.gathered);
        Some((gathered, first, s.end, s.whole))
    }

    /// `playtest.watch`'s `film`.
    pub fn json(&self) -> serde_json::Value {
        let s = self.shared.lock();
        let state = match (&s.why, s.later) {
            (Some(_), _) => "failed",
            (None, None) => "opening",
            (None, Some(_)) => "ready",
        };
        serde_json::json!({"file": self.path, "state": state, "why": s.why, "ticks": s.end, "whole": s.whole})
    }
}

type Film = FilmReader<BufReader<File>>;

fn open(path: &Path) -> Result<Film, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    FilmReader::open(BufReader::new(file)).map_err(|e| format!("{}: {e:#}", path.display()))
}

fn block(film: &mut Film, n: usize) -> Result<Vec<Arc<Shot>>, String> {
    let at = film.state_blocks[n];
    let frames = film.read_state(&at).map_err(|e| format!("the film can't be read: {e:#}"))?;
    Ok(frames.into_iter().map(|f| Arc::new(Shot::of(f))).collect())
}

/// The film's own offset: enough of its start to lay `trace` against.
fn laid(film: &mut Film, trace: &[Stood]) -> Result<i64, String> {
    let mut stood: Vec<Stood> = Vec::new();
    for n in 0..film.state_blocks.len() {
        for shot in block(film, n)? {
            stood.extend(shot.players.iter().filter_map(|p| Some((shot.tick, p.player, p.at?))));
        }
        let long = stood.first().zip(stood.last()).map_or(0, |(a, b)| b.0 - a.0);
        if i64::from(long) > i64::from(LAID) + 2 * EITHER_WAY {
            break;
        }
    }
    fit(&stood, trace).ok_or_else(|| "The film and the trace of this match do not line up".to_owned())
}

/// The thread's work, until the reel is dropped or its film is no good.
fn read(path: &Path, trace: &[Stood], shared: &Shared) -> Result<(), String> {
    let played = trace.is_empty();
    // A film that grows has no head at first, and no block for a while.
    let mut film = loop {
        match open(path) {
            Ok(film) if !played && film.state_blocks.is_empty() => return Err("The film of this match says nothing of where things were".into()),
            Ok(film) => break film,
            Err(why) if !played => return Err(why),
            Err(_) => {
                let (s, _) = shared.wake.wait_timeout_while(shared.lock(), AGAIN, |s| !s.closed).unwrap_or_else(PoisonError::into_inner);
                if s.closed {
                    return Ok(());
                }
            }
        }
    };
    let later = if played { 0 } else { laid(&mut film, trace)? };
    let (mut taken, mut looks) = (0, 0);
    loop {
        looks += 1;
        // What came of it since, for a match that is played.
        while played && taken < film.state_blocks.len() {
            let shots = block(&mut film, taken)?;
            let mut s = shared.lock();
            for shot in &shots {
                if s.first.is_none() && shot.players.iter().any(|p| p.at.is_some()) {
                    s.first = Some(shot.tick);
                }
                if s.first.is_some() {
                    s.gathered.take(shot);
                }
            }
            s.end = film.state_blocks[taken].end();
            if s.closed {
                return Ok(());
            }
            taken += 1;
        }
        let whole = film.sealed || (!played && looks > ENDING);
        let want = {
            let mut s = shared.lock();
            (s.later, s.end, s.whole) = (Some(later), film.state_blocks.last().map_or(0, |b| b.end()), whole);
            s.want
        };
        if let Some(on) = want.and_then(|tick| film.state_blocks.iter().position(|b| b.holds(tick))) {
            let need: Vec<usize> = (on..film.state_blocks.len().min(on + 2)).collect();
            for &n in &need {
                let first = film.state_blocks[n].first;
                if !shared.lock().blocks.contains_key(&first) {
                    let shots = Arc::new(block(&mut film, n)?);
                    shared.lock().blocks.insert(first, shots);
                }
            }
            let firsts: Vec<u32> = need.iter().map(|&n| film.state_blocks[n].first).collect();
            shared.lock().blocks.retain(|first, _| firsts.contains(first));
        }
        let idle = |s: &mut State| !s.closed && s.want == want;
        let s = shared.lock();
        let s = if whole {
            shared.wake.wait_while(s, idle).unwrap_or_else(PoisonError::into_inner)
        } else {
            shared.wake.wait_timeout_while(s, AGAIN, idle).unwrap_or_else(PoisonError::into_inner).0
        };
        if s.closed {
            return Ok(());
        }
        drop(s);
        if !whole && let Ok(longer) = open(path) {
            film = longer;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use film::state::{Node, Object, Player, Transform, Unit};

    /// A match of two: player 1 walks along X with a weapon, player 0 stands.
    pub(crate) fn frame(tick: u32) -> Frame {
        let x = tick as f32 * 0.1;
        let transform = |x: f32| Transform { position: [x, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], scale: 1.0 };
        let unit = |id: u32, x: f32, weapon: u32| Object {
            tag: 5,
            transform: transform(x),
            nodes: vec![Node(matrix([x, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0))],
            unit: Some(Unit { player: id, actor: NONE, team: 0, seat: -1, weapon, aim: [0.0, 1.0, 0.0] }),
            ..Object::new(id)
        };
        let gun = Object { kind: 2, tag: 6, parent: 11, nodes: vec![Node([x; 13])], transform: transform(0.0), ..Object::new(20) };
        let player = |n: u32, unit: u32| Player { id: 0xe000_0000 + n, name: format!("Bot {n}"), team: n as i8, unit, local_user: -1, camo: 0, spawn_grace: 0 };
        Frame { tick, objects: vec![unit(10, -1.0, NONE), unit(11, x, 20), gun], players: vec![player(0, 10), player(1, 11)], ..Frame::default() }
    }

    #[test]
    fn a_shot_has_who_plays_and_everything_at_its_nodes() {
        let mut f = frame(30);
        f.events.push(Event::Kill {
            attacker: 0xe000_0001,
            victim: 0xe000_0000,
            code: 0,
            victim_unit: 10,
            attacker_unit: 11,
            position: Some([-1.0, 0.0, 0.0]),
            attacker_position: None,
        });
        let shot = Shot::of(f);
        assert_eq!(shot.bodies.iter().map(|b| b.id).collect::<Vec<_>>(), [10, 11, 20]);
        assert_eq!(shot.bodies[2].at, [3.0; 13], "a weapon in hand is where the hand is");
        let one = &shot.players[1];
        assert_eq!((one.player, one.name.as_str(), one.unit, one.at), (1, "Bot 1", 11, Some([3.0, 0.0, 0.0])));
        assert!((one.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(shot.kills, [Killed { killer: Some(1), victim: 0, place: Some([-1.0, 0.0, 0.0]) }]);
    }

    #[test]
    fn a_film_is_laid_against_the_trace_by_where_its_bots_walk() {
        let film: Vec<Stood> = (400..1200).flat_map(|t| [(t, 0, [-1.0, 0.0, 0.0]), (t, 1, [t as f32 * 0.1, 0.0, 0.0])]).collect();
        // The match's tick 100 is the film's 460.
        let trace = |by: u32| -> Vec<Stood> {
            (0..50).flat_map(|i| {
                let t = 100 + i * SAMPLE_EVERY;
                [(t, 0, [-1.0, 0.0, 0.0]), (t, 1, [(t + by) as f32 * 0.1, 0.0, 0.0])]
            })
            .collect()
        };
        assert_eq!(fit(&film, &trace(360)), Some(360));
        assert_eq!(fit(&film, &trace(5000)), None, "another match's");
        assert_eq!(fit(&[], &trace(360)), None);
    }

    #[test]
    fn a_match_that_is_played_gathers_its_bots_and_kills() {
        let mut g = Gathered::default();
        for tick in 0..SAMPLE_EVERY * 2 {
            g.take(&Shot::of(frame(tick)));
        }
        assert_eq!(g.players[&1], ("Bot 1".into(), 1));
        assert_eq!(g.stood.len(), 4, "each of two, twice");
        assert!(!g.is_empty() && Gathered::default().is_empty());
    }
}
