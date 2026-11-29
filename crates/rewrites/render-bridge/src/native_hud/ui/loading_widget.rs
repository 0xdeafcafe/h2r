//! Screen 0xd1's per-tick update (vtable 0x45aea8 + 0x0c) and the
//! acknowledgement callback it passes to the cache-error dialog.

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;

const UPDATE_CHILDREN: u32 = 0x0022_e391;
const HAS_DIALOG: u32 = 0x0014_9296;
const SELECTED_LEVEL: u32 = 0x0014_8d61;
const CACHE_STATE: u32 = 0x0016_3b20;
const CLOSE: u32 = 0x0014_800c;
const PLAYER_MASK: u32 = 0x0019_01fc;
const SHOW_ERROR: u32 = 0x0019_b527;
const MUSIC_FADE_COMPLETE: u32 = 0x0014_a217;
const SEND_MESSAGE: u32 = 0x0022_e957;
const UPDATE_PROGRESS: u32 = points::UI_LOADING_PROGRESS.base;
const GET_RECT: u32 = 0x0022_e9c6;
const PROGRESS: u32 = 0x0050_9334;
const RESET_SESSIONS: [u32; 2] = [0x0005_9360, 0x0005_93a0];
const DISMISS: u32 = 0x0014_8044;
const RESET_USERS: u32 = 0x0019_06b4;
const RETURN_TO_MENU: u32 = 0x0018_f1c0;

async fn close(cx: &Cx, screen: u32) -> Result<(), EntryError> {
    // These are virtual calls: the slot getter can change the screen before
    // the window getter is fetched (0x2c54bd, 0x2c559f).
    let slot = cx.read(|m| m.u32(m.u32(screen)?.wrapping_add(0x54)))?;
    let slot = cx.call(GuestCall::new(slot).ecx(screen)).await?.eax;
    let window = cx.read(|m| m.u32(m.u32(screen)?.wrapping_add(0x50)))?;
    let window = cx.call(GuestCall::new(window).ecx(screen)).await?.eax;
    cx.call(GuestCall::new(CLOSE).eax(slot).ecx(window)).await?;
    Ok(())
}

// The 16-bit child rectangle at 0x2c5557 keeps its vertical edges and its
// width. Its new left edge is trunc(screen width * share) - width / 2.
// cvttss2si's indefinite integer has zero in its low 16 bits.
fn move_bar(mem: &mut dyn GuestMemory, child: u32, rect: u32, width: i16) -> Result<(), MemFault> {
    let scaled = f32::from(width) * mem.f32(PROGRESS)?;
    let x = if (-2_147_483_648.0..2_147_483_648.0).contains(&scaled) {
        scaled as i32 as u16
    } else {
        0
    };
    let left = x.wrapping_sub((width / 2) as u16);
    let span = mem.u16(rect + 6)?.wrapping_sub(mem.u16(rect + 2)?);
    mem.set_u16(rect + 2, left)?;
    mem.set_u16(rect + 6, left.wrapping_add(span))?;
    let mut bytes = [0; 8];
    mem.read(rect, &mut bytes)?;
    mem.write(child + 0x20, &bytes)
}

