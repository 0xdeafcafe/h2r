//! Campaign loading screen 0xd1, vtable 0x45aea8. The common screen and
//! child-widget services own the channel, tag lookup and pane construction.

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use sim_bridge::sim_sound::clock::system_time;

const BASE_CONSTRUCT: u32 = 0x0022_f5ca;
const SCREEN_DEFINITION: u32 = 0x0014_80ff;
const BUILD_PANE: u32 = 0x0022_f8df;
const CLOSE_CHILDREN: u32 = 0x0022_e335;
const FREE_CHILDREN: u32 = 0x0022_e34b;
const OPEN_CHILDREN: u32 = 0x0022_e315;
const SELECTED_PATH: u32 = 0x0014_8d73;
const CACHE_STATE: u32 = 0x0016_3b20;
const ACTIVE_PRIORITY: u32 = 0x0021_3e30;
const WAITING_PRIORITY: u32 = 0x0021_3e90;
const QUEUE_REQUEST: u32 = 0x0021_3d20;
const VTABLE: u32 = 0x0045_aea8;
const PROGRESS: u32 = 0x0050_9334;

// 0x163890, the two nonblocking priorities requested by screen 0xd1.
pub(crate) async fn request_cache(cx: &Cx, path: u32, priority: i32) -> Result<(), EntryError> {
    let state = cx
        .call(GuestCall::new(points::MAP_STATUS.base).eax(path))
        .await?
        .eax;
    if matches!(state, 3 | 4) {
        return Ok(());
    }
    let mut current = cx
        .call(GuestCall::new(ACTIVE_PRIORITY).eax(path))
        .await?
        .eax as i32;
    if current == -1 {
        current = cx
            .call(GuestCall::new(WAITING_PRIORITY).eax(path))
            .await?
            .eax as i32;
    }
    if current < priority {
        cx.call(
            GuestCall::new(QUEUE_REQUEST)
                .eax(path)
                .args([priority as u32]),
        )
        .await?;
    }
    Ok(())
}

async fn construct(
    cx: &Cx,
    screen: u32,
    window: u32,
    slot: u32,
    mask: u32,
) -> Result<(), EntryError> {
    cx.call(
        GuestCall::new(BASE_CONSTRUCT)
            .edi(screen)
            .args([0xd1, window, slot, mask]),
    )
    .await?;
    cx.write(|m| {
        m.set_u32(screen + 0x610, 0)?;
        m.set_u32(screen, VTABLE)?;
        m.set_u8(screen + 0x614, 0)
    })?;
    Ok(())
}

async fn load(cx: Cx) -> EntryResult {
    let screen = cx
        .call(GuestCall::new(points::UI_ALLOC.base).args([0x618]))
        .await?
        .eax;
    let request = cx.arg(0)?;
    if screen != 0 {
        let (window, slot, mask) = cx.read(|m| -> Result<_, MemFault> {
            Ok((
                m.u32(request + 4)?,
                m.u32(request + 8)?,
                u32::from(m.u16(request + 2)?),
            ))
        })?;
        construct(&cx, screen, window, slot, mask).await?;
    }
    // The store at 0x2b1493 is unconditional, including the allocator's
    // failure path. Propagate the guest memory fault there.
    cx.write(|m| m.set_u8(screen + 0x6c, 1))?;
    cx.call(
        GuestCall::new(points::SCREEN_PUSH.base)
            .edi(screen)
            .ebx(request),
    )
    .await?;
    Ok(Ret::new(screen, 4))
}

// Vtable +0x48. Screen 0xd1 builds its pane through the normal screen
// service, then closes and unlinks all the children before starting the draw.
async fn init(cx: Cx) -> EntryResult {
    let screen = cx.entry().ecx;
    let id = cx.read(|m| m.u32(screen + 0x70))?;
    let tag = cx
        .call(GuestCall::new(SCREEN_DEFINITION).esi(id))
        .await?
        .eax;
    let pane = cx.entry().esp.wrapping_sub(0x70);
    cx.write(|m| {
        m.write(pane, &[0; 0x6c])?;
        m.set_u32(pane + 4, 1)?;
        m.set_u32(pane + 0x68, tag)
    })?;
    cx.call(
        GuestCall::new(BUILD_PANE)
            .ecx(screen)
            .eax(pane)
            .reserve(0x70),
    )
    .await?;
    cx.call(GuestCall::new(CLOSE_CHILDREN).ecx(screen)).await?;
    cx.call(GuestCall::new(FREE_CHILDREN).ecx(screen)).await?;
    cx.write(|m| {
        m.set_f32(PROGRESS - 4, -1.0)?;
        m.set_f32(PROGRESS, 0.0)?;
        let stamp = system_time(m)?;
        m.set_u32(PROGRESS + 4, stamp)
    })?;
    cx.call(GuestCall::new(points::UI_LOADING_START.base).ecx(PROGRESS))
        .await?;
    let ret = cx.call(GuestCall::new(OPEN_CHILDREN).ecx(screen)).await?;
    Ok(Ret::new(ret.eax, 4))
}

