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
const GET_RECT: u32 = 0x0022_e9c6;
const PROGRESS: u32 = 0x0050_9334;
const RESET_SESSIONS: [u32; 2] = [0x0005_9360, 0x0005_93a0];
const DISMISS: u32 = 0x0014_8044;
const RESET_USERS: u32 = 0x0019_06b4;
const RETURN_TO_MENU: u32 = 0x0018_f1c0;

/// The getters in screen 0xd1's vtable slots `+0x54` and `+0x50`: the
/// user at `+0x78` and the channel at `+0x74` (as `ui_overlay::list`
/// reads them).
const SLOT_GETTER: u32 = 0x0023_0130;
const WINDOW_GETTER: u32 = 0x0023_012c;

/// The screen's slot and window, as the two virtual calls at `0x2c54bd`
/// and `0x2c559f` return them. The vtable is retail's 0x45aea8, which the
/// constructor writes; a slot holding another body is a broken image.
fn slot_and_window(mem: &dyn GuestMemory, screen: u32) -> Result<(u32, u32), MemFault> {
    let vtable = mem.u32(screen)?;
    let (slot, window) = (mem.u32(vtable.wrapping_add(0x54))?, mem.u32(vtable.wrapping_add(0x50))?);
    assert!(
        slot == SLOT_GETTER && window == WINDOW_GETTER,
        "loading: screen {screen:#x}'s vtable {vtable:#x} holds getters {slot:#x}, {window:#x}, not 0x230130, 0x23012c"
    );
    Ok((mem.u32(screen + 0x78)?, mem.u32(screen + 0x74)?))
}

