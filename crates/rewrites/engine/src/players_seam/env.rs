//! What rows 1 and 18 read from outside the stores (docs/rewrites/sim-world/sim-world.md,
//! "Systems"): the engine's and the clock's globals and the scenario's switch
//! volumes, as the [`Env`] the systems take. [`import`] reads it from the
//! guest when a row starts; a callee may not change it within the row. The
//! tick's mask and entries are the world's [`sim_world::TickInput`]
//! ([`super::tick_input`]), which the row's seam puts in the env.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::entry::ENTRY_SIZE;
use sim_players::system::{
    Entry, Env, MACHINE_CLIENT, NONE, Stores, SwitchRecord, damage_reply::Owner, respawn,
};

pub const ENGINE: u32 = 0x004e_6948;
const CONFIG: u32 = 0x0051_0c54;
const DISPLAY: u32 = 0x0051_0c50;
pub const SESSION: u32 = 0x004e_034c;
pub const GAME: u32 = 0x004e_9ae8;
pub const ENGINE_TABLE: u32 = 0x0055_e4d0;
pub const SLOT_RECORDS: u32 = 0x0050_2120;
/// `[0x4cf77c]`: the network block (`+8` its mode, `+4` the entity table's
/// owner).
const NETWORK: u32 = 0x004c_f77c;
const RECORDS: u32 = 0x004e_0350;
const RECORD_KIND: u32 = 0x0046_86c4;
const NO_COOP_RESPAWN: u32 = 0x004f_55e7;
/// `[0x45dbc0]`, `[0x45dbcc]` and `[0x45dbd4]` (`.rdata`): the entry's float
/// range and the co-op respawn delay.
const RANGE_MAX: u32 = 0x0045_dbc0;
const RANGE_MIN: u32 = 0x0045_dbcc;
const COOP_DELAY: u32 = 0x0045_dbd4;
/// The two image constants multiplied by the camouflage expiry.
pub fn camouflage_fade_rate(m: &dyn GuestMemory) -> Result<f32, MemFault> {
    Ok(m.f32(RANGE_MAX)? * m.f32(0x0045_dc20)?)
}

/// The three HUD bytes `[0x547f70..0x547f73]` the unit path clears.
pub const HUD_FLAGS: u32 = 0x0054_7f70;

