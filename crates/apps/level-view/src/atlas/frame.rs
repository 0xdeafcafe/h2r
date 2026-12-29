//! Map coordinates stay in the shared atlas. The viewport and each
//! high-resolution layer are independent square crops in that space.
use super::{Atlas, Part, PIXELS, SIDE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub min: [f32; 2],
    pub span: f32,
}

impl Default for Frame {
    fn default() -> Self { Self { min: [0.; 2], span: SIDE as f32 } }
}

impl Frame {
    pub(super) fn fit(points: impl Iterator<Item = [f32; 2]>) -> Self {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for point in points {
            for k in 0..2 {
                lo[k] = lo[k].min(point[k]);
                hi[k] = hi[k].max(point[k]);
            }
        }
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.07;
        if !span.is_finite() || span <= 0. { return Self::default(); }
        Self { min: std::array::from_fn(|k| (lo[k] + hi[k] - span) * 0.5), span }
    }

    pub fn uv(self, point: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|k| (point[k] - self.min[k]) / self.span)
    }

    pub fn local(self, point: [f32; 2]) -> [f32; 2] {
        self.uv(point).map(|v| v * PIXELS as f32)
    }

    pub fn point(self, uv: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|k| self.min[k] + uv[k] * self.span)
    }

    /// Keep a label-height strip available even beside a solid square room.
    pub fn with_margin(self) -> Self {
        Self { min: self.min.map(|v| v - self.span * 0.035), span: self.span * 1.07 }
    }

    pub fn zoom(&mut self, at: [f32; 2], wheel: f32) {
        let anchor = self.point(at);
        self.span = (self.span * 1.22f32.powf(-wheel)).clamp(0.1, SIDE as f32 * 2.);
        self.min = std::array::from_fn(|k| anchor[k] - at[k] * self.span);
    }

    pub fn pan(&mut self, delta: [f32; 2]) {
        self.min = std::array::from_fn(|k| self.min[k] - delta[k] * self.span);
    }
}

fn touches(a: &Part, b: &Part) -> bool {
    // At a seam the two floor polygons can land in adjacent pixels.
    a.mask.iter().enumerate().any(|(i, &v)| {
        if v == 0 { return false; }
        let (x, y) = (i % SIDE, i / SIDE);
        (y.saturating_sub(1)..=(y+1).min(SIDE-1)).any(|row| {
            (x.saturating_sub(1)..=(x+1).min(SIDE-1)).any(|col| b.mask[row*SIDE+col] != 0)
        })
    })
}

impl Atlas {
    /// Direct neighbours only. A road touching a neighbour must not pull
    /// the rest of the level back into the frame.
    pub fn focus(&self, current: Option<u16>) -> Frame {
        current.and_then(|i| self.parts.get(usize::from(i))).map(|p| p.neighbours).unwrap_or_default()
    }

    pub(super) fn neighbour_frame(&self, index: usize) -> Frame {
        let here = &self.parts[index];
        let group = self.parts.iter().filter(|p| std::ptr::eq(*p, here) || touches(here, p));
        Frame::fit(group.flat_map(|p| p.rings.points.iter().map(|&v| self.project(v)))).with_margin()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_frame_fits_direct_neighbours_and_excludes_the_cinematic() {
        let floors = [0., 10., 19., 90., 4.].map(|x| vec![vec![
            [x,0.,0.], [x+10.,0.,0.], [x+10.,10.,0.], [x,10.,0.],
        ]]);
        let floors = floors.each_ref().map(|part| part.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let atlas = Atlas::of(&floors, &[None; 5], |_| Some(Vec::new()), &|| false).unwrap();
        let view = atlas.focus(Some(0));
        let in_view = |x| (0.0..1.).contains(&view.uv(atlas.project([x,5.,0.]))[0]);
        assert!(in_view(0.) && in_view(20.));
        assert!(!in_view(28.) && !in_view(95.));
        assert!(view.span < SIDE as f32 * 0.25);
        assert!(atlas.focus(Some(3)).span < view.span);
        assert_eq!(atlas.focus(None), Frame::default());
        let local = atlas.parts[0].heights(&atlas);
        assert!(local.iter().filter(|z| z.is_finite()).count() > PIXELS * PIXELS * 3 / 4);
    }

    #[test]
    fn pointer_stays_on_its_floor_through_zoom_and_drag() {
        let mut view = Frame::default();
        let uv = [0.2, 0.7];
        let point = view.point(uv);
        view.zoom(uv, 3.);
        assert!(view.span < SIDE as f32);
        view.pan([0.1, -0.25]);
        let after = view.uv(point);
        assert!((after[0]-0.3).abs() < 1e-5 && (after[1]-0.45).abs() < 1e-5);
    }
}
