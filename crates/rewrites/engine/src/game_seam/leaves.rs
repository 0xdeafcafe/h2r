//! Leaf guest functions the game rows called, as Rust over the guest memory
//! no store holds (docs/rewrites/sim-world/sim-world.md, "The phase stores"). Each is a
//! port of one retail function, registers and order as the guest has them;
//! the row bodies run them through `Callouts::frame`, so the call, its
//! scatter before it and its import after it are gone.
//!
//! | Function | Retail | What |
//! |---|---|---|
//! | `entity_queue` | `0xb58c0` | ORs update flags into a replicated entity's queued word |
//! | `user_view_clear` | `0x13ac42` | a local user's `0x270`-byte view record zeroed, its seven leading words -1 |
//! | `forget_peer` | `0x69580` | a leaving player's peer record reset and its bit cleared from each connected peer's mask |
//! | `engine_hook` | `0x158140`, with `0x196780` and `0x161e60` | the teams with a player compared with the engine globals' two team words; on a change both rewritten, the entity queued, the team flags set, a new team's row count set |
//! | `bank_scores` | `0x1e97b0` | the results block's players' and teams' score words |
//!
//! The ones that read a store's records (the engine's words, the game's
//! over flag) take them as arguments, from the store, so the guest's copy
//! is not read.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::engine::RESULTS_BLOCK;
use sim_game::rows::Banked;

/// The network session pointer; `+4` is the entity table, `+8` the state.
pub const NETWORK: u32 = 0x004c_f77c;
/// The network state in which a host queues entity updates.
const HOSTING: u32 = 4;
/// The entity table's header, before its `0x20`-byte rows.
const ENTITY_ROWS: u32 = 0x2098;
/// The entity table's pointer to each entity's replication row (`8` bytes,
/// byte `+0x44` bit 2: the entity replicates).
const ENTITY_REPLICATION: u32 = 0x20a4;
/// An entity row's queued update word.
const QUEUED: u32 = 0x20;

/// `0xb58c0 (entity, flags)`, `ret 8`: on a host in network state 4, ORs
/// `flags` into the entity's queued update word when the entity is
/// replicated (bit 2 of its row's `+0x44`). In any other state, or for an
/// entity that is not replicated, nothing happens.
pub fn entity_queue(m: &mut dyn GuestMemory, entity: u32, flags: u32) -> Result<(), MemFault> {
    let network = m.u32(NETWORK)?;
    if m.u32(network.wrapping_add(8))? != HOSTING {
        return Ok(());
    }
    let table = m.u32(network.wrapping_add(4))?;
    let replication = m.u32(table.wrapping_add(ENTITY_REPLICATION))?;
    let slot = entity & 0x3ff;
    if m.u8(replication.wrapping_add(slot.wrapping_mul(8)).wrapping_add(0x44))? & 4 == 0 {
        return Ok(());
    }
    let word = table.wrapping_add(ENTITY_ROWS).wrapping_add(slot << 5).wrapping_add(QUEUED);
    let queued = m.u32(word)?;
    m.set_u32(word, queued | flags)
}

/// The local users' view records: `0x270` bytes each.
const USER_VIEWS: u32 = 0x004e_69d0;
const USER_VIEW: u32 = 0x270;

/// `0x13ac42 (edx: user)`: the user's view record zeroed (`0x9c` words), then
/// its first seven words set to -1.
pub fn user_view_clear(m: &mut dyn GuestMemory, user: i32) -> Result<(), MemFault> {
    let at = USER_VIEWS.wrapping_add((user as u32).wrapping_mul(USER_VIEW));
    for w in 0..(USER_VIEW / 4) {
        m.set_u32(at.wrapping_add(4 * w), 0)?;
    }
    for w in 0..7 {
        m.set_u32(at.wrapping_add(4 * w), u32::MAX)?;
    }
    Ok(())
}

/// A peer table's connected-peer pointers (`+0x40`, 15 of them) and its
/// `0x88`-byte per-player records (from `+0x7c`).
const PEER_POINTERS: u32 = 0x40;
const PEERS: u32 = 15;
const PEER_RECORDS: u32 = 0x7c;
const PEER_RECORD: u32 = 0x88;
/// The peer states the walk keeps: bits 2 and 4 of its mask `0x14`.
const PEER_STATES: u32 = 0x14;

