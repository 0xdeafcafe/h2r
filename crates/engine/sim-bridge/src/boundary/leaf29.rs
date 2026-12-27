//! Portal visibility and controller boundaries.
//! Offsets from the registered entry identify faulting argument and result accesses.
use engine::sim_seats::input::RATES;
use guest_callback::site::{
    byte, imul, logic_flags, pop_at, push_at, read, ret, set_al, set_byte, set_word, sub_flags, word, write,
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_collision::clusters::flood::layout::{PORTAL_STRIDE, PORTALS};
use sim_collision::portal_activation::{self, PortalActivation};
use sim_objects::vehicle_body;
use sim_players::aircraft_controls::{self, ObjectId, PilotView, PlayerId};
use sim_players::{PLAYER_SIZE, gamepad_preferences};

type Access<T> = Result<T, GuestFault>;

struct Frame<'a> {
    pc: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    saved: bool,
}

/// Shifts by more than one leave OF and AF undefined.
fn shifted(c: &mut CpuAbi, result: u32, carry: u32) {
    logic_flags(c, result);
    c.eflags |= carry & 1;
    c.eflags_defined &= !0x800;
}

impl PortalActivation for Frame<'_> {
    type Error = GuestFault;

    fn open_activation_set(&mut self) -> Access<()> {
        let c = &mut *self.cpu;
        push_at(c, self.mem, self.pc + 0x10, c.ebx)?;
        push_at(c, self.mem, self.pc + 0x11, c.ebp)?;
        c.ebp = read(c, self.mem, self.pc + 0x12, 0x004f_93a4)?;
        push_at(c, self.mem, self.pc + 0x18, c.edi)?;
        self.saved = true;
        c.edi = 0;
        logic_flags(c, 0);
        Ok(())
    }

    fn flags(&mut self, portal: u32) -> Access<u8> {
        let c = &mut *self.cpu;
        c.ecx = read(c, self.mem, self.pc + 0x20, c.esi.wrapping_add(PORTALS))?;
        let at = c
            .ecx
            .wrapping_add(portal.wrapping_mul(PORTAL_STRIDE))
            .wrapping_add(0x18);
        let flags = byte(c, self.mem, self.pc + 0x23, at)?;
        // Unmarked portals go straight to the count read with ZF set.
        logic_flags(c, 0);
        Ok(flags)
    }

    fn active_word(&mut self, index: u32, mask: u32) -> Access<u32> {
        let c = &mut *self.cpu;
        c.ecx = c.eax & 31;
        c.ebx = mask;
        c.edx = index;
        shifted(c, index, c.eax >> 4);
        c.ecx = read(c, self.mem, self.pc + 0x3b, c.ebp.wrapping_add(index * 4))?;
        Ok(c.ecx)
    }

    fn set_active_word(&mut self, index: u32, value: u32) -> Access<()> {
        let c = &mut *self.cpu;
        c.edx = c.ebp.wrapping_add(index * 4);
        c.ebx = !c.ebx;
        c.ecx = value;
        logic_flags(c, value);
        write(c, self.mem, self.pc + 0x47, c.edx, value)
    }

    fn count(&mut self) -> Access<i32> {
        let c = &mut *self.cpu;
        c.ecx = read(c, self.mem, self.pc + 0x49, c.esi.wrapping_add(PORTALS - 4))?;
        c.eax = c.eax.wrapping_add(1);
        c.edi = c.edi.wrapping_add(PORTAL_STRIDE);
        sub_flags(c, c.eax, c.ecx, 32);
        Ok(c.ecx as i32)
    }
}

