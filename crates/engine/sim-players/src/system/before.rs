//! Tick phase 1, `players_before` `0x0014d3a0`, as a system over the
//! stores (docs/engine/sim-world/sim-world.md, "Systems"). The body is read from
//! `h2 disasm`. `P` is a player's datum (by its own offsets), `E` the
//! engine globals, `G` the players' globals block, `R` the tick record:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 0 | the prologue | `14d2a0` |
//! | 1 | each valid player with flags `+2` bit 0 set, bit 1 clear and no unit (`+0x2c` = -1): mode 2 (a client's machine = 4 or `15dd40` false): `14f0f0`; else the player joins the pick list. Mode 1 (not a client): flag `0x8` in `+2`: `14f2e0`; else `138820` and `1388a0` both true: `14cd80` | `15dd40`, `14f0f0`, `14f2e0` |
//! | 2 | while the list has entries: pick `n > 1 ? (s >> 16) % n : 0` (one draw of the World's stream); `15dd40` true: `14f2e0`, `15ed60`; else flag `0x8`: `+0x164` = `fistp(delay * rate)`; the last entry takes the picked one's place | `15dd40`, `14f2e0`, `15ed60` |
//! | 3 | the co-op respawn walk | `14cdd0` |
//! | 4 | each player with a unit (`+0x2c`, else `+0x30`): the topmost parent's `(i16) +0x2c` goes to `player+0x2a` unless -1 | |
//! | 5 | each player whose bit is set in `R+8` and whose entry `14d0a0` accepts: a unit with object flag `+0x134` bit 0 takes the unit path, otherwise the no-unit path | see below |
//!
//! Step 5, unit path: entry `+0x1d` bit 0 (the accept action, A, on its
//! first tick) with the display shown and the (held clear or `163b60`
//! false) pair clears `[0x547f73]`, `[0x547f70]` and sets `[0x547f72]`:
//! the cutscene skip a press asks for (`display_shown` is the skip byte
//! `[0x510c50]+6`, `display_held` the outro byte `+0x22`; the main loop's
//! `0x12bad0` runs it, `engine::cinematic_skip`). With `[G+6]` set, object `+0x12c` -1 calls `150790`
//! and the player is done. Else the entry is copied, `14d040` rebuilds the
//! copy when `[G+7]` is set and `P+0x28` is not -1, `14f6f0` applies it to
//! the player, and `1e6b00`, `14f820` and `1505f0` take it. No-unit path
//! (`P+0x28` not -1): `162c50`, `2259f0` and the entry's `+0x1c` bit 1
//! decide whether `+2` bit 9 is set (`2259a0`, then `a9400` on a client's
//! machine or `162d00`) or bit 10 is.
//!
//! In Rust: `14d0a0`, `14d040`, `14f6f0` ([`super::entry`]), `162c50`, the
//! co-op trio `138820`, `1388a0`, `14cd80`, the respawn timer and the pick
//! ([`super::leaves`]). The seams are [`BeforeSeams`].

use std::future::Future;

use sim_world::Handle;

use super::entry::{Entry, apply_flags};
use super::{Env, MACHINE_CLIENT, NONE, Stores, body_u8, leaves, u16_at, u32_at};

/// The boundary services and remaining guest callees of `players_before`.
/// A guest callee receives the stores before it runs, and the adapter reads
/// them back afterwards. A service that takes an entry may change it.
pub trait BeforeSeams {
    type Error;

