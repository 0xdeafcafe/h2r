//! What the display supplement reads of a display-only cluster's BSP
//! section: its late shaders, whether every part it draws completes, and
//! its layer-15 parts.

use std::collections::HashMap;

use guest_layout::memory::GuestMemory;
use frame_scene::Owner;
use crate::native_scene_lists::transparent_bsp::Bounds;

const SCREEN_SCALE: u32 = 0x0046_70e4;
const ALPHA_SCALE: u32 = 0x0045_dc10;
const DOUBLE_LOD: u32 = 0x004b_a019;
const LOD_SCALES: u32 = 0x0048_5b28;
const MATERIAL_VIS: u32 = 0x004e_d280;
const ACTIVE_BSP_INDEX: u32 = 0x0046_86c4;
const PART_PLANES: u32 = 0x0051_f400;

fn material_visible(m: &dyn GuestMemory, material: u32, placement: u32) -> Option<bool> {
    let bit = u32::from(m.u8(material.checked_add(0x1c)?).ok()?);
    if bit == 255 { return Some(true); }
    let bsp = u32::from(m.u16(ACTIVE_BSP_INDEX).ok()?);
    if bsp > i16::MAX as u32 { return None; }
    let masks = m.u32(MATERIAL_VIS).ok()?;
    let offset = if placement == 0x7ff { bsp * 32 + 1 } else { bsp * 1024 + placement + 0x201 };
    let word = m.u32(masks.checked_add(offset + bit/32*4)?).ok()?;
    Some(word & (1 << (bit%32)) != 0)
}

/// Read the live BSP part and material at the layer boundary. Native late
/// programs come from LOD zero. Without a guest item carrying the selected
/// LOD, only a single-LOD shader can supply a display-only part.
pub fn display_late_shader(m: &dyn GuestMemory, cluster: u16, part: u8, layer: u8) -> Option<u16> {
    let bsp = m.u32(super::ACTIVE_BSP).ok()?;
    if bsp == 0 || u32::from(cluster) >= m.u32(bsp.checked_add(0x9c)?).ok()? { return None; }
    let section = m.u32(bsp.checked_add(0xa0)?).ok()?.checked_add(u32::from(cluster)*0xb0)?;
    if m.u8(section.checked_add(0x46)?).ok()? == 0 { return None; }
    let geometry = m.u32(section.checked_add(0x50)?).ok()?;
    if geometry == 0 || u32::from(part) >= m.u32(geometry).ok()? { return None; }
    let p = m.u32(geometry.checked_add(4)?).ok()?.checked_add(u32::from(part)*PART_SIZE as u32)?;
    let kind = m.u16(p).ok()?;
    if matches!(kind, 0 | 5) || (kind == 4) != (layer == 6) || m.u16(p.checked_add(12)?).ok()? == 0 {
        return None;
    }
    let index = u32::from(m.u16(p.checked_add(4)?).ok()?);
    if index >= m.u32(bsp.checked_add(0xa4)?).ok()? { return None; }
    let material = m.u32(bsp.checked_add(0xa8)?).ok()?.checked_add(index*32)?;
    if !material_visible(m, material, 0x7ff)? { return None; }
    let shader = m.u32(material.checked_add(12)?).ok()?;
    let plan = LodPlan::read(m, m.u32(guest_layout::tags::TAG_ENTRIES_GLOBAL).ok()?, shader)?;
    let &[(mask, _)] = plan.levels.as_slice() else { return None; };
    (mask & 1u32.checked_shl(u32::from(layer))? != 0
        && !(mask & 0x8080 != 0 && mask & 0xa == 0 && mask & (1 << 21) != 0)).then_some(shader as u16)
}

