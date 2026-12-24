//! Constant-return callbacks from retail data tables. Each one returns a
//! word (sometimes a pointer) in EAX and pops only the return address.
//! See docs/recompiler/emit/lift-pruning.md, "Static initializers".

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:constant";
pub(crate) const NAME: &str = "Constant callback";

// Only stored entry points without direct callers. Keep the two simulation
// callbacks seen on the physics path (0x9b940 and 0x9f550) in generated code.
pub(crate) const ENTRIES: &[u32] = &[
    // Network state and session callbacks.
    0x058dd0, 0x058de0, 0x058df0, 0x058e00, 0x058e10, 0x058e20, 0x058e30, 0x058e40, 0x058e50,
    0x058e60, 0x073790,
    // Simulation entity and event descriptors.
    0x099820, 0x0998c0, 0x0998d0, 0x09a130, 0x09a140, 0x09a280, 0x09a290, 0x09a2a0, 0x09a2b0,
    0x09a5c0, 0x09a5d0, 0x09a5e0, 0x09a5f0, 0x09a9d0, 0x09a9e0, 0x09a9f0, 0x09ac70, 0x09ac80,
    0x09ac90, 0x09b910, 0x09b920, 0x09b930, 0x09bea0, 0x09beb0, 0x09bec0, 0x09c7c0, 0x09c7d0,
    0x09ca40, 0x09ca50, 0x09cd70, 0x09cd80, 0x09d200, 0x09d210, 0x09d220, 0x09d230, 0x09d240,
    0x09ebe0, 0x09edc0, 0x09eef0, 0x09f180, 0x09f190, 0x09f330, 0x09f340, 0x09f560, 0x09f9d0,
    0x09f9e0, 0x09fb90, 0x09fba0, 0x09fce0, 0x09fcf0, 0x09fe20, 0x09fe30, 0x0a0250, 0x0a0260,
    0x0a0270, 0x0a0280, 0x0a0290, 0x0a0690, 0x0a06a0, 0x0a09a0, 0x0a0ad0, 0x0a0ae0, 0x0a0af0,
    0x0a13b0, 0x0a15c0, 0x0a15d0, 0x0a1860, 0x0a1b00, 0x0a1b10, 0x0a1e80, 0x0a1e90, 0x0a1ea0,
    0x0a2850, 0x0a2860, 0x0a2e40, 0x0a2f10, 0x0a2f20, 0x0a3170, 0x0a3270, 0x0a35a0, 0x0a3980,
    0x0a3d30, 0x0a3d40, 0x0a3d50, 0x0a44a0, 0x0a50c0, 0x0a5730, 0x0a5740,
    // Screen loaders, heap size and shape type.
    0x14748e, 0x1475a3, 0x14763a, 0x19b510, 0x19b521, 0x1a1a80, 0x1a2de1, 0x1efad0,
    // Menu and screen callbacks.
    0x22f118, 0x23068b, 0x230714, 0x230c87, 0x2312bc, 0x231339, 0x23141f, 0x231daf, 0x231e28,
    0x232433, 0x2324dd, 0x2325a1, 0x23266b, 0x232d48, 0x232d4e, 0x237649, 0x2376c2, 0x237791,
    0x24ae45, 0x24f8c0, 0x24fa1d, 0x25137e, 0x2521f2, 0x2acaae, 0x2b14d6, 0x2b1a7c, 0x2b2871,
    0x2b28fc, 0x2b2987, 0x2b4391, 0x2b447f, 0x2b455f, 0x2b4682, 0x2b4783, 0x2b4886, 0x2b5479,
    0x2b7263, 0x2b732d, 0x2b7394, 0x2b7784, 0x2b7818, 0x2b78fa, 0x2b831d, 0x2b8b6b, 0x2ba455,
    0x2bb299, 0x2c6a9f, 0x2c8aff, 0x2c8f50,
    // Physics class and dispatch tables.
    0x2d70e0, 0x2da040, 0x2dc140, 0x2de7a0, 0x2df1c0, 0x2df1f0, 0x2df310, 0x2df3f0, 0x2df4b0,
    0x2fbac0, 0x2fbb30, 0x2fbfe0, 0x2fc520, 0x2fc540, 0x2fca70, 0x2fd0a0, 0x2fde30, 0x2fdfa0,
    0x2fdfe0, 0x2fe0b0, 0x2fe190, 0x2fe260, 0x30b610, 0x3111c0, 0x3112d0, 0x3122a0, 0x3128f0,
    0x313310, 0x313b20, 0x3140b0, 0x314370, 0x314850, 0x314ba0, 0x315b40, 0x315b70, 0x315b90,
    0x315bd0, 0x319290, 0x31a860, 0x31aac0, 0x31c4a0,
    // Runtime callbacks.
    0x329ea8, 0x329f37, 0x329fda, 0x32a084, 0x32a103, 0x32a1b4, 0x32a27b, 0x32a332, 0x32a425,
    0x32a4c9, 0x32a574, 0x32a5f5, 0x32a6b7, 0x32a76c, 0x32adc8, 0x372ba0,
];

fn bind(bytes: &[u8]) -> Option<u32> {
    match *bytes {
        [0xb8, a, b, c, d, 0xc3] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

fn answer(value: u32, cpu: &mut CpuAbi, mem: &Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = value;
    mem.ret(cpu, 0)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate constant callback at {entry:#x}"
        );
        let value = bind(x.bytes_at(entry, 6)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected constant callback at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            answer(value, cpu, &ctx.memory())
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
    fn only_a_constant_and_a_plain_return_bind() {
        assert!(ENTRIES.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(bind(&[0xb8, 1, 2, 3, 4, 0xc3]), Some(0x04030201));
        assert_eq!(bind(&[0xb9, 1, 2, 3, 4, 0xc3]), None);
        assert_eq!(bind(&[0xb8, 1, 2, 3, 4, 0xc2]), None);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn stored_callbacks_match_the_complete_retail_return() {
        const SP: u32 = 0x610000;
        const STOP: u32 = 0xff00_aa00;
        let image = Image::require();
        let mut code = image.original();
        let mut ram = image.ram.clone();
        ram.bytes.resize(SP as usize + 4096, 0);
        assert!(ram.load(SP, &STOP.to_le_bytes()));
        let mut mem = Guest::new();
        mem.map_zeroed(SP, 4096, Permissions::RW).unwrap();
        mem.set_u32(SP, STOP).unwrap();

        let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
        let direct: BTreeSet<_> = graph
            .functions
            .values()
            .flat_map(|node| node.targets.iter().copied())
            .collect();
        for &entry in ENTRIES {
            assert!(
                graph.stored.contains(&entry),
                "{entry:#x} has no table slot"
            );
            assert!(!direct.contains(&entry), "{entry:#x} has a direct caller");
            let value = bind(image.xbe.bytes_at(entry, 6).unwrap()).unwrap();
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: !value,
                ecx: 0x1234,
                edx: !entry,
                xmm: [[0x55; 16]; 8],
                eflags: 0xad7,
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2, |c| c.eip == STOP)
                .unwrap();
            let ret = answer(value, &mut cpu, &mem).unwrap();
            assert_eq!(ret, TransferAbi::ret(STOP), "{entry:#x}");
            cpu.eip = ret.target_pc;
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
        }
    }
}
