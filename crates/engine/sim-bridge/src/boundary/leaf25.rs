//! Register and checked-memory adapters for character shapes and LSP records.

use guest_callback::site::{
    byte, logic_flags, pop_at, push_at, read, ret, set_byte, set_word, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::lsp_reports::{self, PlayerRecord, PlayerReport, VariantMarker, VariantReport};
use sim_tags::character_shapes::{ShapeBlock, character_shape};

pub(super) fn get_character_shape(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let definition = c.ecx;
    c.edx = read(c, m, pc, definition.wrapping_add(0x28))?;
    logic_flags(c, c.edx);
    let shape = character_shape(c.edx as i32, c.eax);
    // Each block pointer has a distinct load destination and return site.
    let (load, field, exit) = [(7, 0x2c, 0x14), (0x15, 0x34, 0x1f)][shape.block as usize];
    let base = read(c, m, pc + load, definition.wrapping_add(field))?;
    let register = match shape.block {
        ShapeBlock::Pills => &mut c.ecx,
        ShapeBlock::Spheres => &mut c.edx,
    };
    *register = base;
    // The final address calculation preserves the stride shift's flags.
    logic_flags(c, shape.record_offset as u32);
    c.eflags |= (shape.record_offset >> 32) as u32 & 1;
    c.eflags_defined &= !0x800;
    c.eax = shape.in_block(base);
    ret(c, m, pc + exit, 0)
}

struct PlayerBuffer<'a> {
    c: &'a mut CpuAbi,
    m: &'a mut Guest,
    input: u32,
    output: u32,
    entry: u32,
    word_pc: u32,
    last_option: u32,
    seal_pc: u32,
}

impl PlayerReport for PlayerBuffer<'_> {
    type Error = GuestFault;

    fn clear(&mut self, bytes: u32) -> Result<(), GuestFault> {
        self.c.edx = self.output;
        let mut pc = self.entry + 6;
        let mut at = self.output;
        for i in 0..bytes / 4 {
            write(self.c, self.m, pc, at, 0)?;
            pc += if i == 0 { 2 } else { 3 };
            at = at.wrapping_add(4);
        }
        if bytes & 2 != 0 {
            set_word(self.c, self.m, pc, at, 0)?;
            pc += 4;
            at = at.wrapping_add(2);
        }
        if bytes & 1 != 0 {
            set_byte(self.c, self.m, pc, at, 0)?;
            pc += 3;
        }
        self.seal_pc = pc;
        Ok(())
    }

    fn copy_word(&mut self, from: u32, to: u32) -> Result<(), GuestFault> {
        self.c.edx = read(self.c, self.m, self.word_pc, self.input.wrapping_add(from))?;
        write(
            self.c,
            self.m,
            self.word_pc + 2,
            self.output.wrapping_add(to),
            self.c.edx,
        )
    }

    fn copy_option(&mut self, index: u32, from: u32, to: u32) -> Result<(), GuestFault> {
        let pc = self.word_pc + 5 + 6 * index;
        let value = byte(self.c, self.m, pc, self.input.wrapping_add(from))?;
        // Only the last load can reuse the input pointer's low byte.
        let register = if index == self.last_option {
            &mut self.c.ecx
        } else {
            &mut self.c.edx
        };
        *register = (*register & !0xff) | u32::from(value);
        set_byte(self.c, self.m, pc + 3, self.output.wrapping_add(to), value)
    }

    fn delimit(&mut self, begin: u32, end: u32, end_offset: u32) -> Result<(), GuestFault> {
        write(self.c, self.m, self.seal_pc, self.output, begin)?;
        write(
            self.c,
            self.m,
            self.seal_pc + 6,
            self.output.wrapping_add(end_offset),
            end,
        )
    }
}

fn player_record(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
    record: PlayerRecord,
    word: u32,
    last: u32,
) -> Result<TransferAbi, GuestFault> {
    let input = c.ecx;
    logic_flags(c, input);
    let mut buffer = PlayerBuffer {
        input,
        output: c.eax,
        c,
        m,
        entry: pc,
        word_pc: pc + word,
        last_option: last,
        seal_pc: pc + word + 5 + (last + 1) * 6,
    };
    record.write(input != 0, &mut buffer)?;
    ret(buffer.c, buffer.m, buffer.seal_pc + 13, 0)
}

