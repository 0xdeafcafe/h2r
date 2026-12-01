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
fn residue_report_disc() {
    let Some(path) = xbe_path() else {
        eprintln!("SKIPPED residue_report_disc: needs the XBE (H2_XBE)");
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
    // Callees with no summary: direct call targets the lifter does not
    // lift, each with why.
    out.push_str(&format!("{} direct call or tail targets are not lifted, so have no summary:\n\n| target | why |\n|---|---|\n", image.missing.len()));
    for t in &image.missing {
        let owner = image.functions.values().find(|f| f.blocks.values().any(|b| b.insns.iter().any(|i| i.pc <= *t && *t < i.next_pc())));
        let why = match (x.section_containing(*t), owner) {
            (_, Some(f)) if f.blocks.contains_key(t) => format!("a block of {:#010x}", f.entry),
            (_, Some(f)) => format!("inside an instruction of {:#010x}", f.entry),
            (None, _) => "outside every section".to_string(),
            (Some(_), None) => "no function the lifter accepts starts there".to_string(),
        };
        out.push_str(&format!("| {t:#010x} | {why} |\n"));
    }
    out.push('\n');
    out.push_str(&report::passes_markdown(&a));
    out.push('\n');
    out.push_str(&report::binding_markdown(&a));
    out.push('\n');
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
    // Several entries, comma-separated, go one after another.
    if let Ok(list) = std::env::var("LOCATE_DUMP") {
        let mut text = String::new();
        for f in list.split(',').filter_map(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()) {
            text.push_str(&format!("== {f:#010x}\n"));
            text.push_str(&dump(&x, &image.functions[&f], &a.results[&f]));
            for (c, r) in &a.results {
                if let Some(e) = r.captures.get(&f) {
                    text.push_str(&format!("caller {c:#010x} hands {e:?}\n"));
                }
            }
        }
        std::fs::write(Path::new(env!("CARGO_TARGET_TMPDIR")).join("locate-dump.txt"), text).unwrap();
    }

    // Every resolved site, one line each, as `locate-resolved.tsv`; with
    // `LOCATE_BASELINE=<an earlier run's file>`, no site resolved there may
    // now resolve to a different set (wrong); one that falls back to residue
    // (lost) is listed in `locate-baseline.txt`, not failed: residue is never
    // wrong, only unproven.
    let (resolved, all) = resolved_sites(&a);
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locate-resolved.tsv");
    let text: String = resolved.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect();
    std::fs::write(&file, text).unwrap();
    if let Some(base) = std::env::var_os("LOCATE_BASELINE") {
        let old = std::fs::read_to_string(base).unwrap();
        let mut lost = Vec::new();
        let mut wrong = Vec::new();
        let mut checked = 0usize;
        // A site a binding proves unreachable (a branch its callers'
        // values never take, a callee that never returns) is gone, not lost.
        let mut gone = Vec::new();
        // A function whose stack probe A1 took for a plain `ret` and A6
        // corrects (and the functions bound from it): its frame offsets
        // after the probe move by the probe's size. Listed, not failed.
        // Its callers, up the call graph, took its stack change from that
        // wrong return.
        let mut corrected_fns: std::collections::BTreeSet<u32> = a.results.iter().filter(|(_, r)| !r.over_a1.is_empty()).map(|(f, _)| *f).collect();
        let mut callers: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (c, r) in &a.results {
            for t in r.captures.keys() {
                callers.entry(*t).or_default().push(*c);
            }
        }
        let mut work: Vec<u32> = corrected_fns.iter().copied().collect();
        while let Some(f) = work.pop() {
            // Only a stack change that rests on A6 moves its callers.
            if a.results[&f].summary.esp_assumed & locate::domain::DEP_A6 == 0 {
                continue;
            }
            for c in callers.get(&f).into_iter().flatten() {
                if corrected_fns.insert(*c) {
                    work.push(*c);
                }
            }
        }
        let mut work: Vec<u32> = corrected_fns.iter().copied().collect();
        while let Some(f) = work.pop() {
            for t in a.results[&f].captures.keys() {
                if a.results.get(t).is_some_and(|r| r.entry.is_some()) && corrected_fns.insert(*t) {
                    work.push(*t);
                }
            }
        }
        let mut corrected = Vec::new();
        for line in old.lines() {
            let Some((k, v)) = line.split_once('\t') else { continue };
            checked += 1;
            let f = u32::from_str_radix(&k[..8], 16).unwrap_or(0);
            match (resolved.get(k), all.get(k)) {
                (Some(now), _) if narrower(now, v) => {}
                (None, None) => gone.push(k.to_string()),
                (Some(now), _) if corrected_fns.contains(&f) => corrected.push(format!("{k}: was {v}, now {now}")),
                (Some(now), _) => wrong.push(format!("{k}: was {v}, now {now}")),
                (now, why) => lost.push(format!("{k}: was {v}, now {}", now.map_or_else(|| why.cloned().unwrap_or_default(), String::clone))),
            }
        }
        let mut note = format!(
            "{checked} resolved sites checked, {} unreachable now, {} residue now, {} corrected (a stack probe A1 took for a plain return), {} wrong\n",
            gone.len(),
            lost.len(),
            corrected.len(),
            wrong.len()
        );
        for l in wrong.iter().take(40) {
            note.push_str(&format!("wrong {l}\n"));
        }
        let mut by_fn: BTreeMap<&str, usize> = BTreeMap::new();
        for c in &corrected {
            *by_fn.entry(&c[..8]).or_default() += 1;
        }
        for (f, n) in by_fn {
            note.push_str(&format!("corrected {f} {n}\n"));
        }
        for l in corrected.iter().take(10) {
            note.push_str(&format!("corrected {l}\n"));
        }
        let mut by_fn: BTreeMap<&str, usize> = BTreeMap::new();
        for c in &lost {
            *by_fn.entry(&c[..8]).or_default() += 1;
        }
        for (f, n) in by_fn {
            note.push_str(&format!("lost in {f} {n}\n"));
        }
        for l in lost.iter().take(200) {
            note.push_str(&format!("lost {l}\n"));
        }
        let mut by_fn: BTreeMap<&str, usize> = BTreeMap::new();
        for g in &gone {
            *by_fn.entry(&g[..8]).or_default() += 1;
        }
        for (f, n) in by_fn {
            note.push_str(&format!("unreachable {f} {n}\n"));
        }
        eprint!("{note}");
        std::fs::write(Path::new(env!("CARGO_TARGET_TMPDIR")).join("locate-baseline.txt"), note).unwrap();
        assert!(wrong.is_empty(), "{} sites resolved in the baseline resolve to a set that is not the same or narrower", wrong.len());
    }

    for (f, what, reg) in FIXTURES {
        let l = live_in(&a, f).unwrap_or_else(|| panic!("{f:#x} ({what}) is not lifted"));
        assert!(l.regs.contains(&reg), "{f:#x} ({what}) must read {reg:?} at entry: {l:?}");
    }
}

/// Resolved sites keyed by `function pc op bytes occurrence`, each with its
/// locations: `base lo hi stride` pairs, or the targets of a transfer.
fn resolved_sites(a: &locate::Analysis) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    use locate::report::{Verdict, verdict};
    let mut out = BTreeMap::new();
    let mut all = BTreeMap::new();
    for (f, r) in &a.results {
        let mut occ: BTreeMap<(u32, &str, u32), usize> = BTreeMap::new();
        for s in &r.sites {
            let n = occ.entry((s.pc, s.op.name(), s.bytes)).or_default();
            let key = format!("{f:08x} {:08x} {} {} {}", s.pc, s.op.name(), s.bytes, *n);
            *n += 1;
            let Verdict::Resolved(_) = verdict(s) else {
                all.insert(key, format!("{:?} {}", verdict(s), s.addr));
                continue;
            };
            all.insert(key.clone(), String::new());
            let v = match (&s.targets, s.kernel) {
                (_, Some(o)) => format!("kernel {o}"),
                (Some(t), _) => format!("code {}", t.iter().map(|t| format!("{t:x}")).collect::<Vec<_>>().join(",")),
                _ => s
                    .addr
                    .set()
                    .unwrap_or(&[])
                    .iter()
                    .map(|(b, si)| {
                        // An aligned-frame offset as the plain frame range
                        // it lies in.
                        // A frame offset computed modulo 2^32 is negative.
                        let w = if *b == locate::Base::Frame && si.lo >= 1 << 31 && si.lo < 1 << 32 { 1 << 32 } else { 0 };
                        let si = &locate::Si { lo: si.lo - w, hi: si.hi - w, stride: si.stride };
                        let (lo, hi, stride) = match r.align {
                            Some((k0, n)) if *b == locate::Base::Frame && si.hi < i64::from(locate::domain::ALIGNED / 2) => {
                                let j = |v: i64| v - i64::from(locate::domain::ALIGNED) + i64::from(k0);
                                (j(si.lo) - i64::from(n - 1), j(si.hi), 1)
                            }
                            _ => (si.lo, si.hi, si.stride),
                        };
                        format!("{}{} {} {} {}", b, if s.fs { "@fs" } else { "" }, lo, hi, stride)
                    })
                    .collect::<Vec<_>>()
                    .join(";"),
            };
            out.insert(key, v);
        }
    }
    (out, all)
}

