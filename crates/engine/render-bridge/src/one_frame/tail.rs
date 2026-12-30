//! The freeze frame after the final view, while the frame is still open.

use guest_layout::memory::{GuestMemory, MemFault};
use runtime::CpuAbi;

use crate::{fade_record, frame_tail};

pub(super) fn finish(mem: &mut dyn GuestMemory, cpu: &mut CpuAbi) -> Result<(), MemFault> {
    cpu.eax = 0;
    let record = fade_record::update(mem, cpu)
        .unwrap_or_else(|cause| panic!("one_frame: freeze-frame fade record: {cause}"));
    if frame_tail::read(mem, record)?.is_none() {
        return Ok(());
    }
    let setup = frame_tail::setup(mem)
        .unwrap_or_else(|cause| panic!("one_frame: freeze-frame composite: {cause}"));
    // A game with no picture of its own (a match host, a check without a
    // window) registers no host: the hold draws as nothing, as its fade does.
    let Some(host) = frame_tail::host() else {
        crate::gap::once("freeze frame: no overlay host");
        return Ok(());
    };
    frame_tail::finish(mem, host.as_ref(), &setup, record)?;
    Ok(())
}
