//! `x::game`: allegiance and game time, typed over the game store where it holds the data
//! and through [`Host`](super::Host) where a virtual call picks the code.

use super::{Word, call};
use crate::cx::AiCx;
use crate::fp;

/// `bfe60` (`edx` a bit index, stack 0 the pair table at `[0x4f55ec] + 0xc4`): whether the bit
/// is set. The table is the game store's second pair table (`sim_game::timers::State`).
pub fn fbfe60(cx: &mut AiCx, index: i32) -> bool {
    let at = index >> 5;
    let word = match usize::try_from(at).ok().and_then(|i| cx.game.timers.pairs_b.get(i)) {
        Some(w) => *w,
        None => {
            // `bfe70`: `sar edx, 5; and eax, [ecx+edx*4]` reads whatever word the index names.
            crate::gap!((), "bfe60: a pair bit outside the 16x16 table, read from guest memory", 0xbfe73u32);
            let table = cx.mem_u32(0x004f_55ec).wrapping_add(0xc4);
            cx.mem_u32(table.wrapping_add((at as u32).wrapping_mul(4)))
        }
    };
    word >> (index & 31) & 1 != 0
}

/// `15e020` (stack 0 and 1 two teams, `ret 8`): the game engine's own allegiance test, a virtual call
/// through the engine object for the running game type (`[0x55e4d0 + [0x4e9ae8]+0xc14 * 4]`). The
/// arguments are the whole stack words the caller pushed: a team's low word is the team, and its high
/// word is whatever the caller's register held (`265d30`'s is the reference's salt).
pub async fn game_engine_team_is_enemy(cx: &mut AiCx<'_>, a: impl Word, b: impl Word) -> bool {
    call(cx, 0x15e020, &[], &[a.word(), b.word()]).await.eax as u8 != 0
}

/// `20f040` (`ax` a team, `eax` the whole word the caller held): whether a clump's team counts for the side
/// the clump queries test. Team 1 and none are told first (0 and 1); in mode 1 the team's pair with 1 is the
/// bit `team * 16 + 1` of the game store's first pair table, set meaning 0 (a team outside 0 to 15 is 1); in
/// mode 2 it is `15e020(eax, 1)`, whose result is the answer; in any other mode it is 1. The mode 2 call is
/// made with the whole `eax`: a caller that sign extended the team passes it so.
pub async fn dialogue_team_get(cx: &mut AiCx<'_>, eax: u32) -> bool {
    let team = eax as u16 as i16;
    if team == 1 {
        return false;
    }
    if team == -1 {
        return true;
    }
    match cx.engine_mode() {
        1 => {
            if !(0..16).contains(&team) {
                return true;
            }
            let index = i32::from(team) * 16 + 1;
            let word = cx.game.timers.pairs_a.get((index >> 5) as usize).copied();
            match word {
                Some(w) => w >> (index & 31) & 1 == 0,
                None => panic!("sim-ai: pair bit {index} lies outside the 16x16 table"),
            }
        }
        2 => game_engine_team_is_enemy(cx, eax, 1u32).await,
        _ => true,
    }
}

/// `1df560` (`cx` a team, `si` another): whether the two stand apart. A team of none stands apart
/// from any; in mode 1 the pair is the clear bit `a * 16 + b` of `bfe60`'s table (both under 16,
/// else apart); in mode 2 it is `15e020(a, b)`; in any other mode the teams differ.
pub async fn game_team_is_enemy(cx: &mut AiCx<'_>, a: i16, b: i16) -> bool {
    if a == -1 || b == -1 {
        return true;
    }
    match cx.engine_mode() {
        1 => {
            if !(0..16).contains(&a) || !(0..16).contains(&b) {
                return true;
            }
            !fbfe60(cx, i32::from(a) * 16 + i32::from(b))
        }
        2 => game_engine_team_is_enemy(cx, a, b).await,
        _ => a != b,
    }
}

