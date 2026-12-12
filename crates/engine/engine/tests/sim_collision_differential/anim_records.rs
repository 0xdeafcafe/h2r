//! The animation manager's record initialisers `0x1caed0` and `0x1cafc0`
//! (`sim_collision_bridge::clusters::anim_records`) against the lifted guest:
//! the CPU, flags, xmm registers and every stored byte over a block that
//! starts as noise, so a byte the guest leaves alone and the port writes
//! (or the reverse) shows.
use super::light_lists::compare;
use super::*;
use sim_collision_bridge::clusters::anim_records as a;

const BLOCK: u32 = 0x0073_0000;

fn run(name: &str, entry: u32, sites: &[u32], body: super::light_lists::Body<'_>) {
    with_oracle(name, |oracle, image| {
        let m0 = fresh(image);
        for n in 0..6u32 {
            let mut rng = Rng(0x7f4a_7c15_9e37_79b9 ^ (u64::from(n) + 1));
            let mut c = entry_cpu(&mut rng, entry);
            c.esp = STACK;
            c.eax = BLOCK + n * 0x100;
            if n % 2 == 1 {
                c.eflags |= 0x400;
            }
            let mut m = m0.clone();
            for i in 0..0x90 {
                m.store(c.eax + i, &[(i as u8).wrapping_mul(37).wrapping_add(n as u8) | 1]);
            }
            compare(oracle, &c, &m, &format!("{name} {n}"), entry, sites, body);
        }
    });
}

#[test]
fn the_record_initialiser_matches_the_guest() {
    run("animation record differential test", a::record::ENTRY, a::record::SITES, &|c, g, pc| a::record::run(c, g, pc));
}

#[test]
fn the_records_initialiser_matches_the_guest() {
    run("animation records differential test", a::records::ENTRY, a::records::SITES, &|c, g, pc| a::records::run(c, g, pc));
}
