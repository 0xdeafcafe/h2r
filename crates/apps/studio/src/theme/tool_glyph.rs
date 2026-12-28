//! Tool glyphs drawn as strokes (docs/apps/studio/design-standards.md,
//! "Visual tools"). The bundled Lucide cut has no mesh, sky or weather
//! shapes, so a tool whose meaning no font glyph carries draws its own
//! here, in a 16 pt box about a centre, in the ink of the button's state
//! (as `crate::ui::kit::icon::chevron_on` does for the chevrons).
use super::{Paint, faded};

/// A drawn glyph. Each is one meaning, used for it everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolGlyph {
    Vertex,
    Edge,
    Face,
    SelectAll,
    SelectNone,
    Invert,
    Linked,
    Grow,
    Shrink,
    Extrude,
    Inset,
    Bevel,
    LoopCut,
    Subdivide,
    Merge,
    Weld,
    Dissolve,
    Fill,
    ToQuads,
    Triangulate,
    Flip,
    Normals,
    Retopo,
    Simplify,
    Unwrap,
    Lods,
    Wire,
    Solid,
    /// Each face alone (Inset).
    Each,
    Sun,
    Moon,
    Cloud,
    Fog,
    Bounce,
    Sky,
    /// A day running round (the sweep).
    Sweep,
    /// Collision drawn over the picture.
    Overlay,
    /// Faces in one plane (Select coplanar).
    Coplanar,
    /// A solid box added to the level's collision.
    CollisionBox,
    /// Collision rebuilt with every edit.
    InStep,
    /// A UV corner held in place.
    Pin,
    Unpin,
    /// UVs projected flat, from a box's six sides, round a cylinder.
    Planar,
    BoxMap,
    Cylinder,
    /// The transport (docs/apps/studio/cinematics.md, "The screen"):
    /// to the start, to the previous key, pause, to the next key, to the
    /// end, loop, snap.
    ToStart,
    PrevKey,
    Pause,
    NextKey,
    ToEnd,
    Loop,
    Snap,
    /// A track's switches: muted, locked, soloed.
    Mute,
    Lock,
    /// Spoken lines (the Dialogue track).
    Speech,
    Solo,
    /// The Cinematics stage steps out of the shot camera to a free one
    /// over the camera setups.
    StepOut,
    /// A marker on the timeline's ruler.
    Marker,
}

impl ToolGlyph {
    /// Art.pm or Art2.pm key for a tool with an authored Ick drawing.
    pub(crate) const fn design_name(self) -> Option<&'static str> {
        use ToolGlyph::*;
        Some(match self {
            Vertex => "Point",
            Edge => "Edge",
            Face => "Face",
            Extrude => "Extrude",
            Inset => "Inset",
            Bevel => "Bevel",
            LoopCut => "Loop",
            Weld => "Weld",
            Sun => "Sun",
            Moon => "Moon",
            Fog => "Fog",
            Sky => "Sky",
            ToStart => "ToStart",
            Pause => "Pause",
            ToEnd => "ToEnd",
            Loop => "Repeat",
            Snap => "Snap",
            Lock => "Lock",
            Marker => "Flag",
            _ => return None,
        })
    }

    pub const ALL: [ToolGlyph; 58] = [
        Self::Vertex, Self::Edge, Self::Face, Self::SelectAll, Self::SelectNone, Self::Invert, Self::Linked,
        Self::Grow, Self::Shrink, Self::Extrude, Self::Inset, Self::Bevel, Self::LoopCut, Self::Subdivide,
        Self::Merge, Self::Weld, Self::Dissolve, Self::Fill, Self::ToQuads, Self::Triangulate, Self::Flip,
        Self::Normals, Self::Retopo, Self::Simplify, Self::Unwrap, Self::Lods, Self::Wire, Self::Solid,
        Self::Each, Self::Sun, Self::Moon, Self::Cloud, Self::Fog, Self::Bounce, Self::Sky, Self::Sweep,
        Self::Overlay, Self::Coplanar, Self::CollisionBox, Self::InStep, Self::Pin, Self::Unpin, Self::Planar,
        Self::BoxMap, Self::Cylinder, Self::ToStart, Self::PrevKey, Self::Pause, Self::NextKey, Self::ToEnd,
        Self::Loop, Self::Snap, Self::Mute, Self::Lock, Self::Speech, Self::Solo, Self::StepOut, Self::Marker,
    ];
}

