//! The location analysis over the whole retail image and over the game
//! tick's closure: the residue report (`docs/recompiler/locate/locate.md`),
//! and the live-in fixtures for guest functions Rust calls. Needs the
//! user's own XBE; prints markdown and writes it under Cargo's test
//! scratch directory as `locate-residue.md`.
//!
//! `H2_XBE=<path>/default.xbe cargo xtask test -p locate --disc -E 'binary(residue)'`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ir::Gpr;
use locate::report::{self, live_in};
use locate::{Closure, XbeImage, analyse};

/// `game_tick`: the root of everything a simulation tick runs.
const GAME_TICK: u32 = 0x0013_7fe0;
const LIMIT: usize = 40_000;

/// Guest functions a Rust port calls with a register the callee reads at
/// entry, each found the hard way (a fix that added the register): the
/// analysis must name that register live in.
const FIXTURES: [(u32, &str, Gpr); 4] = [
    (0x001c_fb90, "vehicle mover apply", Gpr::Esi),
    (0x001d_0b20, "reads esi = buffer + 0x3c", Gpr::Esi),
    (0x000b_8d30, "reads cl", Gpr::Ecx),
    (0x0011_9280, "reads ebx", Gpr::Ebx),
];

fn xbe_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let candidates = [
        std::env::var_os("H2_XBE").map(PathBuf::from),
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/default.xbe")),
        Some(home.join("Library/Application Support/h2recomp/data/disc/default.xbe")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

#[test]
#[ignore = "needs the XBE; prints the residue report"]
fn residue_report() {
    let Some(path) = xbe_path() else {
        eprintln!("SKIPPED residue_report: needs the XBE (H2_XBE)");
        return;
    };
    let data = std::fs::read(path).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let t0 = Instant::now();
    let analysis = analyze::analyze(&x).unwrap();
    let lifter = lift::Lifter::new(&analysis, &x).unwrap();
    let all: Vec<u32> = analysis.functions.keys().copied().collect();
    let image = Closure::build(&all, usize::MAX, |pc| lifter.lift(pc));
    let tick = Closure::build(&[GAME_TICK], LIMIT, |pc| lifter.lift(pc));
    let lifted = t0.elapsed();
    let kernel: BTreeMap<u32, u32> = kernel::EXPORTS.iter().map(|e| (e.ordinal, e.cleanup())).collect();
    let t1 = Instant::now();
    let a = analyse(&image.functions, &XbeImage::new(&x), &kernel);
    let took = t1.elapsed();

    let whole = report::tally(&a, |_| true);
    let in_tick = report::tally(&a, |f| tick.functions.contains_key(&f));
    let mut out = format!(
        "# Location residue\n\n{} functions lifted in {:.1} s; analysed in {:.1} s; {} in recursive groups that did not settle.\n\n",
        image.functions.len(),
        lifted.as_secs_f64(),
        took.as_secs_f64(),
        a.unsettled.len()
    );
    out.push_str(&report::markdown("Whole image", &whole));
    out.push('\n');
    out.push_str(&report::markdown("Game tick closure", &in_tick));

    let callees: Vec<(u32, String)> = FIXTURES.iter().map(|(f, n, _)| (*f, (*n).to_string())).collect();
    out.push_str("\n## Fixtures: live in for guest functions Rust calls\n\n");
    out.push_str(&report::live_in_markdown(&a, &callees));

    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locate-residue.md");
    std::fs::write(&file, &out).unwrap();
    println!("{out}");
    eprintln!("written to {}", file.display());

    // `LOCATE_DUMP=<hex entry>`: that function's instructions, each with
    // its sites, and its summary, under the scratch directory as
    // `locate-dump.txt`.
    if let Some(f) = std::env::var("LOCATE_DUMP").ok().and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locate-dump.txt");
        std::fs::write(&file, dump(&x, &image.functions[&f], &a.results[&f])).unwrap();
    }

    for (f, what, reg) in FIXTURES {
        let l = live_in(&a, f).unwrap_or_else(|| panic!("{f:#x} ({what}) is not lifted"));
        assert!(l.regs.contains(&reg), "{f:#x} ({what}) must read {reg:?} at entry: {l:?}");
    }
}

fn dump(x: &xbe::Xbe, f: &ir::IrFunction, r: &locate::FnResult) -> String {
    use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut fmt = IntelFormatter::new();
    for i in f.insns() {
        let bytes = x.bytes_at(i.pc, i.len as usize).unwrap_or_default();
        let mut d = Decoder::with_ip(32, bytes, u64::from(i.pc), DecoderOptions::NONE);
        let mut text = String::new();
        fmt.format(&d.decode(), &mut text);
        let _ = writeln!(out, "{:#010x}  {text}", i.pc);
        for s in r.sites.iter().filter(|s| s.pc == i.pc) {
            let _ = writeln!(out, "            {} {} deps={:#x} {:?}", s.op.name(), s.addr, s.addr.deps, report::verdict(s));
        }
    }
    let _ = writeln!(out, "\n{:#?}", r.summary);
    out
}