pub(super) fn load_player_appearance(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    player_record(pc, c, m, PlayerRecord::Appearance, 0x1f, 3)
}

pub(super) fn load_controller_settings(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    player_record(pc, c, m, PlayerRecord::ControllerSettings, 0x23, 2)
}

struct VariantBuffer<'a> {
    c: &'a mut CpuAbi,
    m: &'a mut Guest,
    entry: u32,
    input: u32,
    output: u32,
}

impl VariantReport for VariantBuffer<'_> {
    type Error = GuestFault;

    fn marker(&mut self, marker: VariantMarker, at: u32, value: u32) -> Result<(), GuestFault> {
        let pc = self.entry + [0, 0x1b, 0x5f, 0x66][marker as usize];
        write(self.c, self.m, pc, self.output.wrapping_add(at), value)
    }

    fn copy_name(&mut self, from: u32, to: u32, words: u32) -> Result<(), GuestFault> {
        let c = &mut *self.c;
        push_at(c, self.m, self.entry + 6, c.esi)?;
        push_at(c, self.m, self.entry + 7, c.edi)?;
        c.esi = self.input.wrapping_add(from);
        c.edi = self.output.wrapping_add(to);
        c.ecx = words;
        // A fault in REP MOVSD exposes the completed transfers and DF step.
        let step = if c.eflags & 0x400 == 0 {
            4
        } else {
            4u32.wrapping_neg()
        };
        let pc = self.entry + 0x13;
        while c.ecx != 0 {
            let value = read(c, self.m, pc, c.esi)?;
            write(c, self.m, pc, c.edi, value)?;
            c.esi = c.esi.wrapping_add(step);
            c.edi = c.edi.wrapping_add(step);
            c.ecx -= 1;
        }
        Ok(())
    }

    fn copy_word(&mut self, index: usize, from: u32, to: u32) -> Result<(), GuestFault> {
        let (load, store) = [
            (0x15, 0x18),
            (0x22, 0x25),
            (0x28, 0x2b),
            (0x2e, 0x31),
            (0x34, 0x37),
            (0x3a, 0x40),
        ][index];
        self.c.ecx = read(
            self.c,
            self.m,
            self.entry + load,
            self.input.wrapping_add(from),
        )?;
        write(
            self.c,
            self.m,
            self.entry + store,
            self.output.wrapping_add(to),
            self.c.ecx,
        )
    }

    fn copy_byte(&mut self, index: usize, from: u32, to: u32) -> Result<(), GuestFault> {
        let pc = self.entry + 0x43 + 9 * index as u32;
        let value = byte(self.c, self.m, pc, self.input.wrapping_add(from))?;
        let store = if index == 2 {
            self.c.edx = (self.c.edx & !0xff) | u32::from(value);
            self.c.edi = pop_at(self.c, self.m, pc + 6)?;
            pc + 7
        } else {
            self.c.ecx = (self.c.ecx & !0xff) | u32::from(value);
            pc + 6
        };
        set_byte(self.c, self.m, store, self.output.wrapping_add(to), value)
    }
}

pub(super) fn load_game_variant(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    lsp_reports::load_game_variant(&mut VariantBuffer {
        entry: pc,
        input: c.edx,
        output: c.eax,
        c,
        m,
    })?;
    c.esi = pop_at(c, m, pc + 0x6d)?;
    ret(c, m, pc + 0x6e, 0)
}

#[cfg(test)]
use super::SITES;

#[cfg(test)]
mod tests {
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const BASE: u32 = 0x0060_0000;
    const END: u32 = BASE + 4096;
    const SP: u32 = BASE + 0xe00;
    const SOURCE: u32 = BASE + 0x201;
    const OUTPUT: u32 = BASE + 0x603;
    const SHAPE: u32 = 0x001c_2460;
    const VARIANT: u32 = 0x001c_5e10;
    const APPEARANCE: u32 = 0x001c_5e80;
    const SETTINGS: u32 = 0x001c_61c0;

