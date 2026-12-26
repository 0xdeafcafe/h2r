//! What a campaign sets for a mission while it runs
//! (docs/apps/studio/game-campaigns.md, "What a mission's settings do"):
//! where the players start and where the mission is won. Its difficulty and
//! skulls are applied as the mission is queued (`super::options`,
//! `crate::skulls`), its seats in the co-op lobby (`crate::coop_live`).
//!
//! * **Start.** `PLAYER_SPAWN_LOCATION` (`0x14ef00`) answers a player's
//!   first spawn with the starting location the campaign names, and each
//!   other player's with the nearest one nobody stands on. When all are
//!   taken the game picks, and `crate::coop_players` lays its grid round
//!   the campaign's start. A friend who joins the running game spawns by
//!   the squad as in any campaign.
//! * **End.** Before a tick, a player who has been outside the campaign's
//!   end volume and stands in it wins the mission: the level scripts' own
//!   `game_won` (`0x1388e0`) runs once, then the tick.
//!
//! A location or volume the level does not have is refused by name in the
//! log, and the mission plays as its level does.
//!
//! Both are part of the simulation. They read the running game and the
//! campaign, which joining a co-op game compared with the host's, so every
//! console decides alike.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use content::campaign_list::Setup;
use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::{Flow, TickFlow};

use crate::campaigns::State;
use crate::coop_players::layout::{OPTIONS_MODE, SCENARIO_STARTS, START_STRIDE};
use crate::coop_players::volumes::{
    MAX_VOLUMES, TRIGGER_VOLUMES, VOLUME_FORWARD, VOLUME_ORIGIN, VOLUME_PARENT, VOLUME_SIZE,
    VOLUME_STRIDE, VOLUME_UP, Volume,
};
use crate::coop_players::{self as players, NONE, layout, spots};
use crate::level_boot::OPT_MAP;

/// The feature id (`H2_FEATURES=-campaign-missions` turns it off).
pub const FEATURE: &str = "campaign-missions";

/// `game_won`, as the level scripts call it: no arguments. In a campaign it
/// raises the progress and starts the way out of the mission.
pub const GAME_WON: u32 = 0x0013_88e0;

pub const GUEST_CALLS: &[u32] = &[GAME_WON, points::GAME_TICK.base];

/// A starting location's BSP (`i16`), and the game globals' active one.
const START_BSP: u32 = 0x12;
const ACTIVE_BSP: u32 = 2;

/// The running game's map id, when it is a campaign's.
pub fn running_map<M: GuestMemory + ?Sized>(m: &M) -> Option<u32> {
    if !players::is_campaign(m) {
        return None;
    }
    let globals = m.u32(points::GAME_GLOBALS.base).ok()?;
    m.u32(globals.wrapping_add(OPTIONS_MODE + OPT_MAP)).ok()
}

/// Whether [`Missions`] is installed: with `campaign-missions` off the
/// level's own start holds for every player.
static ON: AtomicBool = AtomicBool::new(false);

/// Say whether [`Missions`] is installed, as `super::install` finds it.
pub(super) fn set_on(on: bool) {
    ON.store(on, Ordering::SeqCst);
}

/// The starting location the running mission's campaign names, when its
/// level has it. None with `campaign-missions` off: player 1 is then at the
/// level's start, and the others belong round that one.
pub fn start_of<M: GuestMemory + ?Sized>(m: &M) -> Option<u16> {
    start_when(ON.load(Ordering::SeqCst), m, |map| super::setup_of(map)?.start)
}

fn start_when<M: GuestMemory + ?Sized>(
    on: bool,
    m: &M,
    named: impl FnOnce(u32) -> Option<u32>,
) -> Option<u16> {
    if !on {
        return None;
    }
    level_start(m, named(running_map(m)?)?).ok()
}

