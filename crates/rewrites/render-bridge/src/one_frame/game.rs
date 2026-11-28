//! A game record owns its camera and split-screen rectangle. Resolve the
//! projection from that record before opening the view in the frame scene.

pub(super) mod projection;
mod environment;
pub(super) use environment::{GUEST_CALLS, environment};

use engine::{light_constants::Fpu, view_records::record};
use frame_scene::{ViewKey, ViewKind};
use guest_layout::memory::{GuestMemory, MemFault};
use scene_extract::{layout::camera, visibility::view};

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
    mem.set_u32(view::VIEW_INDEX, index)?;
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

pub(super) fn draw_view(mem: &mut dyn GuestMemory, key: ViewKey, camera: frame_scene::Camera,
    fpu: Fpu, stack: u32) -> Result<(), MemFault> {
    let view = visibility_inputs(mem)?;
    let visible = crate::scene_step::game_record(mem, key, camera, &view);
    crate::native_decals::collect(mem, &visible);
    crate::native_objects::frame_objects(mem, &visible.objects);
    crate::native_decals::draw(mem, 0..=0);
    crate::native_lights::draw_view(mem, visible.start, &visible.clusters, &visible.placements, &visible.clip, fpu);
    crate::native_decals::draw(mem, 1..=1);
    crate::native_layers::frame_late(mem, &visible.placements, 2);
    crate::native_decals::draw(mem, 2..=6);
    super::late::draw(mem, key, &visible.placements, fpu, stack.wrapping_sub(80), camera)?;
    Ok(())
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
        let lens = view::LensInputs::read(&crate::native_world::Mem(mem))
            .expect("one_frame: model widget lens");
        let camera = OverlayCamera {
            position: mem.vec3(entry.eax)?,
            forward: mem.vec3(forward)?,
            up: mem.vec3(entry.ecx)?,
            fov_y,
            planes: [mem.f32(0x0046_7014)?, mem.f32(0x0046_7018)?],
            projection: Some(view::projection_terms(fov_y, viewport, &lens)),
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
    use engine::render_loop::occlusion::guest::{MAIN_VIS, VIS_OBJECTS};
    use scene_extract::visibility::guest::{ACTIVE_STRUCTURE, ACTIVE_VIS};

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