async fn update(cx: Cx) -> EntryResult {
    let screen = cx.entry().ecx;
    cx.call(GuestCall::new(UPDATE_CHILDREN).ecx(screen)).await?;
    if cx.read(|m| m.u8(screen + 0x42))? & 2 != 0 {
        return Ok(Ret::new(0, 0));
    }

    for kind in [0, 1, 3] {
        if cx.call(GuestCall::new(HAS_DIALOG).args([kind])).await?.eax as u8 != 0 {
            if cx.read(|m| m.u8(screen + 0x614))? == 0 {
                close(&cx, screen).await?;
                cx.write(|m| m.set_u8(screen + 0x614, 1))?;
            }
            return Ok(Ret::new(0, 0));
        }
    }
    if cx.read(|m| m.u32(screen + 0x610))? != 0 {
        return Ok(Ret::new(0, 0));
    }

    let level = cx.call(GuestCall::new(SELECTED_LEVEL)).await?.eax;
    let path = if level == 0 { 0 } else { level.wrapping_add(8) };
    let state = if path == 0 {
        3
    } else {
        cx.call(GuestCall::new(CACHE_STATE).eax(path)).await?.eax
    };
    match state {
        2 => {
            if cx.call(GuestCall::new(MUSIC_FADE_COMPLETE)).await?.eax as u8 != 0 {
                let finished = cx.read(|m| -> Result<bool, MemFault> {
                    let distance =
                        (f64::from(m.f32(PROGRESS)?) - f64::from(m.f32(0x0045_dbc0)?)).abs();
                    Ok(f64::from(m.f32(0x0045_dbdc)?) > distance)
                })?;
                if finished {
                    cx.call(GuestCall::new(points::CAMPAIGN_START.base)).await?;
                    cx.call(GuestCall::new(SEND_MESSAGE).ecx(screen).args([3]))
                        .await?;
                }
            }
        }
        3 => {
            if cx.read(|m| m.u8(screen + 0x614))? == 0 {
                close(&cx, screen).await?;
                let mask = cx.call(GuestCall::new(PLAYER_MASK)).await?.eax;
                cx.call(GuestCall::new(SHOW_ERROR).args([
                    1,
                    0x22,
                    4,
                    mask,
                    points::UI_LOADING_ERROR_ACK.base,
                    0,
                ]))
                .await?;
                cx.write(|m| m.set_u8(screen + 0x614, 1))?;
            }
        }
        _ => {
            super::super::loading_lifecycle::request_cache(&cx, path, 1).await?;
        }
    }
    if path != 0 {
        cx.call(GuestCall::new(UPDATE_PROGRESS).args([path]))
            .await?;
    }
    let width = cx.read(|m| -> Result<i16, MemFault> {
        Ok(m.u16(screen + 0x26)?.wrapping_sub(m.u16(screen + 0x22)?) as i16)
    })?;
    let child = cx
        .call(
            GuestCall::new(points::ITEM_TEXT.base)
                .ecx(screen)
                .args([8, 1, 0]),
        )
        .await?
        .eax;
    if child != 0 {
        // [ebp-0xc], live across the shared widget-bounds call.
        let rect = cx.entry().esp.wrapping_sub(0x10);
        cx.call(GuestCall::new(GET_RECT).reserve(0x10).ecx(child).eax(rect))
            .await?;
        cx.write(|m| move_bar(m, child, rect, width))?;
    }
    Ok(Ret::new(0, 0))
}

async fn acknowledge(cx: Cx) -> EntryResult {
    for session in RESET_SESSIONS {
        cx.call(GuestCall::new(session).args([1])).await?;
    }
    if cx
        .call(GuestCall::new(DISMISS).eax(4).ecx(5).args([0x0b]))
        .await?
        .eax as u8
        == 0
    {
        cx.call(GuestCall::new(RESET_USERS)).await?;
        cx.call(GuestCall::new(RETURN_TO_MENU).args([0])).await?;
    }
    Ok(Ret::new(1, 4))
}

