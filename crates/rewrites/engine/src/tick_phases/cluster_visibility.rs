//! Tick phase 9, `0x138c10` (`cluster_visibility` in the driver's table):
//! the engine's side of the tick's cluster sets. Each set is a bit per
//! cluster of the structure BSP `[0x4e0348]` (`+0x9c` clusters, `+0x58` the
//! potentially visible rows): the players' set `E+0x1138`, the second set
//! `E+0x1178` and the active set `E+0x11b8` (the players' set, the AI's
//! clusters and the cluster an override names). The sets are a system over
//! [`sim_game::clusters::State`] (docs/rewrites/sim-world/sim-world.md, "The game
//! store"); when the players' set or the active set changes, each listener
//! in the 68-row table at `0x440df4` (`+0` the players' set, `+4` the
//! active set) is told `(old, set, count)`.
//!
//! This module is the retail layout and the seams. The guest body is
//! `0x138c10..0x138daa`, with `0x138b30` (a gather), `0x138ab0` (the
//! override's cluster) and the object lookups `0xbadc0` and `0xbaf80`.
//! `E` is `[0x4e6948]`, `B` the BSP:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | the players' and active sets copied to the frame (`+0x50`, `+0x10`), where the listeners read the old sets |
//! | 2 | `0x138b30(E+0x1138, 0)` and `0x138b30(E+0x1178, 1)`: clear the set; `[E+8]` not 3: the guest's `0x150820(set, n)` (the players' clusters); else the first mapped local user's record `0x4e9c8c + 0x358 * u` (record 0 when none, or `[0x4686c4]` is `0xffff`) `+0x10` cluster's row; then with `E+0x11f8` and `[[0x4e8c34]]` set, the row of `0x16cee0`'s cluster |
//! | 3 | `0x1c9b50` (`ebx` the frame's `+0x90`, the cluster count): the AI's clusters; set: active = AI \| players; else active = players |
//! | 4 | `0x138ab0`'s cluster (the override `E+0x11fa`: 1 an object, its root's cluster at `+0x2c` when its `+4` bit 8 is set, a dead one clears the kind; 2 the cluster `E+0x11fc`): active \|= its row |
//! | 5 | the players' set changed: each listener `[0x440df4 + 0x24 i]` set, called `(old, E+0x1138, count)`; the active set changed: `[0x440df8 + 0x24 i]`, `(old, E+0x11b8, count)` |
//!
//! The seams: the BSP's rows ([`BspRows`]), the guest calls above, the
//! objects pool the override reads (and the engine's override kind it
//! clears), the local users' records, and the frame copies of the old sets.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::clusters::{Rows, Set, State, WORDS, Which, words};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8c10;
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::game_seam::engine::ENGINE;
/// The structure BSP pointer.
pub const BSP: u32 = 0x004e_0348;
/// The objects pool pointer.
pub const OBJECTS: u32 = 0x004e_0300;
/// The players' globals; `+0xc` the four local users' players.
pub const LOCAL_USERS: u32 = 0x004e_8c20;
/// The local users' records, `0x358` bytes each, `+0x10` a cluster.
pub const USER_RECORDS: u32 = 0x004e_9c8c;
const USER_RECORD: u32 = 0x358;
/// `0xffff` here: no local user record.
pub const USER_RECORDS_OFF: u32 = 0x0046_86c4;
/// The override's switch.
pub const OVERRIDE_ON: u32 = 0x004e_8c34;
/// The listeners: 68 rows of `0x24`, `+0` and `+4` the two callbacks.
pub const LISTENERS: u32 = 0x0044_0df4;
const LISTENER: u32 = 0x24;
const LISTENERS_END: u32 = 0x990;

