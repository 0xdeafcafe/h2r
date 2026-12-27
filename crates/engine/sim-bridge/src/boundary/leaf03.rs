use engine::light_passes::global::{DEFINITION as LIGHT_DEFINITION, PASS_FLAGS};
use guest_callback::site::{add_flags, byte, logic_flags, read, ret};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use engine::light_passes::light_pass_selection::{
    self, DiffuseImplementation, DiffuseInput, ShadowApplication, ShadowApplicationInput,
    ShadowGeneration, ShadowGenerationInput,
};

fn logic_byte_flags(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, i32::from(value as i8) as u32);
}

pub(super) fn shadow_buffer_generate(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let record_flags = cpu.eax as u8;
    logic_byte_flags(cpu, record_flags);
    let sp = cpu.esp;
    let implementation = light_pass_selection::shadow_generation(
        record_flags != 0,
        |input| -> Result<u32, GuestFault> {
            match input {
                ShadowGenerationInput::Object => {
                    let object = byte(cpu, mem, 0x30cda, sp.wrapping_add(4))?;
                    cpu.eax = (cpu.eax & !0xff) | u32::from(object);
                    logic_byte_flags(cpu, object);
                    Ok(u32::from(object))
                }
                ShadowGenerationInput::PassFlags => {
                    let flags = read(cpu, mem, 0x30ce2, PASS_FLAGS)?;
                    cpu.ecx = flags >> 4;
                    // Both ObjectDepth exits leave this bit value in the X86 test flags.
                    logic_flags(cpu, (flags >> 4) & 1);
                    Ok(flags)
                }
            }
        },
    )?;
    let (value, pc) = match implementation {
        None => {
            logic_flags(cpu, u32::MAX);
            (u32::MAX, 0x30cd7)
        }
        Some(ShadowGeneration::ColourMask) => {
            logic_flags(cpu, 0);
            (0, 0x30cfa)
        }
        Some(ShadowGeneration::ObjectDepth) => (1, 0x30d02),
        Some(ShadowGeneration::StructureDepth) => (2, 0x30d0a),
    };
    cpu.eax = value;
    ret(cpu, mem, pc, 4)
}

pub(super) fn shadow_buffer_apply(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let flags = read(cpu, mem, 0x30d10, PASS_FLAGS)?;
    cpu.eax = flags;
    logic_flags(cpu, flags & light_pass_selection::CONTEXT_ZERO);
    let sp = cpu.esp;
    let pass =
        light_pass_selection::shadow_application(flags, |input| -> Result<u8, GuestFault> {
            match input {
                ShadowApplicationInput::DefinitionFlags => {
                    let definition = read(cpu, mem, 0x30d19, LIGHT_DEFINITION)?;
                    cpu.ecx = definition;
                    let definition_flags = byte(cpu, mem, 0x30d1f, definition)?;
                    logic_flags(
                        cpu,
                        u32::from(definition_flags & light_pass_selection::DEFINITION_BIT_5),
                    );
                    Ok(definition_flags)
                }
                ShadowApplicationInput::ShaderInteger => {
                    cpu.edx = flags >> 2;
                    cpu.eax = flags >> 1;
                    logic_flags(cpu, 1);
                    let value = byte(cpu, mem, 0x30d83, sp.wrapping_add(4))?;
                    logic_byte_flags(cpu, value);
                    Ok(value)
                }
                ShadowApplicationInput::UseShadow => {
                    cpu.edx = flags >> 2;
                    logic_flags(cpu, 1);
                    let value = byte(cpu, mem, 0x30d2e, sp.wrapping_add(8))?;
                    cpu.ecx = (cpu.ecx & !0xff) | u32::from(value);
                    logic_byte_flags(cpu, value);
                    Ok(value)
                }
                ShadowApplicationInput::RecordBit10 => {
                    let value = byte(cpu, mem, 0x30d36, sp.wrapping_add(12))?;
                    cpu.ecx = (cpu.ecx & !0xff) | u32::from(value);
                    logic_byte_flags(cpu, value);
                    Ok(value)
                }
            }
        })?;
    let value = pass.implementation().map_or(u32::MAX, |index| index as u32);
    let pc = match pass {
        ShadowApplication::SphericalLight => {
            logic_flags(cpu, u32::MAX);
            0x30d8e
        }
        ShadowApplication::NoReceiver => {
            cpu.edx = flags >> 2;
            logic_flags(cpu, u32::MAX);
            0x30d8e
        }
        ShadowApplication::DefinitionOverride
        | ShadowApplication::SpecularInput
        | ShadowApplication::RecordOverride => 0x30d43,
        ShadowApplication::Extended => {
            cpu.ecx = flags >> 6;
            logic_flags(cpu, 1);
            0x30d55
        }
        ShadowApplication::ColourMask | ShadowApplication::Depth => {
            cpu.ecx = flags >> 6;
            cpu.edx = flags >> 4;
            add_flags(cpu, value.wrapping_sub(4), 4);
            0x30d6e
        }
        ShadowApplication::Plain { .. } => {
            cpu.ecx = flags >> 6;
            cpu.edx = flags >> 4;
            logic_flags(cpu, value);
            0x30d7a
        }
    };
    cpu.eax = value;
    ret(cpu, mem, pc, 12)
}

