//! Stored entry points that return a field, report a fixed result or fill
//! caller-owned outputs. See docs/recompiler/emit/lift-pruning.md.
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:table_outputs";
pub(crate) const NAME: &str = "Table output callback";

// Only stored pointers with no direct calls. The real image test verifies
// both conditions and compares every entry with its original instructions.
pub(crate) const ENTRIES: &[u32] = &[
    0x055620, 0x055630, 0x072c70, 0x073350, 0x073470, 0x094e80, 0x09ad10, 0x09b950, 0x09bee0,
    0x09c7e0, 0x09ca60, 0x09cda0, 0x09ce20, 0x09dcf0, 0x09edd0, 0x09ef00, 0x09f1a0, 0x09f350,
    0x09f570, 0x09f9f0, 0x0a0430, 0x0a0880, 0x0a13c0, 0x0a1870, 0x0a1b20, 0x0a2f30, 0x0a3280,
    0x0a35b0, 0x0a3b10, 0x0a5760, 0x18f3ba, 0x19b516, 0x19b51d, 0x22d82c, 0x22f52e, 0x22f57f,
    0x230612, 0x232d3f, 0x236ae6, 0x236b0d, 0x236b34, 0x236b5b, 0x236b7c, 0x236b9d, 0x236bbe,
    0x236be5, 0x236c0c, 0x236c33, 0x236c5a, 0x236c81, 0x236ca8, 0x236ceb, 0x236d0c, 0x236d2d,
    0x236d54, 0x236d7b, 0x236d9c, 0x236dc3, 0x236de4, 0x236e05, 0x236e26, 0x236e47, 0x236e6e,
    0x236e8f, 0x236eb6, 0x236edd, 0x236f04, 0x236f25, 0x236f4c, 0x236f6d, 0x236f8e, 0x236fb5,
    0x236fdc, 0x236ffd, 0x237024, 0x23704b, 0x2370ac, 0x2370d3, 0x2370fa, 0x237121, 0x237148,
    0x23716f, 0x237196, 0x2371bd, 0x2371e4, 0x23720b, 0x237232, 0x237259, 0x237280, 0x2372a1,
    0x2372c2, 0x2372e3, 0x23730a, 0x23732b, 0x237352, 0x237397, 0x237607, 0x24dc50, 0x2b198a,
    0x2b2d7d, 0x2b3ef5, 0x2b51ea, 0x2bb295, 0x2c4e9c, 0x2c55f4, 0x2c6a7d, 0x2d7650, 0x2d7660,
    0x2d9840, 0x2dae30, 0x2ed7f0, 0x2ed800, 0x312a20, 0x313410, 0x313c40, 0x3141b0, 0x314950,
    0x314cc0, 0x3330fd, 0x333105, 0x333110, 0x333118, 0x333120, 0x333128, 0x334304, 0x3877fc,
    0x387845, 0x4105f6,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Factor {
    Integer(u32),
    FloatAt(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    Return {
        value: Option<u32>,
        pop: u32,
    },
    Pushed(u32),
    Field(u32),
    Global(u32),
    MinimumBits(u32),
    Variant {
        kind: u32,
        offset: u32,
        factor: Factor,
    },
}

impl Output {
    // Bind only complete bodies including the callee's stack adjustment.
    fn bind(b: &[u8]) -> Option<Self> {
        let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let signed = |byte: u8| byte as i8 as u32;
        Some(match *b {
            [0xc2, pop, 0, ..] => Self::Return {
                value: None,
                pop: pop.into(),
            },
            [0xb8, _, _, _, _, 0xc2, pop, 0, ..] => Self::Return {
                value: Some(word(1)),
                pop: pop.into(),
            },
            [0x6a, imm, 0x58, 0xc3, ..] => Self::Pushed(signed(imm)),
            [0x8d, 0x41, disp, 0xc3, ..] => Self::Field(signed(disp)),
            [0x8d, 0x81, _, _, _, _, 0xc3, ..] => Self::Field(word(2)),
            [0xa1, _, _, _, _, 0xc3, ..] => Self::Global(word(1)),
            [0x8b, 0x44, 0x24, 12, 0xc7, 0, _, _, _, _, 0xc2, 12, 0, ..] => {
                Self::MinimumBits(word(6))
            }
            [0x8b, 0x44, 0x24, 4, ..] => {
                let float = b.get(4..8) == Some(&[0xf3, 0x0f, 0x10, 5]);
                let store = if float { 12 } else { 4 };
                if b.get(store..store + 2)? != [0xc7, 0]
                    || b.get(store + 6..store + 12)? != [0x8b, 0x44, 0x24, 8, 0xc7, 0]
                    || b.get(store + 16..store + 20)? != [0x8b, 0x44, 0x24, 12]
                {
                    return None;
                }
                let factor = match (float, b.get(store + 20..)?) {
                    (true, [0xf3, 0x0f, 0x11, 0, 0xc2, 12, 0, ..]) => Factor::FloatAt(word(8)),
                    (false, [0xc7, 0, _, _, _, _, 0xc2, 12, 0, ..]) => {
                        Factor::Integer(word(store + 22))
                    }
                    _ => return None,
                };
                Self::Variant {
                    kind: word(store + 2),
                    offset: word(store + 12),
                    factor,
                }
            }
            _ => return None,
        })
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let sp = cpu.esp;
        let pop = match self {
            Self::Return { value, pop } => {
                if let Some(value) = value {
                    cpu.eax = value;
                }
                pop
            }
            Self::Field(offset) => {
                cpu.eax = cpu.ecx.wrapping_add(offset);
                0
            }
            Self::Global(at) => {
                cpu.eax = mem.u32(at)?;
                0
            }
            Self::Pushed(value) => {
                // PUSH/POP leaves the scratch word below the return address.
                mem.set_u32(sp.wrapping_sub(4), value)?;
                cpu.eax = value;
                0
            }
            Self::MinimumBits(bits) => {
                cpu.eax = mem.u32(sp.wrapping_add(12))?;
                mem.set_u32(cpu.eax, bits)?;
                12
            }
            Self::Variant {
                kind,
                offset,
                factor,
            } => {
                // A pointer can alias a later argument. MOVSS loads its
                // live conversion factor before the first output store.
                cpu.eax = mem.u32(sp.wrapping_add(4))?;
                let value = match factor {
                    Factor::Integer(n) => n,
                    Factor::FloatAt(at) => {
                        let bits = mem.u32(at)?;
                        cpu.xmm[0] = u128::from(bits).to_le_bytes();
                        bits
                    }
                };
                mem.set_u32(cpu.eax, kind)?;
                cpu.eax = mem.u32(sp.wrapping_add(8))?;
                mem.set_u32(cpu.eax, offset)?;
                cpu.eax = mem.u32(sp.wrapping_add(12))?;
                mem.set_u32(cpu.eax, value)?;
                12
            }
        };
        mem.ret(cpu, pop)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate table output at {entry:#x}"
        );
        let output = Output::bind(x.bytes_at(entry, 39)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected table output at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            output.run(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lifted::image::Image;
    use runtime::guest::Permissions;
    use std::collections::BTreeSet;

    #[test]
    fn only_complete_output_sequences_bind() {
        assert!(ENTRIES.windows(2).all(|p| p[0] < p[1]));
        let mut bytes = [
            0x8b, 0x44, 0x24, 4, 0xc7, 0, 5, 0, 0, 0, 0x8b, 0x44, 0x24, 8, 0xc7, 0, 8, 0, 0, 0,
            0x8b, 0x44, 0x24, 12, 0xc7, 0, 2, 0, 0, 0, 0xc2, 12, 0,
        ];
        assert_eq!(
            Output::bind(&bytes),
            Some(Output::Variant {
                kind: 5,
                offset: 8,
                factor: Factor::Integer(2)
            })
        );
        for n in 0..bytes.len() {
            assert_eq!(Output::bind(&bytes[..n]), None);
        }
        bytes[13] = 4;
        assert_eq!(Output::bind(&bytes), None);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn all_outputs_keep_the_retail_registers_and_writes() {
        let image = Image::require();
        let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
        let direct: BTreeSet<_> = graph
            .functions
            .values()
            .flat_map(|node| node.targets.iter().copied())
            .collect();
        let mut code = image.original();
        let mut ram = image.ram.clone();
        const SP: u32 = 0x610000;
        const SIZE: u32 = SP + 4096;
        const STOP: u32 = 0xffff_fffc;
        assert_eq!(ram.base, 0);
        ram.bytes.resize(SIZE as usize, 0);
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        let mut counts = [0; 7];
        for &entry in ENTRIES {
            assert!(graph.stored.contains(&entry), "no slot for {entry:#x}");
            assert!(!direct.contains(&entry), "direct call to {entry:#x}");
            let output = Output::bind(image.xbe.bytes_at(entry, 39).unwrap())
                .unwrap_or_else(|| panic!("{entry:#x}"));
            counts[match output {
                Output::Return { .. } => 0,
                Output::Pushed(_) => 1,
                Output::Field(_) => 2,
                Output::Global(_) => 3,
                Output::MinimumBits(_) => 4,
                Output::Variant {
                    factor: Factor::Integer(_),
                    ..
                } => 5,
                Output::Variant {
                    factor: Factor::FloatAt(_),
                    ..
                } => 6,
            }] += 1;
            for layout in 0..3 {
                let alias = layout == 1;
                let mut write = |address: u32, value: u32| {
                    mem.set_u32(address, value).unwrap();
                    assert!(ram.load(address, &value.to_le_bytes()));
                };
                for i in 0..=8 {
                    write(SP - 4 + 4 * i, !entry ^ i);
                }
                write(SP, STOP);
                for i in 1..=3 {
                    let at = if alias { SP + 0x40 } else { SP + 0x40 + 4 * i };
                    write(SP + 4 * i, at);
                    write(at, !entry ^ i);
                }
                if layout == 2 {
                    // Overwrite the already consumed second argument through
                    // the third pointer, leaving all three outputs observable.
                    write(SP + 12, SP + 8);
                }
                if let Output::Global(at)
                | Output::Variant {
                    factor: Factor::FloatAt(at),
                    ..
                } = output
                {
                    write(at, if alias { 0x7f80_1234 } else { entry });
                }
                let mut cpu = CpuAbi {
                    eip: entry,
                    esp: SP,
                    eax: !entry,
                    ecx: if alias { u32::MAX } else { 0x480000 },
                    edx: entry,
                    xmm: [[0x55; 16]; 8],
                    eflags: 0xad7,
                    ..CpuAbi::default()
                };
                let mut oracle = lifted::cpu::to_interp(&cpu);
                // The floating variant uses eight instructions through RET.
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 8, |c| c.eip == STOP)
                    .unwrap_or_else(|e| panic!("{entry:#x} layout {layout}: {e:?}"));
                let ret = output.run(&mut cpu, &mut mem).unwrap();
                assert_eq!(ret, TransferAbi::ret(STOP), "{entry:#x}");
                cpu.eip = ret.target_pc;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
                let mut actual = [0; 96];
                mem.read_bytes(SP - 4, &mut actual, 1).unwrap();
                assert_eq!(
                    &actual[..],
                    &ram.bytes[SP as usize - 4..SP as usize + 92],
                    "{entry:#x}"
                );
            }
        }
        assert_eq!(counts, [19, 11, 14, 2, 24, 19, 39]);
        let mut actual = vec![0; SIZE as usize];
        mem.read_bytes(0, &mut actual, 1).unwrap();
        assert!(actual == ram.bytes);
    }
}