/// `now` names no location outside `was`.
fn narrower(now: &str, was: &str) -> bool {
    if now == was {
        return true;
    }
    if let (Some(n), Some(w)) = (now.strip_prefix("code "), was.strip_prefix("code ")) {
        let w: Vec<&str> = w.split(',').collect();
        return n.split(',').all(|t| w.contains(&t));
    }
    let parse = |s: &str| -> Vec<(String, i64, i64, i64)> {
        s.split(';')
            .filter_map(|p| {
                let v: Vec<&str> = p.split(' ').collect();
                let (lo, hi): (i64, i64) = (v[1].parse().ok()?, v[2].parse().ok()?);
                // A frame offset computed modulo 2^32 is negative.
                let w = if v[0] == "frame" && (1i64 << 31..1i64 << 32).contains(&lo) { 1i64 << 32 } else { 0 };
                Some((v[0].to_string(), lo - w, hi - w, v[3].parse().ok()?))
            })
            .collect()
    };
    let w = parse(was);
    parse(now).iter().all(|(b, lo, hi, st)| {
        w.iter().any(|(wb, wlo, whi, wst)| {
            wb == b && lo >= wlo && hi <= whi && (*wst == 0 && lo == hi || *wst != 0 && (lo - wlo) % wst == 0 && (*st == 0 || st % wst == 0))
        })
    })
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
    if let Some(e) = &r.entry {
        for (i, v) in e.regs.iter().enumerate() {
            if let Some(v) = v {
                let _ = writeln!(out, "bound {} = {v}", locate::domain::REG_NAMES[i]);
            }
        }
        for (i, v) in e.args.iter().enumerate() {
            if let Some(v) = v {
                let _ = writeln!(out, "bound [esp+{:#x}] = {v}", 4 + 4 * i);
            }
        }
    }
    let _ = writeln!(out, "pinned {:x?}\nesp lost {:x?}\nesp_delta {:?} proven {} assumed {:#x} returns {}", r.pinned, r.esp_lost, r.summary.esp_delta, r.summary.esp_proven, r.summary.esp_assumed, r.summary.returns);
    out
}