/// `want` as a starting location of the loaded level that a player can spawn
/// on now, or why not.
fn level_start<M: GuestMemory + ?Sized>(m: &M, want: u32) -> Result<u16, String> {
    let count = players::starts(m).map_or(0, |s| s.at.len());
    let start = u16::try_from(want)
        .ok()
        .filter(|&s| usize::from(s) < count)
        .ok_or_else(|| format!("the level has {count} starting locations, and no number {want}"))?;
    if bsp_of(m, start) != active_bsp(m) {
        return Err(format!("starting location {want} is in a part of the level that is not loaded at its start"));
    }
    Ok(start)
}

fn bsp_of<M: GuestMemory + ?Sized>(m: &M, start: u16) -> Option<u16> {
    let s = m.u32(points::SCENARIO.base).ok().filter(|&s| s != 0)?;
    let base = m.u32(s.wrapping_add(SCENARIO_STARTS + 4)).ok()?;
    m.u16(base.wrapping_add(u32::from(start) * START_STRIDE + START_BSP)).ok()
}

fn active_bsp<M: GuestMemory + ?Sized>(m: &M) -> Option<u16> {
    let globals = m.u32(points::GAME_GLOBALS.base).ok()?;
    m.u16(globals.wrapping_add(ACTIVE_BSP)).ok()
}

/// Where the player `handle` spawns when the campaign starts the mission at
/// `want`: there, or on the nearest starting location clear of every other
/// player. `Ok(None)` leaves the pick to the game: not a first spawn, a
/// friend joining the running game, or no location clear.
pub fn pick_start<M: GuestMemory + ?Sized>(
    m: &M,
    want: u32,
    handle: u32,
) -> Result<Option<u16>, String> {
    let ps = players::players(m);
    let Some(p) = ps.iter().find(|p| p.handle == handle) else {
        return Ok(None);
    };
    if p.flags & layout::FIRST_SPAWN == 0 || players::joins_in_progress(m, &ps, p) {
        return Ok(None);
    }
    let want = level_start(m, want)?;
    let Some(starts) = players::starts(m) else {
        return Ok(None);
    };
    let units = spots::unit_positions(m, &ps, handle);
    let from = starts.at[usize::from(want)];
    let mut near: Vec<(u16, [f32; 3])> = (0u16..)
        .zip(starts.at.iter().copied())
        .filter(|&(i, _)| bsp_of(m, i) == active_bsp(m))
        .collect();
    near.sort_by(|a, b| {
        players::distance(a.1, from).total_cmp(&players::distance(b.1, from)).then(a.0.cmp(&b.0))
    });
    // Two locations at one place sort by index: the campaign's own first.
    let own = near.iter().position(|&(i, _)| i == want).map(|i| near.remove(i));
    Ok(own
        .into_iter()
        .chain(near)
        .find(|&(_, at)| spots::clear_of(at, &units))
        .map(|(i, _)| i))
}

/// The level's trigger volume `name`, or why the mission cannot end there.
/// `strings` is the map's string table, which a volume's name indexes.
pub fn volume_named<M: GuestMemory + ?Sized>(
    m: &M,
    strings: &[Option<String>],
    name: &str,
) -> Result<Volume, String> {
    let read = |a: u32| m.u32(a).map_err(|e| format!("the level's trigger volumes did not read ({e:?})"));
    let s = read(points::SCENARIO.base)?;
    let count = read(s.wrapping_add(TRIGGER_VOLUMES))?.min(MAX_VOLUMES);
    let base = read(s.wrapping_add(TRIGGER_VOLUMES + 4))?;
    for i in 0..count {
        let at = base.wrapping_add(i * VOLUME_STRIDE);
        // A string id: the index in the low 24 bits.
        let id = read(at)? & 0x00ff_ffff;
        if strings.get(id as usize).and_then(|s| s.as_deref()) != Some(name) {
            continue;
        }
        if m.u16(at.wrapping_add(VOLUME_PARENT)).is_ok_and(|p| (p as i16) >= 0) {
            return Err(format!("trigger volume {name} moves with an object, and a mission cannot end in it"));
        }
        let v = |o: u32| m.vec3(at.wrapping_add(o)).ok();
        return v(VOLUME_ORIGIN)
            .zip(v(VOLUME_FORWARD))
            .zip(v(VOLUME_UP))
            .zip(v(VOLUME_SIZE))
            .and_then(|(((origin, forward), up), size)| {
                Volume::new(i as u16, origin, forward, up, size)
            })
            .ok_or_else(|| format!("trigger volume {name} has no size"));
    }
    Err(format!("the level has no trigger volume called {name}"))
}

