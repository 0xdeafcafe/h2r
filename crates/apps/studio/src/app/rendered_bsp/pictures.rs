//! The picker, the API and hover tips share one set of pictures.
//! Floor coverage is also the hit test, including under another floor.
use std::sync::Arc;
use dear_imgui_rs::TextureId;
use level_view::atlas::{Atlas, SIDE};
use super::{App, RenderedBsp};
use crate::app::map_pack::Picture;

#[derive(Default)]
pub(crate) struct Pictures {
    pub atlas: Option<Atlas>,
    layers: Vec<Layer>,
    pub open: bool,
    pub requested: std::cell::Cell<bool>,
    plan: Option<(Pose, Arc<Picture>)>,
    pub texture: Option<TextureId>,
}

#[derive(Default)]
struct Layer {
    overhead: Option<Vec<u8>>,
    eye: Option<Arc<Picture>>,
    fallback: Option<Arc<Picture>>,
    texture: Option<TextureId>,
}

#[derive(PartialEq)]
struct Pose {
    current: Option<u16>,
    hover: Option<u16>,
    eye: [f32; 3],
    forward: [f32; 3],
}

impl App {
    pub(crate) fn prepare_bsp_map(&mut self) {
        if self.areas.rendered.pictures.atlas.is_some() || self.session.collision().is_none() {
            return;
        }
        let atlas = Atlas::new(&self.session);
        let pictures = &mut self.areas.rendered.pictures;
        pictures.layers.resize_with(atlas.parts.len(), Default::default);
        pictures.atlas = Some(atlas);
    }

    pub(crate) fn bsp_atlas(&self) -> Option<&Atlas> {
        self.areas.rendered.pictures.atlas.as_ref()
    }

    pub(crate) fn bsp_hits(&self, xy: [f32; 2]) -> Vec<u16> {
        self.bsp_atlas().map_or_else(Vec::new, |a| a.hits(xy))
    }

    pub(crate) fn bsp_cycle(&self, xy: [f32; 2]) -> Option<u16> {
        self.bsp_atlas()?.cycle(xy, self.bsp_now())
    }

    pub(crate) fn bsp_thumbnail(&self, index: u16) -> Option<TextureId> {
        let pictures = &self.areas.rendered.pictures;
        if pictures.atlas.is_none() {
            pictures.requested.set(true);
            crate::perf::keep_drawing("BSP preview");
        }
        pictures.layers.get(usize::from(index))?.texture
    }

    pub(crate) fn bsp_map_texture(&self) -> Option<TextureId> {
        self.areas.rendered.pictures.texture
    }

    pub(crate) fn bsp_map_picture(&mut self) -> Option<Arc<Picture>> {
        self.prepare_bsp_map();
        let camera = self.session.camera();
        let r = &mut self.areas.rendered;
        let pose = Pose {
            current: r.current, hover: r.hover, eye: camera.eye(), forward: camera.forward(),
        };
        let pictures = &mut r.pictures;
        if let Some((old, pic)) = &pictures.plan && old == &pose {
            return Some(pic.clone());
        }
        let atlas = pictures.atlas.as_ref()?;
        if atlas.parts.is_empty() { return None; }
        let rgba = draw(atlas, &pictures.layers, &pose);
        let pic = Arc::new(Picture { width: SIDE as u32, height: SIDE as u32, rgba });
        pictures.plan = Some((pose, pic.clone()));
        Some(pic)
    }
}

impl RenderedBsp {
    #[cfg(feature = "native")]
    pub(crate) fn picture_state(&self, index: u16) -> (&'static str, &'static str) {
        let layer = self.pictures.layers.get(usize::from(index));
        let state = |ready| if ready { "ready" } else { "shape" };
        (state(layer.is_some_and(|l| l.eye.is_some())), state(layer.is_some_and(|l| l.overhead.is_some())))
    }
}

impl Pictures {
    #[cfg(feature = "native")]
    pub(crate) fn receive(&mut self, i: usize, overhead: bool, rgba: Vec<u8>) {
        let Some(layer) = self.layers.get_mut(i) else { return };
        if overhead && rgba.len() == SIDE * SIDE * 4 {
            layer.overhead = Some(rgba);
            self.plan = None;
        } else if !overhead && rgba.len() == 192 * 108 * 4 {
            layer.eye = Some(Arc::new(Picture { width: 192, height: 108, rgba }));
        }
    }

    pub(crate) fn upload_rows(&mut self, mut upload: impl FnMut(usize, &Arc<Picture>) -> Option<TextureId>) {
        let Some(atlas) = &self.atlas else { return };
        for (i, layer) in self.layers.iter_mut().enumerate() {
            if layer.eye.is_none() && layer.fallback.is_none() && !atlas.parts[i].mask.contains(&255) {
                continue;
            }
            let pic = layer.eye.as_ref().unwrap_or_else(|| {
                layer.fallback.get_or_insert_with(|| Arc::new(shape(&atlas.parts[i].mask)))
            });
            layer.texture = upload(i, pic);
        }
    }
}

const BACK: [u8; 4] = [22, 26, 32, 255];
const FLOOR: [u8; 4] = [157, 179, 187, 255];
const ACCENT: [u8; 4] = [85, 170, 255, 255];