/// `0x150820(set, n)`, `ret 8`: the players' clusters.
pub const PLAYER_CLUSTERS: u32 = 0x0015_0820;
/// `0x16cee0`: the override's cluster, `ax` (`0xffff` none).
pub const OVERRIDE_CLUSTER: u32 = 0x0016_cee0;
/// `0x1c9b50(count)` with `ebx` the set, `ret 4`: the AI's clusters.
pub const AI_CLUSTERS: u32 = 0x001c_9b50;
/// The functions the phase calls in the guest: the players' cluster walk
/// (with the BSP's visibility query under it), the camera override's
/// cluster, and the AI's (the AI lane's). The listeners are guest calls
/// to the addresses the table holds.
pub const GUEST_CALLS: &[u32] = &[PLAYER_CLUSTERS, OVERRIDE_CLUSTER, AI_CLUSTERS];

/// The guest's frame under its return address: `sub esp, 0xc0`, four
/// pushes, the return address.
const FRAME: u32 = 0xd4;
/// The frame's copies: the active set, the players' set, the AI's set.
const OLD_ACTIVE: u32 = 0x10;
const OLD_PLAYERS: u32 = 0x50;
const AI_SET: u32 = 0x90;
/// `0x138b30`'s own frame below the phase's: two arguments, the return
/// address and two pushes.
const GATHER_FRAME: u32 = 0x14;

pub const PLAYERS_SET: u32 = 0x1138;
pub const SECOND_SET: u32 = 0x1178;
pub const ACTIVE_SET: u32 = 0x11b8;
const KIND: u32 = 8;
const OVERRIDE_FLAG: u32 = 0x11f8;
const OVERRIDE_KIND: u32 = 0x11fa;
const OVERRIDE_VALUE: u32 = 0x11fc;
const CLUSTERS: u32 = 0x9c;
const ROWS: u32 = 0x58;

/// A set from the guest.
pub fn read_set(m: &dyn GuestMemory, at: u32) -> Result<Set, MemFault> {
    let mut set = [0; WORDS];
    for (i, w) in set.iter_mut().enumerate() {
        *w = m.u32(at.wrapping_add(4 * i as u32))?;
    }
    Ok(set)
}

/// A set to the guest.
pub fn write_set(m: &mut dyn GuestMemory, at: u32, set: &Set) -> Result<(), MemFault> {
    for (i, w) in set.iter().enumerate() {
        m.set_u32(at.wrapping_add(4 * i as u32), *w)?;
    }
    Ok(())
}

/// The three sets from the engine at `e`.
pub fn import(m: &dyn GuestMemory, e: u32) -> Result<State, MemFault> {
    Ok(State {
        players: read_set(m, e.wrapping_add(PLAYERS_SET))?,
        second: read_set(m, e.wrapping_add(SECOND_SET))?,
        active: read_set(m, e.wrapping_add(ACTIVE_SET))?,
    })
}

/// The three sets to the engine at `e`.
pub fn scatter(m: &mut dyn GuestMemory, e: u32, s: &State) -> Result<(), MemFault> {
    write_set(m, e.wrapping_add(PLAYERS_SET), &s.players)?;
    write_set(m, e.wrapping_add(SECOND_SET), &s.second)?;
    write_set(m, e.wrapping_add(ACTIVE_SET), &s.active)
}

fn set_at(which: Which) -> u32 {
    match which {
        Which::Players => PLAYERS_SET,
        Which::Second => SECOND_SET,
    }
}

/// The BSP's visibility rows, read from the guest as the system asks.
pub struct BspRows<'a> {
    m: &'a dyn GuestMemory,
    bsp: u32,
    count: i32,
}

impl<'a> BspRows<'a> {
    pub fn new(m: &'a dyn GuestMemory, bsp: u32) -> Result<Self, MemFault> {
        Ok(Self {
            m,
            bsp,
            count: m.i32(bsp.wrapping_add(CLUSTERS))?,
        })
    }
}

impl Rows for BspRows<'_> {
    fn count(&self) -> i32 {
        self.count
    }

    fn row(&self, cluster: u16) -> Option<Vec<u32>> {
        let n = words(self.count).max(0) as usize;
        let at = words(self.count).wrapping_mul(i32::from(cluster as i16));
        let base = self
            .m
            .u32(self.bsp.wrapping_add(ROWS))
            .ok()?
            .wrapping_add((at as u32).wrapping_mul(4));
        (0..n)
            .map(|i| self.m.u32(base.wrapping_add(4 * i as u32)).ok())
            .collect()
    }
}

