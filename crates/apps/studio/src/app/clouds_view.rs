//! The Clouds editor's camera and handles (docs/apps/studio/clouds-editor.md,
//! "Handles"): pure geometry over a `clds` layer, shared by the editor's
//! picture (`ui::clouds_editor`) and `clouds.render`.
//!
//! The camera orbits the middle of the layer's slab above the map's
//! origin ([`Orbit`], [`camera`]); it is the game's own render camera
//! (`frame_types::RenderCamera`), so the cloud march and the handles
//! project alike. The volume is a box in the wind's frame
//! ([`Gizmo`]): `shape_size` across the wind, `stretch` times that along
//! it, from `altitude` up `thickness`, centred where the weather's
//! `offset` puts the origin's clouds. Its handles each move one or two
//! fields ([`drag`]):
//!
//! | Grab | Drag | Fields |
//! |---|---|---|
//! | the volume | across the ground | `offset` (the clouds follow the pointer) |
//! | the volume, Shift | up and down | `altitude` |
//! | top | up and down | `thickness` |
//! | bottom | up and down | `altitude`, `thickness` (the top stays) |
//! | side | out and in | `shape_size` |
//! | end | out and in | `stretch` |
//! | the arrow's tip | across the layer's top | `wind` |
//! | empty sky | left and right | `coverage` |
use frame_types::{RenderCamera, transform};
use sky_clouds::SkyClouds;

/// The camera's vertical field of view, degrees.
pub const FOV_DEG: f32 = 50.0;
/// How near the pointer must come to a handle to grab it, pixels.
pub const REACH_PX: f32 = 10.0;
/// Pixels of a sky drag across the picture for the whole cover, 0 to 1.
pub const COVER_PX: f32 = 400.0;
/// The arrow's length per unit of wind speed, as a share of the box's
/// half width.
pub const WIND_SCALE: f32 = 0.25;

/// Where the camera stands round the layer: yaw from +x towards +y and
/// pitch above the slab's middle, radians, and the distance as a share of
/// the layer's framing ([`framing`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Orbit {
    /// From the south-west, a little above the slab.
    fn default() -> Self {
        Self { yaw: -2.4, pitch: 0.3, zoom: 1.0 }
    }
}

impl Orbit {
    /// Turned by a pointer drag of `dx`, `dy` pixels.
    pub fn turned(self, dx: f32, dy: f32) -> Self {
        Self { yaw: self.yaw - dx * 0.008, pitch: (self.pitch + dy * 0.008).clamp(-1.45, 1.45), ..self }
    }

    /// Zoomed by `wheel` notches (in: positive).
    pub fn zoomed(self, wheel: f32) -> Self {
        Self { zoom: (self.zoom * (1.0 - wheel * 0.1)).clamp(0.15, 4.0), ..self }
    }
}

/// The distance at zoom 1: the slab and a few cloud tiles in view, inside
/// the march's reach.
pub fn framing(layer: &SkyClouds) -> f32 {
    let size = layer.thickness.max(layer.shape_size) * 2.8;
    size.clamp(800.0, (layer.max_distance * 0.6).max(800.0))
}

/// The middle of the slab above the map's origin, which the camera orbits.
pub fn target(layer: &SkyClouds) -> [f32; 3] {
    [0.0, 0.0, layer.altitude + layer.thickness * 0.5]
}

/// The camera for a picture `size` pixels wide and high.
pub fn camera(layer: &SkyClouds, orbit: &Orbit, size: [u32; 2]) -> RenderCamera {
    let t = target(layer);
    let d = framing(layer) * orbit.zoom;
    let (cp, sp) = (orbit.pitch.cos(), orbit.pitch.sin());
    let dir = [cp * orbit.yaw.cos(), cp * orbit.yaw.sin(), sp];
    let position = [t[0] + dir[0] * d, t[1] + dir[1] * d, t[2] + dir[2] * d];
    let clamp = |v: u32| i16::try_from(v.max(1)).unwrap_or(i16::MAX);
    RenderCamera {
        position,
        forward: [-dir[0], -dir[1], -dir[2]],
        up: [0.0, 0.0, 1.0],
        fov: FOV_DEG.to_radians(),
        projection_xy: None,
        viewport: [0, 0, clamp(size[1]), clamp(size[0])],
        near: 0.5,
        far: (d + layer.max_distance) * 2.0,
    }
}

