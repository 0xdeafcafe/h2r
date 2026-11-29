//! A game record owns its camera and split-screen rectangle. Resolve the
//! projection from that record before opening the view in the frame scene.

pub(super) mod projection;
mod environment;
pub(super) use environment::{GUEST_CALLS, environment};

use engine::{light_constants::Fpu, render_loop::view_scene, view_records::record};
use frame_scene::{ViewKey, ViewKind};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use scene_extract::layout::camera;

/// `render_game_view`'s gate (`0x0002b911`): the record camera's field of
/// view (`+0x28`) above this, or the view draws no scene, HUD or UI.
const MIN_FIELD_OF_VIEW: u32 = 0x0045_dbdc;
/// The view context stack (`0x0002bbe8`, `0x00013c44`): the depth, -1
/// outside a view, and its slots.
pub(super) const CONTEXT_DEPTH: u32 = 0x0046_701c;
pub(super) const CONTEXT_STACK: u32 = 0x0048_50d0;
/// The slots below the live context at `0x00485600`.
const CONTEXT_SLOTS: u32 = 2;
/// The context's exposure block pointer (`+0x290`): the record's `+0xf4`.
const CONTEXT_EXPOSURE: u32 = 0x290;
const RECORD_EXPOSURE: u32 = 0xf4;
/// The texture camera `0x00025820` renders before a game record: its
/// object (none -1, or 0 before the first frame), the 0x30-byte record and
/// the off byte the view setup reads.
const TEXTURE_CAMERA: u32 = 0x004b_9970;
const TEXTURE_CAMERA_SIZE: usize = 0x30;
const SCENARIO: u32 = 0x004e_0350;
const CINEMATIC: u32 = 0x0051_0c50;
const SCALE_OFF: u32 = 0x0050_93fc;
/// After each game record (`0x0002b6ca`): no flare view, and the last
/// view's forward kept at `0x00485b14`.
const LAST_FORWARD: u32 = 0x0048_5b14;
const CAMERA_FORWARD: u32 = camera::RENDER_CAMERA + 0xc;

/// `0x00025820` for a game record. The texture camera's extra view is
/// not built; a requested one stops the frame by name. Unless the
/// cinematic byte holds it, the camera is cleared for the next frame.
pub(super) fn texture_camera(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let object = m.u32(TEXTURE_CAMERA)?;
    if m.u32(SCENARIO)? != 0 && object != u32::MAX && object != 0 {
        unimplemented!("one_frame: the texture camera view (object {object:#010x})");
    }
    let cinematic = m.u32(CINEMATIC)?;
    if cinematic == 0 || m.u8(cinematic + 5)? == 0 {
        m.write(TEXTURE_CAMERA, &[0; TEXTURE_CAMERA_SIZE])?;
        m.set_u32(TEXTURE_CAMERA, u32::MAX)?;
        m.set_u8(SCALE_OFF, 0)?;
    }
    Ok(())
}

/// `0x0002b911`: whether the record's camera draws.
pub(super) fn drawn(m: &dyn GuestMemory, addr: u32) -> Result<bool, MemFault> {
    Ok(m.f32(addr + record::CAMERA + 0x28)? > m.f32(MIN_FIELD_OF_VIEW)?)
}

/// `0x0002b6b9..0x0002b6db`, after each game record.
pub(super) fn after_record(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    m.set_u32(scene_extract::flares::CURRENT_VIEW, u32::MAX)?;
    let mut forward = [0; 12];
    m.read(CAMERA_FORWARD, &mut forward)?;
    m.write(LAST_FORWARD, &forward)
}

/// `0x0002bbe8..0x0002bc1b` and the setup `0x000132d0`'s lasting writes
/// beside the context copy: the record's exposure block in the context,
/// the context pushed on the stack, the target (0 for a game view), the
/// draw byte and the cleared shader-draw cache (`0x00016b10`).
fn push_context(m: &mut dyn GuestMemory, addr: u32) -> Result<(), MemFault> {
    use crate::view_setup::{CONTEXT, TARGET, VIEW_SIZE};
    m.set_u32(CONTEXT + CONTEXT_EXPOSURE, addr + RECORD_EXPOSURE)?;
    let depth = m.u32(CONTEXT_DEPTH)?.wrapping_add(1);
    assert!(depth < CONTEXT_SLOTS, "one_frame: view context depth {depth}");
    m.set_u32(CONTEXT_DEPTH, depth)?;
    let mut context = [0; VIEW_SIZE as usize];
    m.read(CONTEXT, &mut context)?;
    m.write(CONTEXT_STACK + depth * VIEW_SIZE, &context)?;
    let kind = m.u16(CONTEXT + 2)?;
    assert_eq!(kind, 0, "one_frame: game view context kind {kind}");
    m.set_u32(TARGET, 0)?;
    m.set_u8(engine::render_loop::layer::DRAW_FLAG, 1)?;
    // An open shader's restore list (0x18900) is device state only.
    crate::frame_step::layer::clear_cache(m)
}

