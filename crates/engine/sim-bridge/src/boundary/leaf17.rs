//! Register and storage conventions for campaign preferences and local gamepads.

use guest_callback::site::{
    self, logic_flags, read, ret, set_byte, set_word, sub_flags, word, write,
};
use guest_layout::global::PLAYER_SLOTS;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::campaign_preferences as preferences;
use sim_players::gamepad::{self, GamepadType, Motors, Vibration};

type Exit = Result<TransferAbi, GuestFault>;

const DIRTY: u32 = 0x0051_0819;
const SETTINGS: u32 = 0x0051_0820;
const SOLO: u32 = SETTINGS + 0x174;
const COOP: u32 = SETTINGS + 0x178;
const SAVED: u32 = 0x0051_0a30;
const HANDLES: u32 = 0x004e_61cc;
const TYPES: u32 = 0x004e_62fc;
const MOTORS: u32 = 0x004e_6354;

pub(super) fn get_campaign_difficulty(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let stored = read(c, m, pc, SOLO)?;
    let result = preferences::difficulty(stored as i32);
    c.ecx = result.level as u32;
    let store = if result.below_minimum {
        logic_flags(c, c.ecx);
        pc + 0x0c
    } else {
        sub_flags(c, stored, preferences::LEGENDARY as u32, 32);
        pc + 0x19
    };
    write(c, m, store, c.eax, c.ecx)?;
    ret(c, m, store + 2, 0)
}

pub(super) fn set_campaign_difficulty(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    set_difficulty(pc, c, m, SOLO)
}

pub(super) fn set_coop_difficulty(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    set_difficulty(pc, c, m, COOP)
}

fn set_difficulty(pc: u32, c: &mut CpuAbi, m: &mut Guest, field: u32) -> Exit {
    let change = preferences::change_difficulty(c.eax as i32);
    let (store, mark) = if change.initial.below_minimum {
        logic_flags(c, c.eax);
        (pc + 4, pc + 0x0e)
    } else {
        sub_flags(c, c.eax, preferences::LEGENDARY as u32, 32);
        (pc + 0x19, pc + 0x2a)
    };
    write(c, m, store, field, change.initial.level as u32)?;
    if let Some(level) = change.replacement {
        write(c, m, pc + 0x25, field, level as u32)?;
    }
    set_byte(c, m, mark, DIRTY, u8::from(change.dirty))?;
    ret(c, m, mark + 7, 0)
}

/// REP STOSD commits each word and advances the cursor before the next
/// potentially faulting store. The direction flag belongs to the caller.
fn clear_words(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    let step = if c.eflags & 0x400 == 0 { 4 } else { -4 };
    while c.ecx != 0 {
        write(c, m, pc, c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add_signed(step);
        c.ecx -= 1;
    }
    Ok(())
}

pub(super) fn create_default_preferences(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let defaults = preferences::Defaults::default();
    site::push_at(c, m, pc, c.edi)?;
    c.eax = site::zero(c);
    c.ecx = 127;
    c.edi = SETTINGS;
    clear_words(c, m, pc + 0x0d)?;
    c.eax = defaults.saved_slots[0] as u32;
    logic_flags(c, c.eax);
    c.edx = defaults.difficulty as u32;
    write(c, m, pc + 0x17, SETTINGS + 0x18, c.eax)?;
    write(
        c,
        m,
        pc + 0x1c,
        SETTINGS + 0x1c,
        defaults.saved_slots[1] as u32,
    )?;
    c.ecx = 122;
    c.eax = site::zero(c);
    c.edi = SAVED;
    write(c, m, pc + 0x2d, SETTINGS + 0x14, defaults.selection as u32)?;
    write(c, m, pc + 0x37, SETTINGS + 0x1e8, c.eax)?;
    write(c, m, pc + 0x41, SOLO, c.edx)?;
    write(c, m, pc + 0x47, COOP, c.edx)?;
    clear_words(c, m, pc + 0x4d)?;
    set_byte(c, m, pc + 0x4f, DIRTY, u8::from(defaults.dirty))?;
    c.edi = site::pop_at(c, m, pc + 0x55)?;
    ret(c, m, pc + 0x56, 0)
}

pub(super) fn get_gamepad_type(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let slot = c.eax as i16 as u32;
    c.eax = slot << 2;
    // SHL by two leaves OF undefined and bit 30 in CF.
    logic_flags(c, c.eax);
    c.eflags_defined &= !0x800;
    c.eflags |= (slot >> 30) & 1;
    c.ecx = read(c, m, pc + 6, HANDLES.wrapping_add(c.eax))?;
    logic_flags(c, c.ecx);
    let mut return_pc = pc + 0x19;
    let kind = gamepad::gamepad_type(c.ecx != 0, || {
        return_pc = pc + 0x16;
        read(c, m, pc + 0x10, TYPES.wrapping_add(c.eax)).map(GamepadType)
    })?;
    c.eax = kind.0;
    ret(c, m, return_pc, 0)
}

struct RumbleArgs<'a> {
    pc: u32,
    slot: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl gamepad::VibrationInput for RumbleArgs<'_> {
    type Error = GuestFault;

    fn enabled(&mut self) -> Result<bool, GuestFault> {
        let c = &mut *self.cpu;
        let options = read(c, self.mem, self.pc + 0x1a, self.slot.wrapping_add(0x114))? >> 1;
        let enabled = (!options & 1) as u8;
        c.eax = (options & !0xff) | u32::from(enabled);
        logic_flags(c, u32::from(enabled));
        // The temporary byte overlaps the saved controller index.
        set_byte(c, self.mem, self.pc + 0x26, c.esp.wrapping_add(3), enabled)?;
        Ok(enabled != 0)
    }

    fn requested(&mut self) -> Result<Motors, GuestFault> {
        let c = &mut *self.cpu;
        let left = word(c, self.mem, self.pc + 0x2c, c.esp.wrapping_add(8))?;
        c.edx = (c.edx & !0xffff) | u32::from(left);
        let right = word(c, self.mem, self.pc + 0x31, c.esp.wrapping_add(12))?;
        c.eax = (c.eax & !0xffff) | u32::from(right);
        Ok(Motors { left, right })
    }
}

