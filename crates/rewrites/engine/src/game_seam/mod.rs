//! The game store's guest seam: retail's layout for the records the `World`
//! rows 19, 20, 21 and 23 step (docs/engine/sim-world.md, "The game store";
//! docs/engine/sim-world-design.md, "Guest memory and the seams"). The rows
//! are `sim_game::rows`, pure over the store; this module moves bytes:
//!
//! - [`import`] reads the records and the rows' [`Env`] from the guest into
//!   a store. The bridge calls it at a tick's first seam and after a guest
//!   or `Port` row whose `writes` hold the game store.
//! - [`scatter`] writes the records a row changed ([`Dirty`]) back, for the
//!   guest readers that remain. The bridge calls it before every `Port` or
//!   `Guest` row.
//! - [`serve`] answers a row's [`Callout`]: the AI's notice, a guest call,
//!   and the end fade's writes into the sound classes.
//! - [`run_row`] is one row with its seam, the way the differential tests
//!   run it and the driver runs a `World` row that has callouts.
//!
//! [`Env`]: sim_game::rows::Env
//! [`Dirty`]: sim_game::rows::Dirty

use std::sync::Mutex;

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::rows::Callout;
use sim_world::{Access, Tick, World};

use crate::sim_tick::{Run, SYSTEMS, System};

pub mod check;
pub mod clock;
pub mod fade;
pub mod timers;

/// The guest functions the rows call: the AI's notice.
pub const GUEST_CALLS: &[u32] = timers::GUEST_CALLS;

/// Every row entry this module serves.
pub const ENTRIES: &[u32] = &[timers::ENTRY, check::ENTRY, fade::ENTRY, clock::ENTRY];

/// The `SYSTEMS` row at `entry`, when it is one of [`ENTRIES`].
pub fn row(entry: u32) -> Option<&'static System> {
    SYSTEMS.iter().find(|r| r.entry == entry && ENTRIES.contains(&entry))
}

/// The records and inputs from the guest into `g`. Every part is tried; the
/// first fault (no map loaded) is returned and leaves that part as it was.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    [clock::import(m, g), timers::import(m, g), check::import(m, g)].into_iter().collect()
}

/// What the row at `entry` reads: only its own record and inputs.
pub fn import_for(entry: u32, m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    match entry {
        clock::ENTRY => clock::import(m, g),
        timers::ENTRY => timers::import(m, g),
        check::ENTRY | fade::ENTRY => check::import(m, g),
        _ => panic!("game_seam: {entry:#x} is not one of ENTRIES"),
    }
}

/// The records a row changed back into the guest, and them clean. A fault
/// leaves that record dirty.
pub fn scatter(m: &mut dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let dirty = sim_game::lock(g).dirty;
    if !dirty.any() {
        return Ok(());
    }
    let mut first = Ok(());
    let mut keep = |ok: Result<(), MemFault>, undo: &mut dyn FnMut(&mut GameState)| {
        if let Err(e) = ok {
            undo(&mut sim_game::lock(g));
            if first.is_ok() {
                first = Err(e);
            }
        }
    };
    {
        sim_game::lock(g).dirty = Default::default();
    }
    if dirty.timers {
        let s = sim_game::lock(g).timers.clone();
        keep(timers::scatter(m, &s), &mut |g| g.dirty.timers = true);
    }
    if dirty.over {
        let s = sim_game::lock(g).over.clone();
        keep(check::scatter(m, &s), &mut |g| g.dirty.over = true);
    }
    if dirty.clock {
        let s = sim_game::lock(g).clock.clone();
        keep(clock::scatter(m, &s), &mut |g| g.dirty.clock = true);
    }
    first
}

/// Answers a callout. `reserve` is the stack the driver keeps below its
/// entry `esp`, `record` the tick record (`EBX`).
pub async fn serve(cx: &Cx, reserve: u32, record: u32, c: Callout) -> Result<(), EntryError> {
    match c {
        Callout::AiNotice(n) => {
            let table = cx.read(|m| m.u32(timers::TABLE))?;
            let call = GuestCall::new(timers::AI_NOTICE)
                .reserve(reserve.wrapping_add(timers::FRAME))
                .eax(0)
                .ecx(u32::from(n.b))
                .edx(u32::from(n.a))
                .ebx(record)
                .esi(timers::timer_at(table, n.timer))
                .edi(n.timer as u16 as u32)
                .args([u32::from(n.a), u32::from(n.b), 0, 0]);
            cx.call(call).await?;
        }
        Callout::EndFade => {
            cx.write(|m| fade::end_fade(m))?;
        }
    }
    Ok(())
}

/// One `World` row of [`ENTRIES`] with its seam: the guest's records in,
/// the row, the changed records out, and each callout served with the store
/// read again after it, until the row has nothing more to ask.
pub async fn run_row(
    cx: &Cx,
    reserve: u32,
    record: u32,
    world: &mut World,
    game: &Mutex<GameState>,
    row: &System,
    tick: &Tick,
) -> Result<(), EntryError> {
    let Run::World(step) = row.run else {
        panic!("game_seam: row {} is not a World row", row.name);
    };
    cx.read(|m| import_for(row.entry, m, game))?;
    loop {
        {
            let mut access = Access::new(world, row.name, row.reads, row.writes);
            step(&mut access, tick);
        }
        cx.write(|m| scatter(m, game))?;
        let Some(c) = sim_game::lock(game).serve() else {
            return Ok(());
        };
        serve(cx, reserve, record, c).await?;
        cx.read(|m| import_for(row.entry, m, game))?;
    }
}

#[cfg(test)]
mod tests;
