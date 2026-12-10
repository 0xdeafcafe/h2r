//! The editor's transform gizmo as world-space edges
//! (docs/extensions/agent/agent-api-edit.md, "The gizmo mark"): one
//! [`MarkShape`] per handle, so a hot or active handle is lit on its own.
//! The window projects them over the finished frame with the camera the
//! frame was drawn with, on top of the level, in the same present as it.

use agent_proto::editor::{GIZMO_SIZE_MAX, GizmoHandle, GizmoTool, MarkGizmo};

use super::scene::{Edge, Emphasis, MarkShape, Point, add, cross, scale, unit};

/// The axis colours, as Studio's theme draws them.
const AXIS: [[f32; 3]; 3] = [
    [235.0 / 255.0, 96.0 / 255.0, 88.0 / 255.0],
    [110.0 / 255.0, 200.0 / 255.0, 125.0 / 255.0],
    [105.0 / 255.0, 175.0 / 255.0, 255.0 / 255.0],
];

/// How far a hot handle's colour goes toward white.
const HOT_LIFT: f32 = 0.45;
/// Segments to a rotate ring.
const RING_SEGMENTS: usize = 48;
/// The stalk starts this far out of the origin, so the handles do not pile up there.
const STALK_START: f32 = 0.12;
/// A plane square spans this far along its two axes (fractions of the size).
const PLANE: (f32, f32) = (0.3, 0.5);

fn lift(c: [f32; 3], by: f32) -> [f32; 3] {
    c.map(|n| n + (1.0 - n) * by)
}

/// A handle's colour: its axis (the plane's normal, for a plane), lifted
/// toward white while hot and white while active; `screen` is the mark's.
fn colour(handle: GizmoHandle, base: [f32; 3], hot: bool, active: bool) -> [f32; 3] {
    if active {
        return [1.0; 3];
    }
    let axis = match handle {
        GizmoHandle::X | GizmoHandle::Yz => Some(0),
        GizmoHandle::Y | GizmoHandle::Zx => Some(1),
        GizmoHandle::Z | GizmoHandle::Xy => Some(2),
        GizmoHandle::Screen => None,
    };
    let own = axis.map_or(base, |k| AXIS[k]);
    if hot { lift(own, HOT_LIFT) } else { own }
}

fn at(o: Point, e: &[Point; 3], local: [f32; 3]) -> Point {
    (0..3).fold(o, |p, k| add(p, scale(e[k], local[k])))
}

fn polyline(points: &[Point]) -> Vec<Edge> {
    points.windows(2).map(|w| [w[0], w[1]]).collect()
}

fn cube(centre: Point, e: &[Point; 3], half: f32) -> Vec<Edge> {
    let corner = |bits: usize| -> Point {
        at(
            centre,
            e,
            std::array::from_fn(|k| if bits & (1 << k) != 0 { half } else { -half }),
        )
    };
    let mut edges = Vec::with_capacity(12);
    for bits in 0..8 {
        for axis in [1, 2, 4] {
            if bits & axis == 0 {
                edges.push([corner(bits), corner(bits | axis)]);
            }
        }
    }
    edges
}

/// An arrow along axis `k`: a shaft and four barbs back from the tip.
fn arrow(o: Point, e: &[Point; 3], k: usize, len: f32) -> Vec<Edge> {
    let mut local = [0.0; 3];
    local[k] = len;
    let tip = at(o, e, local);
    local[k] = len * STALK_START;
    let mut edges = vec![[at(o, e, local), tip]];
    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
    for (a, b) in [(u, 1.0), (u, -1.0), (v, 1.0), (v, -1.0)] {
        let mut barb = [0.0; 3];
        barb[k] = len * 0.86;
        barb[a] = b * len * 0.05;
        edges.push([tip, at(o, e, barb)]);
    }
    edges
}

fn ring(o: Point, e: &[Point; 3], k: usize, radius: f32) -> Vec<Edge> {
    let (u, v) = (e[(k + 1) % 3], e[(k + 2) % 3]);
    let points: Vec<Point> = (0..=RING_SEGMENTS)
        .map(|i| {
            let t = i as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
            add(o, add(scale(u, radius * t.cos()), scale(v, radius * t.sin())))
        })
        .collect();
    polyline(&points)
}

fn plane(o: Point, e: &[Point; 3], a: usize, b: usize, len: f32) -> Vec<Edge> {
    let corner = |x: f32, y: f32| {
        let mut local = [0.0; 3];
        local[a] = x * len;
        local[b] = y * len;
        at(o, e, local)
    };
    let (lo, hi) = PLANE;
    polyline(&[corner(lo, lo), corner(hi, lo), corner(hi, hi), corner(lo, hi), corner(lo, lo)])
}

/// The three short strokes of the free-move centre.
fn centre(o: Point, e: &[Point; 3], len: f32) -> Vec<Edge> {
    (0..3)
        .map(|k| [add(o, scale(e[k], -0.07 * len)), add(o, scale(e[k], 0.07 * len))])
        .collect()
}