// Vtable +8. Only an interrupted load whose map is pending queues the
// background-priority copy. Both paths close the loading renderer.
async fn dispose(cx: Cx) -> EntryResult {
    let screen = cx.entry().ecx;
    if cx.read(|m| m.u32(screen + 0x610))? == 0 {
        let path = cx.call(GuestCall::new(SELECTED_PATH)).await?.eax;
        if path != 0 && cx.call(GuestCall::new(CACHE_STATE).eax(path)).await?.eax == 1 {
            request_cache(&cx, path, 0).await?;
        }
    }
    cx.call(GuestCall::new(CLOSE_CHILDREN).ecx(screen)).await?;
    let ret = cx
        .call(GuestCall::new(points::UI_LOADING_CLOSE.base))
        .await?;
    Ok(Ret::new(ret.eax, 0))
}

pub(super) fn place(b: &mut hooks::Builder) {
    b.calls_guest_slice(&[
        points::UI_ALLOC.base,
        points::SCREEN_PUSH.base,
        BASE_CONSTRUCT,
        SCREEN_DEFINITION,
        BUILD_PANE,
        CLOSE_CHILDREN,
        FREE_CHILDREN,
        OPEN_CHILDREN,
        SELECTED_PATH,
        CACHE_STATE,
        points::MAP_STATUS.base,
        ACTIVE_PRIORITY,
        WAITING_PRIORITY,
        QUEUE_REQUEST,
        points::UI_LOADING_START.base,
        points::UI_LOADING_CLOSE.base,
    ]);
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_LOAD,
            "allocate campaign loading widget",
            |cx| Box::pin(load(cx)),
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_CONSTRUCT,
            "construct campaign loading widget",
            |cx| {
                Box::pin(async move {
                    let screen = cx.entry().eax;
                    construct(&cx, screen, cx.arg(0)?, cx.arg(1)?, cx.arg(2)?).await?;
                    Ok(Ret::new(screen, 12))
                })
            },
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_LOADER,
            "campaign loading widget loader address",
            |_| Box::pin(async { Ok(Ret::new(points::UI_LOADING_WIDGET_LOAD.base, 0)) }),
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_INIT,
            "open campaign loading widget",
            |cx| Box::pin(init(cx)),
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_DISPOSE,
            "dispose campaign loading widget",
            |cx| Box::pin(dispose(cx)),
        )
        .replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::GuestMemory;
    use guest_layout::entry::{Regs, testing::run};
    use guest_layout::testing::FakeGuest;

    const SCREEN: u32 = 0x3000;
    const REQUEST: u32 = 0x4400;
    const STACK: u32 = 0x6000;

    fn registers() -> Regs {
        Regs {
            esp: STACK,
            ecx: SCREEN,
            ..Regs::default()
        }
    }

    fn returns(eax: u32) -> Regs {
        Regs {
            eax,
            ..Regs::default()
        }
    }

    #[test]
    fn loader_builds_screen_d1_from_the_request_before_queueing() {
        let mut m = FakeGuest::new();
        m.put_u32(STACK + 4, REQUEST)
            .put_u32(REQUEST, 0xff80_0000)
            .put_u32(REQUEST + 4, 5)
            .put_u32(REQUEST + 8, 4)
            .put(SCREEN, &[0xcd; 0x618]);
        let got = run(&|cx| Box::pin(load(cx)), m, registers(), |call, m| {
            if call.target == points::SCREEN_PUSH.base {
                assert_eq!(m.u32(SCREEN).unwrap(), VTABLE);
                assert_eq!(m.u32(SCREEN + 0x610).unwrap(), 0);
                assert_eq!(m.u32(SCREEN + 0x614).unwrap(), 0xcdcd_cd00);
                assert_eq!(m.u8(SCREEN + 0x6c).unwrap(), 1);
            }
            returns(if call.target == points::UI_ALLOC.base {
                SCREEN
            } else {
                0
            })
        });
        assert_eq!(got.result, Ok(Ret::new(SCREEN, 4)));
        assert_eq!(
            got.calls,
            [
                GuestCall::new(points::UI_ALLOC.base).args([0x618]),
                GuestCall::new(BASE_CONSTRUCT)
                    .edi(SCREEN)
                    .args([0xd1, 5, 4, 0xff80]),
                GuestCall::new(points::SCREEN_PUSH.base)
                    .edi(SCREEN)
                    .ebx(REQUEST),
            ]
        );
    }

    #[test]
    fn pane_lives_through_construction_then_open_samples_the_tick_count() {
        let mut m = FakeGuest::new();
        m.put_u32(SCREEN + 0x70, 0xd1)
            .put_u32(sim_bridge::sim_sound::clock::TICK_COUNT_IMPORT, 0x4000)
            .put_u32(0x4000, 1234)
            .put(STACK - 0x80, &[0xcc; 0x80])
            .put(PROGRESS - 4, &[0xcc; 12]);
        let pane = STACK - 0x70;
        let got = run(&|cx| Box::pin(init(cx)), m, registers(), |call, m| {
            if call.target == BUILD_PANE {
                let mut expected = [0; 0x6c];
                expected[4] = 1;
                expected[0x68..].copy_from_slice(&0xee00_0020_u32.to_le_bytes());
                let mut actual = [0; 0x6c];
                m.read(pane, &mut actual).unwrap();
                assert_eq!(actual, expected);
            }
            if call.target == points::UI_LOADING_START.base {
                assert_eq!(m.f32(PROGRESS - 4).unwrap(), -1.0);
                assert_eq!(m.f32(PROGRESS).unwrap(), 0.0);
                assert_eq!(m.u32(PROGRESS + 4).unwrap(), 1234);
            }
            returns(if call.target == SCREEN_DEFINITION {
                0xee00_0020
            } else {
                0
            })
        });
        assert_eq!(got.result, Ok(Ret::new(0, 4)));
        assert_eq!(
            got.calls,
            [
                GuestCall::new(SCREEN_DEFINITION).esi(0xd1),
                GuestCall::new(BUILD_PANE)
                    .ecx(SCREEN)
                    .eax(pane)
                    .reserve(0x70),
                GuestCall::new(CLOSE_CHILDREN).ecx(SCREEN),
                GuestCall::new(FREE_CHILDREN).ecx(SCREEN),
                GuestCall::new(points::UI_LOADING_START.base).ecx(PROGRESS),
                GuestCall::new(OPEN_CHILDREN).ecx(SCREEN),
            ]
        );
    }

    #[test]
    fn close_disposes_children_and_a_cancelled_pending_map_can_queue_priority_zero() {
        let path = 0x8000;
        for finished in [0, 1] {
            let mut m = FakeGuest::new();
            m.put_u32(SCREEN + 0x610, finished);
            let got = run(&|cx| Box::pin(dispose(cx)), m, registers(), |call, _| {
                returns(match call.target {
                    SELECTED_PATH => path,
                    at if at == CACHE_STATE || at == points::MAP_STATUS.base => 1,
                    ACTIVE_PRIORITY | WAITING_PRIORITY => u32::MAX,
                    _ => 0,
                })
            });
            let mut expected = vec![];
            if finished == 0 {
                expected.extend([
                    GuestCall::new(SELECTED_PATH),
                    GuestCall::new(CACHE_STATE).eax(path),
                    GuestCall::new(points::MAP_STATUS.base).eax(path),
                    GuestCall::new(ACTIVE_PRIORITY).eax(path),
                    GuestCall::new(WAITING_PRIORITY).eax(path),
                    GuestCall::new(QUEUE_REQUEST).eax(path).args([0]),
                ]);
            }
            expected.extend([
                GuestCall::new(CLOSE_CHILDREN).ecx(SCREEN),
                GuestCall::new(points::UI_LOADING_CLOSE.base),
            ]);
            assert_eq!(got.calls, expected);
            assert_eq!(got.result, Ok(Ret::new(0, 0)));
        }
    }
}
