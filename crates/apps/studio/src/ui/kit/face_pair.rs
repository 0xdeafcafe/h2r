//! Inspect Face's edge-aligned geometry and lightmap coordinates.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::seams::Tolerances;

use super::{tips, tokens as t, touch, words};
use crate::theme;

type Triangle = [[f64; 2]; 3];
type Positions = [[f32; 3]; 3];

pub(crate) const LIGHTMAP_WIDTH: f32 = 284.0;
const GRID_STEP: f32 = 16.0;

/// Keep the sample itself visible between the four strokes.
pub(crate) fn crosshair(origin: [f32; 2], size: [f32; 2], uv: [f32; 2]) {
    if !uv.iter().all(|v| (0.0..=1.0).contains(v)) { return; }
    let dl = theme::paint();
    let _clip = dl.clip(origin, [origin[0] + size[0], origin[1] + size[1]]);
    let [x, y] = [0, 1].map(|i| origin[i] + size[i] * uv[i]);
    for [dx, dy] in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
        let a = [x + 3. * dx, y + 3. * dy];
        let b = [x + 11. * dx, y + 11. * dy];
        dl.add_line(a, b, theme::ink(t::DOCUMENT)).thickness(3.0).build();
        dl.add_line(a, b, theme::ink(t::GOLD)).build();
    }
}

/// Draws the face pair in one geometry panel and one UV panel.
/// Scope the ImGui ID when showing multiple pairs in the same window.
pub(crate) fn show(
    ui: &Ui,
    size: [f32; 2],
    positions: [[f32; 3]; 3],
    neighbour: Option<[[f32; 3]; 3]>,
    lightmap: [[f32; 2]; 3],
    other: Option<[[f32; 2]; 3]>,
    edge: usize,
) {
    if !size.into_iter().all(|n| n.is_finite() && n >= 4.0) {
        return;
    }
    let edge = (edge < 3).then_some(edge);
    let joined = neighbour.zip(edge).and_then(|(next, edge)| matching_edge(positions, next, edge));
    let projection = project(positions, neighbour.zip(joined), edge.unwrap_or(0));
    let (face, next) = projection.map_or((None, None), |(face, next)| (Some(face), next));
    let geometry_note = if face.is_none() {
        "Face geometry is invalid or collapsed."
    } else if edge.is_none() {
        "No edge selected."
    } else if neighbour.is_none() {
        "No neighbouring face available."
    } else if joined.is_none() {
        "Neighbour has no matching edge."
    } else if next.is_none() {
        "Neighbour geometry is invalid or collapsed."
    } else {
        ""
    };

    let gap = t::space::ICON.min(size[0] * 0.25);
    let panel_size = [(size[0] - gap) * 0.5, size[1]];
    let geometry_tip = tips::Tip::new(
        "Level geometry",
        "Blue is the picked face and grey is its neighbour. Gold marks the selected edge.",
    )
    .note(geometry_note);
    panel(ui, "##inspect-face-geometry", panel_size, geometry_tip, [face, next], [edge, None], Panel::Captioned);

    ui.same_line_with_spacing(0.0, gap);
    lightmap_panel(ui, panel_size, lightmap, other, [edge, joined], Panel::Captioned);
}

/// Draws the two faces on one 152-point lightmap grid. The caller supplies
/// the available width after insets and scopes the ID for multiple plots.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_lightmap(
    ui: &Ui,
    width: f32,
    positions: Positions,
    neighbour: Option<Positions>,
    lightmap: [[f32; 2]; 3],
    other: Option<[[f32; 2]; 3]>,
    edge: usize,
    numbers: [Option<u32>; 2],
) {
    if !width.is_finite() || width < 4.0 {
        return;
    }
    let edge = (edge < 3).then_some(edge);
    let joined = neighbour.zip(edge).and_then(|(next, edge)| matching_edge(positions, next, edge));
    lightmap_panel(ui, [width.min(LIGHTMAP_WIDTH), t::size::UV_PLOT], lightmap, other, [edge, joined], Panel::Lightmap(numbers));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Captioned,
    Lightmap([Option<u32>; 2]),
}

fn lightmap_panel(
    ui: &Ui,
    size: [f32; 2],
    lightmap: [[f32; 2]; 3],
    other: Option<[[f32; 2]; 3]>,
    edges: [Option<usize>; 2],
    style: Panel,
) {
    let uv = uv_triangle(lightmap);
    let next_uv = other.and_then(uv_triangle);
    let uv_note = if uv.is_none() {
        "Face UVs are invalid or collapsed."
    } else if other.is_none() {
        "No neighbour UVs available."
    } else if next_uv.is_none() {
        "Neighbour UVs are invalid or collapsed."
    } else {
        ""
    };
    let uv_tip = tips::Tip::new(
        "Lightmap UVs",
        "Both faces use one UV scale. A gap between the gold edges can indicate a lightmap seam.",
    )
    .note(uv_note);
    panel(ui, "##inspect-face-lightmap-uvs", size, uv_tip, [uv, next_uv], edges, style);
}

