//! The worker prepares the images. The panel places them as textured quads,
//! so moving its camera never rerasterises geometry or reads a cache file.
use std::sync::Arc;
use dear_imgui_rs::TextureId;
use level_view::atlas::{Atlas, Frame, PIXELS, SIDE};
use super::{App, RenderedBsp};
use crate::app::map_pack::Picture;

mod layer;
pub(crate) use layer::Prepared;

#[derive(Default)]
pub(crate) struct Pictures {
    pub atlas: Option<Arc<Atlas>>,
    pub layers: Vec<Layer>,
    warning: Option<String>,
    pub open: bool,
    pub pending: bool,
    /// A pick made before the first wall plan. Only complete its camera
    /// move if the user hasn't flown elsewhere meanwhile.
    pub entry: Option<(u16, [f32; 3])>,
    pub requested: std::cell::Cell<bool>,
    view: Option<(Option<u16>, Frame)>,
}

pub(crate) struct Layer {
    pub data: Prepared,
    pub texture: Option<TextureId>,
    pub row: Option<TextureId>,
    tip: Option<TextureId>,
    failure: Option<String>,
}

impl Layer {
    fn new(data: Prepared) -> Self {
        Self { data, texture: None, row: None, tip: None, failure: None }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Browser and explicit cold exports. Native frames receive the plan
    /// from the worker started at level open.
    pub(crate) fn prepare_bsp_map(&mut self) {
        if self.bsp_atlas().is_some() || self.session.collision().is_none() { return; }
        let atlas = Arc::new(Atlas::new(&self.session));
        let layers = atlas.parts.iter().map(Prepared::plan).collect();
        self.areas.rendered.pictures.install(atlas, layers);
    }

    pub(crate) fn bsp_atlas(&self) -> Option<&Atlas> {
        self.areas.rendered.pictures.atlas.as_deref()
    }

    pub(crate) fn bsp_hits(&self, xy: [f32; 2]) -> Vec<u16> {
        let pictures = &self.areas.rendered.pictures;
        let Some(atlas) = &pictures.atlas else { return Vec::new() };
        let at = pictures.frame(self.bsp_now()).point(xy);
        let floors = atlas.hits(at);
        pictures.layers.iter().enumerate().filter_map(|(i, layer)| {
            let on = if layer.data.textured { layer.data.contains(at) } else { floors.contains(&(i as u16)) };
            on.then_some(i as u16)
        }).collect()
    }

    pub(crate) fn bsp_cycle(&self, xy: [f32; 2]) -> Option<u16> {
        let hits = self.bsp_hits(xy);
        let first = *hits.first()?;
        Some(hits.windows(2).find(|pair| Some(pair[0]) == self.bsp_now()).map_or(first, |pair| pair[1]))
    }

    pub(crate) fn bsp_thumbnail(&self, index: u16) -> Option<TextureId> {
        let pictures = &self.areas.rendered.pictures;
        if pictures.atlas.is_none() {
            pictures.requested.set(true);
            crate::perf::keep_drawing("BSP preview");
        }
        pictures.layers.get(usize::from(index))?.tip
    }

    /// The API flattens the layers only when it needs an actual file.
    pub(crate) fn bsp_map_picture(&mut self) -> Option<Arc<Picture>> {
        self.prepare_bsp_map();
        let camera = self.session.camera();
        let r = &self.areas.rendered;
        let atlas = r.pictures.atlas.as_ref()?;
        if atlas.parts.is_empty() { return None; }
        let view = r.pictures.frame(r.current);
        let mut rgba = draw(&r.pictures.layers, view, r.current, r.hover);
        marker(&mut rgba, view.local(atlas.project(camera.eye())), camera.forward());
        Some(Arc::new(Picture { width: PIXELS as u32, height: PIXELS as u32, rgba }))
    }
}

impl RenderedBsp {
    pub(crate) fn picture_state(&self, index: u16) -> &'static str {
        match self.pictures.layers.get(usize::from(index)) {
            Some(l) if l.data.textured => "ready",
            Some(l) if l.failure.is_some() => "failed",
            _ => "plan",
        }
    }
}

impl Pictures {
    pub(crate) fn install(&mut self, atlas: Arc<Atlas>, layers: Vec<Prepared>) {
        self.pending = false;
        // A cold PNG export may have made a temporary plan while the
        // worker owned the exact mesh runs. Keep its layers and atlas paired.
        self.reset();
        self.layers = layers.into_iter().map(Layer::new).collect();
        self.atlas = Some(atlas);
    }

    pub(crate) fn receive(&mut self, i: usize, data: Prepared) {
        if let Some(layer) = self.layers.get_mut(i) { *layer = Layer::new(data); }
    }

    pub(crate) fn reset(&mut self) { self.view = None; }

    pub(crate) fn frame(&self, current: Option<u16>) -> Frame {
        if let Some((at, view)) = self.view && current == at { return view; }
        self.atlas.as_ref().map_or_else(Frame::default, |a| a.focus(current))
    }

    pub(crate) fn set_frame(&mut self, current: Option<u16>, frame: Frame) {
        self.view = Some((current, frame));
    }

