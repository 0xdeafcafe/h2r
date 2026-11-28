//! The per-user HUD and the final full-screen UI from the view records.

use engine::light_constants::Fpu;
use engine::view_records::record;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{UI_FADE_DRAW, UI_HUD_DRAW};
use scene_extract::layout::camera::RENDER_CAMERA;

const VIEW_INDEX: u32 = 0x004b_9ed4;
const VIEW_USER: u32 = 0x004b_9ed8;
const VIEW_CONTROLLER: u32 = 0x004b_9edc;
const CINEMATIC_OVERLAYS: u32 = 0x0013_c780;
const SPLIT_DIVIDERS: u32 = 0x0013_e635;

pub(super) const GUEST_CALLS: &[u32] = &[
    CINEMATIC_OVERLAYS,
    SPLIT_DIVIDERS,
    UI_HUD_DRAW.base,
    UI_FADE_DRAW.base,
];

// The HUD reads the display projection in the active context. Its
// camera is the scratch copy; the global camera is the gather copy.
const CAMERA_AND_PROJECTION: usize = record::CAMERA_SIZE as usize + 0xc0;

fn project(m: &mut dyn GuestMemory, source: u32, stack: u32, fpu: Fpu) -> Result<(), MemFault> {
    let mut bytes = [0; record::CAMERA_SIZE as usize];
    m.read(source, &mut bytes)?;
    m.write(RENDER_CAMERA, &bytes)?;
    super::game::projection::finish(m, 0, stack, fpu.mxcsr, fpu.x87_control)
        .unwrap_or_else(|why| panic!("one_frame: overlay projection: {why}"));
    Ok(())
}

pub(super) fn display_camera(m: &mut dyn GuestMemory, source: u32, stack: u32, fpu: Fpu) -> Result<(), MemFault> {
    project(m, source, stack, fpu)?;
    let mut projected = [0; CAMERA_AND_PROJECTION];
    m.read(RENDER_CAMERA, &mut projected)?;
    m.write(crate::view_setup::CONTEXT + 0x18, &projected)
}

/// 0x2bc8a: the player's HUD, fade and controller's UI over this view.
pub(super) async fn player(cx: &Cx, addr: u32, fpu: Fpu) -> Result<(), EntryError> {
    let (user, controller) = cx.write(|m| {
        let mut gather = [0; CAMERA_AND_PROJECTION];
        m.read(RENDER_CAMERA, &mut gather)?;
        display_camera(m, addr + record::SCRATCH, cx.entry().esp, fpu)?;
        m.write(RENDER_CAMERA, &gather)?;
        let user = m.u32(addr + 8)?;
        let controller = if user == u32::MAX {
            u32::MAX
        } else {
            let player = scene_extract::hud::player_record(m, user).flatten()
                .unwrap_or_else(|| panic!("one_frame: missing HUD player for local user {user}"));
            m.u32(player + 0x24)?
        };
        m.set_u32(VIEW_USER, user)?;
        m.set_u32(VIEW_CONTROLLER, controller)?;
        Ok::<_, MemFault>((user, controller))
    })?;
    if user != u32::MAX {
        cx.call(GuestCall::new(UI_HUD_DRAW.base)).await?;
    }
    cx.call(GuestCall::new(UI_FADE_DRAW.base)).await?;
    super::menu::ui(cx, u32::MAX, controller, addr + record::SCRATCH + record::VIEWPORT).await
}

/// 0x2c790: cinematic bars and subtitles, split dividers, then shared UI.
pub(super) async fn draw(cx: &Cx, addr: u32, fpu: Fpu) -> Result<(), EntryError> {
    cx.write(|m| {
        let kind = m.u32(addr)?;
        assert_eq!(kind, 1, "one_frame: unknown alternate view kind {kind}");
        m.set_u32(VIEW_INDEX, u32::MAX)?;
        let context = crate::view_setup::CONTEXT;
        m.write(context, &[0; crate::view_setup::VIEW_SIZE as usize])?;
        m.set_u16(context, u16::MAX)?;
        display_camera(m, addr + record::SCRATCH, cx.entry().esp, fpu)?;
        project(m, addr + record::CAMERA, cx.entry().esp, fpu)
    })?;
    cx.call(GuestCall::new(CINEMATIC_OVERLAYS)).await?;
    cx.call(GuestCall::new(SPLIT_DIVIDERS)).await?;
    super::menu::ui(cx, 4, u32::MAX, RENDER_CAMERA + record::VIEWPORT).await
}