async fn close(cx: &Cx, screen: u32) -> Result<(), EntryError> {
    let (slot, window) = cx.read(|m| slot_and_window(m, screen))?;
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

async fn selected_cache(cx: &Cx) -> Result<(u32, u32), EntryError> {
    let level = cx.call(GuestCall::new(SELECTED_LEVEL)).await?.eax;
    let path = if level == 0 { 0 } else { level.wrapping_add(8) };
    let state = if path == 0 {
        3
    } else {
        cx.call(GuestCall::new(CACHE_STATE).eax(path)).await?.eax
    };
    Ok((path, state))
}

// 0x235c4a, selected by the menu music controller for screen 0xd1.
async fn update_music(cx: Cx) -> EntryResult {
    use super::super::loading_progress::{fade_estimate, fast_fade, hastened_stop};

    let flag = cx.entry().edi.wrapping_add(8);
    let fast = fast_fade();
    let (path, state) = selected_cache(&cx).await?;
    let (eax, value) = match state {
        0 | 3 => (0, Some(1)),
        2 => (0, Some(0)),
        1 => {
            let (remaining, duration) = cx.read(|m| fade_estimate(m, path, fast))?;
            (remaining as u32, (remaining <= duration).then_some(0))
        }
        _ => (state.wrapping_sub(3), None),
    };
    if let Some(value) = value {
        cx.write(|m| m.set_u32(flag, value))?;
    }
    if fast && value == Some(0) {
        // `load.fast-fade`: the controller's stop of the menu music
        // (0x235b82, 0x18a5e0) fades over the paced length, not the
        // track's own fade-out (5 s on the main menu's).
        cx.write(|m| -> Result<(), MemFault> {
            if let Some((tag, ms)) = hastened_stop(m, true)? {
                sim_bridge::sim_sound::entries::hasten_loop_stop(m, tag, ms);
            }
            Ok(())
        })?;
    }
    Ok(Ret::new(eax, 0))
}

/// 0x14a217 (0x235cbf on the controller at 0x54e7e0) as retail calls it,
/// or with `load.fast-fade` its body at the short fade length.
async fn music_fade_complete(cx: &Cx) -> Result<bool, EntryError> {
    use super::super::loading_progress::{fade_complete, fast_fade};

    if fast_fade() {
        return Ok(cx.read(|m| fade_complete(m, true))?);
    }
    Ok(cx.call(GuestCall::new(MUSIC_FADE_COMPLETE)).await?.eax as u8 != 0)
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

    let (path, state) = selected_cache(&cx).await?;
    match state {
        2 => {
            if music_fade_complete(&cx).await? {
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
            super::request_cache(&cx, path, 1).await?;
        }
    }
    if path != 0 {
        // Our own Rust (0x2c52e7); the XMM0 return is unused here.
        cx.write(|m| {
            let fast = super::super::loading_progress::fast_fade();
            super::super::loading_progress::advance(m, path, fast)
        })?;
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
            &points::UI_LOADING_MUSIC,
            "update campaign loading music",
            |cx| Box::pin(update_music(cx)),
        )
        .replaces_guest();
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
    ]);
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

    #[test]
    fn music_writes_the_supplied_controller_at_the_retail_cache_threshold() {
        use engine::map_status;

        const MUSIC: u32 = 0x71000;
        for (level, state, weight, span, eax, flag) in [
            (0, 0, 0.0, 0, 0, 1),
            (PATH - 8, 0, 0.0, 0, 0, 1),
            (PATH - 8, 1, 3.99, 0, 0, 0),
            (PATH - 8, 1, 3.99, -1, 0, 0x77),
            (PATH - 8, 1, 4.0, 999, 1000, 0x77),
            (PATH - 8, 1, 4.0, 1000, 1000, 0),
            (PATH - 8, 2, 0.0, 0, 0, 0),
            (PATH - 8, 3, 0.0, 0, 0, 1),
            (PATH - 8, 9, 0.0, 0, 6, 0x77),
        ] {
            let mut m = FakeGuest::new();
            m.put_u32(MUSIC + 8, 0x77);
            if state == 1 {
                // Pending files contribute zero towards the map's weight.
                // Select the campaign wigl through the same matg as progress.
                m.put_u32(0x004e_0350, 0x1100)
                    .put_u32(0x004e_034c, 0x2000)
                    .put_u32(0x2110, 1)
                    .put_u32(0x2114, 0x3000)
                    .put_u32(0x308c, 3)
                    .put_u32(0x004e_3b44, 0x4000)
                    .put_u32(0x4038, 0x5000)
                    .put_u32(0x5004, 4)
                    .put_u32(0x4048, 0x6000)
                    .put_u32(0x61c0, span as u32)
                    .put_u32(map_status::LOCALE, 0)
                    .map(
                        map_status::SLOT_PATHS,
                        map_status::SLOTS * map_status::SLOT_STRIDE,
                    )
                    .map(map_status::REQUESTS, map_status::REQUEST_BYTES as u32)
                    .map(map_status::QUEUE, map_status::QUEUE_BYTES as u32)
                    .put(PATH, b"levels\\mission\0")
                    .put(0x1000, b"shared\0")
                    .put_f32(0x0045_e31c, weight);
                for ptr in [0x0046_87fc, 0x0046_8800, 0x0046_8804, 0x0046_8808] {
                    m.put_u32(ptr, 0x1000);
                }
            }
            let regs = Regs {
                edi: MUSIC,
                ..Default::default()
            };
            let run = testing::run(&|cx| Box::pin(update_music(cx)), m, regs, |call, _| {
                let eax = match call.target {
                    SELECTED_LEVEL => level,
                    CACHE_STATE => {
                        assert_ne!(level, 0);
                        assert_eq!(call.eax, Some(PATH));
                        state
                    }
                    target => panic!("unexpected music call {target:#x}"),
                };
                Regs {
                    eax,
                    ..Default::default()
                }
            });
            assert_eq!(run.result, Ok(Ret::new(eax, 0)));
            assert_eq!(run.guest.u32(MUSIC + 8).unwrap(), flag);
        }
    }

    fn tick(state: u32, share: f32, dialog: bool, posted: bool) -> testing::Run {
        let mut m = FakeGuest::new();
        let table = 0x6200;
        m.put_u32(SCREEN, table)
            .put_u8(SCREEN + 0x614, u8::from(posted))
            .put_u16(SCREEN + 0x22, (-160i16) as u16)
            .put_u16(SCREEN + 0x26, 160)
            .put_u32(table + 0x50, 0x23012c)
            .put_u32(table + 0x54, 0x230130)
            // The channel and the user the two getters return.
            .put_u32(SCREEN + 0x74, 5)
            .put_u32(SCREEN + 0x78, 4)
            .put_u32(CHILD + 0x20, 0)
            .put_f32(PROGRESS, share)
            .put_f32(0x0045_dbc0, 1.0)
            .put_f32(0x0045_dbdc, 0.0001)
            .map(STACK - 0x100, 0x200)
            // The progress port reads the cache tables, the scenario path and
            // the tick clock; zeroed pages stand in for an idle cache.
            .map(0, 0x1000)
            .map(PATH, 0x100)
            .map(0x0040_0000, 0x0022_0000);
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
            wanted.extend([points::ITEM_TEXT.base, GET_RECT]);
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
