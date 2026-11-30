//! A game-engine event's show, as Rust over a [`World`]: `19eb30` (the
//! event's player announced, or every listed player), `19de80` (the row by
//! the event's subjects) and `19df10` (the announcement row), down to the
//! point where `19e890` draws. Which announcements an event makes is
//! decided here once; the callers draw them or name the gap.
//!
//! | Retail | Here |
//! |---|---|
//! | `19eb30 (event: edi)` | [`plan`]: the event's player (`+8`), or each player the iterator `19f240` lists (not leaving) |
//! | `19de80 (event: eax, player: esi)` | [`subjects`]: the player as `+0xc`, as `+0x14`, its team as `+0x10`, as `+0x18`, then anyone: kinds 0, 2, 1, 3, 4; the first row found is announced |
//! | `19df10 (player: eax, event: edi, kind)` | [`row`]: the first row of the event type's block (`BLOCKS`, from the globals tag) whose event and kind match and whose subject tests pass |
//! | `19e890`'s early exits | [`draws`]: a player with no local user, and every event but type 0 kind `0x13` while announcements are quiet, draw nothing |
//!
//! The walk reads guest memory (the globals tag's rows, the mode block) and
//! the players through [`World`]: the leaving seam reads the Rust-owned
//! players ([`PlayersWorld`]) and the CPU-state seat `19eb30`
//! (`sim_seats::event`) the guest's datum array. `19e890`'s text, HUD and
//! announcer calls are not here: the seat calls the guest `19e890`, the
//! seam logs a gap.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::{LEAVING, PlayersState};
use sim_world::Handle;

/// The game settings: `+0x16c` the globals tag.
pub const SETTINGS: u32 = 0x004e_034c;
/// The tag instance table: 16-byte rows, `+8` the definition.
pub const TAGS: u32 = 0x004e_3b44;
/// The game engine's block: `+0x1128` the quiet byte.
const MODE: u32 = 0x004e_6948;
const NONE: u32 = u32::MAX;

/// `19df10`'s first jump table, by the event's type: the offset of its
/// announcement block in the globals' definition, or none.
pub const BLOCKS: [Option<u32>; 11] = [
    Some(0x98),
    Some(0xa0),
    Some(0xa8),
    Some(0xb0),
    Some(0xb8),
    None,
    Some(0xc8),
    None,
    Some(0xd8),
    Some(0xe0),
    Some(0xe8),
];
/// One announcement row's stride.
pub const ROW: u32 = 0xa8;

/// An event record's nine words: `+0` the type, `+4` the kind, `+8` the
/// player it names (-1 for every player), `+0xc` and `+0x14` the players,
/// `+0x10` and `+0x18` the teams.
pub type Event = [u32; 9];

/// A player as the walk reads it: the handle, its team byte (`+0xc0`) and
/// its local user word (`+0x28`, -1 for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub handle: u32,
    pub team: i8,
    pub local: i16,
}

/// One announcement: the player and the row found for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Announce {
    pub player: u32,
    pub row: u32,
}

/// What the walk reads.
pub trait World {
    type Error;
    fn u8(&self, a: u32) -> Result<u8, Self::Error>;
    fn u16(&self, a: u32) -> Result<u16, Self::Error>;
    fn u32(&self, a: u32) -> Result<u32, Self::Error>;
    /// The players the iterator `19f240` yields, in slot order: those not
    /// marked leaving (`+2` bit 1).
    fn listed(&self) -> Result<Vec<Seat>, Self::Error>;
    /// The player in the handle's slot (its low word), listed or not;
    /// `None` for a slot with no record.
    fn seat(&self, handle: u32) -> Result<Option<Seat>, Self::Error>;
}

/// `movsx r32, word [a]`.
fn word16<W: World>(w: &W, a: u32) -> Result<u32, W::Error> {
    Ok(w.u16(a)? as i16 as i32 as u32)
}

/// The event's nine words at `at`.
pub fn load<W: World>(w: &W, at: u32) -> Result<Event, W::Error> {
    let mut e = [0; 9];
    for (i, word) in e.iter_mut().enumerate() {
        *word = w.u32(at.wrapping_add(4 * i as u32))?;
    }
    Ok(e)
}

