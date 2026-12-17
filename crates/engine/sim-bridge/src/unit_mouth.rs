//! The unit mouth (`0x18c6a0`) as the sound owners call it: the
//! port over guest memory ([`crate::sim_sound::mouth`]), with the
//! resource cache's touch (`0x12de70`) made by the guest when its answer
//! needs I/O (docs/engine/sim-sound/sound-instances.md, "Owners").

use guest_layout::entry::{Cx, EntryError, GuestCall};
use crate::sim_sound::mouth::{self, CACHE_TOUCH, Call, TOUCH_FLAGS};

pub const GUEST_CALLS: &[u32] = &[CACHE_TOUCH];

/// `0x18c6a0(args)`: the unit's mouth for one tick of its line.
pub async fn run(cx: &Cx, args: [u32; 6]) -> Result<(), EntryError> {
    let call = Call::from_args(args);
    let Some(pending) = cx.write(|m| mouth::run(m, &call))? else {
        return Ok(());
    };
    let regs = cx
        .call(
            GuestCall::new(CACHE_TOUCH)
                // 0x18c77a..0x18c78a keeps the extra-info row in ebx
                // while passing its embedded resource in ecx.
                .ebx(pending.extra)
                .ecx(pending.resource())
                .eax(TOUCH_FLAGS),
        )
        .await?;
    cx.write(|m| mouth::finish(m, &call, &pending, regs.eax & 0xff != 0))?;
    Ok(())
}
