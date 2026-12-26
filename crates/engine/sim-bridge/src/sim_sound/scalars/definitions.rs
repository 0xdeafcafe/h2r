//! Queries over sound tags, the sound gestalt and the globals.

use guest_layout::View;
use guest_layout::tags::entry_layout;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_tags::generated::layout::{Lsnd, LsndTracks, Matg, MatgSoundGlobals, Sfx, SfxSoundEffects, Sncl, SnclSoundClasses, Snd, Snmx};

use super::cpu::*;

/// The tag instance table, the globals tag pair and the sound gestalt.
const TAGS: u32 = 0x004e_3b44;
const GLOBALS: u32 = 0x004e_034c;
const SCENARIO: u32 = 0x004e_0350;
const GESTALT: u32 = 0x0051_ebd4;

/// The live view of the tag at `index` in the loaded instance `table`,
/// `[table + 16 * (index & 0xffff) + 8]`, with the shift's flags. Returns
/// the masked and shifted index too.
fn tag<V: View>(c: &mut CpuAbi, m: &Guest, table: u32, index: u32) -> Result<(u32, V), GuestFault> {
    let offset = shl(c, index & 0xffff, 4);
    Ok((offset, V::at(m.u32(entry_layout::data_field(table, index))?)))
}

/// The globals' sound block: `Matg::SOUND_GLOBALS` when it counts one.
/// Returns (`eax`, `ecx`) after the branch.
fn globals_block(c: &mut CpuAbi, m: &Guest) -> Result<(u32, u32), GuestFault> {
    let globals = m.u32(GLOBALS)?;
    let count = m.u32(Matg::SOUND_GLOBALS_COUNT.at(globals))?;
    logic_flags(c, count);
    let block = if count != 0 {
        m.u32(Matg::SOUND_GLOBALS.at(globals))?
    } else {
        0
    };
    Ok((block, count))
}

/// `0x221810(class)`: the class row, from the body of a call.
fn class_row(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    let (block, count) = globals_block(c, m)?;
    c.ecx = count;
    let index = m.u32(MatgSoundGlobals::SOUND_CLASSES.at(block))?;
    c.ecx = m.u32(TAGS)?;
    let (_, classes) = tag::<Sncl>(c, m, c.ecx, index)?;
    c.edx = classes.addr;
    c.eax = sx16(m, c.esp.wrapping_add(4))?;
    c.ecx = m.u32(Sncl::SOUND_CLASSES.at(c.edx))?;
    c.eax = imul(c, c.eax, SnclSoundClasses::SIZE);
    add_flags(c, c.eax, c.ecx);
    c.eax = c.eax.wrapping_add(c.ecx);
    Ok(())
}

/// `0x221810(class) -> eax`.
pub(super) fn sound_class(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    class_row(c, m)?;
    m.ret(c, 4)
}

/// `0x218d30(eax = tag) -> xmm0`: the class's distance when the tag's flags
/// say so, else its playback row's.
pub(super) fn maximum_distance(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(TAGS)?;
    let (_, sound) = tag::<Snd>(c, m, c.ecx, c.eax)?;
    c.eax = sound.addr;
    // Bit 11, from the high byte.
    let flags = m.u8(sound.addr_of(Snd::FLAGS).wrapping_add(1))? & 8;
    logic_flags8(c, flags);
    let bits = if flags != 0 {
        c.edx = (c.edx & !0xffff) | u32::from(sx8(m, sound.addr_of(Snd::SOUND_CLASS))? as u16);
        let argument = c.edx;
        push(c, m, argument)?;
        push(c, m, 0x0021_8d53)?;
        class_row(c, m)?;
        c.esp = c.esp.wrapping_add(8);
        // The maximum of the two bounds.
        m.u32(SnclSoundClasses::DISTANCE_BOUNDS.at(c.eax).wrapping_add(4))?
    } else {
        let row = sx16(m, sound.addr_of(Snd::UGH_PLAYBACK_PARAMETER_INDEX))?;
        c.ecx = m.u32(GESTALT)?;
        c.eax = imul(c, row, 0x38);
        c.edx = m.u32(c.ecx.wrapping_add(4))?;
        m.u32(c.eax.wrapping_add(c.edx).wrapping_add(4))?
    };
    load_ss(c, 0, bits);
    m.ret(c, 0)
}

