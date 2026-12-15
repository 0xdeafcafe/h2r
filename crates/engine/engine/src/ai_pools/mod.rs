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
//! no hook, so the block's layout and its size CRC (`[0x4e608c]`) are retail's. A row that would
//! grow past [`WIDE_ROOM`], or past the block's free bytes when its allocation is made, is
//! refused: the feature logs the [`Refusal`] once as a gap, and the row stays at retail's size.
//!
//! The swarm spawners' block (`28d9aa`, `ecx = 5`, bumped inline at `28d968`) is not a datum
//! array and stays five records.

pub mod squads;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use guest_layout::memory::{GuestMemory, MemFault};
pub use sim_ai::limits::Limits;

pub use squads::bytes;

/// The counts `H2_AI_POOLS` picks: `wide` is [`Limits::WIDE`], anything else the game's.
pub fn limits(value: Option<&str>) -> Limits {
    match value.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("wide") => Limits::WIDE,
        _ => Limits::GAME,
    }
}

/// `[0x4e6084]`: the block's bytes taken from the bottom.
pub const BLOCK_USED: u32 = 0x004e_6084;
/// `[0x4e6088]`: the block's bytes taken from the top.
pub const BLOCK_TOP: u32 = 0x004e_6088;
/// The game-state block's bytes (`0x123b63` clears `0xff800` dwords).
pub const BLOCK_SIZE: u32 = 0x003f_e000;

/// The bytes the wide rows may add to the game-state block, all rows together: the free bytes a
/// measuring run reads after the heaviest map's initialisation, less a margin (ai-pools.md,
/// "Setting the table"). Until it is measured it is 0, and every row that would grow in the
/// block is refused.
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

/// The rows for `limits` and `reservation`, with `room` bytes of the block for the wide rows to
/// add, and the rows refused. A reservation's rows are the base, not counted against `room`.
pub fn plan(limits: &Limits, reservation: Reservation, room: u32) -> ([Row; 14], Vec<Refusal>) {
    let retail_actors = POOLS[ACTORS].retail;
    let actors = limits.actors.max(retail_actors);
    let mut spent = 0u32;
    let mut refused = Vec::new();
    let rows = std::array::from_fn(|i| {
        let pool = &POOLS[i];
        let reserved = if i == SQUADS { reservation.squad_rows } else { 0 };
        let tail = if i == GROUPS { reservation.group_tail_per_actor } else { 0 };
        let count = pool.field.of(limits);
        let base = Row { count: pool.retail, rows: pool.retail.max(reserved), tail_per_actor: tail, place: Place::Block };
        let base = if base.rows == pool.retail && tail == 0 { Row { place: Place::Retail, ..base } } else { base };
        if count == pool.retail {
            return base;
        }
        if count < pool.retail {
            refused.push(Refusal { pool: pool.name, why: format!("asks {count}, under retail's {}", pool.retail) });
            return base;
        }
        let want = Row { count, rows: count.max(reserved), tail_per_actor: tail, place: Place::Block };
        let extra = want.bytes(pool, actors).saturating_sub(base.bytes(pool, retail_actors));
        if spent.saturating_add(extra) > room {
            refused.push(Refusal {
                pool: pool.name,
                why: format!("{count} needs {extra:#x} more bytes of the game-state block, {:#x} of the room is left", room - spent),
            });
            return base;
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
    /// The row was refused at its allocation: the maker goes on at retail's.
    Refused,
}

/// A hook's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Not a pool's call, or a retail row's: nothing changes.
    Pass,
    /// The allocation's bytes, or the header's count, for [`POOLS`]' row `.0`.
    Set(usize, u32),
    /// The row stays retail's.
    Refused(Refusal),
}

/// The `ai-pools` hooks' answers over a plan.
#[derive(Debug)]
pub struct Pools {
    rows: [Row; 14],
    refused: Vec<Refusal>,
    done: Mutex<[Done; 14]>,
}

impl Pools {
    pub fn new(limits: &Limits, reservation: Reservation, room: u32) -> Self {
        let (rows, refused) = plan(limits, reservation, room);
        Self { rows, refused, done: Mutex::new([Done::Waiting; 14]) }
    }

    pub fn rows(&self) -> &[Row; 14] {
        &self.rows
    }

    /// The rows the plan refused.
    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// Whether every row is retail's: the feature then hooks nothing.
    pub fn is_retail(&self) -> bool {
        self.rows.iter().all(|r| r.place == Place::Retail)
    }

    fn set(&self, i: usize, d: Done) {
        self.done.lock().unwrap_or_else(|e| e.into_inner())[i] = d;
    }

    fn refuse(&self, i: usize, why: String) -> Answer {
        self.set(i, Done::Refused);
        Answer::Refused(Refusal { pool: POOLS[i].name, why })
    }

    /// The game-state allocator's entry (`0x124700`, `[esp]` the return address, `[esp+4]` the
    /// bytes): for a pool's maker whose row is not retail's, the row's bytes when the block has
    /// them free. An [`Answer::Set`] is written to `[esp+4]`.
    pub fn on_allocate(&self, m: &mut dyn GuestMemory, esp: u32) -> Result<Answer, MemFault> {
        let from = m.u32(esp)?;
        let Some(i) = POOLS.iter().position(|p| p.allocated_from == from) else { return Ok(Answer::Pass) };
        let (pool, row) = (&POOLS[i], self.rows[i]);
        if row.place == Place::Retail {
            return Ok(Answer::Pass);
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

    /// `0x16b5f0`'s entry (`[esp]` the return address, `ebx` the count): for a pool whose
    /// allocation grew, the count the header takes. An [`Answer::Set`] goes in `ebx`.
    /// The record ([`set_record`]'s address) is written when the squads or the groups are made.
    pub fn on_make(&self, m: &mut dyn GuestMemory, esp: u32, ebx: u32) -> Result<Answer, MemFault> {
        let from = m.u32(esp)?;
        let Some(i) = POOLS.iter().position(|p| p.made_from == from) else { return Ok(Answer::Pass) };
        if self.done.lock().unwrap_or_else(|e| e.into_inner())[i] != Done::Grown {
            return Ok(Answer::Pass);
        }
        let (pool, row) = (&POOLS[i], self.rows[i]);
        if ebx != pool.retail {
            return Ok(self.refuse(i, format!("the maker counts {ebx}, not retail's {}", pool.retail)));
        }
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
        Ok(Answer::Set(i, row.count))
    }
}

#[cfg(test)]
mod tests;
