//! Boundary for lifted callers of character mode initialization.

use guest_callback::{Result as RunResult, site};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_objects::character_physics::{self, GroundPayload, SentinelPayload};

const ZERO_VECTOR: u32 = 0x0046_87a4;
const UP_VECTOR: u32 = 0x0046_87b0;
const IDENTITY: u32 = 0x0046_87d0;
const INVALID_MATERIAL: u32 = 0x0047_d8e0;

struct Link<'a> {
    c: &'a mut CpuAbi,
    g: &'a mut Guest,
}

pub(super) fn initialize_ground(_: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    c.edx = site::read(c, g, 0x1f03e0, ZERO_VECTOR)?;
    site::push_at(c, g, 0x1f03e6, c.esi)?;
    character_physics::initialize_ground(&mut Link { c, g })?;
    c.edi = site::pop_at(c, g, 0x1f044c)?;
    c.esi = site::pop_at(c, g, 0x1f044d)?;
    site::ret(c, g, 0x1f044e, 0)
}

impl GroundPayload for Link<'_> {
    type Error = GuestFault;

    fn support(&mut self, object: u32) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        c.ecx = object;
        site::logic_flags(c, c.ecx);
        site::write(c, self.g, 0x1f03ea, c.eax.wrapping_add(12), object)?;
        site::push_at(c, self.g, 0x1f03ed, c.edi)
    }

    fn zero_velocity(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        c.edi = site::read(c, g, 0x1f03ee, c.edx)?;
        c.xmm[0] = [0; 16];
        c.esi = c.eax;
        site::write(c, g, 0x1f03f5, c.esi, c.edi)?;
        c.edi = site::read(c, g, 0x1f03f7, c.edx.wrapping_add(4))?;
        site::write(c, g, 0x1f03fa, c.esi.wrapping_add(4), c.edi)?;
        c.edx = site::read(c, g, 0x1f03fd, c.edx.wrapping_add(8))?;
        site::write(c, g, 0x1f0400, c.esi.wrapping_add(8), c.edx)
    }

    fn contact(&mut self, active: bool) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        c.esi = site::read(c, self.g, 0x1f0403, UP_VECTOR)?;
        site::set_byte(c, self.g, 0x1f0409, c.eax.wrapping_add(0x62), active.into())
    }

    fn up_normal(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        c.edi = site::read(c, g, 0x1f040d, c.esi)?;
        c.edx = c.eax.wrapping_add(0x64);
        site::write(c, g, 0x1f0412, c.edx, c.edi)?;
        c.edi = site::read(c, g, 0x1f0414, c.esi.wrapping_add(4))?;
        site::write(c, g, 0x1f0417, c.edx.wrapping_add(4), c.edi)?;
        c.esi = site::read(c, g, 0x1f041a, c.esi.wrapping_add(8))?;
        site::write(c, g, 0x1f041d, c.edx.wrapping_add(8), c.esi)
    }

    fn invalid_material(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        let material = site::word(c, g, 0x1f0420, INVALID_MATERIAL)?;
        c.edx = (c.edx & 0xffff_0000) | u32::from(material);
        c.esi = site::read(c, g, 0x1f0427, IDENTITY)?;
        site::set_word(c, g, 0x1f042d, c.eax.wrapping_add(0x60), material)
    }

    fn references(&mut self, value: u32) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        for (pc, offset) in [(0x1f0431, 0x58), (0x1f0434, 0x5c), (0x1f0437, 0x1c), (0x1f043a, 0x20)] {
            site::write(c, self.g, pc, c.eax.wrapping_add(offset), value)?;
        }
        Ok(())
    }

    fn distance(&mut self, distance: f32) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        c.edi = c.eax.wrapping_add(0x24);
        c.ecx = 13;
        site::write(c, self.g, 0x1f0445, c.eax.wrapping_add(0x70), distance.to_bits())
    }

    fn identity_transform(&mut self) -> Result<(), GuestFault> {
        // REP MOVSD commits both indices and the count after each store.
        let (c, g) = (&mut *self.c, &mut *self.g);
        let stride = if c.eflags & 0x400 == 0 { 4 } else { -4 };
        while c.ecx != 0 {
            let word = site::read(c, g, 0x1f044a, c.esi)?;
            site::write(c, g, 0x1f044a, c.edi, word)?;
            c.esi = c.esi.wrapping_add_signed(stride);
            c.edi = c.edi.wrapping_add_signed(stride);
            c.ecx -= 1;
        }
        Ok(())
    }
}

pub(super) fn initialize_sentinel(_: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    c.ecx = site::read(c, g, 0x1fc2f0, ZERO_VECTOR)?;
    site::push_at(c, g, 0x1fc2f6, c.ebx)?;
    site::push_at(c, g, 0x1fc2f7, c.esi)?;
    site::push_at(c, g, 0x1fc2f8, c.edi)?;
    character_physics::initialize_sentinel(&mut Link { c, g })?;
    c.ebx = site::pop_at(c, g, 0x1fc34b)?;
    site::ret(c, g, 0x1fc34c, 4)
}

