//! Register and memory bindings for the remaining lifted callers.
use crate::behavior_math::cpu;
use guest_callback::site::{add_flags, logic_flags, pop_at, push_at, read, ret, set_al, sub_flags};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_collision::bsp_physics::{self, Assignment, PhysicsSlot};
use sim_collision_bridge::clusters::{display_layout as pads, model_postprocess::Slot};
use sim_core::controller_buttons::{self, Controllers, Pad};

struct Ports<'a> {
    pc: u32,
    c: &'a mut CpuAbi,
    g: &'a Guest,
}

impl Controllers for Ports<'_> {
    type Error = GuestFault;

    fn connected(&mut self, slot: u32, already_down: bool) -> Result<bool, GuestFault> {
        let c = &mut *self.c;
        set_al(c, u8::from(already_down));
        c.edx = slot;
        c.ecx = slot;
        // First port follows XOR EDX,EDX. Later ports follow CMP ECX,-1.
        if slot == 0 {
            logic_flags(c, 0);
        } else {
            sub_flags(c, slot, u32::MAX, 32);
        }
        c.edi = read(c, self.g, self.pc + 0x13, pads::HANDLES + 4 * slot)?;
        Ok(c.edi != 0)
    }

    fn button(&mut self, pad: Pad, button: u32) -> Result<bool, GuestFault> {
        let c = &mut *self.c;
        c.ecx = pads::pad_record(pad);
        match pad {
            Pad::Local(_) => logic_flags(c, c.ecx),
            Pad::Shared => cpu::test8(c, c.ebx as u8),
        }
        c.eip = self.pc + 0x37;
        Ok(self.g.u8((c.ecx + 16).wrapping_add(button))? != 0)
    }
}

pub(super) fn input_any_controller_button_down(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> guest_callback::Result {
    push_at(c, g, pc, c.ebx)?;
    c.eip = pc + 1;
    let shared = g.u8(pads::SHARED_PAD)?;
    c.ebx = c.ebx & !0xff | u32::from(shared);
    set_al(c, 0);
    logic_flags(c, 0);
    push_at(c, g, pc + 9, c.edi)?;
    let button = c.esi;
    let down = controller_buttons::any_button_down(&mut Ports { pc, c, g }, shared != 0, button)?;
    set_al(c, u8::from(down));
    c.ecx = u32::MAX;
    c.edx = u32::MAX;
    sub_flags(c, u32::MAX, u32::MAX, 32);
    c.edi = pop_at(c, g, pc + 0x56)?;
    c.ebx = pop_at(c, g, pc + 0x57)?;
    ret(c, g, pc + 0x58, 0)
}

struct Shape<'a> {
    pc: u32,
    c: &'a mut CpuAbi,
    slot: Slot<'a, Guest>,
}

impl PhysicsSlot for Shape<'_> {
    type Error = GuestFault;

    fn code(&mut self) -> Result<u32, GuestFault> {
        self.c.eip = self.pc + 7;
        self.c.edx = self.slot.code()?;
        Ok(self.c.edx)
    }

    fn assign(&mut self, field: Assignment) -> Result<(), GuestFault> {
        use Assignment::*;
        let c = &mut *self.c;
        c.eip = self.pc
            + match field {
                Bsp(_) => 0x0a,
                ShapeUserData(_) => {
                    c.eax = self.slot.1.wrapping_add(bsp_physics::COLLECTION);
                    logic_flags(c, c.eax);
                    0x12
                }
                ShapeType => 0x19,
                ShapeRefs(_) => 0x1f,
                CollectionUserData(_) => 0x27,
                Child(_) => 0x2e,
                Code(_) => 0x31,
                CollectionType => 0x34,
                CollectionRefs(_) => 0x3a,
                InitialTreeRefs(_) => 0x45,
                InitialTreeType => 0x4b,
                TreeUserData(_) => 0x51,
                Collection(_) => 0x58,
                TreeType => 0x5f,
                TreeRefs(_) => 0x65,
            };
        self.slot.assign(field)
    }

    fn select_tree(&mut self, tree: u32) {
        add_flags(self.c, self.c.ecx, bsp_physics::TREE);
        self.c.ecx = tree;
    }

    fn retain_collection(&mut self) -> Result<(), GuestFault> {
        self.c.eip = self.pc + 0x5b;
        let at = self.c.eax.wrapping_add(6);
        cpu::inc_word(self.c, self.slot.0, at).map_err(|error| match error {
            cpu::Stop::Memory(fault) => fault,
            _ => unreachable!("integer increment"),
        })
    }
}