/// The view end `0x00013c20`: the context popped. A game view is the
/// outermost context; nothing is restored.
pub(super) fn pop_context(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let depth = m.u32(CONTEXT_DEPTH)?.wrapping_sub(1);
    assert_eq!(depth, u32::MAX, "one_frame: a game view inside view context {depth}");
    m.set_u32(CONTEXT_DEPTH, depth)
}

/// `0x0002bae1..0x0002bc66`: the sky's rest pose, the lights' view
/// fields, the context push, the pixel scales, the fog layers update, then, unless a movie takes
/// the view, the scene lists and first-person tables. `false` when the
/// movie drew instead of the scene.
pub(super) async fn scene_setup(cx: &Cx, addr: u32, fpu: Fpu) -> Result<bool, EntryError> {
    cx.call(GuestCall::new(environment::SKY_REST_POSE)).await?;
    let movie = cx.write(|m| {
        view_scene::light_fields(m, fpu)
            .unwrap_or_else(|why| panic!("one_frame: light view fields: {why:?}"));
        push_context(m, addr)?;
        view_scene::pixel_scales(m, fpu)
            .unwrap_or_else(|why| panic!("one_frame: pixel scales: {why:?}"));
        // The setup's fog layers update (0x00025a10 calls 0x00027aa0), from
        // the context just built, drawing on the render's random stream.
        engine::fog_layers::update_frame(m)
            .unwrap_or_else(|why| panic!("one_frame: fog layers: {why:?}"));
        m.u32(super::menu::MOVIE)
    })?;
    if movie != 0 {
        cx.call(GuestCall::new(super::menu::MOVIE_TICK)).await?;
        return Ok(false);
    }
    cx.write(|m| {
        view_scene::reset_scene_lists(m, fpu)
            .unwrap_or_else(|why| panic!("one_frame: scene lists: {why:?}"));
        view_scene::reset_first_person(m)
    })?;
    Ok(true)
}

pub(super) fn publish_camera(mem: &mut dyn GuestMemory, source: u32, fpu: Fpu,
    stack: u32) -> Result<frame_scene::Camera, MemFault> {
    let mut bytes = [0; record::CAMERA_SIZE as usize];
    mem.read(source, &mut bytes)?;
    mem.write(camera::RENDER_CAMERA, &bytes)?;
    let extents = stack.wrapping_sub(16);
    projection::update(mem, extents, fpu.mxcsr)
        .unwrap_or_else(|why| panic!("one_frame: camera extents: {why}"));
    projection::finish(mem, extents, extents, fpu.mxcsr, fpu.x87_control)
        .unwrap_or_else(|why| panic!("one_frame: view projection: {why}"));
    Ok(camera::read(&crate::native_world::Mem(mem), camera::RENDER_CAMERA)
        .expect("one_frame: unusable render camera"))
}

pub(super) fn open_view(mem: &mut dyn GuestMemory, addr: u32, fpu: Fpu, stack: u32)
    -> Result<(ViewKey, frame_scene::Camera), MemFault> {
    let index = mem.u32(addr + 4)?;
    let player = mem.u32(addr + 8)?;
    let key = ViewKey {
        kind: ViewKind::Game,
        view: u8::try_from(index).expect("one_frame: invalid game view index"),
        player: if player == u32::MAX {
            u8::MAX
        } else {
            u8::try_from(player).expect("one_frame: invalid local player")
        },
    };
    mem.set_u8(view_scene::NO_SOURCE_VIS, 0)?;
    mem.set_u32(engine::render_loop::occlusion::guest::VIEW_PLAYER, player)?;
    let camera = publish_camera(mem, addr + record::CAMERA, fpu, stack)?;
    let mut gather = [0; record::CAMERA_SIZE as usize + 0xc0];
    mem.read(camera::RENDER_CAMERA, &mut gather)?;
    let mut display = gather;
    mem.read(addr + record::SCRATCH, &mut display[..record::CAMERA_SIZE as usize])?;
    mem.write(camera::RENDER_CAMERA, &display[..record::CAMERA_SIZE as usize])?;
    let extents = stack.wrapping_sub(16);
    projection::finish(mem, extents, extents, fpu.mxcsr, fpu.x87_control)
        .unwrap_or_else(|why| panic!("one_frame: display projection: {why}"));
    mem.read(camera::RENDER_CAMERA, &mut display)?;
    mem.write(crate::view_setup::CONTEXT + 0x18, &display)?;
    mem.write(camera::RENDER_CAMERA, &gather)?;
    Ok((key, camera))
}