pub(super) fn light_accumulation(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let flags = read(cpu, mem, 0x30da0, PASS_FLAGS)?;
    cpu.eax = flags;
    logic_flags(cpu, flags & light_pass_selection::CONTEXT_ZERO);
    let sp = cpu.esp;
    let implementation = light_pass_selection::diffuse(flags, |input| -> Result<u8, GuestFault> {
        match input {
            DiffuseInput::DefinitionFlags => {
                let definition = read(cpu, mem, 0x30db1, LIGHT_DEFINITION)?;
                cpu.ecx = definition;
                let definition_flags = byte(cpu, mem, 0x30db7, definition)?;
                logic_flags(
                    cpu,
                    u32::from(definition_flags & light_pass_selection::DEFINITION_BIT_5),
                );
                Ok(definition_flags)
            }
            DiffuseInput::ShaderInteger => {
                cpu.edx = flags >> 1;
                logic_flags(cpu, 1);
                let value = byte(cpu, mem, 0x30dcd, sp.wrapping_add(4))?;
                cpu.ecx = (cpu.ecx & !0xff) | u32::from(value);
                logic_byte_flags(cpu, value);
                Ok(value)
            }
            DiffuseInput::ShadowVariant => {
                cpu.edx = flags >> 1;
                cpu.eax = flags >> 2;
                logic_flags(cpu, 1);
                let value = byte(cpu, mem, 0x30de1, sp.wrapping_add(8))?;
                logic_byte_flags(cpu, value);
                Ok(value)
            }
        }
    })?;
    let pc = match implementation {
        DiffuseImplementation::Spherical => 0x30dae,
        DiffuseImplementation::DefinitionOverride => 0x30dc1,
        DiffuseImplementation::SpecularInput => {
            logic_flags(cpu, 0);
            0x30dd7
        }
        DiffuseImplementation::Shadow => 0x30df3,
        DiffuseImplementation::Default => {
            cpu.edx = flags >> 1;
            logic_flags(cpu, 0);
            0x30df3
        }
    };
    cpu.eax = implementation as u32;
    ret(cpu, mem, pc, 8)
}