    /// `14d2a0`: machines coming and going set the players' presence bit.
    fn prologue(
        &mut self,
        st: &mut Stores<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `15dd40`: the player may spawn now.
    fn spawn_ok(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// `14f0f0`: the player waits to respawn.
    fn respawn_a(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `14f2e0`: spawn the player.
    fn spawn_at(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `15ed60`: the spawn is done.
    fn spawn_done(
        &mut self,
        st: &mut Stores<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `14cdd0`: the co-op respawn walk, every tick.
    fn coop_walk(
        &mut self,
        st: &mut Stores<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `163b60`: the display test.
    fn display_test(
        &mut self,
        st: &mut Stores<'_>,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// The three bytes at `[0x547f70..0x547f73]` (not a store): `+3` and
    /// `+0` cleared, `+2` set.
    fn hud_flags(
        &mut self,
        st: &mut Stores<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `150790`: a unit with no body of its own.
    fn no_body(
        &mut self,
        st: &mut Stores<'_>,
        unit: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `1e6b00`: the user's last two entries.
    fn user_entry(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        entry: &mut Entry,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `14f820`: the entry's reply to the unit.
    fn reply_c(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `1505f0`: the entry's controls to the unit.
    fn reply_d(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The classic jetpack cheat in force for this tick (`sim_game::cheats`):
    /// a unit path's entry copy takes the cheat's controls
    /// ([`crate::jetpack::entry_flags`]) before anything reads it.
    /// Off by default, so retail.
    fn jetpack(&self) -> bool {
        false
    }
    /// `2259f0`: the player may take another spectate mark.
    fn may_mark(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// `2259a0`: one more mark.
    fn mark(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `a9400`: a client's machine sends the spectated player.
    fn client_mark(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        found: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `162d00`: the spectated player's event and peer.
    fn local_mark(
        &mut self,
        st: &mut Stores<'_>,
        found: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// The phase.
pub async fn run<S: BeforeSeams>(
    st: &mut Stores<'_>,
    env: &Env,
    seams: &mut S,
) -> Result<(), S::Error> {
    seams.prologue(st).await?;
    // Step 1: scan the players.
    let mut list: Vec<Handle> = Vec::new();
    let mut from = 0i32;
    while let Some(h) = st.next_player(from) {
        from = i32::from(h.index()) + 1;
        let Some(p) = st.player(h) else { continue };
        let word = p.u16_at(2);
        if word & 2 != 0 || word & 1 == 0 || p.u32_at(0x2c) != NONE {
            continue;
        }
        if env.mode == 2 {
            let ok = env.machine != MACHINE_CLIENT && seams.spawn_ok(st, h).await?;
            if ok {
                list.push(h);
            } else {
                seams.respawn_a(st, h).await?;
            }
        } else if env.mode == 1 && env.machine != MACHINE_CLIENT {
            if word & 8 != 0 {
                seams.spawn_at(st, h).await?;
            } else if leaves::coop_game(env) && leaves::coop_respawns(env) {
                leaves::coop_start(st.globals_mut(), env);
            }
        }
    }
    // Step 2: the random pick.
    while !list.is_empty() {
        let n = list.len() as u32;
        let chosen = leaves::pick(&mut *st.rng, n) as usize;
        let h = list[chosen];
        if seams.spawn_ok(st, h).await? {
            seams.spawn_at(st, h).await?;
            seams.spawn_done(st).await?;
        } else if let Some(slot) = st.slot(h.raw()) {
            if let Some(p) = st.player_mut(slot) {
                if p.u8_at(2) & 8 != 0 {
                    p.set_u32(
                        0x164,
                        leaves::respawn_timer(env.respawn_delay, env.rate) as u32,
                    );
                }
            }
        }
        let last = list.len() - 1;
        list[chosen] = list[last];
        list.pop();
    }
    // Step 3.
    seams.coop_walk(st).await?;
    // Step 4: a player takes its unit's topmost parent's team.
    let mut from = 0i32;
    while let Some(h) = st.next_player(from) {
        from = i32::from(h.index()) + 1;
        let Some(p) = st.player(h) else { continue };
        let mut unit = p.u32_at(0x2c);
        if unit == NONE {
            unit = p.u32_at(0x30);
            if unit == NONE {
                continue;
            }
        }
        let top = st.top_parent(unit);
        let team = st.object(top).and_then(|o| u16_at(&o.body, 0x2c));
        if let Some(v) = team.filter(|v| *v != 0xffff) {
            if let Some(p) = st.player_mut(h) {
                p.set_u16(0x2a, v);
            }
        }
    }
    // Step 5: the record's per-player entries.
    let mut from = 0i32;
    while let Some(h) = st.next_player(from) {
        from = i32::from(h.index()) + 1;
        let i = usize::from(h.index());
        if env.mask & (1u32 << (i & 31)) == 0 {
            continue;
        }
        let Some(entry) = env.entries.get(i).copied() else {
            continue;
        };
        if !entry.applies(env.range_max, env.range_min) {
            continue;
        }
        let Some(unit) = st.player(h).map(|p| p.u32_at(0x2c)) else {
            continue;
        };
        // The unit's body: the flag the path turns on and the word `150790`
        // asks about.
        let body = if unit == NONE {
            None
        } else {
            st.object(unit).map(|o| {
                (
                    body_u8(o, 0x134).unwrap_or(0) & 1 != 0,
                    u32_at(&o.body, 0x12c),
                )
            })
        };
        if let Some((true, parent)) = body {
            if entry.u8_at(0x1d) & 1 != 0 && env.display_shown {
                let on = if env.display_held {
                    !seams.display_test(st).await?
                } else {
                    true
                };
                if on {
                    seams.hud_flags(st).await?;
                }
            }
            let g = |o: usize| st.globals().get(o).copied().unwrap_or(0);
            let (g6, g7) = (g(6), g(7));
            if g6 != 0 {
                if parent == Some(NONE) {
                    seams.no_body(st, unit).await?;
                }
                continue;
            }
            let mut local = entry;
            // The jetpack cheat's controls on the held flags, ahead of every
            // reader of the copy (`crate::jetpack`). The debug build made
            // them in its controller read, which runs before the tick,
            // outside the cheats' scope.
            if seams.jetpack() {
                let flags = crate::jetpack::entry_flags(&*st.objects, unit, local.u32_at(0));
                local.set_u32(0, flags);
            }
            if g7 != 0 && st.player(h).is_some_and(|p| p.u16_at(0x28) != 0xffff) {
                local.neutral();
            }
            if let Some(p) = st.player_mut(h) {
                apply_flags(p, &mut local);
            }
            seams.user_entry(st, h, &mut local).await?;
            // Retail reads `P+0x2c` again for each of the two calls
            // (`14d7cd`, `14d7dc`): a unit the call before it changed is
            // the one the next call takes.
            let unit_now = |st: &Stores<'_>| st.player(h).map_or(NONE, |p| p.u32_at(0x2c));
            let unit = unit_now(&*st);
            seams.reply_c(st, h, unit, &mut local).await?;
            let unit = unit_now(&*st);
            seams.reply_d(st, h, unit, &mut local).await?;
        } else {
            if st.player(h).is_none_or(|p| p.u16_at(0x28) == 0xffff) {
                continue;
            }
            let Some(found) = leaves::spectate(st, env, h) else {
                continue;
            };
            if !seams.may_mark(st, h).await? {
                continue;
            }
            let word = st.player(h).map_or(0, |p| p.u16_at(2));
            if entry.u8_at(0x1c) & 2 != 0 {
                if word & 0x200 == 0 && word & 0x400 != 0 {
                    if let Some(p) = st.player_mut(h) {
                        p.set_u16(2, word | 0x200);
                    }
                    seams.mark(st, h).await?;
                    if env.machine == MACHINE_CLIENT {
                        seams.client_mark(st, h, found).await?;
                    } else {
                        seams.local_mark(st, found).await?;
                    }
                }
                if let Some(p) = st.player_mut(h) {
                    p.set_u8(3, p.u8_at(3) & 0xfb);
                }
            } else if let Some(p) = st.player_mut(h) {
                p.set_u16(2, (word & 0xfdff) | 0x400);
            }
        }
    }
    Ok(())
}
