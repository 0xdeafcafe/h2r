//! The late pass's light flares (`0x0002c340`, which the scene passes call
//! at `0x0002c15f`, after the second fog's fans; docs/graphics/d3d-visibility.md,
//! "Lens flares"). The native views cut the scene passes, so nothing
//! submitted a light's lens flare or light volume, or the sky's flares: a
//! weapon's charge glow (the plasma pistol's `overcharge` and
//! `overcharge_fp` lights, whose `lens` is the glowing ball at the
//! muzzle) never drew.
//!
//! With AL set (the scene passes' third argument, [`super::late::gate`])
//! `0x0002c340` walks the main view's visible-light list `[0x00547f98]`
//! (`0x00163cd0` with ebx `0xffff`, which calls back for every entry) with
//! the callback `0x000c3340(light, 0xffff)`, then tail-jumps to the sky's
//! flares `0x0003eec0`. The callback submits the light's `lens` (`ligh
//! +0x94`) at its marker through `0x0002dba0` (a weapon's light at the
//! first-person model's marker, `0x001662a1`) and queues its light volume
//! (`ligh +0xa0`) through `0x00042850`. The list is the Rust gather's
//! ([`crate::native_lights::visible_handles`], equal to the guest's append
//! order); `0x00163cd0` and the list are not made in guest memory. Both
//! guest bodies run as they are.

use guest_layout::entry::{Cx, EntryError, GuestCall};

/// A light's flare and light volume submit `0x000c3340`: stack
/// `(light, 0xffff)`, `ret 8`.
pub const LIGHT_SUBMIT: u32 = 0x000c_3340;
/// The second word `0x00163cd0` passes every callback (`0x0002c351`).
const ANY: u32 = 0xffff;
/// The sky's flares `0x0003eec0`: no arguments, `ret`.
pub const SKY_SUBMIT: u32 = 0x0003_eec0;
const RESERVE: u32 = 0x80;

/// Image entries [`submit`] calls.
pub const GUEST_CALLS: &[u32] = &[LIGHT_SUBMIT, SKY_SUBMIT];

/// What `0x0002c340` does for the view whose visible lights are `lights`.
pub(super) async fn submit(cx: &Cx, lights: &[u32]) -> Result<(), EntryError> {
    for &light in lights {
        cx.call(GuestCall::new(LIGHT_SUBMIT).args([light, ANY]).reserve(RESERVE)).await?;
    }
    cx.call(GuestCall::new(SKY_SUBMIT).reserve(RESERVE)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;

    #[test]
    fn each_visible_light_is_submitted_in_list_order_then_the_skys_flares() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000);
        let lights = [0xe001_0004, 0xe002_0001, 0xe003_0007];
        let body = move |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                submit(&cx, &lights).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let calls: Vec<_> = run.calls.iter().map(|c| (c.target, c.args.clone())).collect();
        assert_eq!(
            calls,
            [
                (LIGHT_SUBMIT, vec![0xe001_0004, ANY]),
                (LIGHT_SUBMIT, vec![0xe002_0001, ANY]),
                (LIGHT_SUBMIT, vec![0xe003_0007, ANY]),
                (SKY_SUBMIT, vec![]),
            ]
        );
    }

    #[test]
    fn a_view_with_no_visible_light_still_submits_the_skys_flares() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000);
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                submit(&cx, &[]).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.calls.iter().map(|c| c.target).collect::<Vec<_>>(), [SKY_SUBMIT]);
    }
}