/// The main gather (0x1320f0) selects this view before walking it. Its
/// object list holds 0x100 rows (0x132026, 0x134a05); the native gather
/// keeps those rows in Rust. The start is the pair selected by 0x2b720.
fn visibility_inputs(mem: &mut dyn GuestMemory) -> Result<scene_extract::visibility::guest::ViewInputs, MemFault> {
    use engine::render_loop::occlusion::guest::MAIN_VIS;
    use scene_extract::visibility::guest::{ACTIVE_STRUCTURE, ACTIVE_VIS, ViewInputs};

    let view = ViewInputs {
        structure: mem.u32(ACTIVE_STRUCTURE)?,
        start: mem.u16(0x004b_9ee4)?,
        mode: 0,
        frusta: 1,
        flags: 0,
        capacity: 0x100,
    };
    mem.set_u32(ACTIVE_VIS, MAIN_VIS)?;
    Ok(view)
}

/// The view's visibility gather, its clusters marked and its decals
/// collected: what [`sample_lighting`] and [`draw_view`] draw from.
pub(super) fn gather_view(
    mem: &mut dyn GuestMemory,
    key: ViewKey,
    camera: frame_scene::Camera,
) -> Result<scene_extract::visibility::GameSections, MemFault> {
    let view = visibility_inputs(mem)?;
    let visible = crate::scene_step::game_record(mem, key, camera, &view);
    view_scene::mark_visible_clusters(mem, &visible.clusters)?;
    crate::native_decals::collect(mem, &visible);
    Ok(visible)
}

/// The visible roots' light samples (`0x0003dfe0`), before the objects'
/// setup reads their records (docs/graphics/native-objects.md, "Object
/// setup"). The centre sample's rays query the collision world, so this
/// runs on the runtime's guest, between the entry's memory closures.
pub(super) fn sample_lighting(
    rt: &runtime::Runtime,
    cpu: &runtime::CpuAbi,
    objects: &[u32],
    stack: u32,
) {
    let esp = stack.wrapping_sub(crate::native_scene_lists::SAMPLE_FRAME_DEPTH);
    let mut g = rt.memory();
    crate::native_scene_lists::sample_roots(&mut g, cpu, objects, esp)
        .unwrap_or_else(|why| panic!("one_frame: object light samples: {why}"));
}

pub(super) fn draw_view(
    mem: &mut dyn GuestMemory,
    key: ViewKey,
    camera: frame_scene::Camera,
    fpu: Fpu,
    stack: u32,
    visible: &scene_extract::visibility::GameSections,
) -> Result<bool, MemFault> {
    let markers = crate::native_objects::frame_objects(mem, &visible.objects);
    crate::native_decals::draw(mem, 0..=0);
    crate::native_lights::draw_view(mem, visible.start, &visible.clusters, &visible.placements, &visible.clip, fpu);
    crate::native_decals::draw(mem, 1..=1);
    crate::native_layers::frame_late(mem, &visible.placements, 2);
    crate::native_decals::draw(mem, 2..=6);
    super::late::draw(mem, key, &visible.placements, fpu, stack.wrapping_sub(80), camera, markers)
}

/// The loading draw (`0x000289e0`, answering in `al`).
pub(crate) const LOADING_DRAW: u32 = guest_layout::points::ui_render::LOADING_DRAW.base;

/// The side view skips its passes when the loading draw answers true
/// (`0x0002bd14`, to `0x0002c327`): the loading screen covers the view.
fn covers_view(eax: u32) -> bool {
    eax as u8 != 0
}