/// How far over the horizon [`look_up`] looks, in degrees: the horizon is at
/// the picture's foot.
const LOOK_UP: f32 = 24.0;

/// A picture from the ground in the middle of the level, towards `azimuth`
/// (degrees, 0 is +x): up at the clouds, or down at those under it.
pub fn look_up(layer: &SkyClouds, azimuth: f32, size: [u32; 2]) -> RenderCamera {
    let under = layer.altitude + layer.thickness <= 0.0;
    let (up, round) = ((if under { -LOOK_UP } else { LOOK_UP }).to_radians(), azimuth.to_radians());
    RenderCamera {
        position: [0.0; 3],
        forward: [up.cos() * round.cos(), up.cos() * round.sin(), up.sin()],
        far: layer.max_distance * 2.0,
        ..camera(layer, &Orbit::default(), size)
    }
}

/// Where world point `p` falls on the picture, 0..1 (x right, y down);
/// `None` behind the camera.
pub fn project(cam: &RenderCamera, p: [f32; 3]) -> Option<[f32; 2]> {
    let c = transform(&cam.view_projection(), [p[0], p[1], p[2], 1.0]);
    if c[3] <= cam.near {
        return None;
    }
    let ndc = [c[0] / c[3], c[1] / c[3]];
    Some([(ndc[0] + 1.0) * 0.5, (1.0 - ndc[1]) * 0.5])
}

/// The world ray through picture point `uv` (0..1, y down).
pub fn ray(cam: &RenderCamera, uv: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    cam.ray([uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0])
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The wind's unit direction across the ground; +x with no wind
/// (`native_render::clouds::light::wind_dir`).
pub fn wind_dir(wind: [f32; 2]) -> [f32; 2] {
    let l = wind[0].hypot(wind[1]);
    if l > 1e-6 { [wind[0] / l, wind[1] / l] } else { [1.0, 0.0] }
}

/// The volume's box and its handles' places, world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gizmo {
    /// The box's centre across the ground: where the offset puts the
    /// origin's clouds.
    pub centre: [f32; 2],
    /// Along and across the wind, unit.
    pub along: [f32; 2],
    pub across: [f32; 2],
    /// Half the box across the wind (`shape_size`) and along it
    /// (`shape_size` times `stretch`).
    pub half_across: f32,
    pub half_along: f32,
    pub base: f32,
    pub top: f32,
}

impl Gizmo {
    pub fn of(layer: &SkyClouds) -> Self {
        let along = wind_dir(layer.wind);
        let half_across = layer.shape_size.max(1.0);
        Self {
            centre: [-layer.offset[0], -layer.offset[1]],
            along,
            across: [-along[1], along[0]],
            half_across,
            half_along: half_across * layer.stretch.max(1.0),
            base: layer.altitude,
            top: layer.altitude + layer.thickness,
        }
    }

    fn at(&self, along: f32, across: f32, z: f32) -> [f32; 3] {
        [
            self.centre[0] + self.along[0] * along + self.across[0] * across,
            self.centre[1] + self.along[1] * along + self.across[1] * across,
            z,
        ]
    }

    fn mid(&self) -> f32 {
        (self.base + self.top) * 0.5
    }