/// `0x69580 (eax: player, ecx: peer table)`: the player's record (`+0x7c`
/// of `0x88` bytes by its index) has `+0x20` cleared and its first three
/// words set to -1; then every peer whose state byte (`+2`) is 2 or 4, that
/// is not at -1 (`+0x3c`) and has `+0x75` set loses the player's bit from its
/// word `+0x7c`.
pub fn forget_peer(m: &mut dyn GuestMemory, player: u32, table: u32) -> Result<(), MemFault> {
    let index = player & 0xffff;
    let record = table.wrapping_add(PEER_RECORDS).wrapping_add(index.wrapping_mul(PEER_RECORD));
    m.set_u32(record.wrapping_add(0x20), 0)?;
    for w in 0..3 {
        m.set_u32(record.wrapping_add(4 * w), u32::MAX)?;
    }
    for i in 0..PEERS {
        let peer = m.u32(table.wrapping_add(PEER_POINTERS).wrapping_add(4 * i))?;
        if peer == 0 || PEER_STATES & (1u32 << (u32::from(m.u8(peer.wrapping_add(2))?) & 31)) == 0 {
            continue;
        }
        if m.u32(peer.wrapping_add(0x3c))? == u32::MAX || m.u8(peer.wrapping_add(0x75))? == 0 {
            continue;
        }
        let word = peer.wrapping_add(0x7c);
        let mask = m.u32(word)?;
        m.set_u32(word, mask & !(1u32 << (index & 31)))?;
    }
    Ok(())
}

/// The results block's players: `0x1c` bytes each from `+0x1c`, whose words
/// are the pending score (`-0x18`), the total (`-0x16`), two cleared
/// half-words (`-6`, `-4`) and a cleared word (`+0`).
const BLOCK_PLAYERS: u32 = 16;
const BLOCK_PLAYER: u32 = 0x1c;
/// The results block's teams: `0x12` bytes each from `+0x1c4`, whose words
/// are the pending score (`+0`, the store's) and the total (`+2`).
const BLOCK_TEAMS: u32 = 0x1c4;
const BLOCK_TEAM: u32 = 0x12;

/// `0x1e97b0 (block)`, `ret 4`, the part of it the guest's block holds:
/// each player with a pending score (`block + 0x1c * (i + 1) - 0x18`) adds
/// it to its total and, while the game is not over, clears it; every
/// player's two half-words and its word are cleared; each team the store
/// handed a score ([`Banked::teams`]) adds it to its total. An entity
/// update is queued for the game's entity (`G+0x28`) with bit `i` for a
/// player and bit `16 + t` for a team, when there is one.
pub fn bank_scores(m: &mut dyn GuestMemory, banked: &Banked) -> Result<(), MemFault> {
    let block = banked.block;
    let entity = m.u32(block.wrapping_sub(RESULTS_BLOCK).wrapping_add(0x28))?;
    for i in 0..BLOCK_PLAYERS {
        let at = block.wrapping_add(0x1c).wrapping_add(BLOCK_PLAYER * i);
        let pending = m.u16(at.wrapping_sub(0x18))?;
        m.set_u16(at.wrapping_sub(6), 0)?;
        m.set_u32(at, 0)?;
        m.set_u16(at.wrapping_sub(4), 0)?;
        if pending == 0 {
            continue;
        }
        let total = m.u16(at.wrapping_sub(0x16))?;
        m.set_u16(at.wrapping_sub(0x16), total.wrapping_add(pending))?;
        if !banked.finished {
            m.set_u16(at.wrapping_sub(0x18), 0)?;
        }
        if entity != u32::MAX {
            entity_queue(m, entity, 1 << i)?;
        }
    }
    for (t, &taken) in banked.teams.iter().enumerate() {
        if taken == 0 {
            continue;
        }
        let at = block.wrapping_add(BLOCK_TEAMS).wrapping_add(BLOCK_TEAM * t as u32);
        let total = m.u16(at.wrapping_add(2))?;
        m.set_u16(at.wrapping_add(2), total.wrapping_add(taken as u16))?;
        if entity != u32::MAX {
            entity_queue(m, entity, 1 << (16 + t))?;
        }
    }
    Ok(())
}