pub(super) fn light_accumulation_specular(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let flags = read(cpu, mem, 0x30e00, PASS_FLAGS)?;
    let sp = cpu.esp;
    let implementation = light_pass_selection::specular(flags, || {
        cpu.eax = flags >> 1;
        logic_flags(cpu, 1);
        Ok::<_, GuestFault>(byte(cpu, mem, 0x30e0f, sp.wrapping_add(4))? != 0)
    })?;
    let (value, pc) = match implementation {
        Some(value) => (value, 0x30e19),
        None => (u32::MAX, 0x30e1f),
    };
    cpu.eax = value;
    logic_flags(cpu, value);
    ret(cpu, mem, pc, 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const GENERATE: u32 = 0x0003_0cd0;
    const APPLY: u32 = 0x0003_0d10;
    const DIFFUSE: u32 = 0x0003_0da0;
    const SPECULAR: u32 = 0x0003_0e00;

    const SCRATCH: u32 = 0x0060_0000;
    const SP: u32 = SCRATCH + 0x800;
    const DEFINITION: u32 = SCRATCH + 0x400;
    const LIGHT_PAGE: u32 = 0x0048_5000;
    const PASS_PAGE: u32 = 0x004b_a000;
    const PAGE: u32 = 0x1000;
    const BELOW_LIGHT_PAGE: u32 = LIGHT_PAGE - 4;
    const ABOVE_PASS_PAGE: u32 = PASS_PAGE + PAGE;
    const LOCAL_DEFINITION: u32 = LIGHT_PAGE + 0x100;
    const OUTSIDE: u32 = 0x0080_0000;

    fn site(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == entry)
            .expect("leaf03 site")
    }

    fn normal(entry: u32, cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        let regions: &[(u32, usize)] = if matches!(entry, APPLY | DIFFUSE) {
            &[(LIGHT_PAGE, 0x1000), (PASS_PAGE, 0x1000), (SCRATCH, 0x1000)]
        } else {
            &[(PASS_PAGE, 0x1000), (SCRATCH, 0x1000)]
        };
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions,
                sp: SP,
                cases,
                world,
                answer: |_, _, _| None,
            },
        );
    }

    fn fault(
        entry: u32,
        start: u32,
        end: u32,
        esp: u32,
        writes: &[(u32, u32)],
        registers: impl FnOnce(&mut CpuAbi),
    ) {
        let mut bytes = vec![0x5a; (end - start) as usize];
        for &(address, value) in writes {
            let at = (address - start) as usize;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut cpu = CpuAbi {
            eip: entry,
            esp,
            eax: 0xa5bc_0000,
            ecx: 0x7654_1280,
            edx: 0xabcd_1200,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        registers(&mut cpu);
        compare_leaf_faults(site(entry), start, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn shadow_generation_original() {
        normal(GENERATE, 6, |_, k, cpu, put| {
            let (record, object, flags) = [
                (0x80, 0, 0),
                (0, 0, 0),
                (0, 1, 0x10),
                (0, 1, 0x30),
                (0, 0xfe, 0x20),
                (0, 0x80, 0x8000_0010),
            ][k as usize];
            cpu.eax = 0x8123_4500 | record;
            put(cpu.esp, HARNESS_EXIT);
            put(cpu.esp + 4, 0x7531_2400 | object);
            put(PASS_FLAGS, flags);
        });
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn shadow_generation_original_read_faults() {
        fault(GENERATE, PASS_PAGE, ABOVE_PASS_PAGE, OUTSIDE, &[], |_| {});
        fault(
            GENERATE,
            SCRATCH,
            SCRATCH + PAGE,
            SP,
            &[(SP + 4, 0x80)],
            |_| {},
        );
        for (record, object, flags) in [(1, 0, 0), (0, 0, 0), (0, 1, 0x10), (0, 1, 0x30)] {
            fault(
                GENERATE,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                BELOW_LIGHT_PAGE,
                &[(LIGHT_PAGE, object), (PASS_FLAGS, flags)],
                |cpu| cpu.eax |= record,
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn shadow_application_original() {
        normal(APPLY, 12, |_, k, cpu, put| {
            let (flags, definition, integer, shadow, record) = [
                (7, 0, 0, 0, 0),
                (0, 0x20, 1, 1, 0),
                (2, 0, 0x80, 0, 0),
                (2, 0, 0, 0, 0),
                (0, 0, 0x80, 1, 0),
                (6, 0, 0x80, 0, 1),
                (4, 0, 0, 1, 0xff),
                (0x8000_0044, 0, 0, 0x80, 0),
                (0x34, 0, 0, 1, 0),
                (0x14, 0, 0, 1, 0),
                (4, 0, 0, 1, 0),
                (12, 0, 0, 1, 0),
            ][k as usize];
            put(cpu.esp, HARNESS_EXIT);
            put(cpu.esp + 4, 0x1234_5600 | integer);
            put(cpu.esp + 8, 0x89ab_cd00 | shadow);
            put(cpu.esp + 12, 0x6345_2100 | record);
            put(PASS_FLAGS, flags);
            put(LIGHT_DEFINITION, DEFINITION);
            put(DEFINITION, definition);
        });
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn shadow_application_original_read_faults() {
        fault(APPLY, SCRATCH, SCRATCH + PAGE, SP, &[], |_| {});
        fault(
            APPLY,
            PASS_PAGE,
            ABOVE_PASS_PAGE,
            SP,
            &[(PASS_FLAGS, 0)],
            |_| {},
        );
        fault(
            APPLY,
            LIGHT_PAGE,
            ABOVE_PASS_PAGE,
            SP,
            &[(PASS_FLAGS, 0), (LIGHT_DEFINITION, OUTSIDE)],
            |_| {},
        );
        for (flags, offset, extra) in [
            (2, 4, &[][..]),
            (4, 8, &[][..]),
            (4, 12, &[(ABOVE_PASS_PAGE - 4, 0x80)][..]),
        ] {
            let mut writes = vec![
                (PASS_FLAGS, flags),
                (LIGHT_DEFINITION, LOCAL_DEFINITION),
                (LOCAL_DEFINITION, 0),
            ];
            writes.extend_from_slice(extra);
            fault(
                APPLY,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                ABOVE_PASS_PAGE - offset,
                &writes,
                |_| {},
            );
        }
        for (flags, definition, integer, shadow, record) in [
            (1, 0, 0, 0, 0),
            (0, 0x20, 0, 0, 0),
            (2, 0, 1, 0, 0),
            (4, 0, 0, 1, 1),
            (0x44, 0, 0, 1, 0),
            (0x14, 0, 0, 1, 0),
            (0x34, 0, 0, 1, 0),
            (4, 0, 0, 1, 0),
            (0, 0, 0, 0, 0),
        ] {
            fault(
                APPLY,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                BELOW_LIGHT_PAGE,
                &[
                    (PASS_FLAGS, flags),
                    (LIGHT_DEFINITION, LOCAL_DEFINITION),
                    (LOCAL_DEFINITION, definition),
                    (LIGHT_PAGE, integer),
                    (LIGHT_PAGE + 4, shadow),
                    (LIGHT_PAGE + 8, record),
                ],
                |_| {},
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn diffuse_original() {
        normal(DIFFUSE, 8, |_, k, cpu, put| {
            let (flags, definition, integer, shadow) = [
                (7, 0, 0, 0),
                (0, 0x20, 1, 1),
                (6, 0, 0x80, 0),
                (6, 0, 0, 0x81),
                (4, 0, 0, 0),
                (4, 0, 0, 1),
                (0, 0, 0, 0),
                (0x8000_0002, 0, 0, 0),
            ][k as usize];
            put(cpu.esp, HARNESS_EXIT);
            put(cpu.esp + 4, 0x1234_5600 | integer);
            put(cpu.esp + 8, 0x89ab_cd00 | shadow);
            put(PASS_FLAGS, flags);
            put(LIGHT_DEFINITION, DEFINITION);
            put(DEFINITION, definition);
        });
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn diffuse_original_read_faults() {
        fault(DIFFUSE, SCRATCH, SCRATCH + PAGE, SP, &[], |_| {});
        fault(
            DIFFUSE,
            PASS_PAGE,
            ABOVE_PASS_PAGE,
            SP,
            &[(PASS_FLAGS, 0)],
            |_| {},
        );
        fault(
            DIFFUSE,
            LIGHT_PAGE,
            ABOVE_PASS_PAGE,
            SP,
            &[(PASS_FLAGS, 0), (LIGHT_DEFINITION, OUTSIDE)],
            |_| {},
        );
        for (flags, offset, extra) in [(6, 4, &[][..]), (6, 8, &[(ABOVE_PASS_PAGE - 4, 0)][..])] {
            let mut writes = vec![
                (PASS_FLAGS, flags),
                (LIGHT_DEFINITION, LOCAL_DEFINITION),
                (LOCAL_DEFINITION, 0),
            ];
            writes.extend_from_slice(extra);
            fault(
                DIFFUSE,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                ABOVE_PASS_PAGE - offset,
                &writes,
                |_| {},
            );
        }
        for (flags, definition, integer, shadow) in [
            (1, 0, 0, 0),
            (0, 0x20, 0, 0),
            (6, 0, 0x80, 0),
            (4, 0, 0, 1),
            (4, 0, 0, 0),
        ] {
            fault(
                DIFFUSE,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                BELOW_LIGHT_PAGE,
                &[
                    (PASS_FLAGS, flags),
                    (LIGHT_DEFINITION, LOCAL_DEFINITION),
                    (LOCAL_DEFINITION, definition),
                    (LIGHT_PAGE, integer),
                    (LIGHT_PAGE + 4, shadow),
                ],
                |_| {},
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn specular_original() {
        normal(SPECULAR, 8, |_, k, cpu, put| {
            put(cpu.esp, HARNESS_EXIT);
            put(cpu.esp + 4, 0x9876_5400 | (0x80 * (k >> 2)));
            put(PASS_FLAGS, 0x8000_0000 | (k & 3));
        });
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn specular_original_read_faults() {
        fault(SPECULAR, SCRATCH, SCRATCH + PAGE, SP, &[], |_| {});
        fault(
            SPECULAR,
            PASS_PAGE,
            ABOVE_PASS_PAGE,
            OUTSIDE,
            &[(PASS_FLAGS, 3)],
            |_| {},
        );
        for (flags, integer) in [(0, 0), (3, 0), (3, 0x80)] {
            fault(
                SPECULAR,
                LIGHT_PAGE,
                ABOVE_PASS_PAGE,
                BELOW_LIGHT_PAGE,
                &[(PASS_FLAGS, flags), (LIGHT_PAGE, integer)],
                |_| {},
            );
        }
    }
}