/// `19df10`: the row address, or none.
pub fn row<W: World>(w: &W, seat: &Seat, event: &Event, kind: u32) -> Result<Option<u32>, W::Error> {
    let settings = w.u32(SETTINGS)?;
    let tag = w.u32(settings.wrapping_add(0x16c))? & 0xffff;
    let tags = w.u32(TAGS)?;
    let def = w.u32((tag << 4).wrapping_add(tags).wrapping_add(8))?;
    let def = w.u32(def.wrapping_add(0xc))?;
    let block = match BLOCKS.get(event[0] as usize).copied().flatten() {
        Some(off) => def.wrapping_add(off),
        None => 0,
    };
    let count = w.u32(block)? as i32;
    if count <= 0 {
        return Ok(None);
    }
    let mut at = w.u32(block.wrapping_add(4))?;
    for _ in 0..count {
        if row_matches(w, at, seat, event, kind)? {
            return Ok(Some(at));
        }
        at = at.wrapping_add(ROW);
    }
    Ok(None)
}

/// One row of `19df10`'s walk.
fn row_matches<W: World>(w: &W, row: u32, seat: &Seat, event: &Event, kind: u32) -> Result<bool, W::Error> {
    if word16(w, row.wrapping_add(4))? != event[1] || word16(w, row.wrapping_add(6))? != kind {
        return Ok(false);
    }
    // The row's first subject: set when the event names it.
    let first = word16(w, row.wrapping_add(0x10))?.wrapping_sub(1);
    let set = if first <= 3 { event[3 + first as usize] != NONE } else { true };
    // The second subject: the row answers when the event's differs.
    let second = word16(w, row.wrapping_add(0x12))?.wrapping_sub(1);
    let team = i32::from(seat.team) as u32;
    Ok(match second {
        0..=3 if !set => false,
        0 => event[3] != seat.handle,
        1 => event[4] != team,
        2 => event[5] != seat.handle,
        3 => event[6] != team,
        _ => set,
    })
}

/// `19de80`: the announcement for one player, by the event's subjects in
/// order: the player as `+0xc` (kind 0), as `+0x14` (2), its team as `+0x10`
/// (1), as `+0x18` (3), then anyone (4).
pub fn subjects<W: World>(w: &W, event: &Event, seat: &Seat) -> Result<Option<Announce>, W::Error> {
    let team = i32::from(seat.team) as u32;
    let ladder = [
        (seat.handle == event[3], 0),
        (seat.handle == event[5], 2),
        (team == event[4], 1),
        (team == event[6], 3),
        (true, 4),
    ];
    for (applies, kind) in ladder {
        if applies && let Some(row) = row(w, seat, event, kind)? {
            return Ok(Some(Announce { player: seat.handle, row }));
        }
    }
    Ok(None)
}

/// `19eb30`: the announcements the event makes, in order.
pub fn plan<W: World>(w: &W, event: &Event) -> Result<Vec<Announce>, W::Error> {
    let seats = if event[2] == NONE { w.listed()? } else { w.seat(event[2])?.into_iter().collect() };
    let mut out = Vec::new();
    for seat in &seats {
        if let Some(a) = subjects(w, event, seat)? {
            out.push(a);
        }
    }
    Ok(out)
}

/// `19e890`'s early exits: whether the announcement draws and plays. A
/// player with no local user (`+0x28` is `-1`) draws nothing; nor does any
/// event but type 0 kind `0x13` while `[[4e6948] + 0x1128]` is set.
pub fn draws<W: World>(w: &W, event: &Event, player: &Seat) -> Result<bool, W::Error> {
    if player.local == -1 {
        return Ok(false);
    }
    let quiet = w.u8(w.u32(MODE)?.wrapping_add(0x1128))?;
    Ok(quiet == 0 || (event[0] == 0 && event[1] == 0x13))
}

/// The quit event `157de0` builds: type 0, the kind, naming no player, the
/// leaving player as `+0xc` and its team as `+0x10`.
pub fn quit_event(kind: u32, player: u32, team: i32) -> Event {
    [0, kind, NONE, player, team as u32, NONE, NONE, 0, 0xffff]
}

