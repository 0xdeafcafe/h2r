//! The picker draws from the level read, even with no World window or GPU.
//! Only decode a material when it has a sample below the local roof cut.
use std::collections::HashMap;
use map::{Map, TagId};
use scenario_edit::{
    MapSource,
    geometry::{self, LitWorld, WorldPart},
    native_view::sketch::image_within,
    save::MapReader,
    scene::{self, BitmapRole, Image, Sun},
};
use crate::atlas::{Atlas, Part, SIDE};

pub struct Layer {
    pub rgba: Vec<u8>,
    /// Partial pictures remain useful, but must be retried on the next open.
    pub warning: Option<String>,
}

pub struct Renderer {
    map: Map<MapReader>,
    files: assets::ResourceFiles,
    world: LitWorld,
    bases: HashMap<TagId, Result<Option<Image>, String>>,
    sun: Option<Sun>,
}

impl Renderer {
    pub fn new(source: &MapSource, loaded: Option<LitWorld>, sun: Option<Sun>) -> Result<Self, String> {
        let mut map = source.open().map_err(|e| e.to_string())?;
        let world = match loaded {
            Some(w) => w,
            None => {
                let mut raw = geometry::RawFiles::open(source).map_err(|e| e.to_string())?;
                geometry::world_parts_lit(&mut map, &mut raw).map_err(|e| e.to_string())?
            }
        };
        let mut files = assets::ResourceFiles::new();
        scene::set_resource_files(&mut files, source).map_err(|e| e.to_string())?;
        Ok(Self { map, files, world, bases: HashMap::new(), sun })
    }

    /// Transparent outside this structure. The same pixels supply the row
    /// crop and the composite. Keep the unmarked image in the cache.
    pub fn draw(&mut self, atlas: &Atlas, index: usize) -> Result<Layer, String> {
        let part = atlas.parts.get(index).ok_or("Missing floor plan")?;
        let tag = self.world.bsps.get(index).ok_or("Missing structure")?.bsp;
        let (_, range) = self.world.bsp_parts.iter().find(|(id, _)| *id == tag)
            .ok_or("Could not read the structure mesh")?;
        let mut pages = HashMap::new();
        let mut rgba = vec![0; SIDE * SIDE * 4];
        let mut depth = vec![f32::NEG_INFINITY; SIDE * SIDE];
        let floor = nearby_floor(part);
        let mut failed = None;
        for mesh in &self.world.parts[range.clone()] {
            if mesh.transparent || mesh.shader == TagId::NULL { continue; }
            let mut samples = Vec::new();
            for &tri in &mesh.tris {
                raster(atlas, &floor, mesh, tri, &depth, &mut samples);
            }
            if samples.is_empty() { continue; }
            let map = &mut self.map;
            let files = &mut self.files;
            let base = self.bases.entry(mesh.shader).or_insert_with(|| {
                let (template, ids) = scene::shader_bitmaps(map, mesh.shader).map_err(|e| e.to_string())?;
                if scene::template_blend(&template).see_through() { return Ok(None); }
                let Some(id) = ids.into_iter().find(|&id| {
                    map.tag(id).ok().and_then(|t| t.name.as_deref())
                        .is_some_and(|name| scene::bitmap_role(name) == BitmapRole::Diffuse)
                }) else { return Ok(None) };
                let header = tags::Image::read(map, id, 0).map_err(|e| e.to_string())?;
                let tex = image_within(&header, files, 128).ok_or("Could not decode a texture")?;
                Ok(Some(Image { width: tex.width, height: tex.height, rgba: tex.rgba.clone() }))
            });
            let base = match base {
                Ok(Some(base)) => base,
                Ok(None) => continue,
                Err(reason) => {
                    failed.get_or_insert_with(|| reason.clone());
                    continue;
                }
            };
            let page = mesh.lightmap.and_then(|key| {
                pages.entry(key).or_insert_with(|| {
                    let group = self.world.lightmaps.get(key.pages)?;
                    let header = tags::Image::read(map, group.bitmap, usize::from(key.page)).ok()?;
                    scene::lightmap_page(&header, group.palettes.get(usize::from(key.palette))?, files)
                }).as_ref()
            });
            if mesh.lightmap.is_some() && page.is_none() {
                failed.get_or_insert_with(|| "Could not read a lightmap page".to_string());
            }
            for sample in samples {
                let Sample { pixel, z, .. } = sample;
                if z <= depth[pixel] { continue; }
                let Some(uv) = sample.mix(&mesh.uvs) else { continue };
                let albedo = base.sample_linear(uv.map(|t| t.rem_euclid(1.)));
                let light = match (page, sample.mix(&mesh.lightmap_uvs)) {
                    (Some(page), Some(uv)) => scene::lightmap_light(page.sample_linear(uv)),
                    _ => {
                        let n = sample.mix(&mesh.normals).unwrap_or([0., 0., 1.]);
                        self.sun.map_or([1.; 3], |sun| {
                            let (colour, dir) = sun.light();
                            let diffuse = geometry::dot(n, dir).max(0.);
                            colour.map(|c| 0.35 + c * diffuse)
                        })
                    }
                };
                depth[pixel] = z;
                for c in 0..3 {
                    rgba[4*pixel+c] = ((light[c]*albedo[c]).max(0.).powf(1./2.2)*255.) as u8;
                }
                rgba[4*pixel+3] = 255;
            }
        }
        if !has_detail(&rgba) {
            return Err(failed.unwrap_or_else(|| "No textured street or room below the roof cut".into()));
        }
        Ok(Layer { rgba, warning: failed })
    }
}