    pub(crate) fn fail(&mut self, index: Option<usize>, reason: String) {
        self.pending = false;
        if self.layers.is_empty() { self.warn(reason); return; }
        for (i, layer) in self.layers.iter_mut().enumerate() {
            if index.is_none_or(|n| n == i) && !layer.data.textured {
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

    pub(crate) fn upload(&mut self, mut upload: impl FnMut(usize, &str, &Arc<Picture>) -> Option<TextureId>) {
        for (i, layer) in self.layers.iter_mut().enumerate() {
            layer.texture = upload(i, "layer", &layer.data.image);
            layer.row = upload(i, "row", &layer.data.row);
            layer.tip = upload(i, "tip", &layer.data.tip);
        }
    }
}

const BACK: [u8; 4] = [22, 26, 32, 255];
const WALL: [u8; 4] = [205, 217, 226, 255];
const ACCENT: [u8; 4] = [85, 170, 255, 255];

pub(crate) const DIM: f32 = 0.79;

fn draw(layers: &[Layer], view: Frame, current: Option<u16>, hover: Option<u16>) -> Vec<u8> {
    let mut rgba = BACK.repeat(PIXELS * PIXELS);
    let mut order: Vec<_> = (0..layers.len()).collect();
    order.sort_by_key(|&i| (Some(i as u16) == hover, Some(i as u16) == current));
    for i in order {
        let data = &layers[i].data;
        let here = Some(i as u16) == current;
        let dim = !here && current.is_some() && Some(i as u16) != hover;
        let min = view.local(data.frame.min);
        let size = PIXELS as f32 * data.frame.span / view.span;
        let side = data.image.width as usize;
        for y in min[1] as usize..((min[1]+size).ceil() as usize).min(PIXELS) {
            for x in min[0] as usize..((min[0]+size).ceil() as usize).min(PIXELS) {
                let [u,v] = [x,y].map(|n| n as f32 + 0.5);
                let sx = ((u-min[0]) * side as f32 / size) as usize;
                let sy = ((v-min[1]) * side as f32 / size) as usize;
                if sx >= side || sy >= side { continue; }
                let at = 4*(sy*side+sx);
                let from = &data.image.rgba[at..at+4];
                if from[3] == 0 { continue; }
                let alpha = f32::from(from[3])/255.;
                let start = 4*(y*PIXELS+x);
                for c in 0..3 {
                    let before = f32::from(rgba[start+c]);
                    let after = f32::from(from[c]) * if dim { DIM } else { 1. };
                    rgba[start+c] = (before + (after-before)*alpha).round() as u8;
                }
            }
        }
        if here {
            for edge in &data.edges {
                let [a,b] = edge.map(|p| [0,1].map(|k| min[k] + f32::from(p[k])*size/side as f32));
                let vertical = a[0] == b[0];
                let axis = usize::from(vertical);
                let across = a[1-axis].floor() as i32;
                if !(0..PIXELS as i32).contains(&across) { continue; }
                for along in a[axis] as usize..(b[axis].ceil() as usize).min(PIXELS) {
                    let n = if vertical { along * PIXELS + across as usize } else { across as usize * PIXELS + along };
                    rgba[4*n..4*n+4].copy_from_slice(&ACCENT);
                }
            }
        }
    }
    rgba
}

fn marker(rgba: &mut [u8], at: [f32; 2], [fx, fy, _]: [f32; 3]) {
    if at.iter().any(|v| !(0.0..PIXELS as f32).contains(v)) { return; }
    let [x,y] = at.map(|v| v.round() as i32);
    let (sin, cos) = (-fy).atan2(fx).sin_cos();
    for dy in -20..=20 {
        for dx in -20..=20 {
            if !(0..PIXELS as i32).contains(&(x+dx)) || !(0..PIXELS as i32).contains(&(y+dy)) { continue; }
            let along = (dx as f32*cos + dy as f32*sin)*0.5;
            let side = (dy as f32*cos - dx as f32*sin).abs()*0.5;
            let inside = |pad: f32| along >= -3. - side*0.55 - pad && side < (9.-along)*0.39 + pad;
            if !inside(1.3) { continue; }
            let n = 4*((y+dy) as usize*PIXELS + (x+dx) as usize);
            rgba[n..n+4].copy_from_slice(if inside(0.) { &[255;4] } else { &BACK });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_has_a_rim_and_no_wall_or_hole_is_stroked() {
        let make = |left: usize| {
            let mut bytes = vec![0; PIXELS*PIXELS*4];
            for y in 10..110 {
                for x in left..left+100 {
                    if (40..70).contains(&y) && (30..60).contains(&(x-left)) { continue; }
                    let n = 4*(y*PIXELS+x);
                    bytes[n..n+4].copy_from_slice(&[200,140,110,255]);
                }
            }
            Layer::new(Prepared::rendered(bytes, Frame::default()))
        };
        let layers = [make(10),make(210)];
        let image = draw(&layers, Frame::default(), Some(0), None);
        let pixel = |x: usize,y: usize| [0,1,2,3].map(|k| image[4*(y*PIXELS+x)+k]);
        assert_eq!(pixel(10,45), ACCENT);
        assert_eq!(pixel(39,45), [200,140,110,255]);
        assert_eq!(pixel(40,45), BACK);
        assert_eq!(pixel(210,45), pixel(239,45));
        assert_eq!(pixel(210,45), [158,111,87,255]);
        let hovered = draw(&layers, Frame::default(), Some(0), Some(1));
        assert_eq!(&hovered[4*(45*PIXELS+210)..][..4], &[200,140,110,255]);
    }
}
