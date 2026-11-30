//! Full-screen view entries. The UI's stack and widget logic select draws;
//! native_hud turns the selected lists, movie and glyph runs into overlay
//! stages. The scene seal hands those stages to the frame owner's graph.

use crate::native_hud::loading;
use engine::light_constants::Fpu;
use engine::view_records::{self, record};
use guest_layout::entry::{Cx, EntryError, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;

const OUTSIDE_RECORD: u32 = 0x0047_f0f8;
const OUTSIDE_ACTIVE: u32 = 0x004b_a030;
const UI_WINDOW: u32 = 0x0054_d598;
pub(super) const MOVIE: u32 = 0x004e_9194;
const LOADING: u32 = 0x004e_9bb8;
pub(super) const MOVIE_TICK: u32 = 0x0015_6040;
const UI_DRAW: u32 = 0x0014_7af1;
const CACHE_STATUS: u32 = 0x0021_3f10;
const CACHE_FRACTION: u32 = 0x0021_4940;
const PROGRESS: u32 = points::CACHE_PROGRESS_DRAW.base;
pub(crate) const GUEST_CALLS: &[u32] = &[MOVIE_TICK, UI_DRAW, CACHE_STATUS, CACHE_FRACTION, PROGRESS];

fn copy_camera(m: &mut dyn GuestMemory, from: u32, to: u32) -> Result<(), MemFault> {
    let mut bytes = [0; record::CAMERA_SIZE as usize];
    m.read(from, &mut bytes)?;
    m.write(to, &bytes)
}

fn open(
    m: &mut dyn GuestMemory,
    camera: u32,
    colour: u32,
    stack: u32,
    fpu: Fpu,
    menu: bool,
) -> Result<(), MemFault> {
    crate::scene_step::begin(m, None);
    let rgba =
        crate::view_setup::clear_rgba(m, colour).expect("one_frame: unreadable menu clear colour");
    // Screen-space producers read the active context's camera and colour.
    let context = crate::view_setup::CONTEXT;
    m.write(context, &[0; crate::view_setup::VIEW_SIZE as usize])?;
    m.set_u16(context + 8, 1)?;
    let mut rgb = [0; 12];
    m.read(colour, &mut rgb)?;
    m.write(context + 0xc, &rgb)?;
    super::alternate::display_camera(m, camera, stack, fpu)?;
    crate::scene_step::overlay_view(m, rgba, menu);
    Ok(())
}

pub(super) async fn ui(cx: &Cx, window: u32, player: u32, viewport: u32) -> Result<(), EntryError> {
    cx.write(|m| m.set_u32(UI_WINDOW, u32::MAX))?;
    cx.call(GuestCall::new(UI_DRAW).eax(window).args([player, viewport])).await?;
    Ok(())
}

async fn outside(cx: Cx, fpu: Fpu) -> Result<Ret, EntryError> {
    let scratch = OUTSIDE_RECORD + record::SCRATCH;
    cx.write(|m| {
        m.set_u32(OUTSIDE_RECORD, 1)?;
        m.set_u32(OUTSIDE_RECORD + 4, u32::MAX)?;
        m.set_u32(OUTSIDE_RECORD + 8, u32::MAX)?;
        view_records::menu_camera(m, scratch)
            .unwrap_or_else(|why| panic!("one_frame: outside camera: {}", why.name()));
        copy_camera(m, scratch, OUTSIDE_RECORD + record::CAMERA)
    })?;
    super::upkeep::menu_begin(&cx, 1).await?;
    cx.write(|m| {
        let colour = m.u32(0x0046_8718)?;
        let menu = m.u32(LOADING)? == 0;
        open(m, scratch, colour, cx.entry().esp, fpu, menu)
    })?;
    if cx.read(|m| m.u32(MOVIE))? != 0 {
        cx.call(GuestCall::new(MOVIE_TICK)).await?;
    }
    cx.read(|m| crate::native_hud::loading::say_first_frame(m, "outside view"))?;
    crate::native_hud::loading::note_outside();
    ui(&cx, 4, u32::MAX, scratch + record::VIEWPORT).await?;
    let loading = cx.read(|m| m.u32(LOADING))?;
    if loading != 0 {
        let kind = cx.call(GuestCall::new(CACHE_STATUS).eax(loading)).await?.eax;
        if !matches!(kind, 3 | 4) {
            let loading = cx.read(|m| m.u32(LOADING))?;
            cx.call(GuestCall::new(CACHE_FRACTION).esi(loading)).await?;
        }
    }
    cx.write(super::upkeep::finish)?;
    cx.write(|m| m.set_u32(OUTSIDE_ACTIVE, 0))?;
    Ok(Ret::new(0, 0))
}

async fn loop_view(cx: Cx, fpu: Fpu) -> Result<Ret, EntryError> {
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
        open(m, camera, colour, camera, fpu, false)
    })?;
    cx.read(|m| loading::say_first_frame(m, "loop view"))?;
    loading::note_loop();
    match callback {
        0 => {}
        PROGRESS => {
            cx.call(GuestCall::new(PROGRESS).args([arg])).await?;
        }
        other => {
            crate::gap::once(format_args!("one_frame: unknown loop view callback {other:#010x}"));
        }
    }
    cx.write(super::upkeep::finish)?;
    Ok(Ret::new(0, 8))
}

pub(super) fn install(b: &mut Builder) {
    b.raw().implement(&points::RENDER_OUTSIDE_VIEW, "one_frame: outside view", |cpu, ctx, at| {
        let fpu = Fpu { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
        hooks::entry::start_with(cpu, ctx, at, |cx| Box::pin(outside(cx, fpu)))
    }).replaces_guest();
    b.raw().implement(&points::RENDER_LOOP_VIEW, "one_frame: frame loop view", |cpu, ctx, at| {
        let fpu = Fpu { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
        hooks::entry::start_with(cpu, ctx, at, |cx| Box::pin(loop_view(cx, fpu)))
    }).replaces_guest();
    b.calls_guest_slice(GUEST_CALLS);
}