/// Keep flat, blank and truncated pictures out of the cache, including on read.
pub fn has_detail(bytes: &[u8]) -> bool {
    if bytes.len() != SIDE * SIDE * 4 { return false; }
    let mut seen = Vec::new();
    for pixel in bytes.chunks_exact(4) {
        if pixel[3] == 0 { continue; }
        let rgb = [pixel[0], pixel[1], pixel[2]];
        if !seen.contains(&rgb) { seen.push(rgb); }
        if seen.len() >= 12 { return true; }
    }
    false
}

// The pathfinding mesh stops short of kerbs, stairs and door frames. Let
// adjacent pixels borrow a height, without extending streets beneath roofs.
fn nearby_floor(part: &Part) -> Vec<f32> {
    let mut out = part.floor.clone();
    if out.iter().all(|z| !z.is_finite()) {
        out.resize(SIDE * SIDE, 0.);
        out.fill(part.cut - 0.7);
        return out;
    }
    for (i, &z) in part.floor.iter().enumerate() {
        if !z.is_finite() { continue; }
        let (x,y) = (i%SIDE, i/SIDE);
        for row in y.saturating_sub(2)..=(y+2).min(SIDE-1) {
            for col in x.saturating_sub(2)..=(x+2).min(SIDE-1) {
                let f = &mut out[row*SIDE+col];
                if !f.is_finite() { *f = z; }
            }
        }
    }
    out
}

struct Sample {
    pixel: usize,
    z: f32,
    vertices: [usize; 3],
    weight: [f32; 3],
}

impl Sample {
    fn mix<const N: usize>(&self, values: &[[f32; N]]) -> Option<[f32; N]> {
        let [a,b,c] = self.vertices.map(|i| values.get(i));
        let (a,b,c) = (a?,b?,c?);
        let [u,v,w] = self.weight;
        Some(std::array::from_fn(|k| u*a[k]+v*b[k]+w*c[k]))
    }
}

fn raster(atlas: &Atlas, floor: &[f32], mesh: &WorldPart, tri: [u32;3], depth: &[f32], out: &mut Vec<Sample>) {
    let vertices = tri.map(|i| i as usize);
    let [Some(a),Some(b),Some(c)] = vertices.map(|i| mesh.positions.get(i).copied()) else { return };
    let [[ax,ay],[bx,by],[cx,cy]] = [a,b,c].map(|p| atlas.project(p));
    let det = (by-cy)*(ax-cx) + (cx-bx)*(ay-cy);
    if !det.is_finite() || det.abs() < 1e-6 { return; }
    let (left,right) = (ax.min(bx).min(cx), ax.max(bx).max(cx));
    let (top,bottom) = (ay.min(by).min(cy), ay.max(by).max(cy));
    if (right-left).max(bottom-top) > SIDE as f32 * 0.7 { return; }
    for y in top as usize..(bottom.ceil() as usize).min(SIDE) {
        for x in left as usize..(right.ceil() as usize).min(SIDE) {
            let pixel = y*SIDE+x;
            let ground = floor[pixel];
            if !ground.is_finite() { continue; }
            let (dx,dy) = (x as f32+0.5-cx, y as f32+0.5-cy);
            let u = ((by-cy)*dx + (cx-bx)*dy)/det;
            let v = ((cy-ay)*dx + (ax-cx)*dy)/det;
            let w = 1.-u-v;
            if u.min(v).min(w) < -1e-5 { continue; }
            let z = a[2]*u+b[2]*v+c[2]*w;
            if z > depth[pixel] && (ground-1.0..=ground+0.65).contains(&z) {
                out.push(Sample { pixel, z, vertices, weight: [u,v,w] });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_textured_layer_can_be_a_cache_hit() {
        let mut bytes = [120, 128, 132, 255].repeat(SIDE*SIDE);
        assert!(!has_detail(&bytes));
        for n in 0..24 { bytes[4*n] = n as u8; }
        assert!(has_detail(&bytes));
        assert!(!has_detail(&bytes[4..]));
        for pixel in bytes.chunks_exact_mut(4) { pixel[3] = 0; }
        assert!(!has_detail(&bytes));
    }

    #[test]
    fn local_street_height_cuts_roofs_and_sealing_faces() {
        let atlas = Atlas { span: SIDE as f32, ..Default::default() };
        let depth = vec![f32::NEG_INFINITY; SIDE*SIDE];
        let floor = vec![7.; SIDE*SIDE];
        let triangle = |wide: f32, z| {
            let mesh = WorldPart {
                positions: vec![[-wide,-wide,z], [wide,-wide,z], [0.,wide,z]],
                ..WorldPart::default()
            };
            let mut out = vec![];
            raster(&atlas, &floor, &mesh, [0,1,2], &depth, &mut out);
            out.len()
        };
        assert!(triangle(10., 7.) > 0);
        assert_eq!(triangle(10., 8.), 0);
        assert_eq!(triangle(10., 2.), 0);
        assert_eq!(triangle(160., 7.), 0);
    }
}
