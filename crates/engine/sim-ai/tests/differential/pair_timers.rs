//! The oracle drives `1df950` through the same live timer table the AI notices use.
//! The other timer operations have no installed entries.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};

/// Nothing seeded: the campaign, no timers.
fn empty(_: &mut Fixture) {}

fn timers(f: &mut Fixture, count: u16) {
    let at = sim_ai::case::RAW_BASE + 0x6000;
    f.engine_mode = 1;
    f.raw.push((0x004f_55ec, at.to_le_bytes().to_vec()));
    let mut table = vec![0; 0xe4];
    table[..2].copy_from_slice(&count.to_le_bytes());
    // Both rows match the same teams in opposite order. Only the first restarts.
    for (i, (a, b, flag)) in [(2, 1, 8), (1, 2, 9)].into_iter().enumerate() {
        let row = &mut table[4 + i * 0x14..];
        row[0] = a;
        row[2] = b;
        row[6] = 37;
        row[flag] = 1;
        row[0xc] = 3;
        row[0xe] = 5;
    }
    f.raw.push((at, table));
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1df640, "a pair no matrix bit joins", seed: empty, args: Args::none().with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, 2), compare: [Ret]),
        sim_ai::case!(0x1df6c0, "a first timer for a pair", seed: empty, args: Args::none().with_reg(Reg::Edi, 1).with_reg(Reg::Ebx, 2).with_stack(0, 1).with_stack(1, 1).with_stack(2, 3).with_stack(3, 30), compare: [Ret, Rng]),
        sim_ai::case!(0x1df770, "a pair with no timer to take out", seed: empty, args: Args::none().with_reg(Reg::Ebx, 1).with_stack(0, 2), compare: [Ret]),
        sim_ai::case!(0x1df820, "a pair with no flagged timer", seed: empty, args: Args::none().with_stack(0, 1).with_stack(1, 2).with_stack(2, 0), compare: [Ret]),
        sim_ai::case!(0x1df950, "a pair with no timer to restart", seed: |f| timers(f, 0), args: Args::none().with_reg(Reg::Edi, 1).with_reg(Reg::Ebx, 2), compare: [Raw]),
        sim_ai::case!(0x1df950, "only the first flagged timer restarts", seed: |f| timers(f, 2), args: Args::none().with_reg(Reg::Edi, 1).with_reg(Reg::Ebx, 2), compare: [Raw]),
    ]
}