impl SentinelPayload for Link<'_> {
    type Error = GuestFault;

    fn zero_velocity(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        c.edi = c.ecx;
        c.ebx = site::read(c, g, 0x1fc2fb, c.edi)?;
        c.esi = c.eax.wrapping_add(12);
        site::write(c, g, 0x1fc300, c.esi, c.ebx)?;
        c.ebx = site::read(c, g, 0x1fc302, c.edi.wrapping_add(4))?;
        site::write(c, g, 0x1fc305, c.esi.wrapping_add(4), c.ebx)?;
        c.edi = site::read(c, g, 0x1fc308, c.edi.wrapping_add(8))?;
        site::write(c, g, 0x1fc30b, c.esi.wrapping_add(8), c.edi)
    }

    fn copy_position(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        c.edi = site::read(c, g, 0x1fc30e, c.edx)?;
        c.esi = c.eax;
        site::write(c, g, 0x1fc312, c.esi, c.edi)?;
        c.edi = site::read(c, g, 0x1fc314, c.edx.wrapping_add(4))?;
        site::write(c, g, 0x1fc317, c.esi.wrapping_add(4), c.edi)?;
        c.edx = site::read(c, g, 0x1fc31a, c.edx.wrapping_add(8))?;
        site::write(c, g, 0x1fc31d, c.esi.wrapping_add(8), c.edx)
    }

    fn active(&mut self, active: bool) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        site::set_byte(c, self.g, 0x1fc320, c.eax.wrapping_add(0x29), active.into())
    }

    fn zero_offset(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        c.esi = site::read(c, g, 0x1fc324, c.ecx)?;
        c.edx = c.eax.wrapping_add(0x18);
        site::write(c, g, 0x1fc329, c.edx, c.esi)?;
        c.esi = site::read(c, g, 0x1fc32b, c.ecx.wrapping_add(4))?;
        site::write(c, g, 0x1fc32e, c.edx.wrapping_add(4), c.esi)?;
        c.ecx = site::read(c, g, 0x1fc331, c.ecx.wrapping_add(8))?;
        site::write(c, g, 0x1fc334, c.edx.wrapping_add(8), c.ecx)
    }

    fn copy_mode(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.c, &mut *self.g);
        let mode = site::byte(c, g, 0x1fc337, c.esp.wrapping_add(16))?;
        c.edx = (c.edx & !0xff) | u32::from(mode);
        c.edi = site::pop_at(c, g, 0x1fc33b)?;
        c.ecx = u32::MAX;
        site::logic_flags(c, c.ecx);
        site::set_byte(c, g, 0x1fc33f, c.eax.wrapping_add(0x28), mode)?;
        c.esi = site::pop_at(c, g, 0x1fc342)?;
        Ok(())
    }

    fn indices(&mut self, first: i16, second: i16) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        site::set_word(c, self.g, 0x1fc343, c.eax.wrapping_add(0x24), first as u16)?;
        site::set_word(c, self.g, 0x1fc347, c.eax.wrapping_add(0x26), second as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const GROUND: u32 = 0x1f03e0;
    const SENTINEL: u32 = 0x1fc2f0;
    const BASE: u32 = 0x600000;
    const SP: u32 = BASE + 0x800;

    fn registered(entry: u32) -> &'static site::Site {
        super::super::SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn initial(eip: u32, base: u32) -> CpuAbi {
        CpuAbi {
            eip,
            esp: base + 0x600,
            eax: base + 0x100,
            edx: base + 0x200,
            ecx: 0x1234_5678,
            ebx: 0x5555_6666,
            esi: 0x7777_8888,
            edi: 0x9999_aaaa,
            xmm: [[0x55; 16]; 8],
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn mode_payloads_preserve_padding_and_copy_in_order() {
        for entry in [GROUND, SENTINEL] {
            compare(
                std::slice::from_ref(registered(entry)), &[], &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(0x468000, 0x1000), (0x47d000, 0x1000), (BASE, 0x1000)],
                    sp: SP,
                    cases: 6,
                    world: |entry, k, c, put| {
                        c.eax = BASE + 0x100;
                        c.edx = if k == 2 { c.eax - 4 } else { BASE + 0x200 };
                        put(SP, HARNESS_EXIT);
                        put(SP + 4, [0, 1, 0xabcdef80, 0xff, 0x100, 0x12345678][k as usize]);
                        put(ZERO_VECTOR, if k == 3 { c.eax + 8 } else { BASE + 0x300 });
                        put(UP_VECTOR, BASE + 0x340);
                        put(IDENTITY, if k == 4 { c.eax + 0x20 } else { BASE + 0x400 });
                        if entry == GROUND && k == 5 {
                            c.eflags |= 0x400;
                        }
                    },
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    fn put(bytes: &mut [u8], base: u32, at: u32, value: u32) {
        let i = (at - base) as usize;
        bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
    }

    const LO: u32 = 0x468000;
    const END: u32 = 0x47e000;

    fn constants() -> Vec<u8> {
        let mut data = vec![0x5a; (END - LO) as usize];
        put(&mut data, LO, ZERO_VECTOR, LO + 0x300);
        put(&mut data, LO, UP_VECTOR, LO + 0x340);
        put(&mut data, LO, IDENTITY, LO + 0x400);
        data
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn vector_and_stack_faults() {
        for entry in [GROUND, SENTINEL] {
            let s = registered(entry);
            let c = initial(entry, LO);
            compare_leaf_faults(s, BASE, &[0; 0x1000], &[initial(entry, BASE)]);
            let data = constants();
            for offset in [0, 4, 8] {
                let mut bytes = data.clone();
                put(&mut bytes, LO, ZERO_VECTOR, END - offset);
                compare_leaf_faults(s, LO, &bytes, std::slice::from_ref(&c));
                if entry == SENTINEL {
                    compare_leaf_faults(s, LO, &data, &[CpuAbi { edx: END - offset, ..c }]);
                } else {
                    put(&mut bytes, LO, ZERO_VECTOR, LO + 0x300);
                    put(&mut bytes, LO, UP_VECTOR, END - offset);
                    compare_leaf_faults(s, LO, &bytes, std::slice::from_ref(&c));
                }
            }
            // Each saved register, first output, and a later partial output.
            compare_leaf_faults(s, LO, &data, &[
                CpuAbi { esp: LO, ..c }, CpuAbi { esp: LO + 4, ..c },
                CpuAbi { eax: END, ..c }, CpuAbi { eax: END - 0x20, ..c },
            ]);
            if entry == SENTINEL {
                // Both zero-vector copies read the same three addresses.
                compare_leaf_faults(s, LO, &data, &[
                    CpuAbi { esp: LO + 8, ..c }, CpuAbi { esp: END - 4, ..c },
                ]);
            } else {
                compare_leaf_faults(s, LO, &data, &[CpuAbi { esp: END, ..c }]);
            }
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn ground_constant_and_matrix_faults() {
        let s = registered(GROUND);
        let c = initial(GROUND, LO);
        let mut bytes = constants();
        for end in [UP_VECTOR, INVALID_MATERIAL] {
            compare_leaf_faults(s, LO, &bytes[..(end - LO) as usize], std::slice::from_ref(&c));
        }
        for i in 0..13 {
            put(&mut bytes, LO, IDENTITY, END - i * 4);
            compare_leaf_faults(s, LO, &bytes, std::slice::from_ref(&c));
        }
    }

    // The identity pointer lies between two earlier mandatory reads.
    // A single compare_leaf_faults mapping cannot leave just this hole.
    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn missing_identity_pointer() {
        use ir::interp::{Exit, SparseMemory};
        use lifted::StepError;
        use runtime::guest::{Access, FaultReason, Permissions};

        let mut code = callback_tests::image().original();
        let data = constants();
        let mut ram = SparseMemory::new();
        let mut guest = Guest::new();
        let ranges = [(LO, IDENTITY), (IDENTITY + 4, END)];
        for (start, end) in ranges {
            let bytes = &data[(start - LO) as usize..(end - LO) as usize];
            ram.load(start, bytes);
            guest.map_zeroed(start, end - start, Permissions::RW).unwrap();
            guest.write_bytes(start, bytes, 1).unwrap();
        }
        let mut c = initial(GROUND, LO);
        let mut oracle = lifted::cpu::to_interp(&c);
        let Err(StepError::Exit(Exit::Memory { pc, fault })) =
            lifted::code::segment(&mut code, &mut oracle, &mut ram, 4096)
        else {
            panic!("expected an identity pointer read fault");
        };
        assert_eq!((pc, fault.addr, fault.write), (0x1f0427, IDENTITY, false));
        let actual = (registered(GROUND).run)(GROUND, &mut c, &mut guest).unwrap_err();
        assert_eq!((actual.addr, actual.access, actual.reason), (IDENTITY, Access::Read, FaultReason::Unmapped));
        assert_eq!(c.eip, pc);
        assert_eq!(c, lifted::cpu::from_interp(&oracle));
        for (start, end) in ranges {
            let bytes: Vec<_> = (start..end).map(|a| ram.read_u8(a).unwrap()).collect();
            lifted::memory::assert_memory(&guest, start, &bytes, "identity pointer");
        }
    }
}