/// The mission being played, as the end rule follows it.
#[derive(Debug, Default)]
pub struct Run {
    /// The map it is of, and the last tick seen.
    map: u32,
    tick: u32,
    /// The players (bit per index) who have stood outside the end volume.
    outside: u32,
    /// `game_won` has run.
    won: bool,
    /// The end volume, found on the first tick; `None` before it and after
    /// a refusal, `looked` telling the two apart.
    end: Option<Volume>,
    looked: bool,
    /// The refused start is said once a mission.
    start_said: bool,
}

impl Run {
    /// Follows `map` at `tick`: another map, or a tick that went back (a
    /// restart, a revert), starts afresh.
    fn follow(&mut self, map: u32, tick: u32) {
        if self.map != map || tick < self.tick {
            *self = Run { map, ..Run::default() };
        }
        self.tick = tick;
    }

    /// Whether the mission is won on this tick, with every living player's
    /// index and position. A player who starts inside the volume has to
    /// leave it first, so a mission does not end as it begins.
    pub fn wins(&mut self, at: &[(u16, [f32; 3])]) -> bool {
        let Some(end) = self.end.filter(|_| !self.won) else {
            return false;
        };
        for &(index, p) in at {
            let bit = 1u32.checked_shl(u32::from(index)).unwrap_or(0);
            if !end.contains(p) {
                self.outside |= bit;
            } else if self.outside & bit != 0 {
                self.won = true;
            }
        }
        self.won
    }

    fn save(&self) -> Vec<u8> {
        let mut w = snapshot::codec::Writer::new();
        w.u32(self.map).u32(self.tick).u32(self.outside).bool(self.won).bool(self.start_said);
        w.into_bytes()
    }

    /// The end volume is not in the bytes: it is found again in the level.
    fn load(bytes: &[u8]) -> Result<Run, String> {
        let e = |e: snapshot::Error| e.to_string();
        let mut r = snapshot::codec::Reader::new(bytes, FEATURE);
        let run = Run {
            map: r.u32().map_err(e)?,
            tick: r.u32().map_err(e)?,
            outside: r.u32().map_err(e)?,
            won: r.bool().map_err(e)?,
            start_said: r.bool().map_err(e)?,
            ..Run::default()
        };
        r.finish().map_err(e)?;
        Ok(run)
    }
}

/// The feature. Added whenever there is a campaign list, so the plan is the
/// same whatever campaigns are installed.
pub struct Missions {
    pub state: Arc<State>,
    /// Where the loaded map's string table is read from.
    pub vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    pub run: Arc<Mutex<Run>>,
}

fn lock(run: &Mutex<Run>) -> MutexGuard<'_, Run> {
    run.lock().unwrap_or_else(|e| e.into_inner())
}

/// The running mission's settings and map id.
fn running(state: &State, m: &dyn GuestMemory) -> Option<(u32, Setup)> {
    let map = running_map(m)?;
    state.setup_of(map).map(|s| (map, s.clone()))
}

/// The end volume of the loaded map.
fn find_end(vfs: Option<&Mutex<vfs::Vfs>>, m: &dyn GuestMemory, name: &str) -> Result<Volume, String> {
    let source = vfs.and_then(|v| {
        let mut v = v.lock().unwrap_or_else(|e| e.into_inner());
        crate::map_override::active_map_bytes_of(&mut v, m)
    });
    let map = source
        .and_then(crate::map_override::open_source)
        .ok_or("the level's map file did not open, so its trigger volumes have no names")?;
    volume_named(m, map.strings(), name)
}

