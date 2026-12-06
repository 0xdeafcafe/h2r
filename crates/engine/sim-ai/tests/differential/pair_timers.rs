//! Differential cases for `pair_timers` (lane 8): each function on a pair of teams with no timer, the
//! table's empty case. No function of the module has an `ENTRIES` row yet, so the harness skips the cases
//! until the hooks lane adds them; the timers table is the guest's own data (`[0x4f55ec]`), which the
//! harness's image supplies empty.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};

/// Nothing seeded: the campaign, no timers.
fn empty(_: &mut Fixture) {}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1df640, "a pair no matrix bit joins", seed: empty, args: Args::none().with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, 2), compare: [Ret]),
        sim_ai::case!(0x1df6c0, "a first timer for a pair", seed: empty, args: Args::none().with_reg(Reg::Edi, 1).with_reg(Reg::Ebx, 2).with_stack(0, 1).with_stack(1, 1).with_stack(2, 3).with_stack(3, 30), compare: [Ret, Rng]),
        sim_ai::case!(0x1df770, "a pair with no timer to take out", seed: empty, args: Args::none().with_reg(Reg::Ebx, 1).with_stack(0, 2), compare: [Ret]),
        sim_ai::case!(0x1df820, "a pair with no flagged timer", seed: empty, args: Args::none().with_stack(0, 1).with_stack(1, 2).with_stack(2, 0), compare: [Ret]),
        sim_ai::case!(0x1df950, "a pair with no timer to restart", seed: empty, args: Args::none().with_reg(Reg::Edi, 1).with_reg(Reg::Ebx, 2), compare: [Ret]),
    ]
}
