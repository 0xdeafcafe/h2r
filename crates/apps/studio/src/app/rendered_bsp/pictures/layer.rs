//! Built once on the picture worker. The UI can draw a layer at any zoom
//! by changing its corners. Its outline stays one screen stroke wide.
use super::{Arc, BACK, Frame, PIXELS, Picture, SIDE, WALL};
use level_view::atlas::Part;

pub(crate) type Edge = [[u16; 2]; 2];

pub(crate) struct Prepared {
    pub image: Arc<Picture>,
    pub frame: Frame,
    pub row: Arc<Picture>,
    pub tip: Arc<Picture>,
    pub edges: Vec<Edge>,
    /// Occupied tiles in the image. Labels can use the gaps between streets.
    pub tiles: Vec<[u16; 2]>,
    pub textured: bool,
}

impl Prepared {
    pub(crate) fn plan(part: &Part) -> Self {
        let bytes = part.walls.iter().flat_map(|&alpha| [WALL[0], WALL[1], WALL[2], alpha]).collect();
        Self::new(bytes, Frame::default(), SIDE, false)
    }

    pub(crate) fn rendered(bytes: Vec<u8>, frame: Frame) -> Self {
        Self::new(bytes, frame, PIXELS, true)
    }

    fn new(rgba: Vec<u8>, frame: Frame, side: usize, textured: bool) -> Self {
        let edges = if textured { exterior(&rgba, side) } else { Vec::new() };
        let mut occupied = [[false; 32]; 32];
        let (mut lo, mut hi) = ([side; 2], [0; 2]);
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            if p[3] == 0 { continue; }
            let xy = [i%side, i/side];
            occupied[xy[1]*32/side][xy[0]*32/side] = true;
            for k in 0..2 {
                lo[k] = lo[k].min(xy[k]);
                hi[k] = hi[k].max(xy[k]+1);
            }
        }
        let mut tiles = Vec::new();
        for (y, line) in occupied.iter().enumerate() {
            for (x, &used) in line.iter().enumerate() {
                if used { tiles.push([x as u16, y as u16]); }
            }
        }
        let row = Arc::new(crop(&rgba, side, lo, hi, 120, 40));
        let tip = Arc::new(crop(&rgba, side, lo, hi, 208, 132));
        let image = Arc::new(Picture { width: side as u32, height: side as u32, rgba });
        Self { image, frame, row, tip, edges, tiles, textured }
    }

    pub(crate) fn contains(&self, point: [f32; 2]) -> bool {
        let uv = self.frame.uv(point);
        if !uv.iter().all(|v| (0.0..1.).contains(v)) { return false; }
        let side = self.image.width as usize;
        let [x,y] = uv.map(|v| (v * side as f32) as usize);
        self.image.rgba[4*(y*side+x)+3] != 0
    }
}

// Fill the transparent exterior from the margin. Enclosed rooms and holes
// are never visited. Coalesce each straight run into one drawing command.
fn exterior(bytes: &[u8], side: usize) -> Vec<Edge> {
    let mut outside = vec![false; side*side];
    let mut todo = vec![0];
    outside[0] = true;
    while let Some(i) = todo.pop() {
        let (x,y) = (i%side, i/side);
        let mut offer = |j: usize| {
            if !outside[j] && bytes[4*j+3] == 0 {
                outside[j] = true;
                todo.push(j);
            }
        };
        if x > 0 { offer(i-1); }
        if y > 0 { offer(i-side); }
        if x+1 < side { offer(i+1); }
        if y+1 < side { offer(i+side); }
    }
    let mut edges = Vec::new();
    for vertical in [false, true] {
        let at = |u: usize, v: usize| if vertical { [v,u] } else { [u,v] };
        for v in 1..side {
            let mut start = None;
            for u in 0..=side {
                let edge = if u == side { false } else {
                    let [x,y] = at(u,v);
                    let i = y*side+x;
                    outside[i] != outside[i - if vertical { 1 } else { side }]
                };
                if edge {
                    start.get_or_insert(u);
                } else if let Some(first) = start.take() {
                    edges.push([at(first,v), at(u,v)].map(|p| p.map(|a| a as u16)));
                }
            }
        }
    }
    edges
}

/// Crop around a representative patch of the structure. Tall roads and
/// cinematic strips would otherwise become a single column in a wide row.
fn crop(bytes: &[u8], side: usize, lo: [usize;2], hi: [usize;2], w: usize, h: usize) -> Picture {
    let mut rgba = BACK.repeat(w*h);
    if hi[0] > lo[0] && hi[1] > lo[1] {
        let extent = [hi[0]-lo[0], hi[1]-lo[1]];
        // Preserve the short dimension and crop the long one. A portrait
        // BSP gets a readable cross-section instead of a hairline.
        let step = (extent[0] as f32 / w as f32).min(extent[1] as f32 / h as f32).max(0.1);
        let centre = [0,1].map(|k| (lo[k]+hi[k]) as f32 / 2.);
        let mut best = f32::INFINITY;
        let mut focus = centre;
        // Prefer a broad stretch of the road nearest the middle. Looking
        // at the bounding centre alone can land in a courtyard or a gap.
        for (y,line) in bytes.chunks_exact(4*side).enumerate() {
            let mut start = None;
            for x in 0..=side {
                if x < side && line[4*x+3] != 0 {
                    start.get_or_insert(x);
                } else if let Some(first) = start.take() {
                    let xy = [(first+x) as f32 * 0.5, y as f32 + 0.5];
                    let d = (xy[0]-centre[0]).hypot(xy[1]-centre[1]) - (x-first) as f32;
                    if d < best { focus = xy; best = d; }
                }
            }
        }
        for (i,p) in rgba.chunks_exact_mut(4).enumerate() {
            let mut sum = [0u32;3];
            for dy in [0.25, 0.75] {
                for dx in [0.25, 0.75] {
                    let x = focus[0] + ((i%w) as f32 + dx - w as f32*0.5) * step;
                    let y = focus[1] + ((i/w) as f32 + dy - h as f32*0.5) * step;
                    let mut rgb = &BACK[..];
                    if (0.0..side as f32).contains(&x) && (0.0..side as f32).contains(&y) {
                        let j = 4*(y as usize*side+x as usize);
                        if bytes[j+3] != 0 { rgb = &bytes[j..j+4]; }
                    }
                    for c in 0..3 { sum[c] += u32::from(rgb[c]); }
                }
            }
            for c in 0..3 { p[c] = (sum[c]/4) as u8; }
        }
    }
    Picture { width: w as u32, height: h as u32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_outside_gets_an_outline_even_with_rooms_and_a_courtyard() {
        let mut bytes = vec![0; 16*16*4];
        for y in 2..14 {
            for x in 2..14 {
                if !(5..11).contains(&x) || !(6..10).contains(&y) {
                    let n = 4*(16*y+x);
                    bytes[n..n+4].copy_from_slice(&[x as u8, 25, 37, 255]);
                }
            }
        }
        let edges = exterior(&bytes,16);
        assert_eq!(edges.len(),4);
        for [a,b] in edges {
            assert!(a.into_iter().chain(b).all(|k| k == 2 || k == 14));
        }
    }
}