/// `1469f0` (stack 0 a float): the whole ticks of `scale` seconds-worth: the tick rate as a float
/// times `scale`, stored as an `f32` and rounded to an integer by the x87 at the game's control word.
pub fn game_seconds_to_ticks_round(cx: &mut AiCx, scale: f32) -> i32 {
    let product = f32::from(cx.tick.rate_hz as i16) * scale;
    let x = fp::x87();
    x.fist32(fp::ld(&x, product))
}

/// `[0x4cf772]`: a byte that holds the send off while it is set.
const SESSION_HOLD: u32 = 0x004c_f772;
/// `[0x4cf77c]`: the network session pointer; its word `+8` is the session's state.
const SESSION: u32 = 0x004c_f77c;

/// The gate of `1e4390` at `1e44d2` to `1e44e6`: `[0x4cf772]` is clear and the session (`[0x4cf77c]`) has a state (`+8`)
/// that is not zero.
pub fn net_unit_control_wanted(cx: &mut AiCx) -> bool {
    let mut hold = [0u8; 1];
    cx.mem_read(SESSION_HOLD, &mut hold);
    if hold[0] != 0 {
        return false;
    }
    let session = cx.mem_u32(SESSION);
    cx.mem_u32(session.wrapping_add(8)) != 0
}

/// `690d0` (`ecx` the session `[0x4cf77c]`, `edx` a slot, stack 0 the packet): the unit control is queued for the network. Unless
/// the session's state (`+8`) is 3 or 5, or the slot's record (`session + 0x8fc + slot * 0x90`) has its first word all ones, the
/// record takes the game tick (`[[0x510c54]+8]`) at `+0x10` and the packet's `0x7c` bytes at `+0x14`.
pub fn process_actor_control(cx: &mut AiCx, slot: u32, packet: &crate::records::UnitControl) {
    let session = cx.mem_u32(SESSION);
    let state = cx.mem_u32(session.wrapping_add(8));
    if state == 3 || state == 5 {
        return;
    }
    let record = session.wrapping_add(0x8fc).wrapping_add(slot.wrapping_mul(0x90));
    if cx.mem_u32(record) == u32::MAX {
        return;
    }
    cx.set_mem_u32(record.wrapping_add(0x10), cx.tick.tick);
    cx.mem_write(record.wrapping_add(0x14), &packet.bytes);
}

/// `210850` (`eax` a pointer to three floats, written, `esi` a pointer to a scenario point of four words):
/// the point's place in the world: its three floats when its word `+0xc` is none, else carried by the
/// frame that word names.
pub async fn ai_point_get_position(cx: &mut AiCx<'_>, point: [u32; 4]) -> [f32; 3] {
    crate::path::refs::ai_point_get_position(cx, located(point)).await
}

/// A scenario point of four words as the port holds it: the floats, and the word at `+0xc` as the sector (all ones for
/// the world's own frame).
pub fn located(point: [u32; 4]) -> crate::path::refs::Located {
    crate::path::refs::Located { point: [f32::from_bits(point[0]), f32::from_bits(point[1]), f32::from_bits(point[2])], sector: point[3] as u16 as i16 }
}

