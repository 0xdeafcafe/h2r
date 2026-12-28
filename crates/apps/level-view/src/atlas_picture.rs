//! Each BSP has the full resolution of the picker, even when it occupies a
//! tiny corner of the level. Draw only the materials below the local cut.
use std::collections::HashMap;

use map::{Map, TagId};
use scenario_edit::{
    MapSource,
    geometry::{self, LitWorld},
    native_view::sketch::image_within,
    save::MapReader,
    scene::{self, BitmapRole, Image},
};

use crate::atlas::{Atlas, PIXELS};

pub struct Layer {
    pub rgba: Vec<u8>,
    /// Partial pictures remain useful, but must be retried on the next open.
    pub warning: Option<String>,
}

pub struct Renderer {
    map: Map<MapReader>,
    files: assets::ResourceFiles,
    world: LitWorld,
    bases: HashMap<TagId, Result<Option<Vec<Image>>, String>>,
}

impl Renderer {
    pub fn new(source: &MapSource, loaded: Option<LitWorld>) -> Result<Self, String> {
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
        Ok(Self { map, files, world, bases: HashMap::new() })
    }

    /// Transparent outside this structure. The same pixels supply the row
    /// crop and the composite. Keep the unmarked image in the cache.
    pub fn draw(&mut self, atlas: &Atlas, index: usize) -> Result<Layer, String> {
        let part = atlas.parts.get(index).ok_or("Missing floor plan")?;
        let tag = self.world.bsps.get(index).ok_or("Missing structure")?.bsp;
        let (_, range) = self.world.bsp_parts.iter().find(|(id, _)| *id == tag)
            .ok_or("Could not read the structure mesh")?;
        let mut rgba = vec![0; PIXELS * PIXELS * 4];
        let mut depth = vec![f32::NEG_INFINITY; PIXELS * PIXELS];
        let floor = part.heights(atlas);
        if floor.len() != PIXELS * PIXELS || !floor.iter().any(|z| z.is_finite()) {
            return Err("Could not locate a street or room for the roof cut".into());
        }
        let mut failed = None;
        let mut samples = Vec::new();
        let mut runs = Vec::new();
        for mesh in &self.world.parts[range.clone()] {
            if mesh.transparent || mesh.shader == TagId::NULL { continue; }
            samples.clear();
            runs.clear();
            for &tri in &mesh.tris {
                let [Some(a), Some(b), Some(c)] = tri.map(|i| mesh.positions.get(i as usize).copied()) else { continue };
                let points = [a, b, c].map(|p| {
                    let [x, y] = part.frame.local(atlas.project(p));
                    [x, y, p[2]]
                });
                let [Some(u), Some(v), Some(w)] = tri.map(|i| mesh.uvs.get(i as usize).copied()) else { continue };
                if let Some(gradient) = raster(points, [u, v, w], &floor, &depth, &mut samples) {
                    runs.push((samples.len(), gradient));
                }
            }
            if samples.is_empty() { continue; }
            let base = self.bases.entry(mesh.shader)
                .or_insert_with(|| read_base(&mut self.map, &mut self.files, mesh.shader));
            let levels = match base {
                Ok(Some(levels)) => levels,
                Ok(None) => continue,
                Err(reason) => {
                    failed.get_or_insert_with(|| reason.clone());
                    continue;
                }
            };
            // An orthographic projection has constant UV derivatives across
            // each triangle. Select the mip pair once for the whole run.
            let mut first = 0;
            for &(end, gradient) in &runs {
                let filter = Filter::new(levels, gradient);
                for &Sample { pixel, z, uv } in &samples[first..end] {
                    if z <= depth[pixel] { continue; }
                    depth[pixel] = z;
                    rgba[4*pixel..4*pixel+4].copy_from_slice(&filter.colour(uv));
                }
                first = end;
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
    if bytes.len() != PIXELS * PIXELS * 4 { return false; }
    let mut seen = Vec::new();
    for pixel in bytes.chunks_exact(4) {
        if pixel[3] == 0 { continue; }
        let rgb = [pixel[0], pixel[1], pixel[2]];
        if !seen.contains(&rgb) { seen.push(rgb); }
        if seen.len() >= 12 { return true; }
    }
    false
}

fn read_base(map: &mut Map<MapReader>, files: &mut assets::ResourceFiles, shader: TagId) -> Result<Option<Vec<Image>>, String> {
    let (template, ids) = scene::shader_bitmaps(map, shader).map_err(|e| e.to_string())?;
    if scene::template_blend(&template).see_through() { return Ok(None); }
    let Some(id) = ids.into_iter().find(|&id| {
        map.tag(id).ok().and_then(|t| t.name.as_deref())
            .is_some_and(|name| scene::bitmap_role(name) == BitmapRole::Diffuse)
    }) else { return Ok(None) };
    let header = tags::Image::read(map, id, 0).map_err(|e| e.to_string())?;
    let tex = image_within(&header, files, 256).ok_or("Could not decode a texture")?;
    if tex.width == 0 || tex.height == 0 || tex.rgba.len() != tex.width as usize * tex.height as usize * 4 {
        return Err("Incomplete base texture".into());
    }
    let mut levels = vec![Image { width: tex.width, height: tex.height, rgba: tex.rgba.clone() }];
    // Reuse the authored mip chain. A loose bitmap can have just one level.
    while let Some(last) = levels.last() && (last.width > 1 || last.height > 1) {
        let width = (last.width / 2).max(1);
        let height = (last.height / 2).max(1);
        let next = match tex.mips.get(levels.len() - 1) {
            Some(bytes) if bytes.len() == (width * height * 4) as usize => Image { width, height, rgba: bytes.clone() },
            _ => last.half(),
        };
        levels.push(next);
    }
    Ok(Some(levels))
}

struct Filter<'a> {
    fine: &'a Image,
    coarse: &'a Image,
    blend: f32,
}

impl<'a> Filter<'a> {
    fn new(levels: &'a [Image], gradient: [[f32; 2]; 2]) -> Self {
        let texels = gradient.map(|[u, v]| {
            (u * levels[0].width as f32).powi(2) + (v * levels[0].height as f32).powi(2)
        });
        let last = levels.len() - 1;
        let lod = (0.5 * texels[0].max(texels[1]).max(1.).log2()).min(last as f32);
        let index = lod as usize;
        Self { fine: &levels[index], coarse: &levels[(index + 1).min(last)], blend: lod.fract() }
    }

    fn colour(&self, uv: [f32; 2]) -> [u8; 4] {
        let a = bilinear(self.fine, uv);
        let b = if self.blend > 0. { bilinear(self.coarse, uv) } else { a };
        let [r, g, b] = [0, 1, 2].map(|k| a[k] + self.blend * (b[k] - a[k]));
        // Uniform light, with a soft shoulder on the brightest channel.
        // One gain for all three channels preserves the material's hue.
        // Black stays black and white reaches 255 without clipping pale roads.
        let gain = 3. * 255. / (255. + 2. * r.max(g).max(b));
        let [r, g, b] = [r, g, b].map(|c| (c * gain).round() as u8);
        [r, g, b, 255]
    }
}

// Filter the encoded base map as a tiled texture, wrapping both taps even
// when a pixel straddles the seam between two repeats.
fn bilinear(image: &Image, uv: [f32; 2]) -> [f32; 3] {
    let axis = |t: f32, size: u32| {
        let pos = t.rem_euclid(1.) * size as f32 - 0.5;
        let first = (pos.floor() as i32).rem_euclid(size as i32) as usize;
        (first, (first + 1) % size as usize, pos - pos.floor())
    };
    let (x, xx, fx) = axis(uv[0], image.width);
    let (y, yy, fy) = axis(uv[1], image.height);
    let at = |x: usize, y: usize| 4 * (y * image.width as usize + x);
    let (a, b, c, d) = (at(x, y), at(xx, y), at(x, yy), at(xx, yy));
    [0, 1, 2].map(|k| {
        let texel = |i: usize| f32::from(image.rgba[i + k]);
        let top = texel(a) + fx * (texel(b) - texel(a));
        let bottom = texel(c) + fx * (texel(d) - texel(c));
        top + fy * (bottom - top)
    })
}

struct Sample {
    pixel: usize,
    z: f32,
    uv: [f32; 2],
}

fn raster(
    points: [[f32; 3]; 3], uv: [[f32; 2]; 3], floor: &[f32], depth: &[f32], out: &mut Vec<Sample>,
) -> Option<[[f32; 2]; 2]> {
    let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] = points;
    let det = (by-cy)*(ax-cx) + (cx-bx)*(ay-cy);
    if !det.is_finite() || det.abs() < 1e-6 { return None; }
    let (left,right) = (ax.min(bx).min(cx), ax.max(bx).max(cx));
    let (top,bottom) = (ay.min(by).min(cy), ay.max(by).max(cy));
    if (right-left).max(bottom-top) > PIXELS as f32 * 0.7 { return None; }
    let first = out.len();
    let mix = |u: f32, v: f32| [0, 1].map(|k| u * (uv[0][k] - uv[2][k]) + v * (uv[1][k] - uv[2][k]));
    for y in top as usize..(bottom.ceil() as usize).min(PIXELS) {
        for x in left as usize..(right.ceil() as usize).min(PIXELS) {
            let pixel = y*PIXELS+x;
            let ground = floor[pixel];
            if !ground.is_finite() { continue; }
            let (dx,dy) = (x as f32+0.5-cx, y as f32+0.5-cy);
            let u = ((by-cy)*dx + (cx-bx)*dy)/det;
            let v = ((cy-ay)*dx + (ax-cx)*dy)/det;
            let w = 1.-u-v;
            if u.min(v).min(w) < -1e-5 { continue; }
            let z = az*u+bz*v+cz*w;
            if z > depth[pixel] && (ground-1.0..=ground+0.65).contains(&z) {
                let offset = mix(u, v);
                out.push(Sample { pixel, z, uv: [offset[0] + uv[2][0], offset[1] + uv[2][1]] });
            }
        }
    }
    (out.len() > first).then(|| [mix((by-cy)/det, (cy-ay)/det), mix((cx-bx)/det, (ax-cx)/det)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_textured_layer_can_be_a_cache_hit() {
        let mut bytes = [120, 128, 132, 255].repeat(PIXELS*PIXELS);
        assert!(!has_detail(&bytes));
        for n in 0..24 { bytes[4*n] = n as u8; }
        assert!(has_detail(&bytes));
        assert!(!has_detail(&bytes[4..]));
        for pixel in bytes.chunks_exact_mut(4) { pixel[3] = 0; }
        assert!(!has_detail(&bytes));
    }

    #[test]
    fn local_street_height_cuts_roofs_and_sealing_faces() {
        let depth = vec![f32::NEG_INFINITY; PIXELS*PIXELS];
        let floor = vec![7.; PIXELS*PIXELS];
        let triangle = |wide: f32, z| {
            let mid = PIXELS as f32 / 2.;
            let points = [[mid-wide, mid-wide, z], [mid+wide, mid-wide, z], [mid, mid+wide, z]];
            let mut out = vec![];
            let _ = raster(points, [[0.; 2]; 3], &floor, &depth, &mut out);
            out.len()
        };
        assert!(triangle(10., 7.) > 0);
        assert_eq!(triangle(10., 8.), 0);
        assert_eq!(triangle(10., 2.), 0);
        assert_eq!(triangle(PIXELS as f32 * 0.4, 7.), 0);
    }

    #[test]
    fn tiled_materials_filter_at_the_projected_scale_under_even_light() {
        let image = Image { width: 2, height: 1, rgba: vec![40, 20, 0, 255, 200, 200, 200, 255] };
        let levels = image.mip_chain();
        let fine = Filter::new(&levels, [[0.1, 0.], [0., 0.1]]);
        let [r, g, b, a] = fine.colour([0.25, 0.5]);
        assert!(r > 80 && r.abs_diff(g * 2) <= 1);
        assert_eq!((b, a), (0, 255));
        assert_eq!(fine.colour([0.25, 0.5]), fine.colour([-0.75, 0.5]));
        let coarse = Filter::new(&levels, [[1., 0.], [0., 0.1]]);
        assert_eq!(coarse.colour([0.25, 0.5]), coarse.colour([0.75, 0.5]));
        assert_eq!(coarse.colour([0.25, 0.5]), fine.colour([0., 0.5]));
        assert!(coarse.colour([0.25, 0.5])[0] < fine.colour([0.75, 0.5])[0]);
    }

    #[test]
    fn uv_gradients_follow_the_actual_triangle_in_layer_pixels() {
        let floor = vec![0.; PIXELS*PIXELS];
        let depth = vec![f32::NEG_INFINITY; PIXELS*PIXELS];
        let mut samples = Vec::new();
        let gradient = raster(
            [[1., 1., 0.], [5., 1., 0.], [1., 9., 0.]],
            [[0., 0.], [1., 0.], [0., 1.]],
            &floor, &depth, &mut samples,
        ).unwrap();
        assert_eq!(gradient, [[0.25, 0.], [0., 0.125]]);
        assert_eq!(samples[0].uv, [0.125, 0.0625]);
    }
}
