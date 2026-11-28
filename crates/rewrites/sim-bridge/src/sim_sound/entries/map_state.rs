//! The sound manager's map lifecycle slots (docs/engine/sound-instances.md,
//! "Lifecycle"): `0x1257b0` (dispose from the old map) and `0x125920` (a
//! new structure BSP), over the table in place of the guest pool.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::points;
use guest_layout::MemFault;
use sim_sound::owners::Reason;
use sim_sound::schedule::duration_ticks;

use super::{NONE, STOP_FADE_MS, Shared, lock, sg, sound_on, unit_calls, with_units};
use crate::sim_sound::clock::system_time;

/// `0x16b7a0`: delete every datum of the array in `esi` (`data_delete_all`).
pub const DELETE_ALL: u32 = 0x0016_b7a0;
/// `0x191270`: the per-map driver init `0x1257b0` ends with.
pub const MAP_INIT: u32 = 0x0019_1270;
/// `0x21f290`: the driver's flush, `0x1264c0`'s end for a stop that keeps the pump off.
pub const DRIVER_FLUSH: u32 = 0x0021_f290;
/// `0x14a280(ecx = [0x4e033c], eax = 0) -> eax`: the BSP leaf lookup the
/// listeners' rows use.
pub const LEAF_FIND: u32 = 0x0014_a280;
/// `0x11bed0(edx = point, esi = out)`: a point's BSP leaf and cluster.
pub const LOCATE: u32 = 0x0011_bed0;
/// `0x21dde0`, `0x21a100`: the class rows' and the loops' work after the BSP.
pub const CLASS_ROWS_BSP: u32 = 0x0021_dde0;
pub const LOOPS_BSP: u32 = 0x0021_a100;

pub const GUEST_CALLS: &[u32] = &[
    DRIVER_FLUSH, DELETE_ALL, MAP_INIT, LOCATE, LEAF_FIND, CLASS_ROWS_BSP, LOOPS_BSP,
];

/// `[0x502110]` (loops), `[0x51ebd8]` (companions), `[0x51ebd4]`.
const LOOPS: u32 = 0x0050_2110;
const COMPANIONS: u32 = 0x0051_ebd8;
const SCALE_ROWS: u32 = 0x0051_ebd4;
/// `[0x51ebe4]`: the driver; words `+0x2a98` and `+0x2a9c` hold -1 after a map.
const DRIVER: u32 = 0x0051_ebe4;
const DRIVER_MAP_WORDS: u32 = 0x2a98;
/// `[0x4ed288]`: the dialogue's globals; words `+0x20`, `+0x24` clear on a stop.
const DIALOGUE: u32 = 0x004e_d288;
/// `[0x4e033c]`, `[0x4e0348]`: the BSP's index and its table (`+0x30`, 8 bytes a leaf).
const BSP_INDEX: u32 = 0x004e_033c;
const BSP: u32 = 0x004e_0348;

/// Sound globals `+0x80` (pause time), `+0x84`, `+0x1f8`, `+0x200` (the
/// environment current and next).
const PAUSE_TIME: u32 = 0x80;
const AFTER_PAUSE: u32 = 0x84;

/// `0x1264c0(0)`: unpause, finish every sound (the table's stop-all), the
/// driver's flush, then the pause time, the environment and the dialogue's
/// words reset. The start rows go first (`0x21d4d0`), then every sound
/// ends `Cleared`. Called with 0, so the class rule that spares a sound
/// (`0x1265a6`) is never reached: only `0x1257b0` calls it. The loops'
/// query `0x21a1e0` and the pump `0x125d60` change nothing.
async fn stop_all_sounds(cx: &Cx, table: &Shared) -> Result<u64, EntryError> {
    let mut calls = 0;
    let g = cx.read(|m| m.u32(points::SOUND_GLOBALS.base))?;
    cx.write(|m| -> Result<(), MemFault> {
        if m.u8(g.wrapping_add(sg::PAUSED))? != 0 {
            m.set_u8(g.wrapping_add(sg::BUSY), 1)?;
            m.set_u8(g.wrapping_add(sg::PAUSED), 0)?;
            m.set_u8(g.wrapping_add(sg::BUSY), 0)?;
        }
        Ok(())
    })?;
    if cx.read(|m| m.u8(g.wrapping_add(sg::ON[0])))? != 0 {
        let (events, units) = with_units(cx, table, |t, host, tick| {
            t.sounds.starts_free_all();
            t.sounds.finish_all(Reason::Cleared, tick, host)
        })?;
        lock(table).outbox.extend(events);
        unit_calls(cx, table, units).await?;
        cx.call(GuestCall::new(DRIVER_FLUSH)).await?;
        calls += 1;
    }
    cx.write(|m| -> Result<(), MemFault> {
        let now = system_time(&*m)?;
        m.set_u32(g.wrapping_add(PAUSE_TIME), now)?;
        m.set_u32(g.wrapping_add(sg::ENV), NONE)?;
        m.set_u32(g.wrapping_add(sg::ENV_NEXT), NONE)?;
        m.set_u32(g.wrapping_add(AFTER_PAUSE), 0)?;
        let dialogue = m.u32(DIALOGUE)?;
        m.set_u32(dialogue.wrapping_add(0x20), 0)?;
        m.set_u32(dialogue.wrapping_add(0x24), 0)
    })?;
    Ok(calls)
}

