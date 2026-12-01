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
    // The allow-list's facts (a function does not read these registers at
    // entry) go into the analysis, so they reach no caller through it.
    let mut not_read: BTreeMap<u32, locate::Deps> = BTreeMap::new();
    for n in guest_layout::entry::live_in::allow_list() {
        *not_read.entry(n.callee).or_default() |= deps(n.regs);
    }
    let a = locate::analyse_with(&image.functions, &locate::XbeImage::new(&x), &kernel, &not_read);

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
        assert!(l.own_regs.contains(&reg), "{f:#x}'s own code must read {reg:?} at entry: {l:?}");
    }

    // The check's table (guest_layout::entry::live_in): the registers a
    // `GuestCall` can set, definite and maybe, for every callee that reads
    // one. `H2_UPDATE_LIVE_IN=1` writes it; otherwise it must be current.
    let rows: Vec<(u32, guest_layout::entry::live_in::LiveIn, String)> = callees
        .iter()
        .filter_map(|(f, who)| {
            let l = live_in(&a, *f)?;
            let own = mask(&l.own_regs);
            let deep = own | mask(&l.deep_regs);
            let row = guest_layout::entry::live_in::LiveIn { own, deep, all: deep | mask(&l.regs) | mask(&l.maybe_regs) };
            (row.all != 0).then(|| (*f, row, who.clone()))
        })
        .collect();
    let own = |r: Gpr| callees.iter().filter(|(f, _)| live_in(&a, *f).is_some_and(|l| l.own_regs.contains(&r))).count();
    eprintln!(
        "{} rows; callees whose own code reads: {}",
        rows.len(),
        [Gpr::Eax, Gpr::Ecx, Gpr::Edx, Gpr::Ebx, Gpr::Esi, Gpr::Edi].map(|r| format!("{r:?} {}", own(r))).join(", ")
    );
    let text = guest_layout::entry::live_in::render_table(&rows);
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hooking/guest-layout/src/entry/live_in/table.rs");
    if std::env::var_os("H2_UPDATE_LIVE_IN").is_some() {
        std::fs::write(&table, &text).unwrap();
        eprintln!("wrote {} ({} callees)", table.display(), rows.len());
    } else {
        let have = std::fs::read_to_string(&table).unwrap_or_default();
        assert!(have == text, "{} is stale: run with H2_UPDATE_LIVE_IN=1", table.display());
    }
    // `LOCATE_DUMP=<hex>[,<hex>...]`: why each callee's live in lists
    // what it does, for the allow-list: its instructions, each direct call
    // with the callee's live in, and those callees the same way to a depth
    // of four, under the scratch directory as `live-in-<hex>.txt`.
    if let Ok(list) = std::env::var("LOCATE_DUMP") {
        for f in list.split(',').filter_map(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()) {
            let mut out = String::new();
            let mut seen = std::collections::BTreeSet::new();
            explain(&x, &image, &a, f, 0, &mut seen, &mut out);
            let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("live-in-{f:x}.txt"));
            std::fs::write(&file, out).unwrap();
            eprintln!("written to {}", file.display());
        }
    }

    // `LOCATE_ORIGINS=<file>`, lines of `<hex callee> <registers>` (what the
    // check flagged): for each, the functions below the callee where each
    // register's read starts (the deepest callees whose live in lists it),
    // and how often each starts one, under the scratch directory as
    // `live-in-origins.md`. A function that starts many is the one to read
    // for the allow-list.
    if let Ok(list) = std::env::var("LOCATE_ORIGINS") {
        let text = std::fs::read_to_string(list).unwrap();
        let mut out = String::from("# Where flagged live-in registers start\n\n");
        let mut count: BTreeMap<(u32, Gpr), Vec<u32>> = BTreeMap::new();
        for line in text.lines() {
            let mut w = line.split_whitespace();
            let Some(f) = w.next().and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) else { continue };
            for r in w.filter_map(gpr) {
                let mut seen = std::collections::BTreeSet::new();
                let mut o = std::collections::BTreeSet::new();
                origins(&image, &a, f, r, &mut seen, &mut o);
                out.push_str(&format!("- {f:#010x} {r:?}: {}\n", o.iter().map(|o| format!("{o:#x}")).collect::<Vec<_>>().join(" ")));
                for x in o {
                    count.entry((x, r)).or_default().push(f);
                }
            }
        }
        let mut by: Vec<_> = count.into_iter().collect();
        by.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
        out.push_str("\n| origin | register | flagged callees it starts |\n|---|---|---|\n");
        for ((o, r), v) in by {
            out.push_str(&format!("| {o:#010x} | {r:?} | {} |\n", v.len()));
        }
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("live-in-origins.md");
        std::fs::write(&file, out).unwrap();
        eprintln!("written to {}", file.display());
    }

    // Each allow-list entry names registers its function's own live in
    // lists (before the entry took them out).
    let stale: Vec<String> = guest_layout::entry::live_in::allow_list()
        .iter()
        .filter_map(|n| {
            let raw = a.raw_uses.get(&n.callee).copied().unwrap_or(0);
            let stale = n.regs & !mask_of_deps(raw);
            (stale != 0).then(|| format!("{:#x} {}", n.callee, guest_layout::entry::live_in::names(stale)))
        })
        .collect();
    assert!(stale.is_empty(), "allow-list entries whose live in does not list them (remove those registers):\n{}", stale.join("\n"));
}