    /// The handle `h`'s place.
    pub fn handle(&self, layer: &SkyClouds, h: Grab) -> [f32; 3] {
        match h {
            Grab::Top => self.at(0.0, 0.0, self.top),
            Grab::Bottom => self.at(0.0, 0.0, self.base),
            Grab::Extent => self.at(0.0, self.half_across, self.mid()),
            Grab::Stretch => self.at(self.half_along, 0.0, self.mid()),
            Grab::Wind => {
                let k = self.half_across * WIND_SCALE;
                let c = self.at(0.0, 0.0, self.top);
                [c[0] + layer.wind[0] * k, c[1] + layer.wind[1] * k, self.top]
            }
            Grab::Volume | Grab::Sky => self.at(0.0, 0.0, self.mid()),
        }
    }

    /// The box's twelve edges.
    pub fn edges(&self) -> Vec<([f32; 3], [f32; 3])> {
        let (a, c) = (self.half_along, self.half_across);
        let corner = |i: usize, z: f32| {
            let (sa, sc) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i];
            self.at(sa * a, sc * c, z)
        };
        let mut out = Vec::with_capacity(12);
        for i in 0..4 {
            let j = (i + 1) % 4;
            out.push((corner(i, self.base), corner(j, self.base)));
            out.push((corner(i, self.top), corner(j, self.top)));
            out.push((corner(i, self.base), corner(i, self.top)));
        }
        out
    }

    /// Where along the ray from `o` along `d` it first enters the box;
    /// `None` when it misses.
    pub fn hit(&self, o: [f32; 3], d: [f32; 3]) -> Option<f32> {
        let rel = [o[0] - self.centre[0], o[1] - self.centre[1]];
        // The ray in the box's frame: along, across, z.
        let o2 = [rel[0] * self.along[0] + rel[1] * self.along[1], rel[0] * self.across[0] + rel[1] * self.across[1], o[2]];
        let d2 = [
            d[0] * self.along[0] + d[1] * self.along[1],
            d[0] * self.across[0] + d[1] * self.across[1],
            d[2],
        ];
        let lo = [-self.half_along, -self.half_across, self.base];
        let hi = [self.half_along, self.half_across, self.top];
        let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
        for k in 0..3 {
            if d2[k].abs() < 1e-9 {
                if o2[k] < lo[k] || o2[k] > hi[k] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo[k] - o2[k]) / d2[k], (hi[k] - o2[k]) / d2[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        (t0 <= t1).then_some(t0)
    }
}

/// What a press on the picture takes hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Top,
    Bottom,
    Extent,
    Stretch,
    Wind,
    Volume,
    Sky,
}

impl Grab {
    /// The handles, in the order a press tries them (the arrow's tip
    /// first: it sits on the top).
    pub const HANDLES: [Grab; 5] = [Grab::Wind, Grab::Top, Grab::Bottom, Grab::Extent, Grab::Stretch];

    /// What a drag of it does, for its tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Grab::Top => "Drag up or down: the layer's depth",
            Grab::Bottom => "Drag up or down: the layer's base (its top stays)",
            Grab::Extent => "Drag out or in: the clouds' size",
            Grab::Stretch => "Drag out or in: how far the clouds are drawn out along the wind",
            Grab::Wind => "Drag across the layer's top: the wind's direction and speed",
            Grab::Volume => "Drag to slide the clouds across the ground; Shift + drag to raise or lower the layer",
            Grab::Sky => "Drag left or right in empty sky: the cover",
        }
    }
}

/// What a press at `uv` on a `size`-pixel picture takes hold of.
pub fn grab_at(cam: &RenderCamera, layer: &SkyClouds, size: [f32; 2], uv: [f32; 2]) -> Grab {
    let g = Gizmo::of(layer);
    for h in Grab::HANDLES {
        if let Some(p) = project(cam, g.handle(layer, h))
            && ((p[0] - uv[0]) * size[0]).hypot((p[1] - uv[1]) * size[1]) <= REACH_PX
        {
            return h;
        }
    }
    let (o, d) = ray(cam, uv);
    if g.hit(o, d).is_some() { Grab::Volume } else { Grab::Sky }
}

