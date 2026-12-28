//! The AI's guest arrays sized from `sim_ai::limits::Limits` (docs/engine/sim-ai/ai-pools.md).
//!
//! Retail makes each AI array with two immediates in its maker: the bytes it asks the
//! game-state allocator for (`push imm` before `call [allocator]`, the allocator object's `+0`,
//! `0x124700`) and the count it hands `0x16b5f0` (`mov ebx, imm`). [`POOLS`] lists the fourteen
//! datum arrays by the return addresses of those two calls. [`Pools`] answers the two hooks the
//! `ai-pools` feature puts on the callees' entries: the allocation's size and the array's count,
//! for the maker its return address names. Every other caller is left alone.
//!
//! Under the retail counts with no [`Reservation`] the plan is retail's and the feature installs
//! no hook, so the block's layout and its size CRC (`[0x4e608c]`) are retail's. Growth in the
//! block is spent from [`WIDE_ROOM`]; a row past it lives outside the block, in
//! `pool_sizes::outside::CHARACTERS`, and travels with the block as every larger pool does
//! (`pool_sizes::outside`). A row neither can hold is refused: the feature logs the [`Refusal`] once as a gap, and the
//! row stays at retail's size.
//!
//! The swarm spawners' block (`28d9aa`, `ecx = 5`, bumped inline at `28d968`) is not a datum
//! array and stays five records.

pub mod squads;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use guest_layout::memory::{GuestMemory, MemFault};
use pool_sizes::outside::{Entry, note};
pub use sim_ai::limits::Limits;

pub use squads::bytes;

/// The AI's counts at `sizes`.
pub fn limits(sizes: pool_sizes::Sizes) -> Limits {
    match sizes {
        pool_sizes::Sizes::Here => Limits::WIDE,
        pool_sizes::Sizes::Original => Limits::GAME,
    }
}

/// `[0x4e6084]`: the block's bytes taken from the bottom.
pub const BLOCK_USED: u32 = 0x004e_6084;
/// `[0x4e6088]`: the block's bytes taken from the top.
pub const BLOCK_TOP: u32 = 0x004e_6088;
/// The game-state block's bytes (`0x123b63` clears `0xff800` dwords).
pub const BLOCK_SIZE: u32 = 0x003f_e000;

/// The bytes the wide rows may add to the game-state block, all rows together: the free bytes a
/// measuring run reads after the heaviest map's initialisation, less a margin. Until it is measured it is 0, and every row that grows lives outside the
/// block.
pub const WIDE_ROOM: u32 = 0;

/// Which `Limits` count a pool's header takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Clumps,
    Joints,
    FiringSets,
    Flocks,
    Actors,
    Props,
    PropRefs,
    Tracks,
    Swarms,
    Squads,
    SquadGroups,
    CommandScripts,
    CsRecords,
    Vocalisations,
}

impl Field {
    pub fn of(self, l: &Limits) -> u32 {
        match self {
            Field::Clumps => l.clumps,
            Field::Joints => l.joints,
            Field::FiringSets => l.firing_sets,
            Field::Flocks => l.flocks,
            Field::Actors => l.actors,
            Field::Props => l.props,
            Field::PropRefs => l.prop_refs,
            Field::Tracks => l.tracks,
            Field::Swarms => l.swarms,
            Field::Squads => l.squads,
            Field::SquadGroups => l.squad_groups,
            Field::CommandScripts => l.command_scripts,
            Field::CsRecords => l.cs_records,
            Field::Vocalisations => l.vocalisations,
        }
    }

    /// The pool's row in the table of sizes; `None` for one it does not list.
    pub const fn sized(self) -> Option<pool_sizes::Pool> {
        use pool_sizes::Pool as P;
        Some(match self {
            Field::Actors => P::Actors,
            Field::Props => P::Props,
            Field::PropRefs => P::PropRefs,
            Field::Tracks => P::Tracks,
            Field::Squads => P::Squads,
            Field::SquadGroups => P::SquadGroups,
            Field::CommandScripts => P::CommandScripts,
            Field::Swarms => P::Swarms,
            Field::Flocks => P::Flocks,
            Field::Vocalisations => P::Vocalisations,
            Field::Clumps | Field::Joints | Field::FiringSets | Field::CsRecords => return None,
        })
    }
}