/// `[0x4e9ae8]`: the engine globals. `+0xc` is the word of the teams with a
/// listed player and `+0xe` the word of the teams that have had one,
/// `+0x24` its entity, `+0xc14` the engine's index.
const ENGINE_GLOBALS: u32 = 0x004e_9ae8;
/// `[0x4e6948]`: the game engine's block; `+0x184` bit 0 is the net flag.
const GAME_ENGINE: u32 = 0x004e_6948;
/// The engine objects, by `[ENGINE_GLOBALS + 0xc14]`.
const ENGINES: u32 = 0x0055_e4d0;
/// The bytes the team notices read: shown (`0x510ca0`), quiet (`0x510ca1`
/// and, for `196780`, `0x510cb1`).
const NOTICES_SHOWN: u32 = 0x0051_0ca0;
const NOTICES_QUIET: u32 = 0x0051_0ca1;
const FLAGS_QUIET: u32 = 0x0051_0cb1;
/// The 16 team flags `196780` sets, `0x18` bytes apart.
const TEAM_FLAGS: u32 = 0x0051_1a74;
const TEAM_FLAG: u32 = 0x18;
/// The 8 team rows the hook's loop sets a count in (`+0`, low 15 bits),
/// `0x5a` bytes apart, and the two words the count comes from.
const TEAM_ROWS: u32 = 0x0051_5694;
const TEAM_ROW: u32 = 0x5a;
const TEAM_COUNTS: u32 = 0x0046_ddc8;

/// `0x161e60 (ecx: team)`: the engine is loaded, the net flag is set and the
/// team (0 to 7) has had a player.
fn team_announced(m: &dyn GuestMemory, team: u32) -> Result<bool, MemFault> {
    let globals = m.u32(ENGINE_GLOBALS)?;
    let index = m.u32(globals.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(false);
    }
    if m.u8(m.u32(GAME_ENGINE)?.wrapping_add(0x184))? & 1 == 0 || team >= 8 {
        return Ok(false);
    }
    Ok(u32::from(m.u16(globals.wrapping_add(0xe))?) >> team & 1 != 0)
}

/// `0x196780`: with the notices shown and not quiet (`0x510cb1`), each of the
/// 16 team flags whose team `0x161e60` answers for is set.
fn flag_teams(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if m.u8(NOTICES_SHOWN)? == 0 || m.u8(FLAGS_QUIET)? != 0 {
        return Ok(());
    }
    for team in 0..16 {
        let at = TEAM_FLAGS.wrapping_add(team * TEAM_FLAG);
        if team_announced(m, team)? && m.u8(at)? == 0 {
            m.set_u8(at, 1)?;
        }
    }
    Ok(())
}

/// `0x158140`, the engine hook of a player leaving on a client or host with
/// the net flag: the teams with a player (`players`, each its team byte and
/// whether it is leaving; -1 is none) compared with the words at
/// `[0x4e9ae8] + 0xc` (teams with a listed player) and `+0xe` (teams that
/// have had one). Nothing changed, nothing more. Else both words are
/// rewritten (`+0xe` only ever gains), the engine's entity is queued with
/// flag 1 (`0xb58c0`), `196780` flags the teams, and each team that has newly
/// a listed player gets its row's count (`0x515694 + 0x5a * team`, low 15
/// bits) from the words at `0x46ddc8` and `0x46ddca`: the first if above 1,
/// else 1 when the second is not 0, else 0.
pub fn engine_hook(m: &mut dyn GuestMemory, players: &[(i8, bool)]) -> Result<(), MemFault> {
    engine_hook_with(m, players, &mut |m, entity| entity_queue(m, entity, 1))
}