pub(super) fn deactivate_no_way_portals(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> guest_callback::Result {
    push_at(c, m, pc, c.esi)?;
    c.esi = read(c, m, pc + 1, 0x004e_0348)?;
    c.ecx = read(c, m, pc + 7, c.esi.wrapping_add(PORTALS - 4))?;
    c.eax = 0;
    logic_flags(c, c.ecx);
    let count = c.ecx as i32;
    let mut frame = Frame {
        pc,
        cpu: c,
        mem: m,
        saved: false,
    };
    portal_activation::deactivate_no_way_portals(count, &mut frame)?;
    if frame.saved {
        c.edi = pop_at(c, m, pc + 0x54)?;
        c.ebp = pop_at(c, m, pc + 0x55)?;
        c.ebx = pop_at(c, m, pc + 0x56)?;
    }
    c.esi = pop_at(c, m, pc + 0x57)?;
    ret(c, m, pc + 0x58, 0)
}

pub(super) fn dispose_input(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> guest_callback::Result {
    let cleared = gamepad_preferences::cleared_input_state();
    push_at(c, m, pc, c.edi)?;
    c.ecx = cleared.len() as u32;
    c.eax = 0;
    logic_flags(c, c.eax);
    c.edi = RATES;
    let stride = if c.eflags & 0x400 == 0 { 4 } else { -4 };
    for value in cleared {
        write(c, m, pc + 0x0d, c.edi, value)?;
        c.edi = c.edi.wrapping_add_signed(stride);
        c.ecx -= 1;
    }
    c.edi = pop_at(c, m, pc + 0x0f)?;
    ret(c, m, pc + 0x10, 0)
}

pub(super) fn default_gamepad_preferences(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> guest_callback::Result {
    let defaults = gamepad_preferences::default_preferences();
    let dest = c.eax;
    let yaw = read(c, m, pc, 0x0044_a038)?;
    c.xmm[0] = u128::from(yaw).to_le_bytes();
    push_at(c, m, pc + 8, c.esi)?;
    write(c, m, pc + 9, dest, yaw)?;
    let pitch = read(c, m, pc + 0x0d, 0x0044_a03c)?;
    c.xmm[0] = u128::from(pitch).to_le_bytes();
    c.ecx = dest.wrapping_add(8);
    c.edx = u32::MAX;
    logic_flags(c, c.edx);
    write(c, m, pc + 0x1b, dest.wrapping_add(4), pitch)?;
    c.esi = c.ecx;
    // The four unset words are visible if a later store faults.
    for (i, offset) in [0x22, 0x24, 0x27, 0x2a].into_iter().enumerate() {
        write(c, m, pc + offset, c.esi.wrapping_add(4 * i as u32), c.edx)?;
    }
    c.edx = 0;
    logic_flags(c, 0);
    set_byte(c, m, pc + 0x2f, c.ecx, defaults.buttons[0])?;
    c.ecx = (c.ecx & !0xff) | 1;
    let stores = [
        0x33, 0x37, 0x3b, 0x3f, 0x42, 0x46, 0x4a, 0x4e, 0x52, 0x56, 0x5a, 0x5e, 0x62, 0x66, 0x69,
    ];
    for (i, offset) in stores.into_iter().enumerate() {
        set_byte(
            c,
            m,
            pc + offset,
            dest.wrapping_add(9 + i as u32),
            defaults.buttons[i + 1],
        )?;
    }
    set_word(c, m, pc + 0x6c, dest.wrapping_add(24), defaults.stick_layout)?;
    set_byte(c, m, pc + 0x70, dest.wrapping_add(26), defaults.invert.into())?;
    set_byte(c, m, pc + 0x73, dest.wrapping_add(27), defaults.aircraft_invert.into())?;
    c.esi = pop_at(c, m, pc + 0x76)?;
    ret(c, m, pc + 0x77, 0)
}

impl PilotView for Frame<'_> {
    type Error = GuestFault;

    fn player(&mut self, controller: i32) -> Access<PlayerId> {
        let c = &mut *self.cpu;
        c.ecx = read(c, self.mem, self.pc + 5, 0x004e_8c20)?;
        let slot = c
            .ecx
            .wrapping_add((controller as u32).wrapping_mul(4))
            .wrapping_add(0x1c);
        c.eax = read(c, self.mem, self.pc + 0x0b, slot)?;
        sub_flags(c, c.eax, u32::MAX, 32);
        Ok(PlayerId(c.eax))
    }

    fn controlled_unit(&mut self, player: PlayerId) -> Access<ObjectId> {
        let c = &mut *self.cpu;
        c.edx = read(c, self.mem, self.pc + 0x19, 0x004e_8c24)?;
        c.ecx = read(c, self.mem, self.pc + 0x1f, c.edx.wrapping_add(0x44))?;
        c.eax = imul(c, player.0 & 0xffff, PLAYER_SIZE);
        c.ecx = read(
            c,
            self.mem,
            self.pc + 0x2d,
            c.ecx.wrapping_add(c.eax).wrapping_add(0x2c),
        )?;
        Ok(ObjectId(c.ecx))
    }

    fn parent(&mut self, unit: ObjectId) -> Access<ObjectId> {
        let c = &mut *self.cpu;
        set_al(c, 0);
        sub_flags(c, unit.0, u32::MAX, 32);
        c.edx = read(c, self.mem, self.pc + 0x38, 0x004e_0300)?;
        c.edx = read(c, self.mem, self.pc + 0x3e, c.edx.wrapping_add(0x44))?;
        let index = unit.0 & 0xffff;
        logic_flags(c, index);
        c.ecx = index * 3;
        push_at(c, self.mem, self.pc + 0x4a, c.esi)?;
        self.saved = true;
        c.esi = read(c, self.mem, self.pc + 0x4b, c.edx.wrapping_add(c.ecx * 4 + 8))?;
        c.ecx = read(c, self.mem, self.pc + 0x4f, c.esi.wrapping_add(0x14))?;
        sub_flags(c, c.ecx, u32::MAX, 32);
        Ok(ObjectId(c.ecx))
    }

    fn seat_index(&mut self) -> Access<i16> {
        let c = &mut *self.cpu;
        let seat = word(c, self.mem, self.pc + 0x57, c.esi.wrapping_add(0x1fc))?;
        c.esi = (c.esi & 0xffff_0000) | u32::from(seat);
        sub_flags(c, c.esi, u32::MAX, 16);
        Ok(seat as i16)
    }

    fn vehicle_type(&mut self, vehicle: ObjectId) -> Access<i16> {
        let c = &mut *self.cpu;
        let index = vehicle.0 & 0xffff;
        logic_flags(c, index);
        c.ecx = index * 3;
        c.edx = read(c, self.mem, self.pc + 0x6d, c.edx.wrapping_add(c.ecx * 4 + 8))?;
        c.ecx = read(c, self.mem, self.pc + 0x71, c.edx)?;
        c.edx = read(c, self.mem, self.pc + 0x73, 0x004e_3b44)?;
        c.ecx = (c.ecx & 0xffff) << 4;
        shifted(c, c.ecx, 0);
        c.ecx = read(c, self.mem, self.pc + 0x82, c.edx.wrapping_add(c.ecx + 8))?;
        let kind = word(c, self.mem, self.pc + 0x86, c.ecx.wrapping_add(vehicle_body::TYPE))?;
        c.edx = (c.edx & 0xffff_0000) | u32::from(kind);
        sub_flags(c, c.edx, aircraft_controls::FIGHTER as u32, 16);
        Ok(kind as i16)
    }

    fn driver_seat(&mut self, seat: i16) -> Access<bool> {
        let c = &mut *self.cpu;
        // Both accepted vehicle comparisons enter this read with equal operands.
        sub_flags(c, c.edx, c.edx, 16);
        c.ecx = read(c, self.mem, self.pc + 0x99, c.ecx.wrapping_add(0x1cc))?;
        c.edx = imul(c, seat as u32, 0xb0);
        let flags = read(c, self.mem, self.pc + 0xa8, c.ecx.wrapping_add(c.edx))?;
        c.edx = flags >> 2;
        let driver = aircraft_controls::is_driver_seat(flags);
        logic_flags(c, u32::from(driver));
        Ok(driver)
    }
}

pub(super) fn aircraft_pilot(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> guest_callback::Result {
    let controller = c.eax;
    sub_flags(c, controller, u32::MAX, 32);
    let mut frame = Frame {
        pc,
        cpu: c,
        mem: m,
        saved: false,
    };
    let pilot = aircraft_controls::piloting_aircraft(controller as i32, &mut frame)?;
    if frame.saved {
        c.esi = pop_at(c, m, pc + 0xb5)?;
    } else {
        c.ecx = u32::MAX;
        sub_flags(c, c.ecx, u32::MAX, 32);
    }
    set_al(c, pilot.into());
    ret(c, m, pc + 0xb6, 0)
}

#[cfg(test)]
use super::SITES;

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const PORTALS_OFF: u32 = 0x0021_0e20;
    const DISPOSE: u32 = 0x0021_7c20;
    const DEFAULTS: u32 = 0x0021_8420;
    const PILOT: u32 = 0x0021_8510;
    const DATA: u32 = 0x0060_0000;
    const SP: u32 = DATA + 0x3000;
    const END: u32 = DATA + 0x4000;
    const TABLE: u32 = 0x004e_0000;
    const GLOBALS: u32 = 0x004e_8c20;
    const OBJECTS: u32 = 0x004e_0300;
    const TAGS: u32 = 0x004e_3b44;
    const BSP: u32 = 0x004e_0348;
    const ACTIVE: u32 = 0x004f_93a4;
    const YAW: u32 = 0x0044_a038;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn ordinary(entry: u32, cases: u32, regions: &'static [(u32, usize)]) {
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions,
                sp: SP,
                cases,
                world: |entry, k, c, put| {
                    put(SP, HARNESS_EXIT);
                    match entry {
                        PORTALS_OFF => {
                            let n = [-1i32, 0, 1, 2, 36, 67][k as usize];
                            put(BSP, DATA);
                            put(DATA + 0x5c, n as u32);
                            put(DATA + 0x60, DATA + 0x100);
                            put(ACTIVE, DATA + 0x1000);
                            for i in 0..n.max(0) as u32 {
                                put(DATA + 0x118 + 36 * i, if i % 3 == 0 { 0xf7 } else { 0x88 });
                            }
                        }
                        DISPOSE => {
                            if k == 1 {
                                c.eflags |= 0x400;
                            }
                        }
                        DEFAULTS => {
                            c.eax = [DATA + 0xf9, DATA + 4, YAW + 4, SP - 28][k as usize];
                            put(YAW, 0x7f80_1234);
                            put(YAW + 4, 0x8000_0000);
                        }
                        PILOT => {
                            pilot_world(put);
                            c.eax = 2;
                            match k {
                                0 => c.eax = u32::MAX,
                                1 => put(PAD + 0x24, u32::MAX),
                                2 => put(PLAYER + 0x2c, u32::MAX),
                                3 => put(UNIT + 0x14, u32::MAX),
                                4 => put(UNIT + 0x1fc, 0xffff),
                                5 => put(DEF + 0x1f0, 4),
                                6 => put(SEATS + 0xb0, 0xffff_fffb),
                                7 => put(DEF + 0x1f0, 5),
                                8 => put(UNIT + 0x1fc, 0xfffe),
                                9 => (),
                                _ => unreachable!(),
                            }
                        }
                        _ => unreachable!(),
                    }
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    // The stack is live through the last mapped byte unless a case moves
    // it inside the region to exercise an earlier failure.
    fn fault(entry: u32, base: u32, end: u32, setup: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        let mut bytes = vec![0x59; (end - base) as usize];
        let mut cpu = CpuAbi {
            eip: entry,
            esp: end,
            eax: 0x7856_3412,
            ecx: 0x1122_3344,
            edx: 0x5544_3322,
            esi: 0xdead_beef,
            edi: 0x7654_3210,
            ebp: 0x1234,
            ebx: 0x5678,
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            xmm: [[0x45; 16]; 8],
            ..CpuAbi::default()
        };
        cpu.x87.tag = 0xffff;
        setup(&mut cpu, &mut |at, value| {
            let i = (at - base) as usize;
            bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
        });
        compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn portal_masks_cross_words_and_preserve_unmarked_bits() {
        ordinary(PORTALS_OFF, 6, &[(BSP, 4), (ACTIVE, 4), (DATA, 0x4000)]);
        fault(PORTALS_OFF, DATA, END, |_, _| {});
        fault(PORTALS_OFF, BSP, END, |_, put| put(BSP, END - 0x5c));
        fault(PORTALS_OFF, BSP, BSP + 0x1000, |_, put| {
            put(BSP, BSP + 0x100);
            put(BSP + 0x15c, 1);
        });
        // Block pointer, flags, first activation word, second word, return.
        // The loop's count reload uses the same mapped address as its first read.
        for fail in 0..5 {
            fault(PORTALS_OFF, BSP, END, |c, put| {
                c.esp = if fail == 4 { END } else { SP };
                let bsp = if fail == 0 { END - 0x60 } else { DATA };
                put(BSP, bsp);
                put(bsp + 0x5c, 33);
                if fail == 0 {
                    return;
                }
                put(bsp + 0x60, if fail == 1 { END - 0x18 } else { DATA + 0x100 });
                put(
                    ACTIVE,
                    match fail {
                        2 => END,
                        3 => END - 4,
                        _ => DATA + 0x1000,
                    },
                );
            });
        }
        for words in 0..4 {
            fault(PORTALS_OFF, BSP, END, |c, put| {
                c.esp = BSP + 4 * words;
                put(BSP, DATA);
                // With only one stack word, the initial save aliases the global.
                c.esi = DATA;
                put(DATA + 0x5c, 1);
            });
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn input_disposal_clears_the_whole_block_in_either_direction() {
        ordinary(DISPOSE, 2, &[(RATES - 0x200, 0x400), (DATA, 0x4000)]);
        fault(DISPOSE, DATA, END, |c, _| c.esp = DATA);
        for words in [0, 1, 55, 110, 111] {
            fault(DISPOSE, RATES - 0x100, RATES + words * 4, |c, _| {
                if words < 111 {
                    c.esp = RATES - 8;
                }
            });
        }
        fault(DISPOSE, RATES - 4, RATES + 16, |c, _| c.eflags |= 0x400);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn default_layout_rates_aliases_and_store_boundaries() {
        ordinary(DEFAULTS, 4, &[(YAW, 0x40), (DATA, 0x4000)]);
        fault(DEFAULTS, DATA, END, |_, _| {});
        fault(DEFAULTS, YAW, YAW + 0x100, |c, _| c.esp = YAW);
        fault(DEFAULTS, YAW - 0x100, YAW + 4, |c, _| {
            c.eax = YAW - 64;
            c.esp = YAW - 8;
        });
        for width in [0, 4, 8, 12, 16, 20, 24, 26, 27, 28] {
            fault(DEFAULTS, YAW, YAW + 0x100, |c, _| {
                c.eax = YAW + 0x100 - width;
                if width != 28 {
                    c.esp = YAW + 0x40;
                }
            });
        }
    }

    const PAD: u32 = TABLE + 0x5000;
    const PLAYERS: u32 = TABLE + 0x5100;
    const PLAYER: u32 = TABLE + 0x5200;
    const HEAD: u32 = TABLE + 0x5500;
    const HEADERS: u32 = TABLE + 0x5600;
    const UNIT: u32 = TABLE + 0x5700;
    const VEHICLE: u32 = TABLE + 0x5a00;
    const TAG_TABLE: u32 = TABLE + 0x5b00;
    const DEF: u32 = TABLE + 0x6000;
    const SEATS: u32 = TABLE + 0x7000;

    fn pilot_world(put: &mut dyn FnMut(u32, u32)) {
        put(GLOBALS, PAD);
        put(PAD + 0x24, 0x1111_0001);
        put(GLOBALS + 4, PLAYERS);
        put(PLAYERS + 0x44, PLAYER - PLAYER_SIZE);
        put(PLAYER + 0x2c, 0x2222_0002);
        put(OBJECTS, HEAD);
        put(HEAD + 0x44, HEADERS);
        put(HEADERS + 32, UNIT);
        put(UNIT + 0x14, 0x3333_0003);
        put(UNIT + 0x1fc, 1);
        put(HEADERS + 44, VEHICLE);
        put(VEHICLE, 0x4444_0004);
        put(TAGS, TAG_TABLE);
        put(TAG_TABLE + 72, DEF);
        put(DEF + 0x1f0, 3);
        put(DEF + 0x1cc, SEATS);
        put(SEATS + 0xb0, 0x8000_0004);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn pilot_lookup_checks_each_link_and_seat_role() {
        ordinary(PILOT, 10, &[(TABLE, 0x9000), (DATA, 0x4000)]);
        // The three independently faultable global reads. The tag table
        // global lies between OBJECTS and GLOBALS and is necessarily mapped
        // once both are readable in a single contiguous region.
        fault(PILOT, DATA, END, |c, _| c.eax = 2);
        fault(PILOT, TABLE, GLOBALS + 4, |c, put| {
            c.eax = 2;
            put(GLOBALS, PAD);
            put(PAD + 0x24, 1);
        });
        fault(PILOT, PAD, TABLE + 0x9000, |c, put| {
            c.eax = 2;
            put(GLOBALS, PAD);
            put(PAD + 0x24, 1);
            put(GLOBALS + 4, PLAYERS);
            put(PLAYERS + 0x44, PLAYER - PLAYER_SIZE);
            put(PLAYER + 0x2c, 2);
        });
        let end = TABLE + 0x9000;
        for (at, bad) in [
            (GLOBALS, end - 0x24),
            (GLOBALS + 4, end - 0x44),
            (PLAYERS + 0x44, end - PLAYER_SIZE - 0x2c),
            (OBJECTS, end - 0x44),
            (HEAD + 0x44, end - 32),
            (HEADERS + 32, end - 0x14),
            (HEADERS + 32, end - 0x1fc),
            (HEAD + 0x44, end - 44),
            (HEADERS + 44, end),
            (TAGS, end - 72),
            (TAG_TABLE + 72, end - 0x1f0),
            (TAG_TABLE + 72, TABLE - 0x1f0),
            (DEF + 0x1cc, end - 0xb0),
        ] {
            fault(PILOT, TABLE, end, |c, put| {
                c.eax = 2;
                c.esp = TABLE + 0x8000;
                pilot_world(put);
                put(at, bad);
                put(end - 0x1fc + 0x14, 3);
                put(end - 44 + 32, UNIT);
                put(TABLE, 3);
            });
        }
        for controller in [u32::MAX, 2] {
            fault(PILOT, TABLE, end, |c, put| {
                c.eax = controller;
                pilot_world(put);
            });
        }
        fault(PILOT, TABLE, end, |c, put| {
            c.eax = 2;
            c.esp = TABLE;
            pilot_world(put);
        });
    }
}