/// One AI datum array and the two calls that make it.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    pub name: &'static str,
    pub field: Field,
    /// The return address of the maker's `call [allocator]` (the call's address plus 2).
    pub allocated_from: u32,
    /// The return address of its `call 0x16b5f0` (the call's address plus 5).
    pub made_from: u32,
    /// Bytes per element (`mov edx`).
    pub element: u32,
    /// Retail's count (`mov ebx`).
    pub retail: u32,
    /// The global the maker stores the array's address in.
    pub global: u32,
}

impl Pool {
    /// Retail's allocation, the immediate the maker pushes.
    pub const fn retail_bytes(&self) -> u32 {
        bytes(self.retail as usize, self.element as usize)
    }
}

const fn pool(name: &'static str, field: Field, allocated_from: u32, made_from: u32, element: u32, retail: u32, global: u32) -> Pool {
    Pool { name, field, allocated_from, made_from, element, retail, global }
}

/// The fourteen AI datum arrays, in the order `1c7790` makes them.
pub const POOLS: [Pool; 14] = [
    pool("actors", Field::Actors, 0x1dfaf5, 0x1dfb13, 0x888, 256, 0x4f55f0),
    pool("swarms", Field::Swarms, 0x28d944, 0x28d963, 0x34, 32, 0x5044c8),
    pool("props", Field::Props, 0x25c184, 0x25c1a2, 0xc4, 256, 0x50241c),
    pool("prop refs", Field::PropRefs, 0x25c1bd, 0x25c1db, 0x3c, 1024, 0x502418),
    pool("tracks", Field::Tracks, 0x25c1f6, 0x25c214, 0x124, 100, 0x502414),
    pool("squads", Field::Squads, 0x200960, 0x20097e, 0x98, 335, 0x51e9d8),
    pool("squad groups", Field::SquadGroups, 0x200999, 0x2009b7, 0x38, 100, 0x51e9dc),
    pool("clumps", Field::Clumps, 0x1c785b, 0x1c7879, 0x50, 20, 0x502420),
    pool("joints", Field::Joints, 0x1c7894, 0x1c78b2, 0xbc, 20, 0x502424),
    pool("firing sets", Field::FiringSets, 0x1c78d6, 0x1c78f4, 0x484, 15, 0x51eca4),
    pool("command scripts", Field::CommandScripts, 0x257d14, 0x257d32, 0xd4, 40, 0x502408),
    pool("joint command scripts", Field::CsRecords, 0x257d4d, 0x257d6b, 0x8c, 10, 0x502404),
    pool("vocalisations", Field::Vocalisations, 0x20b97d, 0x20b99c, 0x54, 15, 0x4f9398),
    pool("flocks", Field::Flocks, 0x1c7955, 0x1c7973, 0x28, 10, 0x51ecb4),
];

/// [`POOLS`]' rows of the actors, the squads and the squad groups.
pub const ACTORS: usize = 0;
pub const SQUADS: usize = 5;
pub const GROUPS: usize = 6;

/// What a game asks of the squad arrays whatever the limits: more squad rows than the count the
/// header starts with (raised per map by [`squads::prepare`]), and bytes behind the group array
/// for each slot of the actor array.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reservation {
    /// Squad rows of memory; 0 for none past the count.
    pub squad_rows: u32,
    /// Bytes behind the group array per actor slot; 0 for none.
    pub group_tail_per_actor: u32,
}

impl Reservation {
    pub const NONE: Self = Self { squad_rows: 0, group_tail_per_actor: 0 };
}

static RESERVATION: Mutex<Reservation> = Mutex::new(Reservation::NONE);

/// A game's reservation, set before the `ai-pools` feature is built.
pub fn reserve(r: Reservation) {
    *RESERVATION.lock().unwrap_or_else(|e| e.into_inner()) = r;
}

/// The reservation [`reserve`] set.
pub fn reservation() -> Reservation {
    *RESERVATION.lock().unwrap_or_else(|e| e.into_inner())
}

/// The record of what the hooks made, in guest memory so a machine snapshot carries it: the
/// squad header's count, its rows of memory, and the bytes per actor slot behind the group array,
/// a word each. Its address is the feature's (`Builder::guest_alloc`, the same each boot); 0
/// while no hook makes the arrays, and then they are retail's.
static RECORD: AtomicU32 = AtomicU32::new(0);
pub const RECORD_BYTES: u32 = 12;
const RECORD_SQUAD_COUNT: u32 = 0;
const RECORD_SQUAD_ROWS: u32 = 4;
const RECORD_GROUP_TAIL: u32 = 8;
/// Where [`assume_made`] puts the record.
pub const TEST_RECORD: u32 = 0x0054_f000;