/// The parameter along the line from `p` along unit `axis` nearest the
/// ray from `o` along unit `d`; `None` when they are parallel.
pub fn along_axis(p: [f32; 3], axis: [f32; 3], o: [f32; 3], d: [f32; 3]) -> Option<f32> {
    let w = sub(p, o);
    let (b, dd, e) = (dot(axis, d), dot(d, w), dot(axis, w));
    let denom = 1.0 - b * b;
    if denom.abs() < 1e-6 {
        return None;
    }
    Some((b * dd - e) / denom)
}

/// Where the ray from `o` along `d` meets the level plane at height `z`,
/// ahead of `o`.
pub fn on_level(o: [f32; 3], d: [f32; 3], z: f32) -> Option<[f32; 3]> {
    if d[2].abs() < 1e-6 {
        return None;
    }
    let t = (z - o[2]) / d[2];
    (t > 0.0).then(|| add(o, scale(d, t)))
}

/// A drag under way: what it took hold of, the layer and the pointer when
/// it started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub grab: Grab,
    pub start: SkyClouds,
    pub from: [f32; 2],
    /// Shift held at the press: the volume moves up and down.
    pub vertical: bool,
}

/// The fields drag `g` sets with the pointer at `uv` (from the layer it
/// started from, so a drag never drifts); empty when the pointer has no
/// place on the handle's line or plane.
pub fn drag(cam: &RenderCamera, g: &Drag, size: [f32; 2], uv: [f32; 2]) -> Vec<(&'static str, f32)> {
    let s = &g.start;
    let gz = Gizmo::of(s);
    let (o, d) = ray(cam, uv);
    let (o0, d0) = ray(cam, g.from);
    let up = [0.0, 0.0, 1.0];
    let min_depth = 10.0;
    match g.grab {
        Grab::Top => along_axis(gz.handle(s, Grab::Top), up, o, d)
            .map(|t| vec![("thickness", (s.thickness + t).max(min_depth))])
            .unwrap_or_default(),
        Grab::Bottom => along_axis(gz.handle(s, Grab::Bottom), up, o, d)
            .map(|t| {
                let top = s.altitude + s.thickness;
                let base = (s.altitude + t).min(top - min_depth);
                vec![("altitude", base), ("thickness", top - base)]
            })
            .unwrap_or_default(),
        Grab::Extent => {
            let axis = [gz.across[0], gz.across[1], 0.0];
            let centre = gz.handle(s, Grab::Volume);
            along_axis(centre, axis, o, d)
                .map(|t| vec![("shape_size", t.abs().clamp(50.0, 50_000.0))])
                .unwrap_or_default()
        }
        Grab::Stretch => {
            let axis = [gz.along[0], gz.along[1], 0.0];
            let centre = gz.handle(s, Grab::Volume);
            along_axis(centre, axis, o, d)
                .map(|t| vec![("stretch", (t.abs() / gz.half_across).clamp(1.0, 16.0))])
                .unwrap_or_default()
        }
        Grab::Wind => on_level(o, d, gz.top)
            .map(|p| {
                let c = gz.handle(s, Grab::Top);
                let k = gz.half_across * WIND_SCALE;
                vec![("wind.x", (p[0] - c[0]) / k), ("wind.y", (p[1] - c[1]) / k)]
            })
            .unwrap_or_default(),
        Grab::Volume if g.vertical => along_axis(gz.handle(s, Grab::Volume), up, o, d)
            .zip(along_axis(gz.handle(s, Grab::Volume), up, o0, d0))
            .map(|(t, t0)| vec![("altitude", s.altitude + t - t0)])
            .unwrap_or_default(),
        Grab::Volume => {
            let z = gz.mid();
            match (on_level(o0, d0, z), on_level(o, d, z)) {
                // The clouds follow the pointer: the weather's offset
                // moves the other way.
                (Some(a), Some(b)) => vec![("offset.x", s.offset[0] - (b[0] - a[0])), ("offset.y", s.offset[1] - (b[1] - a[1]))],
                _ => Vec::new(),
            }
        }
        Grab::Sky => vec![("coverage", (s.coverage + (uv[0] - g.from[0]) * size[0] / COVER_PX).clamp(0.0, 1.0))],
    }
}