/// The Rust-owned players over guest memory for the rest: the leaving
/// seam's [`World`]. A player is listed when not leaving.
pub struct PlayersWorld<'a> {
    pub m: &'a dyn GuestMemory,
    pub players: &'a PlayersState,
}

impl PlayersWorld<'_> {
    fn seat_of(&self, handle: Handle, p: &sim_players::Player) -> Seat {
        Seat { handle: handle.raw(), team: p.team(), local: p.local_user() }
    }
}

impl World for PlayersWorld<'_> {
    type Error = MemFault;

    fn u8(&self, a: u32) -> Result<u8, MemFault> {
        self.m.u8(a)
    }

    fn u16(&self, a: u32) -> Result<u16, MemFault> {
        self.m.u16(a)
    }

    fn u32(&self, a: u32) -> Result<u32, MemFault> {
        self.m.u32(a)
    }

    fn listed(&self) -> Result<Vec<Seat>, MemFault> {
        Ok(self
            .players
            .players
            .iter()
            .filter(|(_, p)| p.flags() & LEAVING == 0)
            .map(|(h, p)| self.seat_of(h, p))
            .collect())
    }

    fn seat(&self, handle: u32) -> Result<Option<Seat>, MemFault> {
        let Some(h) = self.players.players.handle_at((handle & 0xffff) as u16) else { return Ok(None) };
        Ok(self.players.players.get(h).map(|p| self.seat_of(h, p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SETTINGS_REC: u32 = 0x0060_0000;
    const TAG_TABLE: u32 = 0x0060_1000;
    const TAG_DEF: u32 = 0x0060_2000;
    const ROWS: u32 = 0x0060_4000;
    const MODE_REC: u32 = 0x0060_5000;

    /// A byte map for memory and a fixed roster.
    struct Fake {
        mem: HashMap<u32, u8>,
        seats: Vec<Seat>,
        absent: Vec<u32>,
    }

    impl Fake {
        fn put(&mut self, a: u32, v: u32, n: u32) {
            for i in 0..n {
                self.mem.insert(a + i, (v >> (8 * i)) as u8);
            }
        }

        /// The type 0 block holds `rows`, each `(event kind, kind, first, second)`.
        fn new(rows: &[(u16, u16, u16, u16)], seats: Vec<Seat>) -> Self {
            let mut f = Fake { mem: HashMap::new(), seats, absent: vec![] };
            f.put(SETTINGS, SETTINGS_REC, 4);
            f.put(SETTINGS_REC + 0x16c, 2, 4);
            f.put(TAGS, TAG_TABLE, 4);
            f.put(TAG_TABLE + (2 << 4) + 8, TAG_DEF, 4);
            f.put(TAG_DEF + 0xc, TAG_DEF + 0x100, 4);
            let block = TAG_DEF + 0x100 + 0x98;
            f.put(block, rows.len() as u32, 4);
            f.put(block + 4, ROWS, 4);
            for (i, r) in rows.iter().enumerate() {
                let at = ROWS + ROW * i as u32;
                f.put(at + 4, u32::from(r.0), 2);
                f.put(at + 6, u32::from(r.1), 2);
                f.put(at + 0x10, u32::from(r.2), 2);
                f.put(at + 0x12, u32::from(r.3), 2);
            }
            f.put(MODE, MODE_REC, 4);
            f
        }
    }

    impl World for Fake {
        type Error = ();
        fn u8(&self, a: u32) -> Result<u8, ()> {
            Ok(self.mem.get(&a).copied().unwrap_or(0))
        }
        fn u16(&self, a: u32) -> Result<u16, ()> {
            Ok(u16::from(self.u8(a)?) | u16::from(self.u8(a + 1)?) << 8)
        }
        fn u32(&self, a: u32) -> Result<u32, ()> {
            Ok(u32::from(self.u16(a)?) | u32::from(self.u16(a + 2)?) << 16)
        }
        fn listed(&self) -> Result<Vec<Seat>, ()> {
            Ok(self.seats.clone())
        }
        fn seat(&self, handle: u32) -> Result<Option<Seat>, ()> {
            if self.absent.contains(&handle) {
                return Ok(None);
            }
            Ok(self.seats.iter().copied().find(|s| s.handle & 0xffff == handle & 0xffff))
        }
    }

    fn seat(handle: u32, team: i8, local: i16) -> Seat {
        Seat { handle, team, local }
    }

    const A: u32 = 0xe001_0001;
    const B: u32 = 0xe002_0002;

    #[test]
    fn the_quit_event_names_the_leaver_and_its_team() {
        assert_eq!(quit_event(11, A, 3), [0, 11, NONE, A, 3, NONE, NONE, 0, 0xffff]);
        assert_eq!(quit_event(11, A, -1)[4], NONE);
    }

    #[test]
    fn an_event_naming_no_player_walks_every_listed_player() {
        // One row of event kind 11, first and second subject none (0 - 1 is
        // out of range: always set, always answers).
        let f = Fake::new(&[(11, 4, 0, 0)], vec![seat(A, 1, 0), seat(B, 2, -1)]);
        let a = plan(&f, &quit_event(11, A, 1)).unwrap();
        assert_eq!(a.iter().map(|x| x.player).collect::<Vec<_>>(), [A, B]);
        assert!(a.iter().all(|x| x.row == ROWS));
    }

    #[test]
    fn the_subjects_try_player_second_team_second_team_then_anyone() {
        // Rows by kind: 0 (the player), 1 (the team), 4 (anyone), for event kind 11.
        let rows = [(11, 0, 0, 0), (11, 1, 0, 0), (11, 4, 0, 0)];
        let f = Fake::new(&rows, vec![seat(A, 1, 0), seat(B, 1, 0)]);
        let e = quit_event(11, A, 1);
        // The leaver is the +0xc player: kind 0 first, row 0.
        let mine = subjects(&f, &e, &seat(A, 1, 0)).unwrap().unwrap();
        assert_eq!(mine, Announce { player: A, row: ROWS });
        // B is not +0xc, but its team is the event's team: kind 1, row 1.
        let theirs = subjects(&f, &e, &seat(B, 1, 0)).unwrap().unwrap();
        assert_eq!(theirs, Announce { player: B, row: ROWS + ROW });
        // A player on another team falls to anyone: kind 4, row 2.
        let other = subjects(&f, &e, &seat(0xe003_0003, 4, 0)).unwrap().unwrap();
        assert_eq!(other.row, ROWS + 2 * ROW);
    }

    #[test]
    fn a_row_for_another_event_kind_is_not_found() {
        let f = Fake::new(&[(7, 4, 0, 0)], vec![seat(A, 1, 0)]);
        assert!(plan(&f, &quit_event(11, A, 1)).unwrap().is_empty());
    }

    #[test]
    fn a_named_player_is_announced_alone_and_a_missing_slot_not_at_all() {
        let mut f = Fake::new(&[(11, 4, 0, 0)], vec![seat(A, 1, 0), seat(B, 1, 0)]);
        let mut e = quit_event(11, A, 1);
        e[2] = B;
        assert_eq!(plan(&f, &e).unwrap().iter().map(|x| x.player).collect::<Vec<_>>(), [B]);
        f.absent.push(B);
        assert!(plan(&f, &e).unwrap().is_empty());
    }

    #[test]
    fn only_a_local_player_draws_and_quiet_keeps_all_but_one_event() {
        let mut f = Fake::new(&[], vec![]);
        let e = quit_event(11, A, 1);
        assert!(draws(&f, &e, &seat(A, 1, 0)).unwrap());
        assert!(!draws(&f, &e, &seat(A, 1, -1)).unwrap());
        f.put(MODE_REC + 0x1128, 1, 1);
        assert!(!draws(&f, &e, &seat(A, 1, 0)).unwrap());
        let mut kind13 = e;
        kind13[1] = 0x13;
        assert!(draws(&f, &kind13, &seat(A, 1, 0)).unwrap());
        kind13[0] = 1;
        assert!(!draws(&f, &kind13, &seat(A, 1, 0)).unwrap());
    }
}
