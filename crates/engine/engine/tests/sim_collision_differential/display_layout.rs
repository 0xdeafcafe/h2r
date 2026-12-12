//! `DISPLAY_REFRESH` `0x2133a1` and `DISPLAY_CENTRE` `0x213484`
//! (`sim_collision_bridge::clusters::display_layout`) against the lifted
//! guest: each entry and every resume site, the callees running as guest
//! code between the port's segments. The CPU, flags and every stored byte
//! must match.
use super::*;
use sim_collision_bridge::clusters::display_layout as d;

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const ENABLED: u32 = 0x0051_ea00;
const SURFACE: u32 = 0x0051_ea04;
const LANG_CACHE: u32 = 0x0055_ee50;
const LANG_FILLED: u32 = 0x0055_ee54;
const LAST_INDEX: u32 = 0x0047_004c;

fn run_port<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) -> (Cpu, Ram<'m>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = entry;
    let mut transfer = body(&mut abi, &mut mem, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        let step = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"));
        transfer = TransferAbi::jump(step.target());
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'_>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

fn setup(m: &mut Ram<'_>, enabled: u8, surface: u32, last: u32, filled: u32, lang: u32) {
    m.store(ENABLED, &[enabled]);
    m.word(SURFACE, surface);
    m.word(LAST_INDEX, last);
    m.word(LANG_FILLED, filled);
    m.word(LANG_CACHE, lang);
}

/// The centring layout: the disabled layer, no surface, and every size
/// index the lookup answers (`0..=8`), one it clamps away (`9`), the
/// negative and the `-1` it rejects.
#[test]
fn centre_matches_the_guest() {
    with_oracle("display centre differential test", |oracle, image| {
        let m0 = fresh(image);
        let cases: [(u8, u32, u32); 14] = [
            (0, 0x1234, 0),
            (1, 0, 0),
            (1, 0x1234, 0),
            (1, 0x1234, 1),
            (1, 0x1234, 2),
            (1, 0x1234, 3),
            (1, 0x1234, 4),
            (1, 0x1234, 5),
            (1, 0x1234, 6),
            (1, 0x1234, 7),
            (1, 0x1234, 8),
            (1, 0x1234, 9),
            (1, 0x1234, u32::MAX),
            (1, 0x1234, 0x8000_0000),
        ];
        for (n, (enabled, surface, index)) in cases.into_iter().enumerate() {
            let mut rng = Rng(0x4a7c_159e_3779_b97f ^ (n as u64 + 1));
            let mut c = entry_cpu(&mut rng, d::centre::ENTRY);
            c.esp = STACK;
            let mut m = m0.clone();
            setup(&mut m, enabled, surface, index, 1, 0);
            // A set direction flag walks the empty rect down.
            if n % 2 == 1 {
                c.eflags |= 0x400;
            }
            compare(
                oracle,
                &c,
                &m,
                &format!("centre {n}: enabled {enabled} surface {surface:#x} index {index:#x}"),
                d::centre::ENTRY,
                d::centre::SITES,
                &|c, g, pc| d::centre::run(c, g, pc),
            );
        }
    });
}

/// The refresh: the disabled layer, and a standing surface laid out for the
/// current language (no allocation), with and without the language cache.
#[test]
fn refresh_matches_the_guest() {
    with_oracle("display refresh differential test", |oracle, image| {
        let m0 = fresh(image);
        let cases: [(u8, u32, u32, u32, u32); 4] = [
            (0, 0x1234, 3, 1, 3),
            (1, 0x1234, 3, 1, 3),
            (1, 0x1234, 5, 1, 5),
            (1, 0x1234, 0, 1, 0),
        ];
        for (n, (enabled, surface, last, filled, lang)) in cases.into_iter().enumerate() {
            let mut rng = Rng(0x159e_3779_b97f_4a7c ^ (n as u64 + 1));
            let mut c = entry_cpu(&mut rng, d::refresh::ENTRY);
            c.esp = STACK;
            let mut m = m0.clone();
            setup(&mut m, enabled, surface, last, filled, lang);
            compare(
                oracle,
                &c,
                &m,
                &format!("refresh {n}: enabled {enabled} surface {surface:#x} language {lang:#x}"),
                d::refresh::ENTRY,
                d::refresh::SITES,
                &|c, g, pc| d::refresh::run(c, g, pc),
            );
        }
    });
}