/// Fit the missing view to its own footprint, keeping the plan's north.
fn shape(mask: &[u8]) -> Picture {
    let (mut x0, mut y0, mut x1, mut y1) = (SIDE, SIDE, 0, 0);
    for (i, &v) in mask.iter().enumerate() {
        if v == 0 { continue; }
        x0 = x0.min(i % SIDE);
        x1 = x1.max(i % SIDE);
        y0 = y0.min(i / SIDE);
        y1 = y1.max(i / SIDE);
    }
    let mut rgba = BACK.repeat(192 * 108);
    if x0 <= x1 {
        let zoom = (180. / (x1 + 1 - x0) as f32).min(96. / (y1 + 1 - y0) as f32);
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (i % 192) as f32 - 95.5;
            let y = (i / 192) as f32 - 53.5;
            let x = (x / zoom + (x0 + x1 + 1) as f32 * 0.5).floor() as isize;
            let y = (y / zoom + (y0 + y1 + 1) as f32 * 0.5).floor() as isize;
            if (0..SIDE as isize).contains(&x) && (0..SIDE as isize).contains(&y)
                && mask[y as usize * SIDE + x as usize] != 0
            {
                pixel.copy_from_slice(&FLOOR);
            }
        }
    }
    Picture { width: 192, height: 108, rgba }
}

fn draw(atlas: &Atlas, layers: &[Layer], pose: &Pose) -> Vec<u8> {
    let mut rgba = BACK.repeat(SIDE * SIDE);
    let mut order: Vec<_> = (0..atlas.parts.len()).collect();
    order.sort_by_key(|&i| (Some(i as u16) == pose.hover, Some(i as u16) == pose.current));
    for i in order {
        let mask = &atlas.parts[i].mask;
        let highlight = Some(i as u16) == pose.hover;
        let faded = Some(i as u16) != pose.current && pose.current.is_some();
        let image = layers[i].overhead.as_deref();
        for (n, &hit) in mask.iter().enumerate() {
            if hit == 0 { continue; }
            let pixel = &mut rgba[4*n..4*n+4];
            let colour = image.map_or(&FLOOR[..], |bytes| &bytes[4*n..4*n+4]);
            pixel.copy_from_slice(colour);
            if highlight {
                if n < SIDE || n >= SIDE * (SIDE - 1) || n % SIDE == 0 || n % SIDE == SIDE - 1
                    || [n-1, n+1, n-SIDE, n+SIDE].iter().any(|&p| mask[p] == 0)
                {
                    pixel.copy_from_slice(&ACCENT);
                } else {
                    for k in 0..3 {
                        pixel[k] = ((u16::from(colour[k]) + u16::from(ACCENT[k])) / 2) as u8;
                    }
                }
            } else if faded {
                let [r,g,b] = [colour[0], colour[1], colour[2]].map(u16::from);
                pixel[..3].fill(((r * 3 + g * 6 + b) / 30) as u8);
            }
        }
    }
    marker(&mut rgba, atlas.project(pose.eye), pose.forward);
    rgba
}

fn marker(rgba: &mut [u8], at: [f32; 2], [fx, fy, _]: [f32; 3]) {
    let [x, y] = at.map(|v| v.clamp(10., SIDE as f32 - 11.).round() as i32);
    let (sin, cos) = (-fy).atan2(fx).sin_cos();
    for dy in -10..=10 {
        for dx in -10..=10 {
            let along = dx as f32 * cos + dy as f32 * sin;
            let side = (dy as f32 * cos - dx as f32 * sin).abs();
            let inside = |pad: f32| along >= -3. - side * 0.55 - pad && side < (9. - along) * 0.39 + pad;
            if !inside(1.3) { continue; }
            let n = 4 * ((y+dy) as usize * SIDE + (x+dx) as usize);
            rgba[n..n+4].copy_from_slice(if inside(0.) { &[255; 4] } else { &BACK });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_view::atlas::Part;

    #[test]
    fn bsp_map_stacks_real_colours_and_never_tints_outside_the_floor() {
        let n = 25 * SIDE + 25;
        let part = |pixels: &[usize]| {
            let mut mask = vec![0; SIDE * SIDE];
            for &i in pixels { mask[i] = 255; }
            Part { mask, ..Part::default() }
        };
        let atlas = Atlas {
            parts: vec![part(&[n, n+1]), part(&[n+1, n+2])], ..Default::default()
        };
        let layer = |rgb: [u8; 4]| Layer {
            overhead: Some(rgb.repeat(SIDE * SIDE)), ..Default::default()
        };
        let layers = [layer([200, 80, 60, 255]), layer([60, 90, 150, 255])];
        let mut pose = Pose {
            current: Some(0), hover: None, eye: [0.; 3], forward: [1., 0., 0.],
        };
        let pixel = |rgba: &[u8], i: usize| [0,1,2,3].map(|k| rgba[i * 4 + k]);
        let base = draw(&atlas, &layers, &pose);
        assert_eq!(pixel(&base, n+1), [200, 80, 60, 255]);
        assert_eq!(pixel(&base, n+2), [29, 29, 29, 255]);
        pose.hover = Some(1);
        let lit = draw(&atlas, &layers, &pose);
        for (i, (a, b)) in base.chunks_exact(4).zip(lit.chunks_exact(4)).enumerate() {
            if a != b { assert!(i == n+1 || i == n+2); }
        }
        assert_eq!(pixel(&lit, n+1), ACCENT);
        assert_eq!(pixel(&lit, n+2), ACCENT);
        assert_eq!(pixel(&lit, n+3), BACK);
        pose.current = Some(1);
        pose.hover = None;
        let swapped = draw(&atlas, &layers, &pose);
        assert_eq!(pixel(&swapped, n+1), [60, 90, 150, 255]);
    }
}