    fn site(entry: u32) -> &'static Site {
        super::SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn initial(entry: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            eax: OUTPUT,
            ecx: SOURCE,
            edx: SOURCE,
            esp: SP,
            esi: 0xabcd_1234,
            edi: 0x9876_5432,
            eflags: 0x8d7,
            ..CpuAbi::default()
        }
    }

    fn world(entry: u32, case: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        c.eax = match case {
            2 => SOURCE,
            3 => SOURCE + 1,
            4 => SOURCE - 4,
            _ => OUTPUT,
        };
        match entry {
            SHAPE => {
                c.eax = [0, 1, 0x0200_0000, u32::MAX, 0x8000_0001][case as usize / 2];
                c.ecx = SOURCE;
                put(SOURCE + 0x28, [0, 1, 0, u32::MAX][case as usize % 4]);
                put(SOURCE + 0x2c, 0xffff_fff0);
                put(SOURCE + 0x34, 0x8000_0003);
            }
            APPEARANCE | SETTINGS => {
                c.ecx = if case == 0 { 0 } else { SOURCE };
            }
            VARIANT => {
                c.edx = SOURCE;
                if case == 5 {
                    c.eflags |= 0x400;
                }
                if case == 6 {
                    // The last two markers overwrite both saved registers.
                    c.eax = SP - 0x6b;
                }
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_returns_and_writes() {
        for entry in [SHAPE, APPEARANCE, SETTINGS, VARIANT] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(BASE, 4096)],
                    sp: SP,
                    cases: 10,
                    world,
                    answer: |_, _, _| None,
                },
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn shape_count_selected_pointer_and_return_faults() {
        let s = site(SHAPE);
        compare_leaf_faults(
            s,
            BASE,
            &[0; 4096],
            &[CpuAbi {
                ecx: END - 0x28,
                ..initial(SHAPE)
            }],
        );
        for (fill, offset) in [(0, 0x34), (1, 0x2c)] {
            compare_leaf_faults(
                s,
                BASE,
                &[fill; 4096],
                &[
                    CpuAbi {
                        ecx: END - offset,
                        ..initial(SHAPE)
                    },
                    CpuAbi {
                        esp: END,
                        eax: u32::MAX,
                        ..initial(SHAPE)
                    },
                ],
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn profile_field_marker_and_return_faults() {
        for (entry, options) in [(APPEARANCE, 4), (SETTINGS, 3)] {
            let mut cases = Vec::new();
            for offset in std::iter::once(0).chain(4..4 + options) {
                cases.push(CpuAbi {
                    ecx: END - offset,
                    ..initial(entry)
                });
            }
            for offset in std::iter::once(4).chain(8..=8 + options) {
                cases.push(CpuAbi {
                    eax: END - offset,
                    ..initial(entry)
                });
            }
            cases.push(CpuAbi {
                eax: BASE - 4,
                ..initial(entry)
            });
            for &offset in if entry == SETTINGS {
                &[0, 4, 8, 12, 14][..]
            } else {
                &[0, 4, 8, 12][..]
            } {
                cases.push(CpuAbi {
                    eax: END - offset,
                    ecx: 0,
                    ..initial(entry)
                });
            }
            for ecx in [0, SOURCE] {
                cases.push(CpuAbi {
                    ecx,
                    esp: END,
                    ..initial(entry)
                });
            }
            compare_leaf_faults(site(entry), BASE, &[0xa5; 4096], &cases);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn variant_name_settings_frame_and_return_faults() {
        let mut cases = Vec::new();
        for offset in (4..=0x40)
            .step_by(4)
            .chain([0x44, 0x4c, 0x50, 0x54, 0x74, 0x80, 0xd4, 0xd6, 0xd7])
        {
            cases.push(CpuAbi {
                edx: END - offset,
                ..initial(VARIANT)
            });
        }
        for offset in (0..=0x5c).step_by(4).chain([0x60, 0x61, 0x62, 0x63, 0x67]) {
            cases.push(CpuAbi {
                eax: END - offset,
                ..initial(VARIANT)
            });
        }
        for esp in [BASE, BASE + 4, END] {
            cases.push(CpuAbi {
                esp,
                ..initial(VARIANT)
            });
        }
        cases.push(CpuAbi {
            edx: BASE + 8,
            eflags: 0x402,
            ..initial(VARIANT)
        });
        compare_leaf_faults(site(VARIANT), BASE, &[0xa5; 4096], &cases);
    }
}
