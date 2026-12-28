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
    warning: Option<String>,
    pub open: bool,
    pub requested: std::cell::Cell<bool>,
    plan: Option<(Pose, Arc<Picture>)>,
    pub texture: Option<TextureId>,
}

#[derive(Default)]
struct Layer {
    overhead: Option<Vec<u8>>,
    crop: Option<Arc<Picture>>,
    failure: Option<String>,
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
    pub(crate) fn picture_state(&self, index: u16) -> &'static str {
        match self.pictures.layers.get(usize::from(index)) {
            Some(l) if l.overhead.is_some() => "ready",
            Some(l) if l.failure.is_some() => "failed",
            _ => "plan",
        }
    }
}

impl Pictures {
    pub(crate) fn receive(&mut self, i: usize, rgba: Vec<u8>) {
        let Some(layer) = self.layers.get_mut(i) else { return };
        if rgba.len() != SIDE * SIDE * 4 {
            layer.failure = Some("Incomplete BSP picture".into());
            return;
        }
        layer.overhead = Some(rgba);
        layer.failure = None;
        layer.crop = None;
        self.plan = None;
    }

    pub(crate) fn fail(&mut self, index: Option<usize>, reason: String) {
        for (i, layer) in self.layers.iter_mut().enumerate() {
            if index.is_none_or(|n| n == i) && layer.overhead.is_none() {
                layer.failure = Some(reason.clone());
            }
        }
    }

    pub(crate) fn warn(&mut self, reason: String) {
        self.warning.get_or_insert(reason);
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.layers.iter().find_map(|l| l.failure.as_deref()).or(self.warning.as_deref())
    }

    pub(crate) fn error_for(&self, index: u16) -> Option<&str> {
        self.layers.get(usize::from(index))?.failure.as_deref()
    }

    pub(crate) fn upload_rows(&mut self, mut upload: impl FnMut(usize, &Arc<Picture>) -> Option<TextureId>) {
        let Some(atlas) = &self.atlas else { return };
        for (i, layer) in self.layers.iter_mut().enumerate() {
            let walls = &atlas.parts[i].walls;
            let image = layer.overhead.as_deref();
            let pic = layer.crop.get_or_insert_with(|| Arc::new(crop(image, walls)));
            layer.texture = upload(i, pic);
        }
    }
}

const BACK: [u8; 4] = [22, 26, 32, 255];
const WALL: [u8; 4] = [205, 217, 226, 255];
const ACCENT: [u8; 4] = [85, 170, 255, 255];

fn covered(image: Option<&[u8]>, n: usize) -> bool {
    image.is_some_and(|bytes| bytes[4*n+3] != 0)
}

/// Wall coverage comes only from the standing cut. A floor mask is never ink.
fn sample(image: Option<&[u8]>, walls: &[u8], n: usize, ink: [u8; 4]) -> Option<[u8; 4]> {
    let line = u16::from(walls.get(n).copied().unwrap_or_default());
    let mut colour = if let Some(bytes) = image.filter(|_| covered(image, n)) {
        [0,1,2,3].map(|c| bytes[4*n+c])
    } else if line != 0 {
        BACK
    } else {
        return None;
    };
    let strength = if image.is_some() { line * 2 / 3 } else { line };
    for c in 0..3 {
        colour[c] = ((u16::from(colour[c]) * (255-strength) + u16::from(ink[c]) * strength) / 255) as u8;
    }
    Some(colour)
}