/// The record's address, from the feature's build.
pub fn set_record(addr: u32) {
    RECORD.store(addr, Ordering::Relaxed);
}

fn record() -> Option<u32> {
    Some(RECORD.load(Ordering::Relaxed)).filter(|&a| a != 0)
}

/// The squad array's count and rows of memory as the pools made them; retail's (335, 335) when
/// no hook made it.
pub fn squads_made(m: &dyn GuestMemory) -> Result<(u32, u32), MemFault> {
    let retail = POOLS[SQUADS].retail;
    let Some(at) = record() else { return Ok((retail, retail)) };
    let (count, rows) = (m.u32(at + RECORD_SQUAD_COUNT)?, m.u32(at + RECORD_SQUAD_ROWS)?);
    Ok(if count == 0 { (retail, retail) } else { (count, rows) })
}

/// The bytes per actor slot behind the group array: 0 unless the pools made the group array
/// with a reservation's tail.
pub fn group_tail_made(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    record().map_or(Ok(0), |at| m.u32(at + RECORD_GROUP_TAIL))
}

/// Writes the record at [`TEST_RECORD`] (mapped by the caller) for a guest whose arrays were
/// built without the hooks (a test, a harness).
pub fn assume_made(m: &mut dyn GuestMemory, squad_count: u32, squad_rows: u32, group_tail_per_actor: u32) -> Result<(), MemFault> {
    set_record(TEST_RECORD);
    m.set_u32(TEST_RECORD + RECORD_SQUAD_COUNT, squad_count)?;
    m.set_u32(TEST_RECORD + RECORD_SQUAD_ROWS, squad_rows)?;
    m.set_u32(TEST_RECORD + RECORD_GROUP_TAIL, group_tail_per_actor)
}

/// Where a row's array lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Retail's allocation and count: no hook answers for it.
    Retail,
    /// In the game-state block, at the row's size.
    Block,
    /// Outside the block, in memory the feature takes at build ([`Pools::settle`]); the block
    /// keeps retail's allocation for it, unused.
    Outside,
}

/// One pool's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The header's count.
    pub count: u32,
    /// Rows of memory (at least `count`).
    pub rows: u32,
    /// Bytes behind the array per actor slot.
    pub tail_per_actor: u32,
    pub place: Place,
}

impl Row {
    /// The allocation's bytes with `actors` actor slots.
    pub fn bytes(&self, pool: &Pool, actors: u32) -> u32 {
        bytes(self.rows as usize, pool.element as usize) + self.tail_per_actor * actors
    }
}

/// A row the pools leave at retail's size, and why. The feature logs it once as a gap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub pool: &'static str,
    pub why: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ai-pools gap: {}: {}; left at retail's size", self.pool, self.why)
    }
}

/// Pool `i`'s row at retail's count with `reservation`: retail's, or in the block with the
/// reservation's rows and tail.
fn base(i: usize, reservation: Reservation) -> Row {
    let pool = &POOLS[i];
    let reserved = if i == SQUADS { reservation.squad_rows } else { 0 };
    let tail = if i == GROUPS { reservation.group_tail_per_actor } else { 0 };
    let row = Row { count: pool.retail, rows: pool.retail.max(reserved), tail_per_actor: tail, place: Place::Block };
    if row.rows == pool.retail && tail == 0 { Row { place: Place::Retail, ..row } } else { row }
}

/// The rows for `limits` and `reservation`, with `room` bytes of the block for the wide rows to
/// add, and the rows refused. A reservation's rows are the base, not counted against `room`; a
/// row whose growth is past the room left goes [`Place::Outside`].
pub fn plan(limits: &Limits, reservation: Reservation, room: u32) -> ([Row; 14], Vec<Refusal>) {
    let retail_actors = POOLS[ACTORS].retail;
    let actors = limits.actors.max(retail_actors);
    let mut spent = 0u32;
    let mut refused = Vec::new();
    let rows = std::array::from_fn(|i| {
        let pool = &POOLS[i];
        let base = base(i, reservation);
        let count = pool.field.of(limits);
        if count == pool.retail {
            return base;
        }
        if count < pool.retail {
            refused.push(Refusal { pool: pool.name, why: format!("asks {count}, under retail's {}", pool.retail) });
            return base;
        }
        let want = Row { count, rows: count.max(base.rows), tail_per_actor: base.tail_per_actor, place: Place::Block };
        let extra = want.bytes(pool, actors).saturating_sub(base.bytes(pool, retail_actors));
        if spent.saturating_add(extra) > room {
            return Row { place: Place::Outside, ..want };
        }
        spent += extra;
        want
    });
    (rows, refused)
}