/// The layers the display supplement draws for a display-only cluster:
/// layer 3 (the native world's display stage), the water edge blend (6)
/// and the fog (16), each at its own layer boundary. A part that also
/// draws in any other layer (the texture accumulation of layer 1 that a
/// combined layer-3 shader samples, the overlays 5, 7, 8, 20, 2 and 17,
/// a layer-15 pool surface, the sorted 18, 19 and 21) has no display draw
/// there.
pub const DISPLAY_LAYERS: u32 = 1 << 3 | 1 << 6 | 1 << 16;

/// Whether the display supplement completes every drawn part of
/// `cluster`: each visible material's layers, over all its LODs, lie in
/// [`DISPLAY_LAYERS`]. A cluster it cannot complete is not drawn at all,
/// rather than drawn without the layers it lacks (a terrain without its
/// accumulation pass, a bay floor without its pool surface). `None` when
/// the BSP, a part or a shader does not read.
pub fn display_cluster_complete(m: &dyn GuestMemory, cluster: u16) -> Option<bool> {
    let bsp = m.u32(super::ACTIVE_BSP).ok()?;
    if bsp == 0 || u32::from(cluster) >= m.u32(bsp.checked_add(0x9c)?).ok()? { return None; }
    let section = m.u32(bsp.checked_add(0xa0)?).ok()?.checked_add(u32::from(cluster)*0xb0)?;
    let geometry = m.u32(section.checked_add(0x50)?).ok()?;
    if geometry == 0 { return None; }
    let parts = m.u32(geometry).ok()?;
    if parts > 256 { return None; }
    let first = m.u32(geometry.checked_add(4)?).ok()?;
    let materials = m.u32(bsp.checked_add(0xa4)?).ok()?;
    let table = m.u32(guest_layout::tags::TAG_ENTRIES_GLOBAL).ok()?;
    for part in 0..parts {
        let p = first.checked_add(part*PART_SIZE as u32)?;
        if matches!(m.u16(p).ok()?, 0 | 5) || m.u16(p.checked_add(12)?).ok()? == 0 { continue; }
        let index = u32::from(m.u16(p.checked_add(4)?).ok()?);
        if index >= materials { return None; }
        let material = m.u32(bsp.checked_add(0xa8)?).ok()?.checked_add(index*32)?;
        if !material_visible(m, material, 0x7ff)? { continue; }
        let shader = m.u32(material.checked_add(12)?).ok()?;
        let layers = LodPlan::read(m, table, shader)?.levels.iter().fold(0, |all, &(mask, _)| all | mask);
        if layers & !DISPLAY_LAYERS != 0 { return Some(false); }
    }
    Some(true)
}

// A shader's LOD levels, read from its live tag.
struct LodPlan {
    classification: u32,
    levels: Vec<(u32, f32)>,
}

impl LodPlan {
    fn read(m: &dyn GuestMemory, table: u32, shader: u32) -> Option<Self> {
        let block = |address: u32, len: usize| -> Option<Vec<u8>> { m.bytes(address, len).ok() };
        let word = |data: &[u8], i: usize| u32::from_le_bytes(data[i..i+4].try_into().unwrap());
        let entry = block(table.checked_add((shader & 0xffff)*16)?, 12)?;
        if shader as u16 > i16::MAX as u16 || word(&entry, 0) != u32::from_be_bytes(*b"shad") { return None; }
        let tag = word(&entry, 8);
        let instance = word(&block(tag.checked_add(0x24)?, 4)?, 0);
        let class = block(tag.checked_add(0x3c)?, 2)?;
        let classification = u32::from(u16::from_le_bytes(class.try_into().ok()?));
        if classification > 5 { return None; }
        let template_id = word(&block(instance, 4)?, 0);
        let template = word(&block(table.checked_add((template_id & 0xffff)*16 + 8)?, 4)?, 0);
        let header = word(&block(template.checked_add(0x5c)?, 4)?, 0);
        if header == 0 { return None; }
        let header = block(header, 8)?;
        let count = word(&header, 0);
        if !(1..=256).contains(&count) { return None; }
        let data = block(word(&header, 4), count as usize * 10)?;
        let levels = data.chunks_exact(10).map(|row| (word(row, 2), f32::from_bits(word(row, 6)))).collect();
        Some(Self { classification, levels })
    }