/// The functions at or below `f` whose own instructions read `r`,
/// following the callees `f` calls or jumps to whose `deep` lists it (or,
/// for a register `deep` does not list, whose live in lists it at all).
/// Approximate (it does not ask whether `f` sets `r` before the call), for
/// finding what to read.
fn origins(
    image: &locate::Closure,
    a: &locate::Analysis,
    f: u32,
    r: Gpr,
    seen: &mut std::collections::BTreeSet<u32>,
    out: &mut std::collections::BTreeSet<u32>,
) {
    if !seen.insert(f) {
        return;
    }
    let Some(func) = image.functions.get(&f) else { return };
    let e = locate::edges(func);
    let deep = live_in(a, f).is_some_and(|l| l.deep_regs.contains(&r));
    let lists = |l: &locate::report::LiveIn| {
        if deep { l.deep_regs.contains(&r) } else { l.regs.contains(&r) || l.maybe_regs.contains(&r) }
    };
    let next: Vec<u32> =
        e.calls.iter().chain(&e.tails).copied().filter(|&c| c != f && live_in(a, c).is_some_and(|l| lists(&l))).collect();
    if next.is_empty() || live_in(a, f).is_some_and(|l| l.own_regs.contains(&r)) {
        out.insert(f);
    }
    for c in next {
        origins(image, a, c, r, seen, out);
    }
}

fn gpr(name: &str) -> Option<Gpr> {
    Some(match name.trim_matches(|c: char| !c.is_ascii_alphanumeric()) {
        "eax" => Gpr::Eax,
        "ecx" => Gpr::Ecx,
        "edx" => Gpr::Edx,
        "ebx" => Gpr::Ebx,
        "esi" => Gpr::Esi,
        "edi" => Gpr::Edi,
        _ => return None,
    })
}

/// The check's mask as the analysis's register dependencies.
fn deps(m: u8) -> locate::Deps {
    use guest_layout::entry::live_in::{EAX, EBX, ECX, EDI, EDX, ESI};
    [(EAX, Gpr::Eax), (ECX, Gpr::Ecx), (EDX, Gpr::Edx), (EBX, Gpr::Ebx), (ESI, Gpr::Esi), (EDI, Gpr::Edi)]
        .iter()
        .filter(|(b, _)| m & b != 0)
        .fold(0, |d, (_, r)| d | (1 << r.index()))
}