/// The globals the systems read that no store holds. The mask and the
/// entries are left empty.
///
/// The session's control and the scenario's switch volumes exist only while
/// a game is loaded; a row that never asks for them does not fault on their
/// absence.
pub fn import(m: &dyn GuestMemory) -> Result<Env, MemFault> {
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

/// `b58c0(entity, flags)`: in a mode 4 network session, when the entity's
/// slot (`entity & 0x3ff`) is in use (`[[table + 0x20a4] + slot * 8 + 0x44]`
/// bit 2), its update flags (`[table + 0x2098 + slot * 0x20 + 0x20]`) take
/// `flags`, ORed in. Any other mode, or an unused slot, changes nothing.
pub fn entity_flags(m: &mut dyn GuestMemory, entity: u32, flags: u32) -> Result<(), MemFault> {
    let network = m.u32(NETWORK)?;
    if m.u32(network.wrapping_add(8))? != 4 {
        return Ok(());
    }
    let table = m.u32(network.wrapping_add(4))?;
    let used = m.u32(table.wrapping_add(0x20a4))?;
    let slot = entity & 0x3ff;
    if m.u8(used.wrapping_add(slot * 8).wrapping_add(0x44))? & 4 == 0 {
        return Ok(());
    }
    let at = table.wrapping_add(0x2098).wrapping_add(slot << 5).wrapping_add(0x20);
    let word = m.u32(at)?;
    m.set_u32(at, word | flags)
}

/// Encode the damage reply's shared initial record in the caller's frame.
pub fn write_damage_reply(m: &mut dyn GuestMemory, reply: u32, tag: u32) -> Result<(), MemFault> {
    use sim_effects::damage::{INIT_ONE, INIT_WORD_7C, INIT_WORD_22, initial_record};

    let record = initial_record(tag, m.u16(INIT_WORD_7C)?, m.u16(INIT_WORD_22)?, m.u32(INIT_ONE)?);
    m.write(reply, &record)
}

/// Encode the damage owner where the reply reader expects it.
pub fn write_damage_owner(m: &mut dyn GuestMemory, at: u32, owner: Option<Owner>) -> Result<(), MemFault> {
    if let Some(owner) = owner {
        m.set_u32(at.wrapping_add(4), owner.object.raw())?;
        m.set_u32(at, owner.player.raw())?;
        m.set_u16(at.wrapping_add(8), owner.team as u16)
    } else {
        let src = m.u32(0x0046_7420)?;
        let mut default = [0; 12];
        m.read(src, &mut default)?;
        m.write(at, &default)
    }
}

/// Return the replication entity assigned to an indexed player.
pub fn player_entity(m: &dyn GuestMemory, index: u16) -> Result<Option<u32>, MemFault> {
    let game = m.u32(GAME)?;
    let engine = m.u32(game.wrapping_add(0xc14))?;
    if m.u32(ENGINE_TABLE.wrapping_add(engine.wrapping_mul(4)))? == 0 {
        return Ok(None);
    }
    let at = game.wrapping_add((index as i16 as i32 as u32).wrapping_mul(4)).wrapping_add(0x2c);
    let entity = m.u32(at)?;
    Ok((entity != NONE).then_some(entity))
}

/// Refresh the listed players' respawn status and publish changed flags.
pub fn refresh_respawn_status(m: &mut dyn GuestMemory, st: &mut Stores<'_>) -> Result<(), MemFault> {
    if st.players.env.machine == MACHINE_CLIENT || !st.players.players.iter().any(|(_, p)| p.listed()) {
        return Ok(());
    }
    let game = m.u32(GAME)?;
    let engine_index = m.u32(game.wrapping_add(0xc14))?;
    let mode_active = m.u32(ENGINE_TABLE.wrapping_add(engine_index.wrapping_mul(4)))? != 0;
    let config = m.u32(ENGINE)?;
    let flags = m.u32(config.wrapping_add(0x184))?;
    let limits = respawn::Limits {
        alive_limit: m.i32(config.wrapping_add(0x1b4))?,
        life_limit: m.i32(config.wrapping_add(0x1b8))?,
        team_play: mode_active && flags & 1 != 0,
        balance_teams: flags & (1 << 14) != 0,
        enabled_teams: m.u16(game.wrapping_add(0xc))?,
    };
    for handle in respawn::refresh(st, limits) {
        if let Some(entity) = player_entity(m, handle.index())? {
            entity_flags(m, entity, 0x400)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const N: u32 = 0x0070_0000;
    const T: u32 = 0x0071_0000;
    const U: u32 = 0x0072_0000;
    const WORD: u32 = T + 0x2098 + (5 << 5) + 0x20;

    /// A network session of mode `mode` whose slot 5 is in use.
    fn guest(mode: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(NETWORK & !0xfff, 0x1000).map(N, 0x1000).map(T, 0x4000).map(U, 0x1000);
        g.put_u32(NETWORK, N).put_u32(N + 8, mode).put_u32(N + 4, T).put_u32(T + 0x20a4, U);
        g.put_u8(U + 5 * 8 + 0x44, 4);
        g
    }

    /// A used slot of a mode 4 session takes the flags, ORed in.
    #[test]
    fn entity_flags_or_into_a_used_slot() {
        let mut g = guest(4);
        g.put_u32(WORD, 0x1);
        entity_flags(&mut g, 0xabc0_0000 | 5, 0x100).unwrap();
        assert_eq!(g.u32(WORD).unwrap(), 0x101);
    }

    /// Another mode, or a slot not in use, changes nothing.
    #[test]
    fn entity_flags_leave_other_modes_and_unused_slots() {
        for mode in [0, 3, 5] {
            let mut g = guest(mode);
            entity_flags(&mut g, 5, 0x100).unwrap();
            assert_eq!(g.u32(WORD).unwrap(), 0, "mode {mode}");
        }
        let mut g = guest(4);
        entity_flags(&mut g, 6, 0x100).unwrap();
        assert_eq!(g.u32(T + 0x2098 + (6 << 5) + 0x20).unwrap(), 0);
    }
}