    fn select(&self, m: &dyn GuestMemory, mut pixels: f32) -> Option<(u8, u32, u32)> {
        let mut level = 0;
        if self.classification != 5 {
            if m.u8(DOUBLE_LOD).ok()? != 0 { pixels *= m.f32(engine::light_constants::constant::TWO).ok()?; }
            pixels *= m.f32(LOD_SCALES + self.classification*4).ok()?;
            if !pixels.is_finite() { return None; }
            while level + 1 < self.levels.len() {
                let threshold = self.levels[level].1;
                if !threshold.is_finite() { return None; }
                if pixels >= threshold { break; }
                level += 1;
            }
        }
        Some((level as u8, self.levels[level].0, self.levels[0].0))
    }
}

const PART_SIZE: usize = 0x48;

/// Layer-15 parts of a cluster reached by the display portal flood. No
/// guest render record or visible-subpart mask exists for this owner.
pub(crate) fn display_cluster_transparents(m: &dyn GuestMemory, id: u16, cw: u16)
    -> Option<Vec<frame_scene::transparent::DisplayTransparentPart>> {
    use frame_scene::transparent::DisplayTransparentPart;
    let bsp = m.u32(super::ACTIVE_BSP).ok()?;
    if bsp == 0 || u32::from(id) >= m.u32(bsp.checked_add(0x9c)?).ok()? || id >= 512 { return None; }
    let base = m.u32(bsp.checked_add(0xa0)?).ok()?;
    let section = base.checked_add(u32::from(id)*0xb0)?;
    if m.u16(section.checked_add(0x24)?).ok()? == 0 { return Some(Vec::new()); }
    if m.u8(section.checked_add(0x46)?).ok()? == 0 { return None; }
    let geometry = m.u32(section.checked_add(0x50)?).ok()?;
    if geometry == 0 { return None; }
    let parts = m.u32(geometry).ok()?;
    if parts > 256 { return None; }
    let part_base = m.u32(geometry.checked_add(4)?).ok()?;
    let mat_count = m.u32(bsp.checked_add(0xa4)?).ok()?;
    let mat_base = m.u32(bsp.checked_add(0xa8)?).ok()?;
    let planes = m.u32(PART_PLANES).ok()?;
    let table = m.u32(guest_layout::tags::TAG_ENTRIES_GLOBAL).ok()?;
    let pixels = engine::render_loop::world_walk::cluster_pixel_size(m, section, cw)?;
    let scale = m.f32(SCREEN_SCALE).ok()?;
    let alpha = m.f32(ALPHA_SCALE).ok()?;
    let mut found = Vec::new();
    let mut materials = HashMap::new();
    for part in 0..parts {
        let at = part_base.checked_add(part*PART_SIZE as u32)?;
        let kind = m.u16(at).ok()?;
        if matches!(kind, 0 | 5) { continue; }
        let material = u32::from(m.u16(at.checked_add(4)?).ok()?);
        if material >= mat_count || material > i16::MAX as u32 { return None; }
        let mat = mat_base.checked_add(material*32)?;
        if !material_visible(m, mat, 0x7ff)? { continue; }
        let shader = m.u32(mat.checked_add(12)?).ok()?;
        if shader == u32::MAX { continue; }
        let size = m.f32(at.checked_add(0x2c)?).ok()?;
        let size = if size > 0. { size } else { m.f32(engine::light_constants::constant::ONE).ok()? };
        let plan = match materials.entry(shader) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(LodPlan::read(m, table, shader)?),
        };
        let (lod, layers, base_layers) = plan.select(m, ((f32::from(pixels)*size)*scale)*alpha)?;
        if layers & (1<<15) == 0 || layers & 0xa == 0 && base_layers & (1<<21) != 0 { continue; }
        let bounds = Bounds::read(m, bsp, planes, Owner::Cluster(u32::from(id)), part as u8, at)?;
        let tag = m.u32(table.checked_add((shader & 0xffff)*16+8)?).ok()?;
        let flags = m.u8(tag.checked_add(0x16)?).ok()?;
        let first_subpart = m.u16(at.checked_add(10)?).ok()?;
        let subpart_count = m.u16(at.checked_add(12)?).ok()?;
        let total = m.u16(section.checked_add(0x24)?).ok()?;
        if subpart_count == 0 { continue; }
        if first_subpart.checked_add(subpart_count)? > total { return None; }
        let [class, depth] = crate::native_scene_lists::display_sort_key(m, bounds.position, flags)?;
        found.push(DisplayTransparentPart {
            cluster: id, part: part as u8, lod, shader, position: bounds.position,
            class: class as i32, depth: f32::from_bits(depth),
            plane: bounds.plane.map(|[x,y,z,d]| ([x,y,z],d)),
            first_index: m.u16(at.checked_add(6)?).ok()?,
            index_count: m.u16(at.checked_add(8)?).ok()?,
            triangle_list: m.u16(at.checked_add(2)?).ok()? & 8 != 0,
            first_subpart, subpart_count,
        });
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;
    use crate::native_scene_lists::transparent_bsp::{PLANE_EQUAL, PLANE_HASH};

    const SP: u32 = 0x520000;
    const BSP: u32 = SP+0x1000;
    const GEOM: u32 = BSP+0x400;
    const PARTS: u32 = GEOM+0x100;
    const MAT: u32 = BSP+0x800;
    const HEADER: u32 = SP+0x3000;
    const TABLE: u32 = HEADER+0x400;

    fn fixture() -> FlatMemory {
        let mut m = FlatMemory::new(0x400000, 0x140000);
        for (at, v) in [
            (GEOM, 2), (GEOM+4, PARTS),
            (super::super::ACTIVE_BSP, BSP), (BSP+0xa4, 2), (BSP+0xa8, MAT),
            (MAT+12, 1), (MAT+32+12, 1),
            (PART_PLANES, BSP+0xb00), (BSP+0xb2c, PLANE_HASH), (BSP+0xb30, PLANE_EQUAL),
            (guest_layout::tags::TAG_ENTRIES_GLOBAL, TABLE), (TABLE+16, u32::from_be_bytes(*b"shad")),
            (TABLE+24, HEADER+0x100), (HEADER+0x124, HEADER+0x180), (HEADER+0x180, 2),
            (TABLE+40, HEADER+0x200), (HEADER+0x25c, HEADER), (HEADER, 1),
            (HEADER+4, HEADER+0x40), (HEADER+0x42, (1<<3)|(1<<16)),
        ] { m.set_u32(at, v).unwrap(); }
        m.set_u8(MAT+28, 255).unwrap();
        m.set_u8(MAT+32+28, 255).unwrap();
        m.set_u16(PARTS, 2).unwrap();
        m.set_u16(PARTS+0x48, 2).unwrap();
        m.set_u16(PARTS+0x48+4, 1).unwrap();
        m
    }

    #[test]
    fn display_only_cluster_supplies_water_and_fog_at_their_live_layer() {
        use scene_extract::visibility::frusta::{Frustum, WindowFrusta};
        let mut m = fixture();
        m.bytes.resize(0x170000, 0);
        let section = BSP + 0xd00;
        m.set_u32(BSP + 0x9c, 1).unwrap();
        m.set_u32(BSP + 0xa0, section).unwrap();
        m.set_u32(section + 0x50, GEOM).unwrap();
        m.set_u16(section + 0x24, 2).unwrap();
        m.set_u8(section + 0x46, 1).unwrap();
        for (n, v) in [1.10, 1.25, -0.2, 0.2, 0.1, 0.5].into_iter().enumerate() {
            m.set_f32(section + 0x54 + 4*n as u32, v).unwrap();
        }
        m.set_u16(PARTS, 4).unwrap();
        m.set_u16(PARTS + 12, 1).unwrap();
        m.set_u16(PARTS + 0x48 + 12, 1).unwrap();
        m.set_u32(HEADER + 0x42, 1 << 6 | 1 << 16).unwrap();

        let window = |right: f32| WindowFrusta(vec![(0, Frustum {
            bounds: [-right, right, -1., 1., 0., 1.],
            planes: [[0.; 4]; 6],
        })]);
        let bounds = crate::native_scene_lists::late_cluster_bounds(&m, 0).unwrap();
        assert!(!window(1.).contains_cluster(0, bounds));
        assert!(!window(1.2).contains_cluster(0, bounds), "only part of the section is visible");
        assert!(window(4./3.).contains_cluster(0, bounds));
        assert_eq!(display_late_shader(&m, 0, 0, 6), Some(1));
        assert_eq!(display_late_shader(&m, 0, 1, 16), Some(1));
        m.set_u32(0x004b_9ef0, 3).unwrap(); // fog view
        m.set_u32(0x004b_9f8c, u32::MAX).unwrap();
        let flags = crate::native_scene_lists::display_cluster_fog_flags(&m, 0).unwrap();
        assert_eq!(native_render::fog::layer_implementation(flags, false), Some(0));

        m.set_u8(MAT + 32 + 28, 0).unwrap();
        assert_eq!(display_late_shader(&m, 0, 1, 16), None, "hidden material");
        m.set_u32(HEADER, 2).unwrap();
        assert_eq!(display_late_shader(&m, 0, 0, 6), None, "part needs a per-view LOD");
    }

    /// The left edge of a wide Delta Towers view: a display-only cluster
    /// whose shaders also draw in layers the supplement has no display
    /// draw for is left out whole, not drawn as a flat, unaccumulated or
    /// uncovered slab.
    #[test]
    fn a_display_only_cluster_is_drawn_only_when_every_layer_of_it_is() {
        let mut m = fixture();
        m.bytes.resize(0x170000, 0);
        let section = BSP + 0xd00;
        m.set_u32(BSP + 0x9c, 1).unwrap();
        m.set_u32(BSP + 0xa0, section).unwrap();
        m.set_u32(section + 0x50, GEOM).unwrap();
        m.set_u16(PARTS + 12, 1).unwrap();
        m.set_u16(PARTS + 0x48 + 12, 1).unwrap();
        for (layers, complete) in [
            (1 << 3, true),
            (1 << 3 | 1 << 16, true),
            (1 << 6 | 1 << 16, true),
            (1 << 1 | 1 << 3, false),  // layer 3 samples layer 1's accumulation
            (1 << 3 | 1 << 7, false),
            (1 << 15, false),          // a pool surface: layer 15
            (1 << 3 | 1 << 18, false),
        ] {
            m.set_u32(HEADER + 0x42, layers).unwrap();
            assert_eq!(display_cluster_complete(&m, 0), Some(complete), "layers {layers:#x}");
        }
        // Every LOD counts: a far level that adds a layer refuses too.
        m.set_u32(HEADER + 0x42, 1 << 3).unwrap();
        m.set_u32(HEADER, 2).unwrap();
        m.set_u32(HEADER + 0x40 + 10 + 2, 1 << 3 | 1 << 1).unwrap();
        assert_eq!(display_cluster_complete(&m, 0), Some(false));
        // A part with no subparts draws nothing and does not count.
        m.set_u32(HEADER, 1).unwrap();
        m.set_u16(PARTS + 0x48 + 12, 0).unwrap();
        m.set_u16(PARTS + 0x48 + 4, 0).unwrap();
        assert_eq!(display_cluster_complete(&m, 0), Some(true));
        assert_eq!(display_cluster_complete(&m, 1), None, "no such cluster");
    }
}