/// `0xbadc0(handle, -1)`: the object's address, or 0.
fn object_get(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let d = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(d.wrapping_add(0x38))? {
        return Ok(0);
    }
    let elem = m
        .u32(d.wrapping_add(0x24))?
        .wrapping_mul(index)
        .wrapping_add(m.u32(d.wrapping_add(0x44))?);
    let salt = m.u16(elem)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    // The type mask is -1: every type passes.
    m.u32(elem.wrapping_add(8))
}

/// `0xbaf80(handle)`: the root of the object's parent chain (`+0x14`).
fn object_root(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(u32::MAX);
    }
    let rows = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut at = handle;
    loop {
        let object = m.u32(
            rows.wrapping_add((at & 0xffff).wrapping_mul(12))
                .wrapping_add(8),
        )?;
        let parent = m.u32(object.wrapping_add(0x14))?;
        if parent == u32::MAX {
            return Ok(at);
        }
        at = parent;
    }
}

/// `0x138ab0`: the override's cluster, `0xffff` for none. A seam into the
/// objects pool; a dead override object clears the engine's override kind.
pub fn override_cluster(m: &mut dyn GuestMemory) -> Result<u16, MemFault> {
    let e = m.u32(ENGINE)?;
    match m.u16(e.wrapping_add(OVERRIDE_KIND))? as i16 {
        1 => {
            if object_get(m, m.u32(e.wrapping_add(OVERRIDE_VALUE))?)? == 0 {
                m.set_u16(e.wrapping_add(OVERRIDE_KIND), 0)?;
                return Ok(0xffff);
            }
            let root = object_root(m, m.u32(e.wrapping_add(OVERRIDE_VALUE))?)?;
            let rows = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
            let object = m.u32(
                rows.wrapping_add((root & 0xffff).wrapping_mul(12))
                    .wrapping_add(8),
            )?;
            if (m.u32(object.wrapping_add(4))? >> 8) & 1 == 0 {
                return Ok(0xffff);
            }
            m.u16(object.wrapping_add(0x2c))
        }
        2 => m.u16(e.wrapping_add(OVERRIDE_VALUE)),
        _ => Ok(0xffff),
    }
}

/// The first mapped local user's record, or 0 (`0x138b30`'s scan).
fn user_record(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let users = m.u32(LOCAL_USERS)?.wrapping_add(0xc);
    for u in 0..4u32 {
        if m.u32(users.wrapping_add(4 * u))? != u32::MAX {
            if m.u16(USER_RECORDS_OFF)? == 0xffff {
                return Ok(0);
            }
            return Ok(USER_RECORDS.wrapping_add(USER_RECORD * u));
        }
    }
    Ok(0)
}

/// `0x138b30(set, n)` (`esi` = set), below the phase's frame `below`: the
/// set is cleared, then the players' clusters (or the local user's) and the
/// override's cluster join it.
async fn gather(
    cx: &Cx,
    below: u32,
    bsp: u32,
    state: &mut State,
    which: Which,
    n: u32,
) -> Result<(), EntryError> {
    let reserve = below.wrapping_add(GATHER_FRAME);
    let e = cx.read(|m| m.u32(ENGINE))?;
    let at = e.wrapping_add(set_at(which));
    state.clear(which);
    cx.write(|m| scatter(m, e, state))?;
    if cx.read(|m| m.u32(e.wrapping_add(KIND)))? != 3 {
        // The players' cluster walk is the guest's: it fills the set.
        cx.call(
            GuestCall::new(PLAYER_CLUSTERS)
                .reserve(reserve)
                .args([at, n]),
        )
        .await?;
        let set = cx.read(|m| read_set(m, at))?;
        match which {
            Which::Players => state.players = set,
            Which::Second => state.second = set,
        }
    } else {
        cx.write(|m| -> Result<(), MemFault> {
            let record = user_record(m)?;
            let cluster = m.u16(record.wrapping_add(0x10))?;
            if cluster != 0xffff {
                state.add_row(which, &BspRows::new(m, bsp)?, cluster);
                scatter(m, e, state)?;
            }
            Ok(())
        })?;
    }
    let on = cx.read(|m| -> Result<bool, MemFault> {
        Ok(m.u8(e.wrapping_add(OVERRIDE_FLAG))? != 0 && m.u8(m.u32(OVERRIDE_ON)?)? != 0)
    })?;
    if on {
        let cluster = cx
            .call(GuestCall::new(OVERRIDE_CLUSTER).reserve(reserve))
            .await?
            .eax as u16;
        if cluster != 0xffff {
            cx.write(|m| -> Result<(), MemFault> {
                state.add_row(which, &BspRows::new(m, bsp)?, cluster);
                scatter(m, e, state)
            })?;
        }
    }
    Ok(())
}