/// The ground's grid round the origin at `z` 0, a line every `shape_size`
/// out to ten each way: the editor draws it under the layer so the
/// clouds' size and place read against the map.
pub fn grid(layer: &SkyClouds) -> Vec<([f32; 3], [f32; 3])> {
    let step = layer.shape_size.max(1.0);
    let n = 10;
    let reach = step * n as f32;
    let mut out = Vec::with_capacity(4 * n + 2);
    for i in -(n as i32)..=n as i32 {
        let v = step * i as f32;
        out.push(([v, -reach, 0.0], [v, reach, 0.0]));
        out.push(([-reach, v, 0.0], [reach, v, 0.0]));
    }
    out
}

/// What the editor draws over the picture, as the colour it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Grid,
    Edge,
    /// The wind's arrow, hot while the pointer is on it.
    Wind(bool),
    /// A handle's disc, hot while the pointer is on it.
    Handle(bool),
}

/// One thing drawn over the picture, in screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prim {
    Line { a: [f32; 2], b: [f32; 2], ink: Ink, width: f32 },
    Disc { at: [f32; 2], radius: f32, ink: Ink },
    Head { tip: [f32; 2], back: [[f32; 2]; 2], ink: Ink },
}

/// The part of segment `a`..`b` inside the rectangle `min`..`max`
/// (Liang-Barsky); `None` when none of it is.
pub fn clip_segment(a: [f32; 2], b: [f32; 2], min: [f32; 2], max: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [(-d[0], a[0] - min[0]), (d[0], max[0] - a[0]), (-d[1], a[1] - min[1]), (d[1], max[1] - a[1])] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then(|| ([a[0] + d[0] * t0, a[1] + d[1] * t0], [a[0] + d[0] * t1, a[1] + d[1] * t1]))
}

/// The ground grid, the volume's edges, the wind's arrow and the handles
/// on a picture at `origin` of `size` points, every piece inside it: a
/// line is cut at the rectangle's edge (the grid reaches far behind and
/// beside the volume), a disc or an arrow's head is kept only where its
/// centre or tip is inside. `framed` is the layer the camera was framed
/// by (a drag keeps its first), `over` the handle under the pointer.
pub fn overlay(cam: &RenderCamera, framed: &SkyClouds, layer: &SkyClouds, origin: [f32; 2], size: [f32; 2], over: Option<Grab>) -> Vec<Prim> {
    let max = [origin[0] + size[0], origin[1] + size[1]];
    let at = |p: [f32; 3]| project(cam, p).map(|uv| [origin[0] + uv[0] * size[0], origin[1] + uv[1] * size[1]]);
    let inside = |p: [f32; 2]| p[0] >= origin[0] && p[0] <= max[0] && p[1] >= origin[1] && p[1] <= max[1];
    let mut out = Vec::new();
    // In short pieces so a line half behind the camera still draws its front.
    let mut line = |a: [f32; 3], b: [f32; 3], ink: Ink, width: f32, pieces: usize| {
        for k in 0..pieces {
            let (s0, s1) = (k as f32 / pieces as f32, (k + 1) as f32 / pieces as f32);
            let p = |s: f32| [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s];
            if let (Some(x), Some(y)) = (at(p(s0)), at(p(s1)))
                && let Some((x, y)) = clip_segment(x, y, origin, max)
            {
                out.push(Prim::Line { a: x, b: y, ink, width });
            }
        }
    };
    for (a, b) in grid(framed) {
        line(a, b, Ink::Grid, 1.0, 16);
    }
    let gz = Gizmo::of(layer);
    for (a, b) in gz.edges() {
        line(a, b, Ink::Edge, 1.0, 4);
    }
    let hot = over == Some(Grab::Wind);
    if let (Some(a), Some(b)) = (at(gz.handle(layer, Grab::Top)), at(gz.handle(layer, Grab::Wind))) {
        if let Some((x, y)) = clip_segment(a, b, origin, max) {
            out.push(Prim::Line { a: x, b: y, ink: Ink::Wind(hot), width: 2.0 });
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-3);
        let (ux, uy) = (dx / l, dy / l);
        let head = 9.0;
        let back = [[b[0] - ux * head - uy * head * 0.5, b[1] - uy * head + ux * head * 0.5], [b[0] - ux * head + uy * head * 0.5, b[1] - uy * head - ux * head * 0.5]];
        if inside(b) && back.iter().all(|p| inside(*p)) {
            out.push(Prim::Head { tip: b, back, ink: Ink::Wind(hot) });
        }
    }
    for h in [Grab::Top, Grab::Bottom, Grab::Extent, Grab::Stretch] {
        if let Some(p) = at(gz.handle(layer, h)).filter(|p| inside(*p)) {
            out.push(Prim::Disc { at: p, radius: if over == Some(h) { 7.0 } else { 5.5 }, ink: Ink::Handle(over == Some(h)) });
        }
    }
    out
}