fn panel(ui: &Ui, id: &str, size: [f32; 2], tip: tips::Tip<'_>, faces: [Option<Triangle>; 2], edges: [Option<usize>; 2], style: Panel) {
    let at = touch::aside(ui, || {
        let _off = touch::disabled::off(ui, Some("This view is read-only"));
        touch::touch(ui, id, size, &tip)
    });
    if at.id == 0 || !ui.is_item_visible() {
        return;
    }

    let (min, max) = (at.min, at.max);
    let dl = theme::paint();
    let _clip = dl.clip(min, max);
    dl.add_rect(min, max, theme::ink(t::DOCUMENT)).filled(true).build();
    dl.add_rect(min, max, theme::ink(t::LINE)).build();

    let pad = t::space::EDGE;
    let captioned = style == Panel::Captioned;
    let line = words::caption_line(ui);
    let width = (size[0] - 2.0 * pad).max(0.0);
    let caption = |text, y, colour| {
        let fitted = words::fit_caption(ui, text, width);
        words::caption_text(ui, &dl, [min[0] + pad, y], theme::ink(colour), &fitted);
    };
    if captioned {
        caption(tip.name, min[1] + t::space::ICON, t::LABEL);
    } else {
        let grid = theme::ink(t::LINE);
        for axis in 0..2 {
            for step in 1..(size[axis] / GRID_STEP).ceil() as usize {
                let mut a = min;
                let mut b = max;
                a[axis] += step as f32 * GRID_STEP;
                b[axis] = a[axis];
                dl.add_line(a, b, grid).build();
            }
        }
    }
    if !tip.note.is_empty() && size[1] >= 2.0 * (line + t::space::ICON) {
        caption(tip.note, max[1] - line - t::space::ICON, t::DIM);
    }

    let top = if captioned { pad + line } else { pad };
    let foot = if captioned || !tip.note.is_empty() { pad + line } else { pad };
    let lo = [min[0] + pad, min[1] + top];
    let hi = [max[0] - pad, max[1] - foot];
    let [face, next] = fit(faces, lo, hi);
    for (points, fill, outline) in [
        (next, theme::faded(t::LABEL, 0.08), t::LABEL),
        (face, t::MESH_FACE, t::LINK),
    ] {
        let Some(points) = points else { continue };
        let mut clockwise = points;
        if signed_area(points.map(|p| p.map(f64::from))) < 0.0 {
            clockwise.swap(1, 2);
        }
        dl.add_poly(&clockwise, theme::ink(fill));
        for e in 0..3 {
            dl.add_line(points[e], points[(e + 1) % 3], theme::ink(outline)).build();
        }
    }

    for (points, edge) in [(face, edges[0]), (next, edges[1])] {
        if let (Some(points), Some(e)) = (points, edge) {
            dl.add_line(points[e], points[(e + 1) % 3], theme::ink(t::GOLD)).thickness(2.0).build();
        }
    }
    if let Panel::Lightmap(numbers) = style {
        // Position identifiers in the fitted triangles. A collapsed UV or two
        // coincident centres must not create a second, unreadable caption.
        let mut first: Option<([f32; 2], f32)> = None;
        for (points, number) in [face, next].into_iter().zip(numbers) {
            let (Some(points), Some(number)) = (points, number) else { continue };
            let name = number.to_string();
            let w = words::caption_width(ui, &name).ceil();
            if hi[0] - lo[0] < w || hi[1] - lo[1] < line { continue; }
            let centre = [0, 1].map(|i| (points[0][i] + points[1][i] + points[2][i]) / 3.0);
            let x = (centre[0] - w * 0.5).clamp(lo[0], (hi[0] - w).max(lo[0]));
            let y = (centre[1] - line * 0.5).clamp(lo[1], (hi[1] - line).max(lo[1]));
            if first.is_some_and(|([a, b], width)| x < a + width && a < x + w && (y - b).abs() < line) {
                continue;
            }
            words::caption_text(ui, &dl, [x, y], theme::ink(t::TEXT), &name);
            first = Some(([x, y], w));
        }
    }
}

/// Recover the neighbour's cyclic edge using the same position cells as the seam analysis.
fn matching_edge(face: Positions, next: Positions, edge: usize) -> Option<usize> {
    let weld = Tolerances::default().weld;
    let cell = |p: [f32; 3]| p.map(|x| (x / weld).round() as i64);
    if !face.into_iter().chain(next).flatten().all(f32::is_finite) {
        return None;
    }
    let ends = [cell(face[edge]), cell(face[(edge + 1) % 3])];
    if ends[0] == ends[1] {
        return None;
    }
    let next = next.map(cell);
    (0..3).find(|&e| {
        let side = [next[e], next[(e + 1) % 3]];
        side == ends || side == [ends[1], ends[0]]
    })
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    (len.is_finite() && len > 0.0).then(|| v.map(|x| x / len))
}

