//! Per-view cluster, sky, fog and controller data consumed by the native
//! stages. The streaming system evaluates the fog for this camera position.

use engine::view_records::record;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::MemFault;

const SELECT_FLARES: u32 = engine::render_loop::views::VIEW_PREPARE;
const SELECT_SKY: u32 = 0x0014_b360;
const FOG: u32 = 0x0012_e5e0;
const CONTROLLER: u32 = 0x0015_4310;
/// The selected sky model's rest pose (`0x0003ea60`): its node matrices at
/// `0x004c5040`, the made byte `0x004c5038` and the node count `0x004c503c`
/// the sky rows read.
pub(crate) const SKY_REST_POSE: u32 = 0x0003_ea60;
pub(crate) const GUEST_CALLS: &[u32] = &[SELECT_FLARES, SELECT_SKY, FOG, CONTROLLER, SKY_REST_POSE];

/// The active structure's cluster nearest `eye` by its bounds
/// ([`scene_extract::visibility::graph::nearest_cluster`]); `None` when the
/// structure is not loaded or has no readable bounds.
pub(crate) fn nearest_cluster(m: &dyn guest_layout::memory::GuestMemory, eye: [f32; 3])
    -> Result<Option<u32>, MemFault> {
    use scene_extract::visibility::graph::{layout, nearest_cluster};

    let structure = m.u32(engine::visibility_setup::guest::STRUCTURE)?;
    if structure == 0 {
        return Ok(None);
    }
    let (count, base) = (m.u32(structure + layout::CLUSTER_COUNT)?, m.u32(structure + layout::CLUSTERS)?);
    if count > scene_extract::visibility::graph::MAX_CLUSTERS as u32 {
        return Ok(None);
    }
    let mut bounds = Vec::with_capacity(count as usize);
    for i in 0..count {
        let at = base + i * layout::CLUSTER_STRIDE + layout::CLUSTER_BOUNDS;
        let mut b = [0.0f32; 6];
        for (k, v) in b.iter_mut().enumerate() {
            *v = m.f32(at + 4 * k as u32)?;
        }
        bounds.push(Some(b));
    }
    Ok(nearest_cluster(bounds, eye).map(u32::from))
}

pub(crate) async fn environment(cx: &Cx, addr: u32) -> Result<(), EntryError> {
    let index = cx.read(|m| m.u32(addr + 4))?;
    assert!(index < 4, "one_frame: invalid view index {index}");
    cx.call(GuestCall::new(SELECT_FLARES).eax(index)).await?;
    // 0x2b7bd: the scene view index, before the BSP locate.
    cx.write(|m| m.set_u32(engine::render_loop::occlusion::guest::VIEW_INDEX, index))?;

    // Locals of 0x2b790, pinned above each callee's stack.
    const RESERVE: u32 = 0x180;
    let local = cx.entry().esp.wrapping_sub(RESERVE);
    let camera = addr + record::CAMERA;
    let cluster = cx.write(|m| {
        let loc = engine::visibility_setup::locate(m, m.vec3(camera)?)
            .unwrap_or_else(|why| panic!("one_frame: view {index} BSP leaf: {why:?}"));
        let cluster_at = 0x004b_a054 + 4 * index;
        let leaf_at = 0x004b_a064 + 4 * index;
        let (leaf, cluster) = if loc.0 != u32::MAX {
            let cluster = loc.1 as i16 as i32 as u32;
            m.set_u32(cluster_at, cluster)?;
            m.set_u32(leaf_at, loc.0)?;
            (loc.0, cluster)
        } else {
            // Outside every leaf: the cluster nearest the eye by bounds,
            // never the last one located, so the same eye reads the same
            // sky and fog whatever the camera did before.
            (u32::MAX, nearest_cluster(m, m.vec3(camera)?)?.unwrap_or(u32::MAX))
        };
        m.set_u32(0x004b_9ee0, leaf)?;
        m.set_u32(0x004b_9ee4, cluster)?;
        m.set_u8(0x004b_9ee8, u8::from(loc.0 == u32::MAX))?;
        let context = crate::view_setup::CONTEXT;
        m.write(context, &[0; crate::view_setup::VIEW_SIZE as usize])?;
        m.set_u16(context, index as u16)?;
        m.set_u16(context + 8, 2)?;
        m.set_u16(context + 4, u16::MAX)?;
        m.set_u8(context + 0x26c, 1)?;
        let mut defaults = [0; 16];
        m.read(m.u32(0x0046_86d4)?, &mut defaults)?;
        m.write(local + 0x48, &defaults)?;
        m.set_u32(local + 0x40, 0)?;
        m.set_u32(local + 0x44, 0)?;
        Ok::<_, MemFault>(cluster)
    })?;
    let sky = cx.call(GuestCall::new(SELECT_SKY).ecx(cluster).ebx(local + 0x17)
        .edi(local + 0x28).edx(local + 0x38).reserve(RESERVE)).await?.eax & 0xff;
    cx.call(GuestCall::new(FOG).eax(local + 0x58).ecx(cluster)
        .args([camera, camera + 0xc, sky, 1]).reserve(RESERVE)).await?;
    let (controller, user) = cx.write(|m| {
        if m.u8(local + 0x17)? != 0 {
            let mut rgb = [0; 12];
            m.read(local + 0x28, &mut rgb)?;
            m.write(local + 0x5c, &rgb)?;
        }
        let mut fog = [0; 0x120];
        m.read(local + 0x58, &mut fog)?;
        let context = crate::view_setup::CONTEXT;
        m.write(context + 0xc, &fog[4..16])?;
        m.write(context + 0x14c, &fog)?;
        m.write(0x004b_9ef0, &fog)?;
        if m.u8(local + 0x70)? != 0 {
            let far = m.f32(local + 0x6c)?;
            if far < m.f32(camera + 0x44)? && far > m.f32(camera + 0x40)? {
                m.set_u32(camera + 0x44, far.to_bits())?;
            }
        }
        let user = m.u32(addr + 8)?;
        let controller = if user == u32::MAX { u32::MAX } else {
            let player = scene_extract::hud::player_record(m, user).flatten()
                .expect("one_frame: view controller player");
            m.u32(player + 0x24)?
        };
        m.set_u32(0x004b_9ed4, index)?;
        m.set_u32(0x004b_9ed8, user)?;
        m.set_u32(0x004b_9edc, controller)?;
        m.set_u32(0x004b_9eec, m.u32(local + 0x38)?)?;
        m.set_u8(0x004b_9ee9, sky as u8)?;
        m.set_u32(0x004b_a038, m.u32(0x004b_a038)?.wrapping_add(1))?;
        Ok::<_, MemFault>((controller, user))
    })?;
    if controller != u32::MAX {
        // `2b90c`: `eax` is still the view's user (`[ebp+8]`, loaded at `2b8d9`).
        cx.call(GuestCall::new(CONTROLLER).eax(user).ecx(controller).esi(local + 0x40).reserve(RESERVE)).await?;
    }
    cx.write(|m| {
        let mut controls = [0; 24];
        m.read(local + 0x40, &mut controls)?;
        m.write(crate::view_setup::CONTEXT + 0x270, &controls)
    })?;
    Ok(())
}