/// The model widget's nested draw. The sorted-list path submits the
/// same model-view item directly; this entry takes its live selection.
pub(super) async fn side(cx: guest_layout::entry::Cx)
    -> Result<guest_layout::entry::Ret, guest_layout::entry::EntryError> {
    use frame_scene::{ClipRect, Overlay, OverlayCamera, OverlayModelView};
    let viewport = [cx.arg(1)?, cx.arg(0)?, cx.arg(3)?, cx.arg(2)?].map(|v| v as i16);
    let forward = cx.arg(4)?;
    let fov_y = f32::from_bits(cx.arg(5)?);
    let entry = cx.entry();
    // `render_scene_passes` opens with the loading draw (`0x0002bd0f`).
    if covers_view(cx.call(GuestCall::new(LOADING_DRAW)).await?.eax) {
        return Ok(guest_layout::entry::Ret::new(0, 24));
    }
    cx.write(|mem| -> Result<(), MemFault> {
        let active = mem.u32(scene_extract::visibility::guest::ACTIVE_VIS)?;
        let list = |offset: u32| -> Result<Vec<u32>, MemFault> {
            let header = mem.u32(active + offset)?;
            let count = u32::from(mem.u16(header + 4)?);
            assert!(count <= mem.u32(header)?, "one_frame: model widget selection overflow");
            let items = mem.u32(header + 12)?;
            (0..count).map(|i| mem.u32(items + 4 * i)).collect()
        };
        let lit = list(0x10)?;
        let objects = list(0x14)?;
        let lights = if lit.is_empty() {
            Vec::new()
        } else {
            scene_extract::lights::listed(&crate::native_decorators::Mem(&mut *mem), &lit)
                .unwrap_or_else(|| unimplemented!("one_frame: the model widget's lights do not read for {lit:#x?}"))
        };
        let [top, left, bottom, right] = viewport.map(i32::from);
        let width = mem.u16(engine::view_records::SCREEN + 6)? as i32;
        let height = mem.u16(engine::view_records::SCREEN + 4)? as i32;
        let (x, y) = (left.max(0), top.max(0));
        let (w, h) = (right.min(width) - x, bottom.min(height) - y);
        if w <= 0 || h <= 0 || objects.is_empty() { return Ok(()); }
        let lens = engine::view_projection::Lens::read(&*mem)
            .expect("one_frame: model widget lens");
        let camera = OverlayCamera {
            position: mem.vec3(entry.eax)?,
            forward: mem.vec3(forward)?,
            up: mem.vec3(entry.ecx)?,
            fov_y,
            planes: [mem.f32(0x0046_7014)?, mem.f32(0x0046_7018)?],
            projection: Some(engine::view_projection::terms(fov_y, viewport, &lens)),
        };
        let mut part = Overlay::new([width as u32, height as u32]);
        let clip = ClipRect { x: x as u32, y: y as u32, width: w as u32, height: h as u32 };
        part.push_model_view(clip, OverlayModelView { camera, objects, lights })
            .expect("one_frame: model widget overlay item");
        crate::native_hud::place_model_view(mem, part);
        Ok(())
    })?;
    Ok(guest_layout::entry::Ret::new(0, 24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loading_draw_answers_in_al_only() {
        assert!(covers_view(1));
        assert!(covers_view(0x1234_5601));
        assert!(!covers_view(0x1234_5600));
        assert!(!covers_view(0));
    }

    #[test]
    fn a_model_widget_runs_its_draw_only_while_the_loading_byte_is_set() {
        let mut mem = frame_memory();
        assert!(!crate::native_hud::ui::model_widget_runs(&mem));
        mem.set_u8(crate::view_setup::CLEAR_BLACK, 1).unwrap();
        assert!(crate::native_hud::ui::model_widget_runs(&mem));
    }

    use engine::render_loop::occlusion::guest::{MAIN_VIS, VIS_OBJECTS};
    use scene_extract::visibility::guest::{ACTIVE_STRUCTURE, ACTIVE_VIS};

    fn frame_memory() -> guest_layout::FlatMemory {
        guest_layout::FlatMemory::new(0x0040_0000, 0x0018_0000)
    }

    #[test]
    fn texture_camera_clears_unless_the_cinematic_holds_it() {
        let mut mem = frame_memory();
        mem.write(TEXTURE_CAMERA, &[7; TEXTURE_CAMERA_SIZE]).unwrap();
        mem.set_u32(TEXTURE_CAMERA, 0).unwrap();
        mem.set_u8(SCALE_OFF, 1).unwrap();
        mem.set_u32(SCENARIO, 0x1000).unwrap();
        texture_camera(&mut mem).unwrap();
        assert_eq!(mem.u32(TEXTURE_CAMERA).unwrap(), u32::MAX);
        assert_eq!(mem.u32(TEXTURE_CAMERA + 0x2c).unwrap(), 0);
        assert_eq!(mem.u8(SCALE_OFF).unwrap(), 0);

        let cinematic = 0x0050_0000;
        mem.set_u32(CINEMATIC, cinematic).unwrap();
        mem.set_u8(cinematic + 5, 1).unwrap();
        mem.set_u8(SCALE_OFF, 1).unwrap();
        mem.set_u32(TEXTURE_CAMERA + 0x2c, 9).unwrap();
        texture_camera(&mut mem).unwrap();
        assert_eq!((mem.u32(TEXTURE_CAMERA + 0x2c).unwrap(), mem.u8(SCALE_OFF).unwrap()), (9, 1));
    }

    #[test]
    #[should_panic(expected = "the texture camera view")]
    fn a_requested_texture_camera_stops_the_frame() {
        let mut mem = frame_memory();
        mem.set_u32(SCENARIO, 0x1000).unwrap();
        mem.set_u32(TEXTURE_CAMERA, 0xe123_0004).unwrap();
        let _ = texture_camera(&mut mem);
    }

    #[test]
    fn a_record_draws_only_above_the_least_field_of_view() {
        let mut mem = frame_memory();
        let record = 0x0047_f0f8;
        mem.set_f32(MIN_FIELD_OF_VIEW, 1.0e-4).unwrap();
        assert!(!drawn(&mem, record).unwrap());
        mem.set_f32(record + record::CAMERA + 0x28, 1.2).unwrap();
        assert!(drawn(&mem, record).unwrap());
        mem.set_f32(record + record::CAMERA + 0x28, f32::NAN).unwrap();
        assert!(!drawn(&mem, record).unwrap());
    }

    #[test]
    fn the_view_context_is_pushed_and_popped_around_a_game_view() {
        use crate::frame_step::layer::{SETUP, SETUP_OPEN};
        use crate::view_setup::{CONTEXT, TARGET, VIEW_SIZE};
        let mut mem = frame_memory();
        let record = 0x0047_f0f8;
        mem.set_u32(CONTEXT_DEPTH, u32::MAX).unwrap();
        mem.set_u16(CONTEXT, 1).unwrap();
        mem.set_u32(TARGET, 0x12).unwrap();
        mem.set_u32(SETUP + SETUP_OPEN, 0x1234).unwrap();
        push_context(&mut mem, record).unwrap();
        assert_eq!(mem.u32(CONTEXT_DEPTH).unwrap(), 0);
        assert_eq!(mem.u32(CONTEXT + CONTEXT_EXPOSURE).unwrap(), record + RECORD_EXPOSURE);
        let mut pushed = [0; VIEW_SIZE as usize];
        mem.read(CONTEXT_STACK, &mut pushed).unwrap();
        let mut live = [0; VIEW_SIZE as usize];
        mem.read(CONTEXT, &mut live).unwrap();
        assert_eq!(pushed, live);
        assert_eq!(mem.u32(TARGET).unwrap(), 0);
        assert_eq!(mem.u8(engine::render_loop::layer::DRAW_FLAG).unwrap(), 1);
        assert_eq!(mem.u32(SETUP + SETUP_OPEN).unwrap(), 0);
        assert_eq!(mem.u32(SETUP).unwrap(), u32::MAX);
        pop_context(&mut mem).unwrap();
        assert_eq!(mem.u32(CONTEXT_DEPTH).unwrap(), u32::MAX);
    }

    #[test]
    fn after_a_record_no_flare_view_and_its_forward_kept() {
        let mut mem = frame_memory();
        mem.set_u32(scene_extract::flares::CURRENT_VIEW, 2).unwrap();
        for (i, v) in [0.0f32, 1.0, 0.0].into_iter().enumerate() {
            mem.set_f32(CAMERA_FORWARD + 4 * i as u32, v).unwrap();
        }
        after_record(&mut mem).unwrap();
        assert_eq!(mem.u32(scene_extract::flares::CURRENT_VIEW).unwrap(), u32::MAX);
        assert_eq!(mem.f32(LAST_FORWARD + 4).unwrap(), 1.0);
    }

    #[test]
    fn main_view_selects_its_visibility_without_a_guest_object_list() {
        let mut mem = guest_layout::FlatMemory::new(0x004b_0000, 0xa0000);
        mem.set_u32(ACTIVE_STRUCTURE, 0x1000).unwrap();
        mem.set_u16(0x004b_9ee4, 3).unwrap();
        assert_eq!(mem.u32(MAIN_VIS + VIS_OBJECTS).unwrap(), 0);
        assert_eq!(mem.u32(ACTIVE_VIS).unwrap(), 0);

        let view = visibility_inputs(&mut mem).unwrap();
        assert_eq!(mem.u32(ACTIVE_VIS).unwrap(), MAIN_VIS);
        assert_eq!((view.structure, view.start, view.capacity), (0x1000, 3, 256));
    }
}
