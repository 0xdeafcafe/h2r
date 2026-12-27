//! Differential fixture for checking solver support against the original call frame.
use super::*;
use super::alloc::View;
use sim_havok::island_solve::{self as island, Args};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::Journal;
use std::collections::BTreeMap;

fn model(c: &CpuAbi, g: &Guest) -> std::result::Result<(BTreeMap<u32, u32>, u32), island::Fallback> {
    let view = View(g);
    let mut j = Journal::new(&view);
    let args = Args::read(&j, c.esp).ok_or(island::Fallback::Memory)?;
    let fpu = Fpu { mxcsr: c.mxcsr, control: c.x87.control };
    let eax = island::solve(&mut j, &args, fpu)?;
    Ok((j.finish(), eax))
}

/// Whether the model answers this island. A decline is counted.
pub fn supported(c: &CpuAbi, g: &Guest) -> bool {
    if !world::monitor_off(g) {
        return false;
    }
    let reason = match model(c, g) {
        Ok((writes, _)) => {
            if writes.keys().all(|a| g.check(*a, 4, runtime::guest::Access::Write, 1).is_ok()) {
                return true;
            }
            island::Fallback::Memory
        }
        Err(reason) => reason,
    };
    island::count(reason);
    false
}