/// The analysis's register dependencies as the check's mask.
fn mask_of_deps(d: locate::Deps) -> u8 {
    mask(&Gpr::ALL.into_iter().filter(|r| d & (1 << r.index()) != 0).collect::<Vec<_>>())
}

/// `f`'s instructions with each direct call's live in, then each callee
/// that reads a register the same way, to a depth of four.
fn explain(
    x: &xbe::Xbe,
    image: &locate::Closure,
    a: &locate::Analysis,
    f: u32,
    depth: usize,
    seen: &mut std::collections::BTreeSet<u32>,
    out: &mut String,
) {
    use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
    use std::fmt::Write as _;
    if !seen.insert(f) {
        return;
    }
    let Some(func) = image.functions.get(&f) else {
        // An address inside a function: the function that holds it.
        match image.functions.range(..f).next_back() {
            Some((&start, _)) if depth == 0 => {
                let _ = writeln!(out, "\n== {f:#010x} is inside {start:#010x}");
                explain(x, image, a, start, depth, seen, out);
            }
            _ => {
                let _ = writeln!(out, "\n== {f:#010x}: not lifted");
            }
        }
        return;
    };
    let li = live_in(a, f).map(|l| l.describe()).unwrap_or_default();
    let names = |v: &[Gpr]| v.iter().map(|r| format!("{r:?}").to_lowercase()).collect::<Vec<_>>().join(" ");
    let own = live_in(a, f).map(|l| names(&l.own_regs)).unwrap_or_default();
    let deep = live_in(a, f).map(|l| names(&l.deep_regs)).unwrap_or_default();
    let _ = writeln!(
        out,
        "\n== {f:#010x} (depth {depth}): own code reads [{own}] deep [{deep}] reads [{}] maybe [{}] other [{}]",
        li.0, li.2, li.1
    );
    let mut fmt = IntelFormatter::new();
    let mut next = Vec::new();
    for i in func.insns() {
        let bytes = x.bytes_at(i.pc, i.len as usize).unwrap_or_default();
        let mut d = Decoder::with_ip(32, bytes, u64::from(i.pc), DecoderOptions::NONE);
        let insn = d.decode();
        let mut text = String::new();
        fmt.format(&insn, &mut text);
        let mut note = String::new();
        // A call, or a jump to another function's entry (a tail call).
        let tail = insn.is_jmp_near() && insn.near_branch32() != f && image.functions.contains_key(&insn.near_branch32());
        if insn.is_call_near() || tail {
            let t = insn.near_branch32();
            match live_in(a, t) {
                Some(l) => {
                    let (r, _, m) = l.describe();
                    let deep = l.deep_regs.iter().map(|r| format!("{r:?}").to_lowercase()).collect::<Vec<_>>().join(" ");
                    note = format!("    ; live in deep [{deep}] reads [{r}] maybe [{m}]");
                    if !(l.regs.is_empty() && l.maybe_regs.is_empty()) {
                        next.push(t);
                    }
                }
                None => note = "    ; no summary".into(),
            }
        }
        let _ = writeln!(out, "{:#010x}  {text}{note}", i.pc);
    }
    let max = std::env::var("LOCATE_DUMP_DEPTH").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
    if depth < max {
        for t in next {
            explain(x, image, a, t, depth + 1, seen, out);
        }
    }
}

/// The registers of `regs` a `GuestCall` can set, as the check's mask.
fn mask(regs: &[Gpr]) -> u8 {
    use guest_layout::entry::live_in::{EAX, EBX, ECX, EDI, EDX, ESI};
    regs.iter()
        .map(|r| match r {
            Gpr::Eax => EAX,
            Gpr::Ecx => ECX,
            Gpr::Edx => EDX,
            Gpr::Ebx => EBX,
            Gpr::Esi => ESI,
            Gpr::Edi => EDI,
            _ => 0,
        })
        .fold(0, |m, b| m | b)
}