pub(super) fn collision_bsp_physics_fixup(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> guest_callback::Result {
    let (bsp, shape) = (c.eax, c.ecx);
    c.edx = read(c, g, pc, bsp.wrapping_add(0x28))?;
    logic_flags(c, c.edx);
    let count = c.edx as i32;
    bsp_physics::fixup(
        &mut Shape {
            pc,
            c,
            slot: Slot(g, shape),
        },
        shape,
        bsp,
        count,
    )?;
    ret(c, g, pc + 0x6b, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const BUTTON: u32 = 0x0023_e400;
    const FIXUP: u32 = 0x0024_6c60;
    const BASE: u32 = 0x004e_6100;
    const SP: u32 = BASE + 0x40;
    const BSP: u32 = BASE + 0x300;
    const SHAPE: u32 = BASE + 0x400;

    fn registered(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|s| s.entry == entry)
            .unwrap()
    }

    fn world(entry: u32, k: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        match entry {
            BUTTON => {
                let shared = k & 1 != 0;
                c.eax = 0xdead_beef;
                c.ebx = 0xaaff_0042;
                c.edi = 0x8000_0042;
                c.esi = [0, 12, 3, u32::MAX][(k / 2 % 4) as usize];
                put(pads::SHARED_PAD, if shared { 0x80 } else { 0 });
                for slot in 0..4 {
                    let connected = k & (2 << slot) != 0;
                    put(pads::HANDLES + 4 * slot, u32::from(connected));
                    let record = pads::pad_record(Pad::Local(slot));
                    put(
                        (record + 16).wrapping_add(c.esi),
                        u32::from(slot == k % 4) * 0x80,
                    );
                }
                put(
                    (pads::pad_record(Pad::Shared) + 16).wrapping_add(c.esi),
                    k & 8,
                );
            }
            FIXUP => {
                c.eax = BSP;
                c.ecx = match k {
                    0 | 1 => 0xcccc_cccc,
                    2 => BSP,
                    3 => BSP + 0x1c,
                    _ => SHAPE + k,
                };
                if k >= 2 {
                    put(c.ecx + 0x68, 0x9876_5432 ^ k);
                }
                put(
                    BSP + 0x28,
                    [0, u32::MAX, 1, 7, 0x7fff_ffff, 128][k as usize],
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_returns_and_writes() {
        // The BSP shape type pointers also identify these vtable targets.
        const REFERENCES: &[u32] = &[
            0x1c24f0, 0x1c2520, 0x1c2540, 0x1c2580, 0x1c32d0, 0x1c3410, 0x1c5400, 0x1c5690,
            0x1ea9b0, 0x1eb220, 0x1eb2a0, 0x1edf40, 0x1ef040, 0x244930, 0x32131e,
        ];
        for (entry, cases, refs) in [(BUTTON, 32, &[][..]), (FIXUP, 6, REFERENCES)] {
            compare(
                std::slice::from_ref(registered(entry)),
                &[],
                refs,
                Fixture {
                    virtuals: &[],
                    regions: &[(BASE, 0x600), (0x600000, 4)],
                    sp: SP,
                    cases,
                    world,
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    fn fault(c: CpuAbi, end: u32, words: &[(u32, u32)]) {
        let mut bytes = vec![0; (end - BASE) as usize];
        for &(at, value) in words {
            let i = (at - BASE) as usize;
            bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
        }
        compare_leaf_faults(registered(c.eip), BASE, &bytes, &[c]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn controller_stack_mode_handle_button_and_return_faults() {
        let c = CpuAbi {
            eip: BUTTON,
            esp: SP,
            eax: 0xfeed_beef,
            ebx: 0x9182_7364,
            edi: 0x8172_6354,
            ecx: 0x55,
            edx: 0x66,
            esi: 0,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        fault(CpuAbi { esp: BASE, ..c }, SP, &[]);
        fault(c, pads::SHARED_PAD, &[]);
        fault(CpuAbi { esp: BASE + 4, ..c }, BASE + 0x300, &[]);
        for slot in 0..4 {
            let handle = pads::HANDLES + slot * 4;
            fault(c, handle, &[]);
            let mut active = vec![(handle, 1)];
            if slot != 0 {
                active.push((pads::HANDLES, 1));
                active.push((pads::pad_record(Pad::Local(0)) + 16, 1));
            }
            fault(c, pads::pad_record(Pad::Local(slot)) + 16, &active);
            fault(
                c,
                pads::pad_record(Pad::Shared) + 16,
                &[(handle, 1), (pads::SHARED_PAD, 0x80)],
            );
        }
        let end = BASE + 0x300;
        fault(CpuAbi { esp: end, ..c }, end, &[(pads::HANDLES, 1)]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn bsp_count_code_shape_and_return_faults() {
        let c = CpuAbi {
            eip: FIXUP,
            esp: SP,
            eax: BSP,
            ecx: SHAPE,
            edx: 0x9876_5432,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        let count = BSP + 0x28;
        fault(c, count, &[]);
        fault(c, SHAPE + 0x68, &[(count, 1)]);
        // The code pointer is accessible while the first shape stores are not.
        for back in [16, 12, 8] {
            fault(
                CpuAbi {
                    ecx: BASE - back,
                    ..c
                },
                SHAPE,
                &[(count, 1)],
            );
        }
        let end = SHAPE + 0x70;
        for n in [0, u32::MAX, 1] {
            fault(CpuAbi { esp: end, ..c }, end, &[(count, n)]);
        }
    }
}
