//! Register and memory effects of the lifted unit animation query.
use guest_callback::site::{
    add_flags, byte, logic_flags, pop_at, push_at, read, ret, sub_flags, word,
};
use guest_layout::{DatumArray, ObjectHeader, points::OBJECTS};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_objects::anim_channels::{
    OverlayField::{Action, PoseFlags},
    PLAYING, Playback, STOPPED_OR_ENDED, running_damage_overlay,
};
use sim_objects::{
    UnitPart, fields::kind_part, unit_slots::Pose, unit_update::anim_leaves::AnimationChannel,
};

pub(super) fn unit_animation_is_running_damage_overlay(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    c.ecx = read(c, m, pc, OBJECTS.base)?;
    c.edx = read(c, m, pc + 6, DatumArray::DATA.at(c.ecx))?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.eax *= 3;
    let header = c.edx.wrapping_add(c.eax * 4);
    c.eax = read(c, m, pc + 0x11, ObjectHeader::BODY.at(header))?;
    let offset = UnitPart::CHANNELS_OFFSET.at(kind_part(c.eax));
    c.ecx = word(c, m, pc + 0x15, offset)? as i16 as u32;
    add_flags(c, c.ecx, c.eax);
    c.ecx = c.ecx.wrapping_add(c.eax);
    let pose = c.ecx;
    let action = Pose::ACTION.at(pose);
    push_at(c, m, pc + 0x1e, c.esi)?;
    c.esi = read(c, m, pc + 0x1f, action)?;
    c.edx = u32::MAX;
    c.eax &= !0xff;
    sub_flags(c, c.esi, c.edx, 32);
    let tag = c.esi;
    c.esi = pop_at(c, m, pc + 0x2c)?;

    let active = running_damage_overlay(tag, |field| -> Result<u32, GuestFault> {
        Ok(match field {
            Action(Playback::Index) => {
                let v = word(c, m, pc + 0x2f, AnimationChannel::INDEX.at(action))?;
                sub_flags(c, v.into(), c.edx, 16);
                v.into()
            }
            Action(Playback::Playing) => {
                let v = byte(c, m, pc + 0x38, AnimationChannel::PLAYING.at(action))?;
                logic_flags(c, (v & PLAYING).into());
                v.into()
            }
            Action(Playback::State) => {
                let v = byte(c, m, pc + 0x41, AnimationChannel::STATE.at(action))?;
                logic_flags(c, (v & STOPPED_OR_ENDED).into());
                v.into()
            }
            PoseFlags => {
                let v = byte(c, m, pc + 0x4a, Pose::FLAGS.at(pose))?;
                c.ecx = (pose & !0xff) | u32::from(v >> 7);
                logic_flags(c, c.ecx & 1);
                v.into()
            }
        })
    })?;
    c.eax |= u32::from(active);
    ret(c, m, pc + 0x56, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ENTRY: u32 = 0x0010_f890;
    const BASE: u32 = 0x004e_0000;
    const END: u32 = BASE + 0x2000;
    const ARRAY: u32 = BASE + 0x400;
    const DATA: u32 = BASE + 0x500;
    const BODY: u32 = BASE + 0x823;
    const SP: u32 = BASE + 0x1800;
    const UNIT: u32 = 0xbeef_0003;

    fn site() -> &'static Site {
        SITES.iter().find(|s| s.entry == ENTRY).unwrap()
    }

    fn world(_: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        cpu.eax = UNIT;
        cpu.esi = 0x7654_3290;
        let sp = cpu.esp;
        let body = sp - (SP - BODY);
        put(0x004e_0300, ARRAY);
        put(ARRAY + 0x44, DATA);
        put(DATA + 3 * 12 + 8, body);
        let pose = match k {
            7 => body - 0x200,
            8 => sp - 4, // saved ESI aliases the flags
            9 => sp - 4 - 0xdc, // saved ESI replaces the absent tag
            _ => body + 0x500,
        };
        put(body + 0x33e, pose.wrapping_sub(body) & 0xffff);
        put(pose, if k == 5 || k == 8 { 0x7f } else { 0x80 });
        put(pose + 0xdc, if matches!(k, 0 | 9) { u32::MAX } else { 7 });
        put(pose + 0xe2, if k == 1 { 0xffff } else { 0x8001 });
        put(pose + 0xed, match k {
            2 => 0xfe00,
            3 => 0x0101,
            4 => 0x0108,
            _ => 0xfff6,
        });
        put(sp, HARNESS_EXIT);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn overlay_matches_original() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, 0x1000), (0x0060_0000, 0x2000)],
                sp: 0x0060_1800,
                cases: 10,
                world,
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn overlay_faults_match_original() {
        let cpu = CpuAbi {
            eip: ENTRY,
            esp: SP,
            eax: UNIT,
            ecx: 0x7654_3210,
            edx: 0x8765_4321,
            esi: 0x1234_5678,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        // The global itself is outside this mapping.
        compare_leaf_faults(site(), BASE + 0x1000, &[0x55; 0x1000], &[cpu]);
        // The state byte is between the already-read index and live byte,
        // and POP reads the successful PUSH. Neither can fault separately
        // in a single contiguous RW mapping.
        for (addr, value, sp) in [
            (0x004e_0300, END - 0x44, SP), // array data
            (ARRAY + 0x44, END - (3 * 12 + 8), SP), // object header
            (DATA + 3 * 12 + 8, END - 0x33e, SP), // channels offset
            (BODY + 0x33e, 0x500, BASE), // save ESI
            (BODY + 0x33e, END - BODY - 0xdc, SP), // tag
            (BODY + 0x33e, END - BODY - 0xe2, SP), // index
            (BODY + 0x33e, END - BODY - 0xee, SP), // live
            (BODY + 0x33e, (BASE - 0x80).wrapping_sub(BODY), SP), // pose flags
            (BODY + 0x33e, 0x500, END), // return
        ] {
            let mut bytes = vec![0; (END - BASE) as usize];
            let mut put = |at: u32, v: u32| {
                let i = (at - BASE) as usize;
                bytes[i..i + 4].copy_from_slice(&v.to_le_bytes());
            };
            let mut c = cpu;
            world(ENTRY, 6, &mut c, &mut put);
            put(addr, value);
            // Put a playing action just inside the low edge for the flags fault.
            put(BASE + 0x6d, 0x0100);
            c.esp = sp;
            compare_leaf_faults(site(), BASE, &bytes, &[c]);
        }
    }
}