/// `0x218c60(eax = tag, range, permutation) -> eax, xmm0`.
pub(super) fn language_neutral_play_time(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let table = m.u32(TAGS)?;
    let (_, sound) = tag::<Snd>(c, m, table, c.eax)?;
    let index = sx16(m, sound.addr_of(Snd::FIRST_PITCH_RANGE))?.wrapping_add(arg(c, m, 0)?);
    let gestalt = m.u32(GESTALT)?;
    let ranges = m.u32(gestalt.wrapping_add(0x24))?;
    let first = sx16(m, ranges.wrapping_add(index.wrapping_mul(12)).wrapping_add(8))?;
    let permutation = arg(c, m, 1)?;
    c.edx = m.u32(gestalt.wrapping_add(0x2c))?;
    c.ecx = shl(c, first.wrapping_add(permutation), 4);
    c.eax = u32::from(m.u16(c.ecx.wrapping_add(c.edx).wrapping_add(6))?);
    set_ss(c, 0, (c.eax as f32).to_bits());
    m.ret(c, 8)
}

/// The string step for elements of `size` bytes: down with DF set.
fn step(c: &CpuAbi, size: u32) -> u32 {
    if c.eflags & 0x400 != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

/// `0x18c960(a, b) -> eax`: whether the 40-byte attachments are equal.
pub(super) fn attachments_equivalent(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(c.esp.wrapping_add(8))?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.edi = m.u32(c.esp.wrapping_add(0x10))?;
    c.eax = 0;
    logic_flags(c, 0);
    c.ecx = 10;
    let dword = step(c, 4);
    let mut equal = true;
    while c.ecx != 0 && equal {
        let (a, b) = (m.u32(c.esi)?, m.u32(c.edi)?);
        sub_flags(c, a, b, 32);
        (c.esi, c.edi, c.ecx) = (c.esi.wrapping_add(dword), c.edi.wrapping_add(dword), c.ecx - 1);
        equal = a == b;
    }
    c.eax = u32::from(equal);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x18d360(ecx = looping sound) -> al`: a track's sound has class `0x20`
/// or `0x26`.
pub(super) fn looping_is_music(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.ebx;
    push(c, m, saved)?;
    c.ebx = m.u32(TAGS)?;
    let (offset, looping) = tag::<Lsnd>(c, m, c.ebx, c.ecx)?;
    c.ecx = offset;
    c.edx = looping.addr;
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(looping.addr_of(Lsnd::TRACKS_COUNT))?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.eax &= !0xff;
    c.edi = 0;
    logic_flags(c, c.esi);
    if c.esi as i32 > 0 {
        c.edx = m.u32(looping.addr_of(Lsnd::TRACKS))?;
        c.ecx = 0;
        loop {
            c.ecx = c.ecx.wrapping_mul(LsndTracks::SIZE).wrapping_add(c.edx);
            c.ecx = m.u32(LsndTracks::SOUND_LOOP.at(c.ecx))?;
            if c.ecx != u32::MAX {
                let (_, sound) = tag::<Snd>(c, m, c.ebx, c.ecx)?;
                let class = sx8(m, sound.addr_of(Snd::SOUND_CLASS))? as u16;
                c.ecx = (sound.addr & !0xffff) | u32::from(class);
                sub_flags(c, u32::from(class), 0x20, 16);
                let mut found = class == 0x20;
                if !found {
                    sub_flags(c, u32::from(class), 0x26, 16);
                    found = class == 0x26;
                }
                if found {
                    c.eax = (c.eax & !0xff) | 1;
                    break;
                }
            }
            // The `inc`'s flags give way to the `cmp`.
            c.edi = c.edi.wrapping_add(1);
            c.ecx = c.edi as u16 as i16 as u32;
            sub_flags(c, c.ecx, c.esi, 32);
            if (c.ecx as i32) >= (c.esi as i32) {
                break;
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x18d630(ecx = collection tag, edi = label)` from the body of a call.
fn playback_index(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = u32::MAX;
    sub_flags(c, c.ecx, u32::MAX, 32);
    if c.ecx == u32::MAX {
        return Ok(());
    }
    c.edx = m.u32(TAGS)?;
    let (_, collection) = tag::<Sfx>(c, m, c.edx, c.ecx)?;
    c.ecx = collection.addr;
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(collection.addr_of(Sfx::SOUND_EFFECTS_COUNT))?;
    c.edx = 0;
    logic_flags(c, c.esi);
    if c.esi as i32 > 0 {
        c.ecx = m.u32(collection.addr_of(Sfx::SOUND_EFFECTS))?;
        loop {
            let name = m.u32(SfxSoundEffects::NAME.at(c.ecx))?;
            sub_flags(c, name, c.edi, 32);
            if name == c.edi {
                c.eax = c.edx;
                break;
            }
            // The `inc` and `add` flags give way to the `cmp`.
            c.edx = c.edx.wrapping_add(1);
            c.ecx = c.ecx.wrapping_add(SfxSoundEffects::SIZE);
            sub_flags(c, c.edx, c.esi, 32);
            if (c.edx as i32) >= (c.esi as i32) {
                break;
            }
        }
    }
    c.esi = pop(c, m)?;
    Ok(())
}

pub(super) fn find_playback(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    playback_index(c, m)?;
    m.ret(c, 0)
}

/// The call to `0x18d630` returning to `resume`.
fn call_playback_index(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Result<(), GuestFault> {
    push(c, m, resume)?;
    playback_index(c, m)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(())
}

/// `0x18d5b0(eax = label) -> eax`: the scenario collection's index with bit
/// 31, else the globals' with bit 30, else -1.
pub(super) fn find_playback_by_label(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.edi = c.eax;
    c.esi = u32::MAX;
    logic_flags(c, c.edi);
    if c.edi != 0 {
        sub_flags(c, c.edi, u32::MAX, 32);
    }
    if c.edi != 0 && c.edi != u32::MAX {
        sub_flags(c, c.edi, 0x0300_012a, 32);
        if c.edi == 0x0300_012a {
            c.edi = pop(c, m)?;
            c.eax = 0xc000_0000;
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.eax = m.u32(SCENARIO)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x324))?;
        call_playback_index(c, m, 0x0018_d5e0)?;
        sub_flags(c, c.eax, u32::MAX, 32);
        if c.eax != u32::MAX {
            c.eax = (c.eax & 0x3fff_ffff) | 0x8000_0000;
            c.esi = c.eax;
        }
        sub_flags(c, c.esi, u32::MAX, 32);
        if c.esi == u32::MAX {
            c.eax = m.u32(GLOBALS)?;
            c.ecx = m.u32(Matg::SOUND_GLOBALS_COUNT.at(c.eax))?;
            logic_flags(c, c.ecx);
            if c.ecx != 0 {
                c.eax = m.u32(Matg::SOUND_GLOBALS.at(c.eax))?;
                logic_flags(c, c.eax);
                if c.eax != 0 {
                    c.ecx = m.u32(MatgSoundGlobals::SOUND_EFFECTS.at(c.eax))?;
                    call_playback_index(c, m, 0x0018_d617)?;
                    sub_flags(c, c.eax, u32::MAX, 32);
                    if c.eax != u32::MAX {
                        c.eax &= 0x3fff_ffff;
                        c.edi = pop(c, m)?;
                        c.eax |= 0x4000_0000;
                        logic_flags(c, c.eax);
                        c.esi = pop(c, m)?;
                        return m.ret(c, 0);
                    }
                }
            }
        }
    }
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x18d6e0() -> xmm0`: the globals' sound mix's music fade-out seconds, else
/// `[0x45dc10]`.
pub(super) fn fixed_fadeout_time(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let (block, count) = globals_block(c, m)?;
    c.ecx = count;
    load_ss(c, 0, m.u32(0x0045_dc10)?);
    c.eax = m.u32(MatgSoundGlobals::SOUND_MIX.at(block))?;
    sub_flags(c, c.eax, u32::MAX, 32);
    if c.eax != u32::MAX {
        c.ecx = m.u32(TAGS)?;
        let (offset, mix) = tag::<Snmx>(c, m, c.ecx, c.eax)?;
        c.eax = offset;
        c.edx = mix.addr;
        load_ss(c, 0, m.u32(mix.addr_of(Snmx::GAME_MUSIC_FADE_OUT_TIME))?);
    }
    m.ret(c, 0)
}