/// Whether `prim` lies wholly inside the rectangle `min`..`max`.
pub fn within(prim: &Prim, min: [f32; 2], max: [f32; 2]) -> bool {
    let inside = |p: [f32; 2]| p[0] >= min[0] - 1e-3 && p[0] <= max[0] + 1e-3 && p[1] >= min[1] - 1e-3 && p[1] <= max[1] + 1e-3;
    match prim {
        Prim::Line { a, b, .. } => inside(*a) && inside(*b),
        Prim::Disc { at, radius, .. } => inside([at[0] - radius, at[1] - radius]) && inside([at[0] + radius, at[1] + radius]),
        Prim::Head { tip, back, .. } => inside(*tip) && back.iter().all(|p| inside(*p)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [800, 500];
    const PX: [f32; 2] = [800.0, 500.0];

    fn cam(layer: &SkyClouds) -> RenderCamera {
        camera(layer, &Orbit::default(), SIZE)
    }

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// The camera looks at the slab's middle, and a ray through a point's
    /// projection passes through the point.
    #[test]
    fn a_picture_from_the_ground_looks_at_the_clouds_and_keeps_the_horizon() {
        let over = SkyClouds { altitude: 1_500.0, thickness: 500.0, ..SkyClouds::default() };
        let under = SkyClouds { altitude: -1_500.0, ..over };
        for (layer, up) in [(over, 1.0), (under, -1.0)] {
            let c = look_up(&layer, 90.0, SIZE);
            assert_eq!(c.position, [0.0; 3]);
            assert!(c.forward[2] * up > 0.0 && c.forward[1] > 0.8, "{:?}", c.forward);
            let horizon = project(&c, [0.0, 10_000.0, 0.0]).unwrap();
            assert!((0.0..=1.0).contains(&horizon[1]), "{horizon:?}");
        }
    }

    #[test]
    fn the_camera_frames_the_slab_and_rays_invert_the_projection() {
        let layer = SkyClouds::default();
        let c = cam(&layer);
        let mid = project(&c, target(&layer)).unwrap();
        assert!(near(mid[0], 0.5, 1e-4) && near(mid[1], 0.5, 1e-4), "{mid:?}");
        let p = [300.0, -200.0, layer.altitude + 40.0];
        let uv = project(&c, p).unwrap();
        let (o, d) = ray(&c, uv);
        let t = dot(sub(p, o), d);
        let closest = add(o, scale(d, t));
        assert!(sub(closest, p).iter().all(|v| v.abs() < 1.0), "{closest:?} against {p:?}");
        // Behind the camera: nothing.
        let behind = add(c.position, scale(c.forward, -10.0));
        assert_eq!(project(&c, behind), None);
    }

    /// A press on each handle's spot takes that handle; on the box away
    /// from them, the volume; elsewhere, the sky.
    #[test]
    fn a_press_takes_the_handle_under_it() {
        let layer = SkyClouds { wind: [0.0, 3.0], ..SkyClouds::default() };
        let c = cam(&layer);
        let g = Gizmo::of(&layer);
        for h in Grab::HANDLES {
            let uv = project(&c, g.handle(&layer, h)).unwrap();
            assert_eq!(grab_at(&c, &layer, PX, uv), h, "{h:?}");
        }
        // A corner region of the box, off every handle.
        let inside = g.at(g.half_along * 0.6, -g.half_across * 0.6, g.mid());
        assert_eq!(grab_at(&c, &layer, PX, project(&c, inside).unwrap()), Grab::Volume);
        assert_eq!(grab_at(&c, &layer, PX, [0.02, 0.02]), Grab::Sky);
    }

    /// Dragging the top up deepens the layer; the bottom down lowers the
    /// base with the top kept.
    #[test]
    fn the_top_and_bottom_handles_set_the_depth_and_the_base() {
        let layer = SkyClouds::default();
        let c = cam(&layer);
        let g = Gizmo::of(&layer);
        let top = project(&c, g.handle(&layer, Grab::Top)).unwrap();
        let higher = project(&c, add(g.handle(&layer, Grab::Top), [0.0, 0.0, 200.0])).unwrap();
        let d = Drag { grab: Grab::Top, start: layer, from: top, vertical: false };
        let set = drag(&c, &d, PX, higher);
        assert_eq!(set[0].0, "thickness");
        assert!(near(set[0].1, layer.thickness + 200.0, 2.0), "{set:?}");

        let bottom = project(&c, g.handle(&layer, Grab::Bottom)).unwrap();
        let lower = project(&c, add(g.handle(&layer, Grab::Bottom), [0.0, 0.0, -100.0])).unwrap();
        let d = Drag { grab: Grab::Bottom, start: layer, from: bottom, vertical: false };
        let set = drag(&c, &d, PX, lower);
        let top_z = layer.altitude + layer.thickness;
        assert!(near(set[0].1, layer.altitude - 100.0, 2.0), "{set:?}");
        assert!(near(set[0].1 + set[1].1, top_z, 1e-2), "the top stays");
    }

    /// Dragging the volume slides the clouds with the pointer: the offset
    /// moves the other way by the distance on the ground.
    #[test]
    fn the_volume_drags_the_offset() {
        let layer = SkyClouds::default();
        let c = cam(&layer);
        let g = Gizmo::of(&layer);
        let a = g.handle(&layer, Grab::Volume);
        let b = add(a, [250.0, 100.0, 0.0]);
        let d = Drag { grab: Grab::Volume, start: layer, from: project(&c, a).unwrap(), vertical: false };
        let set = drag(&c, &d, PX, project(&c, b).unwrap());
        assert_eq!((set[0].0, set[1].0), ("offset.x", "offset.y"));
        assert!(near(set[0].1, -250.0, 2.0) && near(set[1].1, -100.0, 2.0), "{set:?}");
        // The moved layer's box is centred where the pointer left it.
        let moved = SkyClouds { offset: [set[0].1, set[1].1], ..layer };
        let centre = Gizmo::of(&moved).centre;
        assert!(near(centre[0], 250.0, 2.0) && near(centre[1], 100.0, 2.0));
    }

    /// The arrow's tip sets the wind; a sky drag the cover, clamped.
    #[test]
    fn the_arrow_sets_the_wind_and_the_sky_the_cover() {
        let layer = SkyClouds::default();
        let c = cam(&layer);
        let g = Gizmo::of(&layer);
        let k = g.half_across * WIND_SCALE;
        let to = add(g.handle(&layer, Grab::Top), [0.0, 5.0 * k, 0.0]);
        let d = Drag { grab: Grab::Wind, start: layer, from: project(&c, g.handle(&layer, Grab::Wind)).unwrap(), vertical: false };
        let set = drag(&c, &d, PX, project(&c, to).unwrap());
        assert!(near(set[0].1, 0.0, 0.05) && near(set[1].1, 5.0, 0.05), "{set:?}");

        let d = Drag { grab: Grab::Sky, start: layer, from: [0.1, 0.1], vertical: false };
        let more = drag(&c, &d, PX, [0.1 + 100.0 / PX[0], 0.1]);
        assert!(near(more[0].1, layer.coverage + 0.25, 1e-4), "{more:?}");
        assert_eq!(drag(&c, &d, PX, [1.0, 0.1])[0].1, 1.0, "clamped");
    }

    /// The side handles set the clouds' size and their stretch.
    #[test]
    fn the_side_handles_set_the_size_and_the_stretch() {
        let layer = SkyClouds::default();
        let c = cam(&layer);
        let g = Gizmo::of(&layer);
        let wider = g.at(0.0, g.half_across * 1.5, g.mid());
        let d = Drag { grab: Grab::Extent, start: layer, from: project(&c, g.handle(&layer, Grab::Extent)).unwrap(), vertical: false };
        let set = drag(&c, &d, PX, project(&c, wider).unwrap());
        assert!(near(set[0].1, layer.shape_size * 1.5, 5.0), "{set:?}");
        let longer = g.at(g.half_across * 3.0, 0.0, g.mid());
        let d = Drag { grab: Grab::Stretch, start: layer, from: project(&c, g.handle(&layer, Grab::Stretch)).unwrap(), vertical: false };
        let set = drag(&c, &d, PX, project(&c, longer).unwrap());
        assert!(near(set[0].1, 3.0, 0.02), "{set:?}");
    }

    /// Nothing the editor draws over the picture lies outside its rectangle,
    /// from any side, at any zoom, however far the grid and the arrow reach.
    #[test]
    fn nothing_drawn_over_the_picture_lies_outside_it() {
        let layer = SkyClouds::default();
        let (origin, size) = ([40.0, 300.0], [320.0, 200.0]);
        let max = [origin[0] + size[0], origin[1] + size[1]];
        let mut lines = 0;
        for yaw in [-3.0, -1.2, 0.0, 0.8, 2.4] {
            for pitch in [-0.3, 0.05, 0.5, 1.4] {
                for zoom in [0.15, 0.6, 1.0, 2.5, 4.0] {
                    let framed = camera(&layer, &Orbit { yaw, pitch, zoom }, [320, 200]);
                    for over in [None, Some(Grab::Wind), Some(Grab::Top)] {
                        for prim in overlay(&framed, &layer, &layer, origin, size, over) {
                            assert!(within(&prim, [origin[0], origin[1]], max) || matches!(prim, Prim::Disc { .. }), "{prim:?} left {origin:?}..{max:?} at {yaw} {pitch} {zoom}");
                            if let Prim::Disc { at, .. } = prim {
                                assert!(at[0] >= origin[0] && at[0] <= max[0] && at[1] >= origin[1] && at[1] <= max[1], "a handle's centre {at:?}");
                            }
                            lines += usize::from(matches!(prim, Prim::Line { .. }));
                        }
                    }
                }
            }
        }
        assert!(lines > 500, "the test draws the grid ({lines} lines)");
    }

    #[test]
    fn a_segment_is_cut_at_the_rectangle() {
        let (min, max) = ([0.0, 0.0], [10.0, 10.0]);
        assert_eq!(clip_segment([-10.0, 5.0], [20.0, 5.0], min, max), Some(([0.0, 5.0], [10.0, 5.0])));
        assert_eq!(clip_segment([-5.0, -5.0], [-1.0, 20.0], min, max), None);
        assert_eq!(clip_segment([2.0, 2.0], [3.0, 3.0], min, max), Some(([2.0, 2.0], [3.0, 3.0])));
    }
}