/// Whether `axes` are three finite, nonzero, mutually perpendicular
/// directions; the gizmo draws them as unit lengths.
fn frame(axes: [Point; 3]) -> Option<[Point; 3]> {
    let [x, y, z] = [unit(axes[0])?, unit(axes[1])?, unit(axes[2])?];
    let axes = [x, y, z];
    let dots = axes.iter().enumerate().map(|(i, a)| {
        let b = [x, y, z][(i + 1) % 3];
        a.iter().zip(b).map(|(p, q)| p * q).sum::<f32>().abs()
    });
    if dots.into_iter().any(|d| d > 1e-2) {
        return None;
    }
    // The cross product of two of them is the third, up to its sign.
    let c = cross(x, y);
    (c.iter().zip(z).map(|(p, q)| p * q).sum::<f32>().abs() > 0.99).then_some([x, y, z])
}

/// The gizmo's shapes, a handle each: `base` colours the free-move centre,
/// and a hot or active handle is drawn lit and heavier.
pub(super) fn shapes(gizmo: &MarkGizmo, base: [f32; 3]) -> Result<Vec<MarkShape>, String> {
    if !gizmo.origin.into_iter().all(f32::is_finite) {
        return Err("gizmo needs a finite origin".into());
    }
    if !(gizmo.size.is_finite() && gizmo.size > 0.0 && gizmo.size <= GIZMO_SIZE_MAX) {
        return Err(format!("gizmo size must be above 0 and at most {GIZMO_SIZE_MAX}"));
    }
    let e = frame(gizmo.axes).ok_or("gizmo needs three finite perpendicular axes")?;
    let (o, len) = (gizmo.origin, gizmo.size);
    let mut out = Vec::new();
    let mut handle = |which: GizmoHandle, edges: Vec<Edge>| {
        if gizmo.handles.as_ref().is_some_and(|only| !only.contains(&which)) {
            return;
        }
        let active = gizmo.active == Some(which);
        let hot = gizmo.hot == Some(which) && gizmo.active.is_none();
        out.push(MarkShape {
            anchor: edges.first().map_or(o, |edge| edge[0]),
            edges,
            color: colour(which, base, hot, active),
            style: None,
            label: None,
            emphasis: if active {
                Emphasis::Active
            } else if hot {
                Emphasis::Hot
            } else {
                Emphasis::Gizmo
            },
        });
    };
    let axes = [GizmoHandle::X, GizmoHandle::Y, GizmoHandle::Z];
    match gizmo.tool {
        GizmoTool::Translate => {
            for (k, which) in axes.into_iter().enumerate() {
                handle(which, arrow(o, &e, k, len));
            }
            handle(GizmoHandle::Yz, plane(o, &e, 1, 2, len));
            handle(GizmoHandle::Zx, plane(o, &e, 2, 0, len));
            handle(GizmoHandle::Xy, plane(o, &e, 0, 1, len));
            handle(GizmoHandle::Screen, centre(o, &e, len));
        }
        GizmoTool::Rotate => {
            for (k, which) in axes.into_iter().enumerate() {
                handle(which, ring(o, &e, k, len));
            }
        }
        GizmoTool::Scale => {
            for (k, which) in axes.into_iter().enumerate() {
                let mut local = [0.0; 3];
                local[k] = len;
                let end = at(o, &e, local);
                let mut edges = vec![[o, end]];
                edges.extend(cube(end, &e, len * 0.05));
                handle(which, edges);
            }
            handle(GizmoHandle::Screen, cube(o, &e, len * 0.08));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gizmo(tool: GizmoTool) -> MarkGizmo {
        MarkGizmo {
            origin: [1.0, 2.0, 3.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            tool,
            size: 2.0,
            hot: None,
            active: None,
            handles: None,
        }
    }

    fn emphasis(shapes: &[MarkShape]) -> Vec<Emphasis> {
        shapes.iter().map(|s| s.emphasis).collect()
    }

    #[test]
    fn each_tool_draws_its_handles_one_shape_each() {
        assert_eq!(shapes(&gizmo(GizmoTool::Translate), [1.0; 3]).unwrap().len(), 7);
        assert_eq!(shapes(&gizmo(GizmoTool::Rotate), [1.0; 3]).unwrap().len(), 3);
        assert_eq!(shapes(&gizmo(GizmoTool::Scale), [1.0; 3]).unwrap().len(), 4);
    }

    #[test]
    fn a_translate_arrow_runs_from_the_origin_out_along_its_axis_to_the_size() {
        let shapes = shapes(&gizmo(GizmoTool::Translate), [1.0; 3]).unwrap();
        let x = &shapes[0];
        assert_eq!(x.edges[0][1], [3.0, 2.0, 3.0]);
        assert!(x.edges.iter().skip(1).all(|barb| barb[0] == [3.0, 2.0, 3.0]));
        let y = &shapes[1];
        assert_eq!(y.edges[0][1], [1.0, 4.0, 3.0]);
    }

    #[test]
    fn a_ring_closes_on_itself_at_the_size_from_the_origin() {
        let shapes = shapes(&gizmo(GizmoTool::Rotate), [1.0; 3]).unwrap();
        let ring = &shapes[2];
        assert_eq!(ring.edges.len(), RING_SEGMENTS);
        let first = ring.edges[0][0];
        let last = ring.edges[RING_SEGMENTS - 1][1];
        assert!(first.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-4));
        for edge in &ring.edges {
            let d: Vec<f32> = edge[0].iter().zip([1.0, 2.0, 3.0]).map(|(a, b)| a - b).collect();
            assert!((d.iter().map(|n| n * n).sum::<f32>().sqrt() - 2.0).abs() < 1e-4);
            assert!(d[2].abs() < 1e-4, "the z ring lies flat");
        }
    }

    #[test]
    fn hot_lifts_a_handle_and_active_whitens_it_and_drops_the_hot_one() {
        let mut g = gizmo(GizmoTool::Translate);
        let rest = shapes(&g, [0.5; 3]).unwrap();
        assert_eq!(emphasis(&rest), vec![Emphasis::Gizmo; 7]);
        g.hot = Some(GizmoHandle::Y);
        let hot = shapes(&g, [0.5; 3]).unwrap();
        assert_eq!(hot[1].emphasis, Emphasis::Hot);
        assert!(hot[1].color.iter().zip(rest[1].color).all(|(h, r)| *h >= r));
        assert_ne!(hot[1].color, rest[1].color);
        assert_eq!(hot[0].color, rest[0].color);
        g.active = Some(GizmoHandle::Zx);
        let held = shapes(&g, [0.5; 3]).unwrap();
        assert_eq!(held[4].emphasis, Emphasis::Active);
        assert_eq!(held[4].color, [1.0; 3]);
        // A drag lights its own handle only.
        assert_eq!(held[1].emphasis, Emphasis::Gizmo);
    }

    #[test]
    fn a_plane_takes_its_normals_axis_colour_and_the_centre_the_marks() {
        let shapes = shapes(&gizmo(GizmoTool::Translate), [0.25, 0.5, 0.75]).unwrap();
        assert_eq!(shapes[3].color, AXIS[0], "yz is x's");
        assert_eq!(shapes[4].color, AXIS[1], "zx is y's");
        assert_eq!(shapes[5].color, AXIS[2], "xy is z's");
        assert_eq!(shapes[6].color, [0.25, 0.5, 0.75]);
    }

    #[test]
    fn a_handle_list_leaves_out_the_handles_the_operation_does_not_have() {
        let mut g = gizmo(GizmoTool::Rotate);
        g.handles = Some(vec![GizmoHandle::Z]);
        let only = shapes(&g, [1.0; 3]).unwrap();
        assert_eq!(only.len(), 1);
        assert!(only[0].edges.iter().all(|e| e[0][2] == 3.0), "the z ring is the one left");
        let mut g = gizmo(GizmoTool::Scale);
        g.handles = Some(vec![GizmoHandle::Screen]);
        assert_eq!(shapes(&g, [1.0; 3]).unwrap().len(), 1);
        g.handles = Some(vec![]);
        assert!(shapes(&g, [1.0; 3]).unwrap().is_empty());
    }

    #[test]
    fn local_axes_turn_the_handles_with_the_selection() {
        let mut g = gizmo(GizmoTool::Translate);
        g.axes = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let shapes = shapes(&g, [1.0; 3]).unwrap();
        assert_eq!(shapes[0].edges[0][1], [1.0, 4.0, 3.0], "x runs along world y");
    }

    #[test]
    fn a_bad_gizmo_is_refused_with_its_reason() {
        let mut g = gizmo(GizmoTool::Scale);
        g.size = 0.0;
        assert!(shapes(&g, [1.0; 3]).unwrap_err().contains("size"));
        g.size = f32::NAN;
        assert!(shapes(&g, [1.0; 3]).is_err());
        g.size = GIZMO_SIZE_MAX * 2.0;
        assert!(shapes(&g, [1.0; 3]).is_err());
        let mut g = gizmo(GizmoTool::Scale);
        g.axes[1] = [1.0, 0.0, 0.0];
        assert!(shapes(&g, [1.0; 3]).unwrap_err().contains("perpendicular"));
        let mut g = gizmo(GizmoTool::Scale);
        g.axes[2] = [0.0; 3];
        assert!(shapes(&g, [1.0; 3]).is_err());
        let mut g = gizmo(GizmoTool::Scale);
        g.origin[0] = f32::INFINITY;
        assert!(shapes(&g, [1.0; 3]).unwrap_err().contains("origin"));
    }
}