/// A stroke of a glyph, in points from its centre (x right, y down).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stroke {
    /// A polyline; `soft` draws it at 45 % (a guide, not the subject).
    Line { points: Vec<[f32; 2]>, soft: bool, bold: bool },
    Dot { at: [f32; 2], radius: f32 },
    Ring { at: [f32; 2], radius: f32 },
    /// A filled convex shape; `soft` at 45 %.
    Area { points: Vec<[f32; 2]>, soft: bool },
    /// An arc from `from` to `to` radians (0 is +x, clockwise on screen).
    Arc { at: [f32; 2], radius: f32, from: f32, to: f32 },
}

fn line(points: &[[f32; 2]]) -> Stroke {
    Stroke::Line { points: points.to_vec(), soft: false, bold: false }
}

fn soft(points: &[[f32; 2]]) -> Stroke {
    Stroke::Line { points: points.to_vec(), soft: true, bold: false }
}

fn bold(points: &[[f32; 2]]) -> Stroke {
    Stroke::Line { points: points.to_vec(), soft: false, bold: true }
}

fn dot(x: f32, y: f32, radius: f32) -> Stroke {
    Stroke::Dot { at: [x, y], radius }
}

fn ring(x: f32, y: f32, radius: f32) -> Stroke {
    Stroke::Ring { at: [x, y], radius }
}

/// A closed rectangle's outline.
fn frame(x0: f32, y0: f32, x1: f32, y1: f32) -> [[f32; 2]; 5] {
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

fn area(x0: f32, y0: f32, x1: f32, y1: f32, soft: bool) -> Stroke {
    Stroke::Area { points: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], soft }
}

/// An arrow head at `tip` pointing along `dir` (a unit axis).
fn head(tip: [f32; 2], dir: [f32; 2]) -> Stroke {
    let (bx, by) = (tip[0] - dir[0] * 2.5, tip[1] - dir[1] * 2.5);
    let (sx, sy) = (dir[1] * 2.5, dir[0] * 2.5);
    line(&[[bx - sx, by - sy], tip, [bx + sx, by + sy]])
}

const PI: f32 = std::f32::consts::PI;