/// Keep the picked edge horizontal. With two faces, bisect the view between
/// their interiors so a right-angle fold leaves both triangles visible.
fn project(face: Positions, next: Option<(Positions, usize)>, edge: usize) -> Option<(Triangle, Option<Triangle>)> {
    let face = face.map(|p| p.map(f64::from));
    let origin = face[edge];
    let along = unit(sub(face[(edge + 1) % 3], origin))?;
    let across = |a, b, c| {
        let side = cross(sub(b, a), sub(c, a));
        unit(cross(side, along))
    };
    let up = across(origin, face[(edge + 1) % 3], face[(edge + 2) % 3])?;
    let next = next.and_then(|(points, e)| {
        let points = points.map(|p| p.map(f64::from));
        let a = points[e];
        let b = points[(e + 1) % 3];
        let c = points[(e + 2) % 3];
        // Orient the neighbour's edge along the picked edge before finding its interior.
        let side = if dot(sub(b, a), along) < 0.0 { across(b, a, c) } else { across(a, b, c) }?;
        Some((points, side))
    });
    let y = next.map_or(up, |(_, side)| {
        let between = sub(up, side);
        if dot(between, between) > 1e-12 { unit(between).unwrap_or(up) } else { up }
    });
    let to_plane = |points: [[f64; 3]; 3]| {
        points.map(|p| {
            let from_edge = sub(p, origin);
            [dot(from_edge, along), -dot(from_edge, y)]
        })
    };
    Some((to_plane(face), next.map(|(points, _)| to_plane(points))))
}

fn signed_area([a, b, c]: Triangle) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

fn uv_triangle(uv: [[f32; 2]; 3]) -> Option<Triangle> {
    let uv = uv.map(|p| p.map(f64::from));
    let area = signed_area(uv);
    (area.is_finite() && area != 0.0).then_some(uv)
}

/// Fit both shapes with one scale, keeping their relative size and offset.
/// The second coordinate grows down, as it does in the lightmap.
fn fit(faces: [Option<Triangle>; 2], lo: [f32; 2], hi: [f32; 2]) -> [Option<[[f32; 2]; 3]>; 2] {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for p in faces.into_iter().flatten().flatten() {
        min = [0, 1].map(|i| min[i].min(p[i]));
        max = [0, 1].map(|i| max[i].max(p[i]));
    }
    let span = [0, 1].map(|i| max[i] - min[i]);
    let room = [0, 1].map(|i| f64::from(hi[i]) - f64::from(lo[i]));
    if room.into_iter().any(|x| x <= 0.0) || !span.into_iter().all(|x| x.is_finite() && x > 0.0) {
        return [None, None];
    }
    let scale = (room[0] / span[0]).min(room[1] / span[1]);
    let start = [0, 1].map(|i| f64::from(lo[i]) + (room[i] - span[i] * scale) * 0.5);
    faces.map(|face| face.map(|points| points.map(|p| [0, 1].map(|i| (start[i] + (p[i] - min[i]) * scale) as f32))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_edge_and_reversed_neighbour_share_the_same_projected_endpoints() {
        let face = [[10.0, 0.0, 0.0], [10.0, 1.0, 0.0], [12.0, 0.0, 0.0]];
        let next = [[10.0, 0.0, 1.0], face[0], face[2]];
        let edge = matching_edge(face, next, 2);
        assert_eq!(edge, Some(1));
        assert_eq!(matching_edge(face, next, 0), None);
        let (face, next) = project(face, Some((next, edge.unwrap())), 2).unwrap();
        let next = next.unwrap();
        assert_eq!(face[2], next[2]);
        assert_eq!(face[0], next[1]);
        assert!(face[1][1] < 0.0 && next[0][1] > 0.0);
    }

    #[test]
    fn coincident_vertices_use_the_seam_weld_cells() {
        let face = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let next = [[1.0, 0.0, 0.00002], [0.0, 0.0, -0.00002], [0.0, -1.0, 0.0]];
        assert_eq!(matching_edge(face, next, 0), Some(0));
    }

    #[test]
    fn uv_fit_keeps_the_gap_and_relative_scale() {
        let a = uv_triangle([[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        let b = uv_triangle([[2.0, 0.0], [4.0, 0.0], [2.0, 2.0]]);
        let [a, b] = fit([a, b], [0.0, 0.0], [80.0, 80.0]);
        assert_eq!(a.unwrap(), [[0.0, 20.0], [20.0, 20.0], [0.0, 40.0]]);
        assert_eq!(b.unwrap(), [[40.0, 20.0], [80.0, 20.0], [40.0, 60.0]]);
    }

    #[test]
    fn invalid_or_collapsed_triangles_do_not_project() {
        assert!(project([[0.0; 3]; 3], None, 0).is_none());
        assert!(project([[f32::NAN; 3], [1.0; 3], [2.0; 3]], None, 0).is_none());
        assert!(uv_triangle([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).is_none());
        let face = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let flat = [face[0], face[1], [2.0, 0.0, 0.0]];
        assert!(project(face, Some((flat, 0)), 0).unwrap().1.is_none());
    }
}