/// `0x1257b0`: with sound on and not paused, every sound is marked for a
/// 300 ms fade (flags bit 7, the fade record) and retail waits that long on
/// `KeTickCount`, pumping `0x125d60`. The wait is not run: the one logical
/// clock does not move inside an entry, so a loop on it would never end;
/// the mixer is told of the fade and the sounds end below. No owner hears
/// `stopping` or `Faded`. Then `0x1264c0(0)`, the looping
/// sounds and the companions deleted, the sound off flag (`+0x7a`) clear,
/// the per-map driver init and the driver's map words at -1. Returns the
/// guest calls made.
pub async fn map_dispose(cx: &Cx, table: &Shared) -> Result<u64, EntryError> {
    let mut calls = 0;
    let fade = cx.read(|m| -> Result<bool, MemFault> {
        let g = m.u32(points::SOUND_GLOBALS.base)?;
        Ok(m.u8(g.wrapping_add(sg::PAUSED))? == 0 && sound_on(m))
    })?;
    if fade {
        let ticks = duration_ticks(STOP_FADE_MS);
        let (events, _) = with_units(cx, table, |t, _, tick| t.sounds.fade_mark_all(tick, ticks))?;
        lock(table).outbox.extend(events);
    }
    calls += stop_all_sounds(cx, table).await?;
    lock(table).sounds.loops_delete_all();
    let (loops, companions) = cx.read(|m| -> Result<(u32, u32), MemFault> { Ok((m.u32(LOOPS)?, m.u32(COMPANIONS)?)) })?;
    cx.write(|m| -> Result<(), MemFault> {
        let g = m.u32(points::SOUND_GLOBALS.base)?;
        m.set_u8(g.wrapping_add(sg::ON[2]), 0)
    })?;
    for array in [loops, companions] {
        if array != 0 {
            cx.call(GuestCall::new(DELETE_ALL).esi(array)).await?;
            calls += 1;
        }
    }
    cx.write(|m| m.set_u32(SCALE_ROWS, 0))?;
    cx.call(GuestCall::new(MAP_INIT)).await?;
    cx.write(|m| -> Result<(), MemFault> {
        let words = m.u32(DRIVER)?.wrapping_add(DRIVER_MAP_WORDS);
        m.set_u32(words, NONE)?;
        m.set_u32(words.wrapping_add(4), NONE)
    })?;
    Ok(calls + 1)
}

/// Where the scratch below the entry `ESP` goes: the BSP lookup's point and
/// its leaf and cluster out.
const FRAME: u32 = 0x40;
const AT_LOCATION: u32 = 0x00;
const AT_POINT: u32 = 0x10;

/// `0x125920`: with sound on, each spatial sound (source word 0's byte 3,
/// low half, 1) finds its BSP location again from its position (words 3 to
/// 5) into words 10 and 11; each active listener finds its leaf (`0x14a280`
/// over the BSP index, the table's word at `+0x30` for its cluster); then
/// `0x21dde0` and `0x21a100`. Returns the guest calls made.
pub async fn bsp_loaded(cx: &Cx, table: &Shared) -> Result<u64, EntryError> {
    if !cx.read(|m| Ok::<_, MemFault>(sound_on(m)))? {
        return Ok(0);
    }
    let mut calls = 0;
    let base = cx.entry().esp.wrapping_sub(FRAME);
    let spatial: Vec<_> = lock(table)
        .sounds
        .instances()
        .iter()
        .filter(|(_, i)| (i.source.0[0] >> 24) & 0xf == 1)
        .map(|(h, i)| (h, [i.source.0[3], i.source.0[4], i.source.0[5]]))
        .collect();
    for (handle, point) in spatial {
        cx.write(|m| -> Result<(), MemFault> {
            for (n, word) in point.iter().enumerate() {
                m.set_u32(base.wrapping_add(AT_POINT + 4 * n as u32), *word)?;
            }
            Ok(())
        })?;
        cx.call(GuestCall::new(LOCATE).edx(base.wrapping_add(AT_POINT)).esi(base.wrapping_add(AT_LOCATION)).reserve(FRAME)).await?;
        calls += 1;
        let location = cx.read(|m| -> Result<[u32; 2], MemFault> {
            let at = base.wrapping_add(AT_LOCATION);
            Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?])
        })?;
        lock(table).sounds.set_location(handle, location);
    }
    let g = cx.read(|m| m.u32(points::SOUND_GLOBALS.base))?;
    let index = cx.read(|m| m.u32(BSP_INDEX))?;
    for user in 0..4u32 {
        let at = g.wrapping_add(sg::LISTENERS).wrapping_add(sg::LISTENER * user);
        if cx.read(|m| m.u8(at.wrapping_add(sg::LISTENER_ACTIVE)))? == 0 {
            continue;
        }
        let leaf = cx.call(GuestCall::new(LEAF_FIND).eax(0).ecx(index)).await?.eax;
        calls += 1;
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(at, leaf)?;
            let cluster = if leaf == NONE {
                0xffff
            } else {
                let rows = m.u32(m.u32(BSP)?.wrapping_add(0x30))?;
                m.u16(rows.wrapping_add(leaf.wrapping_mul(8)))?
            };
            m.set_u16(at.wrapping_add(4), cluster)
        })?;
    }
    cx.call(GuestCall::new(CLASS_ROWS_BSP)).await?;
    cx.call(GuestCall::new(LOOPS_BSP)).await?;
    Ok(calls + 2)
}
