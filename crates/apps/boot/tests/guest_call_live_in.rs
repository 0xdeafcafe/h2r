//! The live in of every guest function the boot plans' Rust calls
//! (`Builder::calls_guest`, `calls_guest_at`, `calls_guest_slice` and the
//! `GUEST_CALLS` lists): the registers, flags, XMM and x87 state each reads
//! before writing, from the location analysis
//! (docs/recompiler/locate/locate.md, "Live in of guest callees"). A Rust
//! call that leaves one of these registers unset hands the callee whatever
//! the last guest code left there. Writes the table as markdown under
//! Cargo's test scratch directory as `guest-call-live-in.md`.
//!
//! `H2_XBE=/path/default.xbe cargo xtask test -p boot --disc -E 'binary(guest_call_live_in)'`

use std::collections::BTreeMap;
use std::path::Path;

use ir::Gpr;
use locate::report::{live_in, live_in_markdown};

/// Guest functions a Rust port calls with a register the callee reads at
/// entry, each found the hard way (a fix that added the register).
const FIXTURES: [(u32, Gpr); 4] = [
    // Vehicle mover apply: reads [esi+0x9c] first.
    (0x001c_fb90, Gpr::Esi),
    // Vehicle gather's row prepare: esi = buffer + 0x3c.
    (0x001d_0b20, Gpr::Esi),
    // Barrel fire markers: tests cl.
    (0x000b_8d30, Gpr::Ecx),
    // Damage report special: reads [ebx+8] and [ebx+0x10].
    (0x0011_9280, Gpr::Ebx),
];

#[test]
#[ignore = "needs the XBE; prints the live-in table"]
fn guest_call_live_in() {
    let Some(path) = std::env::var_os("H2_XBE") else {
        eprintln!("SKIPPED guest_call_live_in: needs the XBE (H2_XBE)");
        return;
    };
    let data = std::fs::read(path).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let analysis = analyze::analyze(&x).unwrap();
    let lifter = lift::Lifter::new(&analysis, &x).unwrap();
    let all: Vec<u32> = analysis.functions.keys().copied().collect();
    let image = locate::Closure::build(&all, usize::MAX, |pc| lifter.lift(pc));
    let kernel: BTreeMap<u32, u32> = kernel::EXPORTS.iter().map(|e| (e.ordinal, e.cleanup())).collect();
    let a = locate::analyse(&image.functions, &locate::XbeImage::new(&x), &kernel);

    let facts = boot::registration::plan_facts();
    let mut features: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (feature, addr) in &facts.feature_calls {
        features.entry(*addr).or_default().push(feature.clone());
    }
    let callees: Vec<(u32, String)> = features.iter().map(|(a, f)| (*a, f.join(", "))).collect();
    let mut out = format!("# Live in of the guest functions Rust calls\n\n{} callees.\n\n", callees.len());
    out.push_str(&live_in_markdown(&a, &callees));
    let reads = |r: Gpr| callees.iter().filter(|(f, _)| live_in(&a, *f).is_some_and(|l| l.regs.contains(&r))).count();
    out.push_str("\n| register | callees that read it at entry |\n|---|---|\n");
    for r in [Gpr::Eax, Gpr::Ecx, Gpr::Edx, Gpr::Ebx, Gpr::Ebp, Gpr::Esi, Gpr::Edi] {
        out.push_str(&format!("| {r:?} | {} |\n", reads(r)));
    }
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("guest-call-live-in.md");
    std::fs::write(&file, &out).unwrap();
    println!("{out}");
    eprintln!("written to {}", file.display());

    for (f, reg) in FIXTURES {
        assert!(features.contains_key(&f), "{f:#x} is no longer a declared guest callee");
        let l = live_in(&a, f).unwrap_or_else(|| panic!("{f:#x} is not lifted"));
        assert!(l.regs.contains(&reg), "{f:#x} must read {reg:?} at entry: {l:?}");
    }
}