/// Fit the same structure to the row, preserving north and aspect.
fn crop(image: Option<&[u8]>, walls: &[u8]) -> Picture {
    let (mut x0, mut y0, mut x1, mut y1) = (SIDE, SIDE, 0, 0);
    for i in 0..SIDE*SIDE {
        if !covered(image, i) && walls.get(i).copied().unwrap_or_default() == 0 { continue; }
        x0 = x0.min(i % SIDE);
        x1 = x1.max(i % SIDE);
        y0 = y0.min(i / SIDE);
        y1 = y1.max(i / SIDE);
    }
    let mut rgba = BACK.repeat(192 * 108);
    if x0 <= x1 {
        let zoom = (184. / (x1 + 1 - x0) as f32).min(100. / (y1 + 1 - y0) as f32);
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (i % 192) as f32 - 95.5;
            let y = (i / 192) as f32 - 53.5;
            let x = (x / zoom + (x0 + x1 + 1) as f32 * 0.5).floor() as isize;
            let y = (y / zoom + (y0 + y1 + 1) as f32 * 0.5).floor() as isize;
            if (0..SIDE as isize).contains(&x) && (0..SIDE as isize).contains(&y)
                && let Some(colour) = sample(image, walls, y as usize * SIDE + x as usize, WALL)
            {
                pixel.copy_from_slice(&colour);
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
        let walls = &atlas.parts[i].walls;
        let hover = Some(i as u16) == pose.hover;
        let here = Some(i as u16) == pose.current;
        let faded = !here && !hover && pose.current.is_some();
        let image = layers[i].overhead.as_deref();
        let ink = if here || hover { ACCENT } else { WALL };
        for (n, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let Some(mut colour) = sample(image, walls, n, ink) else { continue };
            if faded {
                for c in 0..3 {
                    colour[c] = ((u16::from(colour[c])*3 + u16::from(BACK[c])*2)/5) as u8;
                }
            } else if (here || hover) && covered(image, n)
                && (n < SIDE || n >= SIDE * (SIDE - 1) || n % SIDE == 0 || n % SIDE == SIDE - 1
                    || [n-1,n+1,n-SIDE,n+SIDE].iter().any(|&p| !covered(image, p)))
            {
                // A restrained rim keeps narrow passages and their materials visible.
                for c in 0..3 {
                    let weight = if hover { 3u16 } else { 2u16 };
                    colour[c] = ((u16::from(colour[c])*(4-weight) + u16::from(ACCENT[c])*weight)/4) as u8;
                }
            }
            pixel.copy_from_slice(&colour);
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
    fn closing_faces_never_turn_into_filled_plans_or_crops() {
        let mut walls = vec![0; SIDE*SIDE];
        let n = 25*SIDE+25;
        walls[n] = 255;
        let part = Part { walls, mask: vec![255; SIDE*SIDE], ..Default::default() };
        let atlas = Atlas { parts: vec![part], ..Default::default() };
        let pose = Pose { current: Some(0), hover: None, eye: [0.;3], forward: [1.,0.,0.] };
        let plan = draw(&atlas, &[Layer::default()], &pose);
        assert_eq!(&plan[4*n..4*n+4], &ACCENT);
        assert_eq!(&plan[4*n+4..4*n+8], &BACK);
        assert_eq!(crop(None, &[]).rgba, BACK.repeat(192*108));
    }

    #[test]
    fn bsp_map_stacks_real_colours_and_row_crops_use_the_same_picture() {
        let n = 25 * SIDE + 25;
        let atlas = Atlas { parts: vec![Part::default(); 2], ..Default::default() };
        let layer = |x: usize, colour: [u8; 4]| {
            let mut bytes = vec![0; SIDE*SIDE*4];
            for dy in 0..5 {
                for dx in 0..5 {
                    let start = 4*(x+dx+dy*SIDE);
                    bytes[start..start+4].copy_from_slice(&colour);
                }
            }
            Layer { overhead: Some(bytes), ..Default::default() }
        };
        let red = [200, 80, 60, 255];
        let blue = [60, 90, 150, 255];
        let layers = [layer(n, red), layer(n+2, blue)];
        let mut pose = Pose { current: Some(0), hover: None, eye: [0.;3], forward: [1.,0.,0.] };
        let pixel = |rgba: &[u8], i: usize| [0,1,2,3].map(|k| rgba[i * 4 + k]);
        let base = draw(&atlas, &layers, &pose);
        let overlap = n + 2*SIDE + 3;
        assert_eq!(pixel(&base, overlap), red);
        assert_ne!(pixel(&base, n), red);
        assert_eq!(pixel(&base, n+7), BACK);
        assert_eq!(pixel(&base, n+6), [44,64,102,255]);
        pose.hover = Some(1);
        assert_eq!(pixel(&draw(&atlas, &layers, &pose), overlap), blue);
        let row = crop(layers[1].overhead.as_deref(), &[]);
        assert_eq!(pixel(&row.rgba, 54*192+96), blue);
    }
}