pub(super) fn place(b: &mut hooks::Builder) {
    b.raw()
        .implement_async(
            &points::UI_LOADING_WIDGET_UPDATE,
            "update campaign loading widget",
            |cx| Box::pin(update(cx)),
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::UI_LOADING_ERROR_ACK,
            "acknowledge campaign loading error",
            |cx| Box::pin(acknowledge(cx)),
        )
        .replaces_guest();
    b.calls_guest_slice(&[
        UPDATE_CHILDREN,
        HAS_DIALOG,
        SELECTED_LEVEL,
        CACHE_STATE,
        CLOSE,
        PLAYER_MASK,
        SHOW_ERROR,
        MUSIC_FADE_COMPLETE,
        SEND_MESSAGE,
        GET_RECT,
        RESET_SESSIONS[0],
        RESET_SESSIONS[1],
        DISMISS,
        RESET_USERS,
        RETURN_TO_MENU,
        // The two slot and window getters in screen 0xd1's retail vtable.
        0x0023_0130,
        0x0023_012c,
    ]);
    b.calls_guest(&points::UI_LOADING_PROGRESS);
    b.calls_guest(&points::ITEM_TEXT);
    b.calls_guest(&points::CAMPAIGN_START);
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{Regs, testing};
    use guest_layout::testing::FakeGuest;

    const SCREEN: u32 = 0x5000;
    const CHILD: u32 = 0x6600;
    const STACK: u32 = 0x9000;
    const PATH: u32 = 0x7308;

    fn tick(state: u32, share: f32, dialog: bool, posted: bool) -> testing::Run {
        let mut m = FakeGuest::new();
        let table = 0x6200;
        m.put_u32(SCREEN, table)
            .put_u8(SCREEN + 0x614, u8::from(posted))
            .put_u16(SCREEN + 0x22, (-160i16) as u16)
            .put_u16(SCREEN + 0x26, 160)
            .put_u32(table + 0x50, 0x23012c)
            .put_u32(table + 0x54, 0x230130)
            .put_u32(CHILD + 0x20, 0)
            .put_f32(PROGRESS, share)
            .put_f32(0x0045_dbc0, 1.0)
            .put_f32(0x0045_dbdc, 0.0001)
            .map(STACK - 0x100, 0x200);
        let regs = Regs {
            ecx: SCREEN,
            esp: STACK,
            ..Default::default()
        };
        testing::run(&|cx| Box::pin(update(cx)), m, regs, |call, mem| {
            let eax = match call.target {
                HAS_DIALOG => u32::from(dialog && call.args == [1]),
                SELECTED_LEVEL => PATH - 8,
                CACHE_STATE => {
                    assert_eq!(call.eax, Some(PATH));
                    state
                }
                // The nonblocking cache-priority request's initial state
                // check observes the map becoming ready before a write.
                pc if pc == points::MAP_STATUS.base => {
                    assert_eq!(call.eax, Some(PATH));
                    3
                }
                MUSIC_FADE_COMPLETE => 1,
                UPDATE_PROGRESS => {
                    assert_eq!(call.args, [PATH]);
                    0
                }
                0x230130 => 4,
                0x23012c => 5,
                CLOSE => {
                    assert_eq!((call.eax, call.ecx), (Some(4), Some(5)));
                    0
                }
                PLAYER_MASK => 2,
                SHOW_ERROR => {
                    assert_eq!(
                        call.args,
                        [1, 0x22, 4, 2, points::UI_LOADING_ERROR_ACK.base, 0]
                    );
                    0
                }
                pc if pc == points::ITEM_TEXT.base => {
                    assert_eq!(call.args, [8, 1, 0]);
                    CHILD
                }
                GET_RECT => {
                    assert_eq!(call.ecx, Some(CHILD));
                    let rect = call.eax.unwrap();
                    mem.set_u32(rect, 0x0014_000a).unwrap();
                    mem.set_u32(rect + 4, 0x0028_001e).unwrap();
                    0
                }
                _ => 0,
            };
            Regs {
                eax,
                ..Default::default()
            }
        })
    }

    #[test]
    fn cache_request_and_ready_handoff_precede_progress_and_bar_layout() {
        for (state, share, expected) in [
            (0, 0.25, vec![points::MAP_STATUS.base]),
            (2, 0.5, vec![MUSIC_FADE_COMPLETE]),
            (
                2,
                1.0,
                vec![MUSIC_FADE_COMPLETE, points::CAMPAIGN_START.base, SEND_MESSAGE],
            ),
        ] {
            let run = tick(state, share, false, false);
            assert_eq!(run.result, Ok(Ret::new(0, 0)));
            let calls: Vec<_> = run.calls.iter().map(|c| c.target).collect();
            let mut wanted = vec![
                UPDATE_CHILDREN,
                HAS_DIALOG,
                HAS_DIALOG,
                HAS_DIALOG,
                SELECTED_LEVEL,
                CACHE_STATE,
            ];
            wanted.extend(expected);
            wanted.extend([UPDATE_PROGRESS, points::ITEM_TEXT.base, GET_RECT]);
            assert_eq!(calls, wanted);
            let left = (320.0 * share) as i16 - 160;
            assert_eq!(run.guest.u16(CHILD + 0x20).unwrap(), 10);
            assert_eq!(run.guest.u16(CHILD + 0x22).unwrap() as i16, left);
            assert_eq!(run.guest.u16(CHILD + 0x24).unwrap(), 30);
            assert_eq!(run.guest.u16(CHILD + 0x26).unwrap() as i16, left + 20);
        }
    }

    #[test]
    fn a_conflicting_dialog_closes_once_and_a_failed_cache_posts_its_error_once() {
        let run = tick(3, 0.0, true, false);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(
            run.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
            [
                UPDATE_CHILDREN,
                HAS_DIALOG,
                HAS_DIALOG,
                0x230130,
                0x23012c,
                CLOSE
            ]
        );
        assert_eq!(run.guest.u8(SCREEN + 0x614).unwrap(), 1);
        for posted in [false, true] {
            let run = tick(3, 0.0, false, posted);
            assert_eq!(run.result, Ok(Ret::new(0, 0)));
            assert_eq!(run.calls.iter().any(|c| c.target == SHOW_ERROR), !posted);
            assert_eq!(run.guest.u8(SCREEN + 0x614).unwrap(), 1);
        }
    }

    #[test]
    fn cache_error_acknowledgement_resets_the_menu_when_dismiss_fails() {
        for dismissed in [false, true] {
            let run = testing::run(
                &|cx| Box::pin(acknowledge(cx)),
                FakeGuest::new(),
                Regs::default(),
                |call, _| {
                    if call.target == DISMISS {
                        assert_eq!((call.eax, call.ecx), (Some(4), Some(5)));
                        assert_eq!(call.args, [0x0b]);
                    }
                    Regs {
                        eax: u32::from(dismissed),
                        ..Default::default()
                    }
                },
            );
            assert_eq!(run.result, Ok(Ret::new(1, 4)));
            let mut wanted = RESET_SESSIONS.to_vec();
            wanted.push(DISMISS);
            if !dismissed {
                wanted.extend([RESET_USERS, RETURN_TO_MENU]);
            }
            assert_eq!(
                run.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
                wanted
            );
        }
    }
}