/// `210a30` (`eax` and `edi` two scenario points of four words, read; the answer in `xmm0`): the squared distance
/// between the two places; the points are compared as they are when they name the same frame (word `+0xc`).
pub async fn ai_distance_squared3d(cx: &mut AiCx<'_>, a: [u32; 4], b: [u32; 4]) -> f32 {
    use crate::entry::{Mem, Reg, Slot};
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &a)), Some(Mem::new(Slot::Reg(Reg::Edi), &b))];
    super::call_mem(cx, 0x210a30, &[], &[], &mut mem).await.float
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sim_game::GameState;
    use sim_players::PlayersState;
    use sim_world::{Rng, Tick};

    use super::*;
    use crate::cx::Objects;
    use crate::entry::{Args, Ret};
    use crate::records::UnitControl;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};
    use crate::{Ai, Nav};

    #[derive(Default)]
    struct Mem(BTreeMap<u32, u8>);

    impl Host for Mem {
        fn callout<'a>(&'a mut self, _addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
            Box::pin(async { Ret::default() })
        }
        fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.0.get(&(addr + i as u32)).copied().unwrap_or(0);
            }
        }
        fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.0.insert(addr + i as u32, *b);
            }
        }
    }

    fn word(m: &mut Mem, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        m.read_mem(addr, &mut b);
        u32::from_le_bytes(b)
    }

    /// Runs `body` over an empty store at tick 77 and the host memory `m`.
    fn with_cx<T>(m: &mut Mem, body: impl FnOnce(&mut AiCx<'_>) -> T) -> T {
        let (mut ai, mut objects, mut rng) = (Ai::new(), Objects::default(), Rng::new(1));
        let (players, game, nav, tags) = (PlayersState::default(), GameState::default(), Nav::default(), AiTags::default());
        let mut cx = AiCx {
            ai: &mut ai,
            objects: &mut objects,
            players: &players,
            game: &game,
            rng: &mut rng,
            tick: Tick::new(77, 30),
            tags: &tags,
            nav: &nav,
            host: m,
        };
        body(&mut cx)
    }

    /// `bfe70`: a bit past the store's 16x16 table reads the word the index names past the guest's table
    /// at `[0x4f55ec] + 0xc4`, a gap.
    #[test]
    fn a_pair_bit_past_the_table_reads_the_guests_word_there() {
        let table = 0x0200_0000u32;
        let mut m = Mem::default();
        m.write_mem(0x004f_55ec, &table.to_le_bytes());
        m.write_mem(table + 0xc4 + 16 * 4, &(1u32 << 5).to_le_bytes());
        let (set, clear) = logging::gap::carry_on(|| with_cx(&mut m, |cx| (fbfe60(cx, 16 * 32 + 5), fbfe60(cx, 16 * 32 + 6))));
        assert!(set);
        assert!(!clear);
    }

    const SESSION_AT: u32 = 0x0100_0000;

    fn session(m: &mut Mem, state: u32) {
        m.write_mem(SESSION, &SESSION_AT.to_le_bytes());
        m.write_mem(SESSION_AT + 8, &state.to_le_bytes());
    }

    /// `1e44d2`: sent when `[0x4cf772]` is clear and the session's `+8` is not zero.
    #[test]
    fn the_unit_control_gate_reads_the_session() {
        let mut m = Mem::default();
        assert!(!with_cx(&mut m, net_unit_control_wanted));
        session(&mut m, 2);
        assert!(with_cx(&mut m, net_unit_control_wanted));
        m.write_mem(SESSION_HOLD, &[1]);
        assert!(!with_cx(&mut m, net_unit_control_wanted));
    }

    /// `690d0`: the slot's record takes the tick at `+0x10` and the 0x7c packet bytes at `+0x14`, unless the session's
    /// state is 3 or 5 or the record's first word is all ones.
    #[test]
    fn a_unit_control_is_queued_in_the_slots_record() {
        let mut packet = UnitControl::default();
        packet.bytes[0] = 0x86;
        packet.bytes[0x7b] = 0x5a;
        let record = SESSION_AT + 0x8fc + 2 * 0x90;
        let mut m = Mem::default();
        session(&mut m, 2);
        m.write_mem(record, &0u32.to_le_bytes());
        with_cx(&mut m, |cx| process_actor_control(cx, 2, &packet));
        assert_eq!(word(&mut m, record + 0x10), 77);
        assert_eq!(word(&mut m, record + 0x14) & 0xff, 0x86);
        assert_eq!(word(&mut m, record + 0x14 + 0x78) >> 24, 0x5a);
        // No record for a slot whose first word is all ones, none in session state 3 or 5.
        let (mut none, mut busy) = (Mem::default(), Mem::default());
        session(&mut none, 2);
        none.write_mem(record, &u32::MAX.to_le_bytes());
        session(&mut busy, 3);
        for m in [&mut none, &mut busy] {
            with_cx(m, |cx| process_actor_control(cx, 2, &packet));
            assert_eq!(word(m, record + 0x10), 0);
        }
    }
}
