//! What rows 1 and 18 read from outside the stores (docs/engine/sim-world.md,
//! "Systems"): the engine's and the clock's globals, the scenario's switch
//! volumes and the update record's entries, as the [`Env`] the systems take.
//! [`import`] reads it from the guest when a row starts; a callee may not
//! change it within the row.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::entry::{ENTRIES, ENTRY_BASE, ENTRY_SIZE};
use sim_players::system::{Entry, Env, NONE, SwitchRecord};

pub const ENGINE: u32 = 0x004e_6948;
const CONFIG: u32 = 0x0051_0c54;
const DISPLAY: u32 = 0x0051_0c50;
pub const SESSION: u32 = 0x004e_034c;
pub const GAME: u32 = 0x004e_9ae8;
pub const ENGINE_TABLE: u32 = 0x0055_e4d0;
pub const SLOT_RECORDS: u32 = 0x0050_2120;
const RECORDS: u32 = 0x004e_0350;
const RECORD_KIND: u32 = 0x0046_86c4;
const NO_COOP_RESPAWN: u32 = 0x004f_55e7;
/// `[0x45dbc0]`, `[0x45dbcc]` and `[0x45dbd4]` (`.rdata`): the entry's float
/// range and the co-op respawn delay.
const RANGE_MAX: u32 = 0x0045_dbc0;
const RANGE_MIN: u32 = 0x0045_dbcc;
const COOP_DELAY: u32 = 0x0045_dbd4;
/// The three HUD bytes `[0x547f70..0x547f73]` the unit path clears.
pub const HUD_FLAGS: u32 = 0x0054_7f70;

/// The globals the systems read that no store holds. `record` is the tick
/// record for `players_before` (the mask and the entries are in it); none
/// for `players_after`, which takes no argument.
///
/// The session's control and the scenario's switch volumes exist only while
/// a game is loaded; a row that never asks for them does not fault on their
/// absence.
pub fn import(m: &dyn GuestMemory, record: Option<u32>) -> Result<Env, MemFault> {
    let e = m.u32(ENGINE)?;
    let c = m.u32(CONFIG)?;
    let d = m.u32(DISPLAY)?;
    let mut env = Env {
        mode: m.u32(e.wrapping_add(8))?,
        machine: m.u8(e.wrapping_add(0xc))?,
        coop: m.u8(e.wrapping_add(0x134))? != 0,
        difficulty: m.u16(e.wrapping_add(0x132))? as i16,
        no_coop_respawn: m.u8(NO_COOP_RESPAWN)? != 0,
        respawn_delay: m.u32(e.wrapping_add(0x1bc))? as i32,
        rate: m.u16(c.wrapping_add(2))? as i16,
        tick_seconds: m.f32(c.wrapping_add(4))?,
        tick: m.u32(c.wrapping_add(8))?,
        display_shown: m.u8(d.wrapping_add(6))? != 0,
        display_held: m.u8(d.wrapping_add(0x22))? != 0,
        range_max: m.f32(RANGE_MAX)?,
        range_min: m.f32(RANGE_MIN)?,
        coop_delay: m.f32(COOP_DELAY)?,
        ..Env::default()
    };
    env.session_control = (|| -> Result<u32, MemFault> {
        let s = m.u32(SESSION)?;
        m.u32(m.u32(s.wrapping_add(0x134))?.wrapping_add(0xb4))
    })()
    .unwrap_or(NONE);
    env.record_kind = m.u16(RECORD_KIND).unwrap_or(0);
    env.switch_records = (|| -> Result<Vec<SwitchRecord>, MemFault> {
        let r = m.u32(RECORDS)?;
        let count = (m.u32(r.wrapping_add(0x130))? as i32).clamp(0, 0x7fff) as u32;
        let array = m.u32(r.wrapping_add(0x134))?;
        let mut out = Vec::with_capacity(count as usize);
        for k in 0..count {
            let at = array.wrapping_add(k.wrapping_mul(0xe));
            out.push(SwitchRecord {
                id: m.u16(at)?,
                kind: m.u16(at.wrapping_add(2))?,
                word: m.u16(at.wrapping_add(4))?,
            });
        }
        Ok(out)
    })()
    .unwrap_or_default();
    if let Some(r) = record {
        env.mask = m.u32(r.wrapping_add(8))?;
        env.entries.clear();
        for i in 0..ENTRIES as u32 {
            let at = r.wrapping_add(ENTRY_BASE).wrapping_add(ENTRY_SIZE as u32 * i);
            env.entries.push(read_entry(m, at)?);
        }
    }
    Ok(env)
}

/// The record entry at `at`.
pub fn read_entry(m: &dyn GuestMemory, at: u32) -> Result<Entry, MemFault> {
    let mut e = Entry::default();
    for w in 0..(ENTRY_SIZE / 4) {
        let v = m.u32(at.wrapping_add(4 * w as u32))?;
        e.0[4 * w..4 * w + 4].copy_from_slice(&v.to_le_bytes());
    }
    Ok(e)
}

/// `e` at `at`: the copy a callee takes by pointer.
pub fn write_entry(m: &mut dyn GuestMemory, at: u32, e: &Entry) -> Result<(), MemFault> {
    for w in 0..(ENTRY_SIZE / 4) {
        let v = u32::from_le_bytes([e.0[4 * w], e.0[4 * w + 1], e.0[4 * w + 2], e.0[4 * w + 3]]);
        m.set_u32(at.wrapping_add(4 * w as u32), v)?;
    }
    Ok(())
}