/// Whether this tick wins the mission.
fn tick_wins(
    run: &mut Run,
    state: &State,
    m: &dyn GuestMemory,
    find: &dyn Fn(&dyn GuestMemory, &str) -> Result<Volume, String>,
) -> bool {
    let Some((map, setup)) = running(state, m) else {
        return false;
    };
    let (Some(name), Some(tick)) = (setup.end.as_deref(), players::game_tick(m)) else {
        return false;
    };
    run.follow(map, tick);
    if !run.looked {
        run.looked = true;
        match find(m, name) {
            Ok(v) => {
                logging::info!(target: "campaigns", "the mission ends in trigger volume {name}");
                run.end = Some(v);
            }
            Err(why) => logging::warn!(target: "campaigns", "the mission's end is REFUSED: {why}"),
        }
    }
    let at: Vec<(u16, [f32; 3])> = players::players(m)
        .iter()
        .filter(|p| p.unit != NONE)
        .filter_map(|p| Some((p.index, players::world_position(m, p.unit)?)))
        .collect();
    let won = !run.won && run.wins(&at);
    if won {
        logging::info!(target: "campaigns", "a player reached {name}: the mission is won");
    }
    won
}

async fn win_and_tick(cx: Cx, reentry: Arc<AtomicBool>) -> Result<Ret, EntryError> {
    cx.call(GuestCall::new(GAME_WON)).await?;
    reentry.store(true, Ordering::SeqCst);
    let r = cx.call(GuestCall::new(points::GAME_TICK.base)).await;
    reentry.store(false, Ordering::SeqCst);
    r?;
    Ok(Ret::new(0, 0))
}