/// What the hooks did, per pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Done {
    #[default]
    Waiting,
    /// The allocation was made at the row's size.
    Grown,
    /// The block's allocation was left retail's; the array is made outside.
    Outside,
    /// The row was refused: the maker goes on at retail's.
    Refused,
}

/// A hook's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Not a pool's call, or a retail row's: nothing changes.
    Pass,
    /// The allocation's bytes, or the header's count, for [`POOLS`]' row `.0`.
    Set(usize, u32),
    /// Pool `.0` is made at `.1`, outside the block, with `.2` in its header: the buffer argument
    /// is rewritten, and `esi` (the maker's copy of it) and `ebx` take `.1` and `.2`.
    Outside(usize, u32, u32),
    /// The row stays retail's.
    Refused(Refusal),
}

/// The `ai-pools` hooks' answers over a plan.
#[derive(Debug)]
pub struct Pools {
    rows: [Row; 14],
    refused: Vec<Refusal>,
    reservation: Reservation,
    /// The actor capacity the plan sizes the tails behind the arrays by.
    actors: u32,
    /// Where each [`Place::Outside`] row lives, 0 for the rest.
    outside: [u32; 14],
    done: Mutex<[Done; 14]>,
}

impl Pools {
    pub fn new(limits: &Limits, reservation: Reservation, room: u32) -> Self {
        let (rows, refused) = plan(limits, reservation, room);
        let actors = limits.actors.max(POOLS[ACTORS].retail);
        Self { rows, refused, reservation, actors, outside: [0; 14], done: Mutex::new([Done::Waiting; 14]) }
    }

    pub fn rows(&self) -> &[Row; 14] {
        &self.rows
    }

    /// The rows refused, by the plan or by [`Self::settle`].
    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// Whether every row is retail's: the feature then hooks nothing.
    pub fn is_retail(&self) -> bool {
        self.rows.iter().all(|r| r.place == Place::Retail)
    }

    /// The bytes an outside row takes.
    pub fn outside_bytes(&self, i: usize) -> u32 {
        self.rows[i].bytes(&POOLS[i], self.actors)
    }

    /// Takes the memory of each [`Place::Outside`] row from `take` (the bytes; `None` when there
    /// is no room). A row `take` cannot hold falls back to its base, and is refused.
    pub fn settle(&mut self, mut take: impl FnMut(u32) -> Option<u32>) {
        for i in 0..POOLS.len() {
            if self.rows[i].place != Place::Outside {
                continue;
            }
            let len = self.outside_bytes(i);
            match take(len) {
                Some(at) => self.outside[i] = at,
                None => {
                    self.rows[i] = base(i, self.reservation);
                    self.refused.push(Refusal {
                        pool: POOLS[i].name,
                        why: format!("no room outside the game-state block for its {len:#x} bytes"),
                    });
                }
            }
        }
    }

    /// The arrays outside the block, `(address, bytes)` in table order.
    pub fn outside_spans(&self) -> Vec<(u32, u32)> {
        (0..POOLS.len()).filter(|&i| self.outside[i] != 0).map(|i| (self.outside[i], self.outside_bytes(i))).collect()
    }

    fn set(&self, i: usize, d: Done) {
        self.done.lock().unwrap_or_else(|e| e.into_inner())[i] = d;
    }

    fn done(&self, i: usize) -> Done {
        self.done.lock().unwrap_or_else(|e| e.into_inner())[i]
    }

    fn refuse(&self, i: usize, why: String) -> Answer {
        self.set(i, Done::Refused);
        Answer::Refused(Refusal { pool: POOLS[i].name, why })
    }