pub(super) fn set_gamepad_rumble(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    site::push_at(c, m, pc, c.ecx)?;
    c.ecx = c.ecx as i16 as u32;
    c.eax = site::imul(c, c.ecx, 0xc70);
    let slot = PLAYER_SLOTS.base.wrapping_add(c.eax);
    c.edx = read(c, m, pc + 0x0c, slot)? >> 4;
    logic_flags(c, c.edx & 1);
    let result = gamepad::vibration(
        c.edx & 1 != 0,
        &mut RumbleArgs {
            pc,
            slot,
            cpu: c,
            mem: m,
        },
    )?;
    let pair = result.motors();
    let store = match result {
        Vibration::Requested(_) => pc + 0x36,
        Vibration::Muted => {
            c.eax = site::zero(c);
            pc + 0x4c
        }
    };
    let output = MOTORS.wrapping_add(c.ecx << 2);
    set_word(c, m, store, output, pair.left)?;
    set_word(c, m, store + 8, output.wrapping_add(2), pair.right)?;
    c.ecx = site::pop_at(c, m, store + 16)?;
    ret(c, m, store + 17, 8)
}

#[cfg(test)]
use super::SITES;

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const GET: u32 = 0x0012_10a0;
    const SET: u32 = 0x0012_1060;
    const SET_COOP: u32 = 0x0012_10c0;
    const DEFAULTS: u32 = 0x0012_1220;
    const TYPE: u32 = 0x0012_49d0;
    const RUMBLE: u32 = 0x0012_4a40;
    const SP: u32 = 0x0080_0200;
    const LEVELS: [i32; 8] = [i32::MIN, -1, 0, 1, 2, 3, 4, i32::MAX];

    fn lookup(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn world(entry: u32, k: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        let level = LEVELS[k as usize] as u32;
        match entry {
            GET => {
                c.eax = if k == 4 { SOLO } else { SP + 0x40 };
                put(SOLO, level);
            }
            SET | SET_COOP => c.eax = level,
            DEFAULTS => {
                c.edi = 0x9876_5432;
                if k == 1 {
                    c.eflags |= 0x400;
                }
            }
            TYPE => {
                let slot = (k as i32 / 2 - 1) as u32;
                c.eax = 0x5678_0000 | (slot & 0xffff);
                put(
                    HANDLES.wrapping_add(slot << 2),
                    if k & 1 == 0 { 0 } else { 0x8020_0040 },
                );
                put(TYPES.wrapping_add(slot << 2), 0x8123_abcd ^ k);
            }
            RUMBLE => {
                let slot = k % 4;
                c.ecx = 0xa5bc_0000 | slot;
                let flags = PLAYER_SLOTS.base + slot * 0xc70;
                put(flags, 0xc000_000f | if k % 3 == 0 { 0 } else { 0x10 });
                put(flags + 0x114, 0xff12_34a1 | ((k & 1) << 1));
                put(SP + 4, 0xbabe_0000 | (k * 0x2222));
                put(SP + 8, 0xface_ffff - k * 0x2222);
            }
            _ => unreachable!(),
        }
    }

    fn normal(entry: u32, cases: u32) {
        static REGIONS: &[(u32, usize)] = &[
            (HANDLES - 4, 0x200),
            (SETTINGS - 0x220, 0x800),
            (PLAYER_SLOTS.base, 0x2800),
            (SP - 0x200, 0x400),
        ];
        compare(
            std::slice::from_ref(lookup(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: REGIONS,
                sp: SP,
                cases,
                world,
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    fn cpu(entry: u32, sp: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: sp,
            eax: 0x1234_0000,
            ecx: 0xabcd_0000,
            edx: 0x98fe_7654,
            edi: 0x1324_5768,
            eflags: 0x8d7,
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn read_campaign_difficulty() {
        normal(GET, 8);
        let site = lookup(GET);
        compare_leaf_faults(site, SP, &[0; 8], &[cpu(GET, SP)]);
        for level in [-1_i32, 2, 4] {
            let mut bytes = [0; 8];
            bytes[..4].copy_from_slice(&level.to_le_bytes());
            let mut c = cpu(GET, SP);
            // Failed output store, then failed return after the output.
            compare_leaf_faults(site, SOLO, &bytes, &[c.clone()]);
            c.eax = SOLO + 4;
            compare_leaf_faults(site, SOLO, &bytes, &[c]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn save_campaign_difficulty() {
        for (entry, field) in [(SET, SOLO), (SET_COOP, COOP)] {
            normal(entry, 8);
            let site = lookup(entry);
            let cases = LEVELS.map(|level| CpuAbi {
                eax: level as u32,
                ..cpu(entry, SP)
            });
            // Initial store, dirty byte, and both return instructions.
            compare_leaf_faults(site, SP, &[0; 8], &cases);
            compare_leaf_faults(site, field, &[0; 4], &cases);
            compare_leaf_faults(site, SETTINGS - 0x20, &[0; 0x200], &cases);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn initialize_preferences() {
        normal(DEFAULTS, 2);
        let site = lookup(DEFAULTS);
        let base = SETTINGS - 0x20;
        // Failed save, partial clears, dirty byte, then return. The saved
        // register is read from the same word that the push just wrote.
        compare_leaf_faults(site, base, &[0; 8], &[cpu(DEFAULTS, SP)]);
        for len in [0x40, 0x240, 0x440] {
            compare_leaf_faults(
                site,
                base,
                &vec![0x55; len],
                &[cpu(DEFAULTS, base + len as u32)],
            );
        }
        compare_leaf_faults(
            site,
            SETTINGS,
            &[0x55; 0x440],
            &[cpu(DEFAULTS, SETTINGS + 0x440)],
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn controller_type() {
        normal(TYPE, 8);
        let site = lookup(TYPE);
        let c = cpu(TYPE, SP);
        compare_leaf_faults(
            site,
            SP,
            &[0; 8],
            &[
                c.clone(),
                CpuAbi {
                    eax: 0xffff,
                    ..c.clone()
                },
            ],
        );
        compare_leaf_faults(site, HANDLES, &[1; 4], &[c.clone()]);
        for byte in [0, 1] {
            compare_leaf_faults(site, HANDLES, &[byte; 0x140], &[c.clone()]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn controller_motors() {
        normal(RUMBLE, 8);
        let site = lookup(RUMBLE);
        let slot = PLAYER_SLOTS.base;
        compare_leaf_faults(site, SP, &[0; 16], &[cpu(RUMBLE, SP)]);
        compare_leaf_faults(site, SP - 4, &[0; 16], &[cpu(RUMBLE, SP)]);
        let mut bytes = [0; 0x160];
        bytes[0] = 0x10;
        // Missing profile option, then either missing motor argument.
        compare_leaf_faults(site, slot, &bytes[..0x114], &[cpu(RUMBLE, slot + 0x40)]);
        for flags in [0, 0x10] {
            bytes[0] = flags;
            for end in [0x144, 0x148, 0x14c] {
                compare_leaf_faults(site, slot, &bytes[..end], &[cpu(RUMBLE, slot + 0x140)]);
            }
        }
        // A negative signed index puts the profile below the motor pair.
        // Cut the mapping at each output word, then at the muted return.
        let index = -136_i32;
        let base = slot.wrapping_add_signed(index * 0xc70);
        let pair = MOTORS.wrapping_add_signed(index * 4);
        for disabled in [0, 2] {
            let mut bytes = vec![0; (pair + 4 - base) as usize];
            bytes[0] = 0x10;
            bytes[0x114] = disabled;
            let mut c = cpu(RUMBLE, base + 0x200);
            c.ecx = index as u32;
            for end in [pair, pair + 2] {
                compare_leaf_faults(site, base, &bytes[..(end - base) as usize], &[c.clone()]);
            }
            if disabled != 0 {
                c.esp = pair + 4;
                compare_leaf_faults(site, base, &bytes, &[c]);
            }
        }
    }
}