/// [`engine_hook`] with the entity queue `0xb58c0 (entity, 1)` as `queue`
/// (the differential logs it).
pub fn engine_hook_with(
    m: &mut dyn GuestMemory,
    players: &[(i8, bool)],
    queue: &mut dyn FnMut(&mut dyn GuestMemory, u32) -> Result<(), MemFault>,
) -> Result<(), MemFault> {
    let globals = m.u32(ENGINE_GLOBALS)?;
    let (listed, had) = (u32::from(m.u16(globals.wrapping_add(0xc))?), u32::from(m.u16(globals.wrapping_add(0xe))?));
    let (mut now, mut ever) = (0u32, 0u32);
    for &(team, leaving) in players {
        if team == -1 {
            continue;
        }
        let bit = 1u32 << (team as u32 & 31);
        ever |= bit;
        if !leaving {
            now |= bit;
        }
    }
    if now == listed && ever == had {
        return Ok(());
    }
    let fresh = !listed & now;
    m.set_u16(globals.wrapping_add(0xc), now as u16)?;
    m.set_u16(globals.wrapping_add(0xe), (had | ever) as u16)?;
    let index = m.u32(globals.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? != 0 {
        let entity = m.u32(globals.wrapping_add(0x24))?;
        if entity != u32::MAX {
            queue(m, entity)?;
        }
    }
    flag_teams(m)?;
    if m.u8(NOTICES_SHOWN)? == 0 || m.u8(NOTICES_QUIET)? != 0 {
        return Ok(());
    }
    let (first, second) = (u32::from(m.u16(TEAM_COUNTS)?), u32::from(m.u16(TEAM_COUNTS + 2)?));
    let count = if first > 1 { first } else { u32::from(second >= 1) };
    for team in 0..8u32 {
        if fresh >> team & 1 == 0 {
            continue;
        }
        let at = TEAM_ROWS.wrapping_add(team * TEAM_ROW);
        let old = m.u16(at)?;
        m.set_u16(at, (old & 0x8000) | (count as u16 & 0x7fff))?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_user_view_is_zeroed_with_seven_words_at_minus_one() {
        let mut g = FakeGuest::new();
        g.map(USER_VIEWS & !0xfff, 0x2000);
        for w in 0..(4 * USER_VIEW / 4) {
            g.put_u32(USER_VIEWS + 4 * w, 0x1111_1111);
        }
        user_view_clear(&mut g, 1).unwrap();
        let at = USER_VIEWS + USER_VIEW;
        for w in 0..(USER_VIEW / 4) {
            let want = if w < 7 { u32::MAX } else { 0 };
            assert_eq!(g.u32(at + 4 * w).unwrap(), want, "word {w}");
        }
        assert_eq!(g.u32(USER_VIEWS + USER_VIEW - 4).unwrap(), 0x1111_1111, "the user before is untouched");
        assert_eq!(g.u32(at + USER_VIEW).unwrap(), 0x1111_1111, "the user after is untouched");
    }

    #[test]
    fn a_leaving_player_is_forgotten_by_the_connected_peers_only() {
        const TABLE: u32 = 0x0068_0000;
        const PEER: u32 = 0x0069_0000;
        let mut g = FakeGuest::new();
        g.map(TABLE, 0x2000).map(PEER, 0x1000);
        // Peer slot 0 is connected (state 2), slot 1 is in state 3, slot 2 has no link
        // (`+0x3c` -1), slot 3 is not flagged (`+0x75` 0); every mask is all ones.
        for (slot, (state, link, flag)) in [(2u8, 0u32, 1u8), (3, 0, 1), (4, u32::MAX, 1), (4, 0, 0)].into_iter().enumerate() {
            let p = PEER + 0x100 * slot as u32;
            g.put_u32(TABLE + PEER_POINTERS + 4 * slot as u32, p);
            g.put_u8(p + 2, state).put_u32(p + 0x3c, link).put_u8(p + 0x75, flag).put_u32(p + 0x7c, u32::MAX);
        }
        g.put_u32(TABLE + PEER_RECORDS + 3 * PEER_RECORD + 0x20, 7);
        forget_peer(&mut g, 0x8001_0003, TABLE).unwrap();
        let record = TABLE + PEER_RECORDS + 3 * PEER_RECORD;
        assert_eq!((g.u32(record).unwrap(), g.u32(record + 4).unwrap(), g.u32(record + 8).unwrap(), g.u32(record + 0x20).unwrap()), (u32::MAX, u32::MAX, u32::MAX, 0));
        assert_eq!(g.u32(PEER + 0x7c).unwrap(), !(1u32 << 3), "the connected peer drops the bit");
        for slot in 1..4u32 {
            assert_eq!(g.u32(PEER + 0x100 * slot + 0x7c).unwrap(), u32::MAX, "peer {slot} is left alone");
        }
    }

    /// The engine globals at `G`, an engine loaded (index 2), the net flag
    /// set, the notices shown, the team words `before` (listed, had).
    fn hook_world(before: (u16, u16)) -> FakeGuest {
        const G: u32 = 0x0066_0000;
        const MODE: u32 = 0x0066_1000;
        let mut g = FakeGuest::new();
        g.map(G, 0x1000).map(MODE, 0x1000).map(ENGINES & !0xfff, 0x1000).map(NOTICES_SHOWN & !0xfff, 0x1000);
        g.map(TEAM_FLAGS & !0xfff, 0x1000).map(TEAM_ROWS & !0xfff, 0x1000).map(TEAM_COUNTS & !0xfff, 0x1000);
        g.map(ENGINE_GLOBALS & !0xfff, 0x1000).map(GAME_ENGINE & !0xfff, 0x1000);
        g.put_u32(ENGINE_GLOBALS, G).put_u32(GAME_ENGINE, MODE).put_u8(MODE + 0x184, 1);
        g.put_u32(G + 0xc14, 2).put_u32(ENGINES + 8, 0x0047_0000).put_u32(G + 0x24, u32::MAX);
        g.put_u16(G + 0xc, before.0).put_u16(G + 0xe, before.1);
        g.put_u8(NOTICES_SHOWN, 1);
        g.put_u16(TEAM_COUNTS, 0).put_u16(TEAM_COUNTS + 2, 1);
        g
    }

    #[test]
    fn the_engine_hook_changes_nothing_when_the_teams_are_as_they_were() {
        let mut g = hook_world((0b11, 0b11));
        engine_hook(&mut g, &[(0, false), (1, false), (-1, false)]).unwrap();
        assert_eq!((g.u16(0x0066_0000 + 0xc).unwrap(), g.u8(TEAM_FLAGS).unwrap(), g.u16(TEAM_ROWS).unwrap()), (0b11, 0, 0));
    }

    #[test]
    fn the_engine_hook_rewrites_the_words_flags_the_teams_and_counts_a_new_team() {
        // Team 0 had a player and has none listed now; team 2 is new.
        let mut g = hook_world((0b01, 0b01));
        g.put_u16(TEAM_ROWS + 2 * TEAM_ROW, 0x8000);
        engine_hook(&mut g, &[(0, true), (2, false)]).unwrap();
        assert_eq!((g.u16(0x0066_0000 + 0xc).unwrap(), g.u16(0x0066_0000 + 0xe).unwrap()), (0b100, 0b101));
        assert_eq!(g.u16(TEAM_ROWS + 2 * TEAM_ROW).unwrap(), 0x8001, "the second word is not 0: a count of 1, bit 15 kept");
        assert_eq!(g.u16(TEAM_ROWS).unwrap(), 0, "team 0 is not new");
        // The teams that have had a player (0 and 2) are flagged by `196780`.
        let flags: Vec<u8> = (0..4).map(|t| g.u8(TEAM_FLAGS + t * TEAM_FLAG).unwrap()).collect();
        assert_eq!(flags, [1, 0, 1, 0]);
    }

    #[test]
    fn the_engine_hook_queues_the_entity_and_takes_the_count_from_the_first_word() {
        let mut g = hook_world((0, 0));
        host(&mut g, 5);
        g.put_u32(0x0066_0000 + 0x24, 5);
        g.put_u16(TEAM_COUNTS, 6);
        engine_hook(&mut g, &[(1, false)]).unwrap();
        assert_eq!(g.u32(TABLE + ENTITY_ROWS + (5 << 5) + QUEUED).unwrap(), 1);
        assert_eq!(g.u16(TEAM_ROWS + TEAM_ROW).unwrap(), 6);
    }

    #[test]
    fn the_engine_hook_without_notices_leaves_the_rows_and_flags_alone() {
        let mut g = hook_world((0, 0));
        g.put_u8(NOTICES_SHOWN, 0);
        engine_hook(&mut g, &[(1, false)]).unwrap();
        assert_eq!((g.u16(0x0066_0000 + 0xc).unwrap(), g.u8(TEAM_FLAGS + TEAM_FLAG).unwrap(), g.u16(TEAM_ROWS + TEAM_ROW).unwrap()), (0b10, 0, 0));
    }

    pub(crate) const NET: u32 = 0x0067_0000;
    pub(crate) const TABLE: u32 = 0x0067_8000;
    pub(crate) const ROWS: u32 = 0x0067_4000;

    /// `g` as a host in network state 4 whose entity `slot` replicates.
    pub(crate) fn host(g: &mut FakeGuest, slot: u32) {
        g.map(NET, 0x100).map(TABLE, 0xb000).map(ROWS, 0x3000);
        g.put_u32(NETWORK, NET).put_u32(NET + 4, TABLE).put_u32(NET + 8, HOSTING);
        g.put_u32(TABLE + ENTITY_REPLICATION, ROWS).put_u8(ROWS + 8 * slot + 0x44, 4);
    }

    /// A guest that is a host ([`host`]).
    pub(crate) fn network(slot: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        host(&mut g, slot);
        g
    }

    /// The queued word of entity `slot`.
    pub(crate) fn queued(g: &FakeGuest, slot: u32) -> u32 {
        g.u32(TABLE + ENTITY_ROWS + (slot << 5) + QUEUED).unwrap()
    }

    #[test]
    fn a_replicated_entity_on_a_host_gets_its_flags_ored_in() {
        let mut g = network(0x77);
        g.put_u32(TABLE + ENTITY_ROWS + (0x77 << 5) + QUEUED, 0x10);
        entity_queue(&mut g, 0xabcd_0077, 2).unwrap();
        entity_queue(&mut g, 0x77, 8).unwrap();
        assert_eq!(queued(&g, 0x77), 0x1a, "the salt is not part of the slot");
    }

    #[test]
    fn nothing_is_queued_off_a_host_or_for_an_entity_that_does_not_replicate() {
        let mut g = network(0x77);
        entity_queue(&mut g, 0x78, 2).unwrap();
        assert_eq!(queued(&g, 0x78), 0);
        for state in [0, 3, 5] {
            g.put_u32(NET + 8, state);
            entity_queue(&mut g, 0x77, 2).unwrap();
            assert_eq!(queued(&g, 0x77), 0, "network state {state}");
        }
    }

    #[test]
    fn the_slot_is_ten_bits() {
        let mut g = network(0x3ff);
        entity_queue(&mut g, 0xffff_ffff, 1).unwrap();
        assert_eq!(queued(&g, 0x3ff), 1);
    }

    #[test]
    fn an_unmapped_session_is_a_fault() {
        assert!(entity_queue(&mut FakeGuest::new(), 1, 1).is_err());
    }

    const GAME: u32 = 0x0069_0000;
    const BLOCK: u32 = GAME + RESULTS_BLOCK;

    /// A game whose entity (`G+0x28`) is `entity`, with player 2 holding 5
    /// pending and 10 banked, and team 3 a total of 1.
    fn block(entity: u32) -> FakeGuest {
        let mut g = network(0x77);
        g.map(GAME, 0x1000);
        g.put_u32(GAME + 0x28, entity);
        let p = BLOCK + 0x1c + BLOCK_PLAYER * 2;
        g.put_u16(p - 0x18, 5).put_u16(p - 0x16, 10).put_u16(p - 6, 0x1111).put_u16(p - 4, 0x2222).put_u32(p, 0x3333_3333);
        g.put_u16(BLOCK + BLOCK_TEAMS + BLOCK_TEAM * 3 + 2, 1);
        g
    }

    fn banked(finished: bool) -> Banked {
        let mut teams = [0; rules::Limits::RETAIL.teams];
        teams[3] = 7;
        Banked { block: BLOCK, finished, teams }
    }

    #[test]
    fn banking_adds_each_pending_word_to_its_total_and_queues_the_game_entity() {
        let mut g = block(0x77);
        bank_scores(&mut g, &banked(false)).unwrap();
        let p = BLOCK + 0x1c + BLOCK_PLAYER * 2;
        assert_eq!((g.u16(p - 0x18).unwrap(), g.u16(p - 0x16).unwrap()), (0, 15));
        assert_eq!((g.u16(p - 6).unwrap(), g.u16(p - 4).unwrap(), g.u32(p).unwrap()), (0, 0, 0));
        assert_eq!(g.u16(BLOCK + BLOCK_TEAMS + BLOCK_TEAM * 3 + 2).unwrap(), 8);
        assert_eq!(queued(&g, 0x77), (1 << 2) | (1 << 19));
    }

    #[test]
    fn a_finished_game_keeps_its_pending_words_and_no_entity_queues_nothing() {
        let mut g = block(u32::MAX);
        bank_scores(&mut g, &banked(true)).unwrap();
        let p = BLOCK + 0x1c + BLOCK_PLAYER * 2;
        assert_eq!((g.u16(p - 0x18).unwrap(), g.u16(p - 0x16).unwrap()), (5, 15));
        assert_eq!(queued(&g, 0x77), 0);
    }
}