impl hooks::Feature for Missions {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(FEATURE, "A campaign's own start and end for a mission")
            .doc("docs/apps/studio/game-campaigns.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        let (state, run) = (Arc::clone(&self.state), Arc::clone(&self.run));
        b.raw()
            .before(
                &points::PLAYER_SPAWN_LOCATION,
                "a mission's own starting location",
                move |c| {
                    let rt = Arc::clone(c.ctx.runtime());
                    let picked = {
                        let m = rt.memory();
                        let Some((map, Setup { start: Some(want), .. })) = running(&state, &*m) else {
                            return Ok(Flow::Continue);
                        };
                        let picked = pick_start(&*m, want, c.cpu.ecx);
                        if let Err(why) = &picked {
                            let mut run = lock(&run);
                            run.follow(map, players::game_tick(&*m).unwrap_or(0));
                            if !std::mem::replace(&mut run.start_said, true) {
                                logging::warn!(
                                    target: "campaigns", "the mission's start is REFUSED: {why}; the level's own is used"
                                );
                            }
                        }
                        picked.ok().flatten()
                    };
                    let Some(start) = picked else {
                        return Ok(Flow::Continue);
                    };
                    logging::info!(
                        target: "campaigns", "player {} starts at location {start}, set by the campaign",
                        players::index_of(c.cpu.ecx)
                    );
                    c.cpu.eax = (c.cpu.eax & 0xffff_0000) | u32::from(start);
                    c.ret(12).map(Flow::Return)
                },
            )
            // Inside the co-op pick, which asks the game's first and lays
            // its grid when that finds no location.
            .after_feature(players::FEATURE);

        let (state, run, vfs) = (Arc::clone(&self.state), Arc::clone(&self.run), self.vfs.clone());
        let reentry = Arc::new(AtomicBool::new(false));
        b.tick()
            .before("a mission's own end", move |c| {
                if reentry.load(Ordering::SeqCst) {
                    return Ok(TickFlow::Continue);
                }
                let won = {
                    let m = c.ctx.memory();
                    tick_wins(&mut lock(&run), &state, &*m, &|m, name| {
                        find_end(vfs.as_deref(), m, name)
                    })
                };
                if !won {
                    return Ok(TickFlow::Continue);
                }
                let reentry = Arc::clone(&reentry);
                c.answer_async(move |cx| -> EntryFuture { Box::pin(win_and_tick(cx, reentry)) })
            })
            // Inside every other row of this class: their answers run the
            // tick we re-enter.
            .first()
            .after_feature(agent::sim::calls::FEATURE)
            .after_feature(agent::EDIT_LIFECYCLE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::map_select::FEATURE)
            .after_feature(crate::hud_kit::FEATURE)
            .after_feature("host-lobby")
            .after_feature("actor-net")
            .after_feature(crate::appearance::FEATURE);

        let (save, load) = (Arc::clone(&self.run), Arc::clone(&self.run));
        b.snapshot(hooks::SnapshotPolicy::section(
            move || lock(&save).save(),
            move |bytes, _| {
                *lock(&load) = Run::load(bytes)?;
                Ok(())
            },
        ));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const GLOBALS: u32 = 0x0010_0000;
    const SCENARIO: u32 = 0x0011_0000;
    const STARTS: u32 = 0x0012_0000;
    const VOLUMES: u32 = 0x0013_0000;
    const PLAYERS: u32 = 0x0014_0000;
    const PLAYER_DATA: u32 = 0x0015_0000;
    const OBJECTS: u32 = 0x0016_0000;
    const OBJECT_DATA: u32 = 0x0017_0000;
    const UNITS: u32 = 0x0018_0000;
    const TIME: u32 = 0x0019_0000;
    const MAP: u32 = 0x777;

    fn vec3(g: &mut FakeGuest, at: u32, p: [f32; 3]) {
        for (i, v) in (0u32..).zip(p) {
            g.put_f32(at + 4 * i, v);
        }
    }

    /// A campaign level with starting locations at x = 0, 10, 4 and one, at
    /// x = 1, in a BSP that is not loaded.
    fn level() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(points::GAME_GLOBALS.base, GLOBALS)
            .put_u32(GLOBALS + OPTIONS_MODE, layout::CAMPAIGN)
            .put_u32(GLOBALS + OPTIONS_MODE + OPT_MAP, MAP)
            .put_u32(points::GAME_TIME.base, TIME)
            .put_u32(TIME + 8, 1)
            .put_u32(points::SCENARIO.base, SCENARIO)
            .put_u32(SCENARIO + SCENARIO_STARTS, 4)
            .put_u32(SCENARIO + SCENARIO_STARTS + 4, STARTS)
            .put_u32(points::PLAYERS.base, PLAYERS)
            .put_u32(PLAYERS + layout::ARRAY_DATA, PLAYER_DATA)
            .put_u32(PLAYERS + layout::ARRAY_LIMIT, 16)
            .put_u32(PLAYERS + layout::ARRAY_IN_USE, PLAYERS + 0x100)
            .map(PLAYER_DATA, 16 * layout::PLAYER_SIZE)
            .put_u32(points::OBJECTS.base, OBJECTS)
            .put_u32(OBJECTS + layout::ARRAY_DATA, OBJECT_DATA);
        for (i, x) in (0u32..).zip([0.0, 10.0, 4.0, 1.0]) {
            vec3(&mut g, STARTS + i * START_STRIDE, [x, 0.0, 0.0]);
        }
        g.put_u16(STARTS + 3 * START_STRIDE + START_BSP, 1);
        g
    }

    /// Player `i`: waiting for its first spawn, or standing at `at`.
    fn player(g: &mut FakeGuest, i: u32, at: Option<[f32; 3]>) -> u32 {
        let used = g.u32(PLAYERS + 0x100).unwrap() | 1 << i;
        let p = PLAYER_DATA + i * layout::PLAYER_SIZE;
        g.put_u32(PLAYERS + 0x100, used)
            .put_u16(p, 0xe1)
            .put_u8(p + layout::PLAYER_FLAGS, if at.is_none() { layout::FIRST_SPAWN } else { 0 })
            .put_u32(p + layout::PLAYER_UNIT, at.map_or(NONE, |_| 0x00ab_0000 | i));
        if let Some(at) = at {
            let unit = UNITS + i * 0x100;
            g.put_u32(OBJECT_DATA + i * layout::OBJECT_HEADER + layout::OBJECT_ADDRESS, unit)
                .put_u32(unit + layout::OBJECT_PARENT, NONE);
            vec3(g, unit + layout::OBJECT_POSITION, at);
        }
        0x00e1_0000 | i
    }