    /// The game-state allocator's entry (`0x124700`, `[esp]` the return address, `[esp+4]` the
    /// bytes): for a pool's maker whose row is in the block, the row's bytes when the block has
    /// them free. An [`Answer::Set`] is written to `[esp+4]`. An outside row's allocation stays
    /// retail's.
    pub fn on_allocate(&self, m: &mut dyn GuestMemory, esp: u32) -> Result<Answer, MemFault> {
        let from = m.u32(esp)?;
        let Some(i) = POOLS.iter().position(|p| p.allocated_from == from) else { return Ok(Answer::Pass) };
        let (pool, row) = (&POOLS[i], self.rows[i]);
        match row.place {
            Place::Retail => return Ok(Answer::Pass),
            Place::Outside if self.outside[i] != 0 => {
                self.set(i, Done::Outside);
                return Ok(Answer::Pass);
            }
            Place::Outside => return Ok(self.refuse(i, "no memory was taken for it outside the block".into())),
            Place::Block => {}
        }
        let asked = m.u32(esp + 4)?;
        if asked != pool.retail_bytes() {
            return Ok(self.refuse(i, format!("the maker asks {asked:#x} bytes, not retail's {:#x}", pool.retail_bytes())));
        }
        let actors = match row.tail_per_actor {
            0 => 0,
            _ => match squads::actors(m)? {
                Some(n) => n,
                None => return Ok(self.refuse(i, "no actor array to size the rows behind it by".into())),
            },
        };
        let size = row.bytes(pool, actors);
        let (used, top) = (m.u32(BLOCK_USED)?, m.u32(BLOCK_TOP)?);
        let free = BLOCK_SIZE.saturating_sub(used).saturating_sub(top);
        if size.next_multiple_of(4) > free {
            return Ok(self.refuse(i, format!("{size:#x} bytes asked, {free:#x} free in the game-state block")));
        }
        m.set_u32(esp + 4, size)?;
        self.set(i, Done::Grown);
        Ok(Answer::Set(i, size))
    }

    /// `0x16b5f0`'s entry (`[esp]` the return address, `[esp+4]` the buffer, `ebx` the count,
    /// `esi` the maker's copy of the buffer): for a pool whose allocation grew, the count the
    /// header takes ([`Answer::Set`], into `ebx`); for an outside row, its memory, whose address
    /// is written to `[esp+4]` here ([`Answer::Outside`]) and noted with the block's unused bytes
    /// (`pool_sizes::outside::note`). The record ([`set_record`]'s address)
    /// is written when the squads or the groups are made.
    pub fn on_make(&self, m: &mut dyn GuestMemory, esp: u32, ebx: u32, esi: u32) -> Result<Answer, MemFault> {
        let from = m.u32(esp)?;
        let Some(i) = POOLS.iter().position(|p| p.made_from == from) else { return Ok(Answer::Pass) };
        let done = self.done(i);
        if done != Done::Grown && done != Done::Outside {
            return Ok(Answer::Pass);
        }
        let (pool, row) = (&POOLS[i], self.rows[i]);
        if ebx != pool.retail {
            return Ok(self.refuse(i, format!("the maker counts {ebx}, not retail's {}", pool.retail)));
        }
        let answer = if done == Done::Outside {
            let buffer = m.u32(esp + 4)?;
            if buffer != esi {
                return Ok(self.refuse(i, format!("the maker passes {buffer:#x}, not the allocation it holds ({esi:#x})")));
            }
            if row.tail_per_actor != 0 && squads::actors(m)?.is_none_or(|n| n > self.actors) {
                return Ok(self.refuse(i, format!("the actor array is not the {} slots its outside rows were sized by", self.actors)));
            }
            let Some(sized) = pool.field.sized() else {
                return Ok(self.refuse(i, "the table of sizes has no row for it".into()));
            };
            note(m, Entry { pool: sized, at: self.outside[i], len: self.outside_bytes(i), idle: buffer, idle_len: pool.retail_bytes() })?;
            m.set_u32(esp + 4, self.outside[i])?;
            Answer::Outside(i, self.outside[i], row.count)
        } else {
            Answer::Set(i, row.count)
        };
        if let Some(at) = record() {
            if i == SQUADS {
                m.set_u32(at + RECORD_SQUAD_COUNT, row.count)?;
                m.set_u32(at + RECORD_SQUAD_ROWS, row.rows)?;
            }
            if i == GROUPS {
                m.set_u32(at + RECORD_GROUP_TAIL, row.tail_per_actor)?;
            }
        }
        self.set(i, Done::Waiting);
        Ok(answer)
    }
}

#[cfg(test)]
mod tests;