/// Step 5 for one set: every listener in column `column` (0 or 4).
async fn tell(
    cx: &Cx,
    below: u32,
    bsp: u32,
    column: u32,
    old: u32,
    set: u32,
) -> Result<(), EntryError> {
    let mut at = 0;
    while at < LISTENERS_END {
        let f = cx.read(|m| m.u32(LISTENERS.wrapping_add(column).wrapping_add(at)))?;
        if f != 0 {
            let args = cx.read(|m| -> Result<[u32; 3], MemFault> {
                Ok([
                    old,
                    m.u32(ENGINE)?.wrapping_add(set),
                    m.u32(bsp.wrapping_add(CLUSTERS))?,
                ])
            })?;
            cx.call(GuestCall::new(f).reserve(below).args(args)).await?;
        }
        at += LISTENER;
    }
    Ok(())
}

/// The phase. `reserve` is the stack the driver keeps below its entry.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let below = reserve.wrapping_add(FRAME);
    let frame = cx.entry().esp.wrapping_sub(below);
    let (bsp, mut state) = cx.write(|m| -> Result<(u32, State), MemFault> {
        let e = m.u32(ENGINE)?;
        let bsp = m.u32(BSP)?;
        let state = import(m, e)?;
        // The listeners read the old sets from the frame.
        write_set(m, frame.wrapping_add(OLD_PLAYERS), &state.players)?;
        write_set(m, frame.wrapping_add(OLD_ACTIVE), &state.active)?;
        Ok((bsp, state))
    })?;
    let before = state;
    gather(cx, below, bsp, &mut state, Which::Players, 0).await?;
    gather(cx, below, bsp, &mut state, Which::Second, 1).await?;
    let ai_set = frame.wrapping_add(AI_SET);
    let count16 = cx.read(|m| m.u16(bsp.wrapping_add(CLUSTERS)))?;
    let ai = cx
        .call(
            GuestCall::new(AI_CLUSTERS)
                .reserve(below)
                .ebx(ai_set)
                .args([u32::from(count16)]),
        )
        .await?
        .eax as u8;
    cx.write(|m| -> Result<(), MemFault> {
        let count = m.i32(bsp.wrapping_add(CLUSTERS))?;
        let e = m.u32(ENGINE)?;
        let ai = if ai != 0 {
            Some(read_set(m, ai_set)?)
        } else {
            None
        };
        state.gather_active(count, ai.as_ref());
        write_set(m, e.wrapping_add(ACTIVE_SET), &state.active)?;
        let cluster = override_cluster(m)?;
        if cluster != 0xffff {
            state.add_active_row(&BspRows::new(m, bsp)?, cluster);
            write_set(m, e.wrapping_add(ACTIVE_SET), &state.active)?;
        }
        Ok(())
    })?;
    let changed = state.changed_since(&before);
    sim_game::lock(&sim_game::GAME).clusters = state;
    if changed.players {
        tell(
            cx,
            below,
            bsp,
            0,
            frame.wrapping_add(OLD_PLAYERS),
            PLAYERS_SET,
        )
        .await?;
    }
    if changed.active {
        tell(
            cx,
            below,
            bsp,
            4,
            frame.wrapping_add(OLD_ACTIVE),
            ACTIVE_SET,
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const E: u32 = 0x0069_0000;
    const B: u32 = 0x0069_4000;
    const VIS: u32 = 0x0069_5000;
    const USERS: u32 = 0x0069_6000;

    /// A BSP of no clusters, no override, every set clear: the phase makes
    /// its three guest calls (`0x150820` twice, `0x1c9b50`) and tells no
    /// listener. The engine pointer another phase's layout set is kept.
    pub(crate) fn idle(g: &mut FakeGuest) {
        if g.u32(ENGINE).unwrap_or(0) == 0 {
            g.put_u32(ENGINE, E);
        }
        let e = g.u32(ENGINE).unwrap();
        g.map(e, 0x1200);
        g.put_u32(BSP, B).put_u32(B + CLUSTERS, 0);
    }

    /// Kind 3 (no player walk), 64 clusters (two words a set), each
    /// cluster's row its own bit; local user 1 at cluster 3.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000);
        idle(&mut g);
        // The listener table: a changed set walks all 68 rows, which span two pages.
        g.map(LISTENERS, LISTENERS_END + 4);
        g.put_u32(E + KIND, 3)
            .put_u32(B + CLUSTERS, 64)
            .put_u32(B + ROWS, VIS);
        for c in 0..64u32 {
            g.put_u32(VIS + 8 * c + 4 * (c / 32), 1 << (c % 32));
        }
        g.put_u32(LOCAL_USERS, USERS);
        for u in 0..4 {
            g.put_u32(USERS + 0xc + 4 * u, if u == 1 { 7 } else { u32::MAX });
        }
        g.put_u16(USER_RECORDS_OFF, 0);
        g.put_u16(USER_RECORDS + USER_RECORD + 0x10, 3);
        g.put_u32(OVERRIDE_ON, 0);
        g
    }

    fn tick(g: FakeGuest, ai: u32) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40, 0).await?;
                Ok(Ret::new(0, 0))
            })
        };
        entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            move |c, m| {
                if c.target == AI_CLUSTERS {
                    // The AI in cluster 40.
                    let set = c.ebx.unwrap();
                    m.set_u32(set + 4, 1 << 8).unwrap();
                    return Regs {
                        eax: ai,
                        ..Default::default()
                    };
                }
                Regs::default()
            },
        )
    }

    fn targets(r: &entry::testing::Run) -> Vec<u32> {
        r.calls.iter().map(|c| c.target).collect()
    }

    #[test]
    fn the_sets_import_and_scatter_round_trip() {
        let mut g = guest();
        g.put_u32(E + PLAYERS_SET + 4, 9)
            .put_u32(E + SECOND_SET, 2)
            .put_u32(E + ACTIVE_SET + 60, 7);
        let s = import(&g, E).unwrap();
        assert_eq!((s.players[1], s.second[0], s.active[15]), (9, 2, 7));
        let mut h = guest();
        scatter(&mut h, E, &s).unwrap();
        assert_eq!(import(&h, E).unwrap(), s);
    }

    #[test]
    fn idle_makes_only_its_three_calls() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000);
        idle(&mut g);
        let r = tick(g, 1);
        assert!(r.result.is_ok());
        assert_eq!(targets(&r), [PLAYER_CLUSTERS, PLAYER_CLUSTERS, AI_CLUSTERS]);
        assert_eq!(r.calls[1].args, [E + SECOND_SET, 1]);
    }

    #[test]
    fn the_sets_gather_and_the_listeners_hear_a_change() {
        let mut g = guest();
        // Listener rows 0 and 2 for the players' set, row 1 for the active one.
        g.put_u32(LISTENERS, 0x0030_a000)
            .put_u32(LISTENERS + 2 * LISTENER, 0x0030_a100);
        g.put_u32(LISTENERS + LISTENER + 4, 0x0030_a200);
        let r = tick(g, 1);
        assert!(r.result.is_ok());
        assert_eq!(
            targets(&r),
            [AI_CLUSTERS, 0x0030_a000, 0x0030_a100, 0x0030_a200]
        );
        let gu = &r.guest;
        assert_eq!(
            (
                gu.u32(E + PLAYERS_SET).unwrap(),
                gu.u32(E + PLAYERS_SET + 4).unwrap()
            ),
            (1 << 3, 0)
        );
        assert_eq!(
            (
                gu.u32(E + SECOND_SET).unwrap(),
                gu.u32(E + SECOND_SET + 4).unwrap()
            ),
            (1 << 3, 0)
        );
        assert_eq!(
            (
                gu.u32(E + ACTIVE_SET).unwrap(),
                gu.u32(E + ACTIVE_SET + 4).unwrap()
            ),
            (1 << 3, 1 << 8)
        );
        let frame = STACK - 0x40 - FRAME;
        assert_eq!(r.calls[1].args, [frame + OLD_PLAYERS, E + PLAYERS_SET, 64]);
        assert_eq!(r.calls[3].args, [frame + OLD_ACTIVE, E + ACTIVE_SET, 64]);
        // The frame holds the old (clear) sets the listeners read.
        assert_eq!(gu.u32(frame + OLD_PLAYERS).unwrap(), 0);
    }

    #[test]
    fn no_ai_copies_the_players_and_the_override_adds_its_cluster() {
        let mut g = guest();
        // Override kind 2: cluster 33.
        g.put_u16(E + OVERRIDE_KIND, 2)
            .put_u32(E + OVERRIDE_VALUE, 33);
        let r = tick(g, 0);
        assert_eq!(targets(&r), [AI_CLUSTERS], "no listener rows");
        let gu = &r.guest;
        assert_eq!(
            (
                gu.u32(E + ACTIVE_SET).unwrap(),
                gu.u32(E + ACTIVE_SET + 4).unwrap()
            ),
            (1 << 3, 1 << 1)
        );
    }

    #[test]
    fn a_dead_override_object_clears_its_kind() {
        let mut g = guest();
        g.put_u16(E + OVERRIDE_KIND, 1)
            .put_u32(E + OVERRIDE_VALUE, 0xe001_0001);
        g.put_u32(OBJECTS, 0x0069_8000)
            .put_u32(0x0069_8000 + 0x38, 0);
        let r = tick(g, 0);
        assert!(r.result.is_ok());
        assert_eq!(r.guest.u16(E + OVERRIDE_KIND).unwrap(), 0);
    }

    #[test]
    fn an_override_object_gives_its_roots_cluster() {
        let mut g = FakeGuest::new();
        const D: u32 = 0x0069_8000;
        const ROWS_AT: u32 = 0x0069_9000;
        g.put_u32(ENGINE, E)
            .put_u16(E + OVERRIDE_KIND, 1)
            .put_u32(E + OVERRIDE_VALUE, 0xe001_0001);
        g.put_u32(OBJECTS, D)
            .put_u32(D + 0x38, 4)
            .put_u32(D + 0x24, 12)
            .put_u32(D + 0x44, ROWS_AT);
        // Object 1 (salted) at 0x69a000, its parent object 2 at 0x69b000.
        g.put_u16(ROWS_AT + 12, 0xe001)
            .put_u32(ROWS_AT + 12 + 8, 0x0069_a000);
        g.put_u32(0x0069_a000 + 0x14, 0xe002_0002);
        g.put_u32(ROWS_AT + 24 + 8, 0x0069_b000)
            .put_u32(0x0069_b000 + 0x14, u32::MAX);
        g.put_u32(0x0069_b000 + 4, 1 << 8)
            .put_u16(0x0069_b000 + 0x2c, 12);
        assert_eq!(override_cluster(&mut g).unwrap(), 12);
        g.put_u32(0x0069_b000 + 4, 0);
        assert_eq!(override_cluster(&mut g).unwrap(), 0xffff);
    }

    #[test]
    fn the_rows_read_a_clusters_words() {
        let g = guest();
        let rows = BspRows::new(&g, B).unwrap();
        assert_eq!(rows.count(), 64);
        assert_eq!(rows.row(40), Some(vec![0, 1 << 8]));
    }
}