    #[test]
    fn the_first_player_starts_where_the_campaign_says_and_the_next_nearest_to_it() {
        let mut g = level();
        let one = player(&mut g, 0, None);
        assert_eq!(pick_start(&g, 2, one), Ok(Some(2)));
        // The host stands on it: 0 is four away and 1 six.
        player(&mut g, 0, Some([4.0, 0.0, 0.0]));
        let two = player(&mut g, 1, None);
        assert_eq!(pick_start(&g, 2, two), Ok(Some(0)));
        // Every location taken: the game's pick, and the co-op grid.
        player(&mut g, 2, Some([0.0; 3]));
        player(&mut g, 3, Some([10.0, 0.0, 0.0]));
        assert_eq!(pick_start(&g, 2, two), Ok(None));
    }

    /// With the feature off player 1 is at the level's own start, so the
    /// extra players' grid is not laid round the campaign's.
    #[test]
    fn the_campaigns_start_counts_only_with_the_feature_on() {
        let g = level();
        let named = |map: u32| (map == MAP).then_some(2);
        assert_eq!(start_when(true, &g, named), Some(2));
        assert_eq!(start_when(false, &g, named), None);
        assert_eq!(start_when(true, &g, |_| Some(9)), None, "the level has no such start");
    }

    #[test]
    fn a_respawn_and_a_friend_joining_later_are_left_to_the_game() {
        let mut g = level();
        let host = player(&mut g, 0, Some([4.0, 0.0, 0.0]));
        assert_eq!(pick_start(&g, 2, host), Ok(None), "not a first spawn");
        let friend = player(&mut g, 1, None);
        g.put_u32(TIME + 8, players::JOIN_SPAWN_TICKS);
        assert_eq!(pick_start(&g, 2, friend), Ok(None));
    }

    #[test]
    fn a_start_the_level_does_not_have_is_refused_by_number() {
        let mut g = level();
        let one = player(&mut g, 0, None);
        let why = pick_start(&g, 9, one).unwrap_err();
        assert!(why.contains("4 starting locations") && why.contains("number 9"), "{why}");
        let why = pick_start(&g, 3, one).unwrap_err();
        assert!(why.contains("starting location 3") && why.contains("not loaded"), "{why}");
    }

    fn strings() -> Vec<Option<String>> {
        vec![Some(String::new()), Some("exit".into()), None, Some("lift".into())]
    }

    /// `exit`, two units square at x 20; `lift`, on an object.
    fn volumes(g: &mut FakeGuest) {
        g.put_u32(SCENARIO + TRIGGER_VOLUMES, 2).put_u32(SCENARIO + TRIGGER_VOLUMES + 4, VOLUMES);
        for (i, (id, parent)) in (0u32..).zip([(0x0400_0001, -1i16), (0x0400_0003, 7)]) {
            let at = VOLUMES + i * VOLUME_STRIDE;
            g.put_u32(at, id).put_u16(at + VOLUME_PARENT, parent as u16);
            vec3(g, at + VOLUME_FORWARD, [1.0, 0.0, 0.0]);
            vec3(g, at + VOLUME_UP, [0.0, 0.0, 1.0]);
            vec3(g, at + VOLUME_ORIGIN, [20.0, 0.0, 0.0]);
            vec3(g, at + VOLUME_SIZE, [2.0, 2.0, 2.0]);
        }
    }

    #[test]
    fn an_end_volume_is_found_by_name_and_a_missing_one_refused_by_name() {
        let mut g = level();
        volumes(&mut g);
        let v = volume_named(&g, &strings(), "exit").unwrap();
        assert!(v.contains([21.0, 1.0, 1.0]) && !v.contains([19.0, 1.0, 1.0]));
        assert!(volume_named(&g, &strings(), "way_out").unwrap_err().contains("way_out"));
        let why = volume_named(&g, &strings(), "lift").unwrap_err();
        assert!(why.contains("lift") && why.contains("moves"), "{why}");
    }