/// The strokes of `g`, every point within 7 pt of the centre.
pub(crate) fn strokes(g: ToolGlyph) -> Vec<Stroke> {
    use ToolGlyph::*;
    match g {
        Vertex => vec![soft(&frame(-5.0, -5.0, 5.0, 5.0)), dot(5.0, -5.0, 2.5)],
        Edge => vec![soft(&frame(-5.0, -5.0, 5.0, 5.0)), bold(&[[5.0, -5.5], [5.0, 5.5]])],
        Face => vec![soft(&frame(-5.0, -5.0, 5.0, 5.0)), area(-3.0, -3.0, 3.0, 3.0, false)],
        SelectAll => vec![dot(0.0, 0.0, 5.0)],
        SelectNone => vec![ring(0.0, 0.0, 5.0)],
        Invert => vec![
            ring(0.0, 0.0, 5.0),
            Stroke::Area {
                points: (0..=8).map(|i| {
                    let a = PI * 0.5 + PI * i as f32 / 8.0;
                    [a.cos() * 5.0, a.sin() * 5.0]
                }).collect(),
                soft: false,
            },
        ],
        Linked => vec![ring(-2.5, 0.0, 3.5), ring(2.5, 0.0, 3.5)],
        Grow => vec![ring(0.0, 0.0, 6.0), line(&[[-3.0, 0.0], [3.0, 0.0]]), line(&[[0.0, -3.0], [0.0, 3.0]])],
        Shrink => vec![ring(0.0, 0.0, 6.0), line(&[[-3.0, 0.0], [3.0, 0.0]])],
        Extrude => vec![
            soft(&[[-6.0, 5.0], [6.0, 5.0]]),
            line(&[[-3.0, 5.0], [-3.0, 0.0], [3.0, 0.0], [3.0, 5.0]]),
            line(&[[0.0, 0.0], [0.0, -6.0]]),
            head([0.0, -6.0], [0.0, -1.0]),
        ],
        Inset => vec![
            line(&frame(-6.0, -6.0, 6.0, 6.0)),
            line(&frame(-2.5, -2.5, 2.5, 2.5)),
            soft(&[[-6.0, -6.0], [-2.5, -2.5]]),
            soft(&[[6.0, -6.0], [2.5, -2.5]]),
            soft(&[[6.0, 6.0], [2.5, 2.5]]),
            soft(&[[-6.0, 6.0], [-2.5, 2.5]]),
        ],
        Bevel => vec![
            soft(&[[-6.0, -1.0], [-6.0, -6.0], [-1.0, -6.0]]),
            line(&[[-6.0, 6.0], [-6.0, -1.0], [-1.0, -6.0], [6.0, -6.0]]),
        ],
        LoopCut => vec![soft(&frame(-6.0, -4.0, 6.0, 4.0)), bold(&[[0.0, -6.5], [0.0, 6.5]])],
        Subdivide => vec![
            line(&frame(-6.0, -6.0, 6.0, 6.0)),
            soft(&[[0.0, -6.0], [0.0, 6.0]]),
            soft(&[[-6.0, 0.0], [6.0, 0.0]]),
        ],
        Merge => vec![
            line(&[[-6.5, 0.0], [-3.0, 0.0]]),
            head([-2.5, 0.0], [1.0, 0.0]),
            line(&[[6.5, 0.0], [3.0, 0.0]]),
            head([2.5, 0.0], [-1.0, 0.0]),
            dot(0.0, 0.0, 1.5),
        ],
        Weld => vec![ring(0.0, 0.0, 6.0), dot(-2.0, 0.0, 1.8), dot(2.0, 0.0, 1.8)],
        Dissolve => vec![
            line(&frame(-6.0, -5.0, 6.0, 5.0)),
            soft(&[[0.0, -5.0], [0.0, -2.5]]),
            soft(&[[0.0, -1.0], [0.0, 1.0]]),
            soft(&[[0.0, 2.5], [0.0, 5.0]]),
        ],
        Fill => vec![
            area(-5.0, -5.0, 5.0, 5.0, true),
            dot(-5.0, -5.0, 1.6),
            dot(5.0, -5.0, 1.6),
            dot(5.0, 5.0, 1.6),
            dot(-5.0, 5.0, 1.6),
        ],
        ToQuads => vec![line(&frame(-6.0, -6.0, 6.0, 6.0)), soft(&[[-6.0, 6.0], [6.0, -6.0]])],
        Triangulate => vec![line(&frame(-6.0, -6.0, 6.0, 6.0)), line(&[[-6.0, 6.0], [6.0, -6.0]])],
        Flip => vec![
            line(&[[-3.0, 6.0], [-3.0, -6.0]]),
            head([-3.0, -6.0], [0.0, -1.0]),
            line(&[[3.0, -6.0], [3.0, 6.0]]),
            head([3.0, 6.0], [0.0, 1.0]),
        ],
        Normals => vec![
            line(&[[-6.0, 5.0], [6.0, 5.0]]),
            line(&[[0.0, 5.0], [0.0, -6.0]]),
            head([0.0, -6.0], [0.0, -1.0]),
        ],
        Retopo => vec![
            line(&frame(-6.0, -6.0, 6.0, 6.0)),
            soft(&[[-2.0, -6.0], [-2.0, 6.0]]),
            soft(&[[2.0, -6.0], [2.0, 6.0]]),
            soft(&[[-6.0, -2.0], [6.0, -2.0]]),
            soft(&[[-6.0, 2.0], [6.0, 2.0]]),
        ],
        Simplify => vec![
            line(&[[-6.0, 5.0], [0.0, -6.0], [6.0, 5.0], [-6.0, 5.0]]),
            soft(&[[0.0, -6.0], [0.0, 5.0]]),
        ],
        Unwrap => vec![line(&[
            [-2.0, -6.0], [2.0, -6.0], [2.0, -2.0], [6.0, -2.0], [6.0, 2.0], [2.0, 2.0], [2.0, 6.0],
            [-2.0, 6.0], [-2.0, 2.0], [-6.0, 2.0], [-6.0, -2.0], [-2.0, -2.0], [-2.0, -6.0],
        ])],
        Lods => vec![
            bold(&[[-6.0, -4.0], [6.0, -4.0]]),
            line(&[[-4.0, 0.0], [4.0, 0.0]]),
            soft(&[[-2.0, 4.0], [2.0, 4.0]]),
        ],
        Wire => vec![
            line(&frame(-6.0, -6.0, 6.0, 6.0)),
            soft(&[[-6.0, -6.0], [6.0, 6.0]]),
            soft(&[[-6.0, 6.0], [6.0, -6.0]]),
        ],
        Solid => vec![area(-5.5, -5.5, 5.5, 5.5, false)],
        Each => vec![line(&frame(-6.5, -3.0, -1.0, 3.0)), line(&frame(1.0, -3.0, 6.5, 3.0))],
        Sun => {
            let mut out = vec![ring(0.0, 0.0, 2.8)];
            for i in 0..8 {
                let a = PI * 0.25 * i as f32;
                out.push(line(&[[a.cos() * 4.8, a.sin() * 4.8], [a.cos() * 6.8, a.sin() * 6.8]]));
            }
            out
        }
        Moon => {
            // The lit limb, then the terminator back to its start.
            let mut points: Vec<[f32; 2]> = (0..=10)
                .map(|i| {
                    let a = PI * 0.35 + PI * 1.3 * i as f32 / 10.0;
                    [a.cos() * 5.5, a.sin() * 5.5]
                })
                .collect();
            let (first, last) = (points[0], points[10]);
            for i in 1..10 {
                let t = i as f32 / 10.0;
                let mid = [last[0] + (first[0] - last[0]) * t, last[1] + (first[1] - last[1]) * t];
                let bulge = (t * PI).sin() * 3.2;
                points.push([mid[0] - bulge, mid[1]]);
            }
            points.push(first);
            vec![line(&points)]
        }
        Cloud => vec![
            Stroke::Arc { at: [-3.0, 1.5], radius: 2.8, from: PI * 0.5, to: PI * 1.5 },
            Stroke::Arc { at: [0.0, -1.0], radius: 3.6, from: PI * 1.05, to: PI * 1.95 },
            Stroke::Arc { at: [3.6, 1.6], radius: 2.7, from: -PI * 0.5, to: PI * 0.5 },
            line(&[[-3.0, 4.3], [3.6, 4.3]]),
        ],
        Fog => vec![
            line(&[[-6.0, -4.0], [6.0, -4.0]]),
            soft(&[[-3.0, 0.0], [6.0, 0.0]]),
            line(&[[-6.0, 4.0], [2.0, 4.0]]),
        ],
        Bounce => vec![
            soft(&[[-6.5, 5.5], [6.5, 5.5]]),
            line(&[[-6.0, -5.0], [-1.0, 5.0], [5.0, -3.5]]),
            line(&[[1.8, -2.6], [5.0, -3.5], [5.4, -0.2]]),
        ],
        Sky => vec![
            Stroke::Arc { at: [0.0, 2.0], radius: 6.0, from: PI, to: PI * 2.0 },
            line(&[[-6.5, 2.0], [6.5, 2.0]]),
            dot(2.0, -1.5, 1.2),
        ],
        Sweep => vec![
            Stroke::Arc { at: [0.0, 0.0], radius: 5.0, from: PI * 0.2, to: PI * 1.8 },
            head([4.0, -3.0], [0.0, 1.0]),
        ],
        Overlay => vec![soft(&frame(-6.0, -6.0, 3.0, 3.0)), line(&frame(-3.0, -3.0, 6.0, 6.0))],
        // Three faces side by side on one plane, seen at a slant.
        Coplanar => vec![
            line(&[[-6.5, 3.0], [-2.5, -3.0], [6.5, -3.0], [2.5, 3.0], [-6.5, 3.0]]),
            soft(&[[-2.0, 3.0], [2.0, -3.0]]),
            Stroke::Area { points: vec![[-6.5, 3.0], [-2.5, -3.0], [2.0, -3.0], [-2.0, 3.0]], soft: true },
        ],
        // A box seen from above its corner.
        CollisionBox => vec![
            line(&frame(-6.0, -2.0, 2.0, 6.0)),
            line(&[[-6.0, -2.0], [-2.0, -6.0], [6.0, -6.0], [2.0, -2.0]]),
            line(&[[6.0, -6.0], [6.0, 2.0], [2.0, 6.0]]),
        ],
        // The surface and, under it, the collision that follows it.
        InStep => vec![
            bold(&[[-6.0, -3.0], [-1.0, -3.0], [1.0, -6.0], [6.0, -6.0]]),
            soft(&[[-6.0, 2.0], [-1.0, 2.0], [1.0, -1.0], [6.0, -1.0]]),
            head([0.0, 5.5], [0.0, -1.0]),
        ],
        Pin => vec![ring(0.0, -3.0, 2.8), line(&[[0.0, 0.0], [0.0, 6.5]])],
        Unpin => vec![ring(0.0, -3.0, 2.8), line(&[[0.0, 0.0], [0.0, 6.5]]), soft(&[[-5.5, 5.5], [5.5, -5.5]])],
        Planar => vec![line(&frame(-6.0, -4.0, 6.0, 4.0)), soft(&[[-6.0, 0.0], [6.0, 0.0]]), soft(&[[0.0, -4.0], [0.0, 4.0]])],
        // A cube unfolded into a cross.
        BoxMap => vec![
            line(&frame(-2.0, -6.5, 2.0, -2.0)),
            line(&frame(-6.5, -2.0, 6.5, 2.0)),
            line(&frame(-2.0, 2.0, 2.0, 6.5)),
            soft(&[[-2.0, -2.0], [-2.0, 2.0]]),
            soft(&[[2.0, -2.0], [2.0, 2.0]]),
        ],
        Cylinder => vec![
            line(&[[-4.5, -3.0], [-4.5, 3.0]]),
            line(&[[4.5, -3.0], [4.5, 3.0]]),
            Stroke::Arc { at: [0.0, -3.0], radius: 4.5, from: PI, to: PI * 2.0 },
            Stroke::Arc { at: [0.0, 3.0], radius: 4.5, from: 0.0, to: PI },
        ],
        ToStart => vec![bold(&[[-5.5, -5.0], [-5.5, 5.0]]), Stroke::Area { points: vec![[5.0, -5.0], [5.0, 5.0], [-3.0, 0.0]], soft: false }],
        ToEnd => vec![bold(&[[5.5, -5.0], [5.5, 5.0]]), Stroke::Area { points: vec![[-5.0, -5.0], [-5.0, 5.0], [3.0, 0.0]], soft: false }],
        // An arrow toward a key's diamond.
        PrevKey => vec![
            Stroke::Area { points: vec![[-3.5, -3.0], [-0.5, 0.0], [-3.5, 3.0], [-6.5, 0.0]], soft: false },
            Stroke::Area { points: vec![[6.0, -4.5], [6.0, 4.5], [1.5, 0.0]], soft: false },
        ],
        NextKey => vec![
            Stroke::Area { points: vec![[3.5, -3.0], [6.5, 0.0], [3.5, 3.0], [0.5, 0.0]], soft: false },
            Stroke::Area { points: vec![[-6.0, -4.5], [-6.0, 4.5], [-1.5, 0.0]], soft: false },
        ],
        Pause => vec![area(-4.5, -5.5, -1.5, 5.5, false), area(1.5, -5.5, 4.5, 5.5, false)],
        // Two arcs chasing each other round.
        Loop => vec![
            Stroke::Arc { at: [0.0, 0.0], radius: 5.5, from: PI * 1.1, to: PI * 1.9 },
            head([5.2, -1.7], [0.0, 1.0]),
            Stroke::Arc { at: [0.0, 0.0], radius: 5.5, from: PI * 0.1, to: PI * 0.9 },
            head([-5.2, 1.7], [0.0, -1.0]),
        ],
        // A horseshoe magnet.
        Snap => vec![
            Stroke::Arc { at: [0.0, 0.5], radius: 4.5, from: 0.0, to: PI },
            line(&[[-4.5, 0.5], [-4.5, -6.0]]),
            line(&[[4.5, 0.5], [4.5, -6.0]]),
            bold(&[[-6.5, -4.5], [-2.5, -4.5]]),
            bold(&[[2.5, -4.5], [6.5, -4.5]]),
        ],
        // A speaker, crossed.
        Mute => vec![
            line(&[[-6.5, -2.0], [-3.5, -2.0], [0.0, -5.5], [0.0, 5.5], [-3.5, 2.0], [-6.5, 2.0], [-6.5, -2.0]]),
            line(&[[2.5, -2.5], [6.5, 2.5]]),
            line(&[[2.5, 2.5], [6.5, -2.5]]),
        ],
        // A padlock.
        Lock => vec![
            line(&frame(-5.0, -1.0, 5.0, 6.0)),
            Stroke::Arc { at: [0.0, -1.0], radius: 3.5, from: PI, to: PI * 2.0 },
            dot(0.0, 2.5, 1.0),
        ],
        // A speech bubble.
        Speech => vec![line(&[[-6.0, -5.0], [6.0, -5.0], [6.0, 3.0], [0.0, 3.0], [-3.0, 6.0], [-3.0, 3.0], [-6.0, 3.0], [-6.0, -5.0]])],
        // A ring round a dot: only this one.
        Solo => vec![ring(0.0, 0.0, 5.5), dot(0.0, 0.0, 2.0)],
        // A camera's frustum seen from outside it.
        StepOut => vec![
            line(&frame(-6.5, -3.0, -1.5, 3.0)),
            line(&[[-1.5, 0.0], [6.5, -5.0], [6.5, 5.0], [-1.5, 0.0]]),
        ],
        // A pennant on its pole.
        Marker => vec![line(&[[-4.0, 6.5], [-4.0, -6.0]]), Stroke::Area { points: vec![[-4.0, -6.0], [5.0, -3.5], [-4.0, -1.0]], soft: false }],
    }
}

