//! Differential cases for `targeting`.

use sim_ai::case::Case;
use sim_ai::entry::{Args, Reg, Slot};

pub fn cases() -> Vec<Case> {
    let one = f32::to_bits(1.0);
    vec![
        sim_ai::case!(0x264260, "facing straight at", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[f32::to_bits(-1.0), 0, 0]).with_stack(0, one), compare: [Ret]),
        sim_ai::case!(0x264260, "across", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[0, one, 0]).with_stack(0, f32::to_bits(2.0)), compare: [Ret]),
        sim_ai::case!(0x264260, "away", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[one, 0, 0]).with_stack(0, one), compare: [Ret]),
    ]
}
