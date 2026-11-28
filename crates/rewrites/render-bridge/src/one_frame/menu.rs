//! Full-screen view entries. The UI's stack and widget logic select draws;
//! native_hud turns the selected lists, movie and glyph runs into overlay
//! stages. The scene seal hands those stages to the frame owner's graph.

use engine::view_records::{self, record};
use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use scene_extract::layout::camera::RENDER_CAMERA;

const OUTSIDE_RECORD: u32 = 0x0047_f0f8;
const OUTSIDE_ACTIVE: u32 = 0x004b_a030;
const UI_WINDOW: u32 = 0x0054_d598;
const MOVIE: u32 = 0x004e_9194;
const LOADING: u32 = 0x004e_9bb8;
const MOVIE_TICK: u32 = 0x0015_6040;
const UI_DRAW: u32 = 0x0014_7af1;
const LOADING_KIND: u32 = 0x0021_3f10;
const LOADING_DRAW: u32 = 0x0021_4940;
const PROGRESS: u32 = 0x0022_33a0;

fn copy_camera(m: &mut dyn GuestMemory, from: u32, to: u32) -> Result<(), MemFault> {
    let mut bytes = [0; record::CAMERA_SIZE as usize];
    m.read(from, &mut bytes)?;
    m.write(to, &bytes)
}

fn open(m: &mut dyn GuestMemory, camera: u32, colour: u32) -> Result<(), MemFault> {
    crate::scene_step::begin(m, None);
    crate::scene_step::overlay_view(m, camera);
    // Screen-space producers read the active context's camera and colour.
    let context = crate::view_setup::CONTEXT;
    m.write(context, &[0; crate::view_setup::VIEW_SIZE as usize])?;
    m.set_u16(context + 8, 1)?;
    let mut rgb = [0; 12];
    m.read(colour, &mut rgb)?;
    m.write(context + 0xc, &rgb)?;
    copy_camera(m, camera, context + 0x18)?;
    copy_camera(m, camera, RENDER_CAMERA)
}

pub(super) async fn ui(cx: &Cx, window: u32, player: u32, viewport: u32) -> Result<(), EntryError> {
    cx.write(|m| m.set_u32(UI_WINDOW, u32::MAX))?;
    cx.call(GuestCall::new(UI_DRAW).eax(window).args([player, viewport])).await?;
    Ok(())
}

async fn outside(cx: Cx) -> Result<Ret, EntryError> {
    let scratch = OUTSIDE_RECORD + record::SCRATCH;
    cx.write(|m| {
        m.set_u32(OUTSIDE_RECORD, 1)?;
        m.set_u32(OUTSIDE_RECORD + 4, u32::MAX)?;
        m.set_u32(OUTSIDE_RECORD + 8, u32::MAX)?;
        view_records::menu_camera(m, scratch)
            .unwrap_or_else(|why| panic!("one_frame: outside camera: {}", why.name()));
        copy_camera(m, scratch, OUTSIDE_RECORD + record::CAMERA)?;
        m.set_u32(OUTSIDE_ACTIVE, 1)
    })?;
    super::upkeep::menu_begin(&cx, 1).await?;
    cx.write(|m| {
        let colour = m.u32(0x0046_8718)?;
        open(m, scratch, colour)
    })?;
    if cx.read(|m| m.u32(MOVIE))? != 0 {
        cx.call(GuestCall::new(MOVIE_TICK)).await?;
    }
    ui(&cx, 4, u32::MAX, scratch + record::VIEWPORT).await?;
    let loading = cx.read(|m| m.u32(LOADING))?;
    if loading != 0 {
        let kind = cx.call(GuestCall::new(LOADING_KIND).eax(loading)).await?.eax;
        if !matches!(kind, 3 | 4) {
            let loading = cx.read(|m| m.u32(LOADING))?;
            cx.call(GuestCall::new(LOADING_DRAW).esi(loading)).await?;
        }
    }
    cx.write(|m| m.set_u32(OUTSIDE_ACTIVE, 0))?;
    Ok(Ret::new(0, 0))
}

async fn loop_view(cx: Cx) -> Result<Ret, EntryError> {
    let callback = cx.arg(0)?;
    let arg = cx.arg(1)?;
    super::upkeep::menu_begin(&cx, 2).await?;
    cx.write(|m| {
        // The loop's camera starts zeroed on its stack. All its callers
        // consume the copy in the view context after the setup.
        let camera = cx.entry().esp.wrapping_sub(record::CAMERA_SIZE);
        m.write(camera, &[0; record::CAMERA_SIZE as usize])?;
        view_records::menu_camera(m, camera)
            .unwrap_or_else(|why| panic!("one_frame: loop camera: {}", why.name()));
        let colour = match cx.entry().eax {
            0 => m.u32(0x0046_8718)?,
            ptr => ptr,
        };
        open(m, camera, colour)
    })?;
    match callback {
        0 => {}
        PROGRESS => {
            cx.call(GuestCall::new(PROGRESS).args([arg])).await?;
        }
        other => unimplemented!("one_frame: loop view callback {other:#010x}"),
    }
    Ok(Ret::new(0, 8))
}

pub(super) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::RENDER_OUTSIDE_VIEW, "one_frame: outside view", |cx| -> EntryFuture {
        Box::pin(outside(cx))
    }).replaces_guest();
    b.raw().implement_async(&points::RENDER_LOOP_VIEW, "one_frame: frame loop view", |cx| -> EntryFuture {
        Box::pin(loop_view(cx))
    }).replaces_guest();
    b.calls_guest_slice(&[MOVIE_TICK, UI_DRAW, LOADING_KIND, LOADING_DRAW, PROGRESS]);
}