/// Paint `g` about `centre` in `colour`.
pub(crate) fn paint(dl: &Paint, g: ToolGlyph, centre: [f32; 2], colour: [f32; 4]) {
    let c = [centre[0].round(), centre[1].round()];
    let at = |p: [f32; 2]| [c[0] + p[0], c[1] + p[1]];
    for stroke in strokes(g) {
        match stroke {
            Stroke::Line { points, soft, bold } => {
                let ink = if soft { faded(colour, 0.45) } else { colour };
                dl.add_polyline(points.into_iter().map(at).collect(), ink)
                    .thickness(if bold { 2.5 } else { 1.5 })
                    .build();
            }
            Stroke::Dot { at: p, radius } => dl.add_circle(at(p), radius, colour).build(),
            Stroke::Ring { at: p, radius } => dl.add_arc(at(p), radius, 0.0, PI * 2.0, colour, 1.5),
            Stroke::Area { points, soft } => {
                let pts: Vec<[f32; 2]> = points.into_iter().map(at).collect();
                dl.add_poly(&pts, if soft { faded(colour, 0.45) } else { colour });
            }
            Stroke::Arc { at: p, radius, from, to } => dl.add_arc(at(p), radius, from, to, colour, 1.5),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(s: &Stroke) -> Vec<[f32; 2]> {
        match s {
            Stroke::Line { points, .. } | Stroke::Area { points, .. } => points.clone(),
            Stroke::Dot { at, radius } | Stroke::Ring { at, radius } | Stroke::Arc { at, radius, .. } => {
                vec![[at[0] - radius, at[1] - radius], [at[0] + radius, at[1] + radius]]
            }
        }
    }

    /// Every glyph fits its 16 pt box, so a toolbar's icons line up.
    #[test]
    fn every_glyph_fits_its_box() {
        for g in ToolGlyph::ALL {
            let all = strokes(g);
            assert!(!all.is_empty(), "{g:?} draws nothing");
            for p in all.iter().flat_map(points) {
                assert!(p[0].abs() <= 8.0 && p[1].abs() <= 8.0, "{g:?} leaves its box at {p:?}");
            }
        }
    }

    /// No two glyphs are the same drawing: one glyph, one meaning.
    #[test]
    fn no_two_glyphs_draw_alike() {
        for (i, a) in ToolGlyph::ALL.iter().enumerate() {
            for b in &ToolGlyph::ALL[i + 1..] {
                assert_ne!(strokes(*a), strokes(*b), "{a:?} and {b:?}");
            }
        }
    }
}