    /// The fixture's state with an end set on its first mission.
    fn state(end: &str) -> (State, u32) {
        let mut st = crate::campaign_menu::tests::state();
        let level = &mut st.built[0].levels[0];
        level.setup.end = Some(end.into());
        let map = level.map_id;
        (st, map)
    }

    const INSIDE: [f32; 3] = [21.0, 1.0, 1.0];
    const OUTSIDE: [f32; 3] = [5.0, 1.0, 1.0];

    #[test]
    fn reaching_the_end_wins_once_and_a_restart_can_win_again() {
        let (st, map) = state("exit");
        let mut g = level();
        volumes(&mut g);
        g.put_u32(GLOBALS + OPTIONS_MODE + OPT_MAP, map);
        let find = |m: &dyn GuestMemory, name: &str| volume_named(m, &strings(), name);
        let mut run = Run::default();
        let mut step = |g: &mut FakeGuest, tick: u32, at: [f32; 3]| {
            g.put_u32(TIME + 8, tick);
            player(g, 0, Some(at));
            tick_wins(&mut run, &st, &*g, &find)
        };
        assert!(!step(&mut g, 10, INSIDE), "it starts inside");
        assert!(!step(&mut g, 11, OUTSIDE));
        assert!(step(&mut g, 12, INSIDE));
        assert!(!step(&mut g, 13, INSIDE), "once");
        // A restart.
        assert!(!step(&mut g, 1, OUTSIDE));
        assert!(step(&mut g, 2, INSIDE));
    }

    #[test]
    fn a_missing_end_never_wins_and_is_looked_for_once() {
        let (st, map) = state("way_out");
        let mut g = level();
        volumes(&mut g);
        g.put_u32(GLOBALS + OPTIONS_MODE + OPT_MAP, map);
        let looks = std::cell::Cell::new(0);
        let find = |m: &dyn GuestMemory, name: &str| {
            looks.set(looks.get() + 1);
            volume_named(m, &strings(), name)
        };
        let mut run = Run::default();
        for (tick, at) in (1u32..).zip([OUTSIDE, INSIDE, OUTSIDE, INSIDE]) {
            g.put_u32(TIME + 8, tick);
            player(&mut g, 0, Some(at));
            assert!(!tick_wins(&mut run, &st, &g, &find));
        }
        assert_eq!(looks.get(), 1);
    }

    #[test]
    fn a_mission_with_no_settings_and_a_multiplayer_game_are_left_alone() {
        let (st, map) = state("exit");
        let mut g = level();
        let find = |_: &dyn GuestMemory, _: &str| -> Result<Volume, String> { panic!("not looked for") };
        assert!(!tick_wins(&mut Run::default(), &st, &g, &find), "another map");
        g.put_u32(GLOBALS + OPTIONS_MODE + OPT_MAP, map).put_u32(GLOBALS + OPTIONS_MODE, 2);
        assert!(!tick_wins(&mut Run::default(), &st, &g, &find), "multiplayer");
    }

    #[test]
    fn a_snapshot_keeps_who_was_outside_and_looks_for_the_volume_again() {
        let run = Run { map: 7, tick: 90, outside: 0b11, looked: true, ..Run::default() };
        let back = Run::load(&run.save()).unwrap();
        assert_eq!((back.map, back.tick, back.outside, back.won, back.looked), (7, 90, 0b11, false, false));
        assert!(Run::load(&[1, 2]).is_err());
    }

    #[test]
    fn winning_calls_the_scripts_game_won_and_then_the_tick() {
        use guest_layout::entry::Regs;
        let f = |cx: Cx| -> EntryFuture { Box::pin(win_and_tick(cx, Arc::default())) };
        let r = guest_layout::entry::testing::run(&f, FakeGuest::new(), Regs::default(), |_, _| Regs::default());
        assert_eq!(r.result, Ok(Ret::new(0, 0)));
        let calls: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
        assert_eq!(calls, GUEST_CALLS);
    }
}
