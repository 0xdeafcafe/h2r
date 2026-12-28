//! Inspect marks on the actual picture, using its camera and visible crop.
use super::*;
use crate::ui::kit::marks::{Corners, Over};
use scenario_edit::geometry::Camera;

pub(crate) fn overlay(ui: &Ui, app: &mut App, view: Area, camera: Option<&Camera>) {
    view.overlay(ui, |area| {
        let origin = area.corners().0;
        let size = area.size();
        let marks = Over::new(origin, size);
        let point = app.pairing.inspect.point.map(|point| {
            let rect = crate::play::pane_size::pick_rect(app);
            [0, 1].map(|i| (point[i] - rect[i]) / (rect[i + 2] - rect[i]).max(f32::EPSILON))
        }).filter(visible);
        if app.pairing.published.as_ref().is_some_and(|s| s["paused"] == true)
            || crate::api::tour_state::paused_tick().is_some()
        {
            marks.facts(ui, "Paused", tick_label(app).as_deref().unwrap_or(""));
        }
        let face = current(app);
        let view = app.pairing.inspect.sample.as_ref().and_then(|sample| {
            let (who, index) = sample["view"].as_str()?.rsplit_once(':')?;
            who.rsplit_once(':')?;
            Some(format!("View {}", u16::from(index.parse::<u8>().ok()?) + 1))
        });
        if let Some(at) = face.as_deref().and_then(|s| inspect::FaceAddr::parse(s).ok()) {
            let area = match at.area {
                inspect::Area::Cluster(n) => format!("Cluster {n}"),
                inspect::Area::Instance(n) => format!("Placement {n}"),
            };
            let view = view.as_deref().map_or_else(String::new, |view| format!("{view} · "));
            marks.count(ui, &format!("{view}{area} · Face {}", at.triangle));
        } else if let Some(view) = &view {
            if let Some(Address::Other { rest, .. }) = &app.pairing.inspect.landed
                && rest.starts_with("object/")
            {
                marks.count(ui, &format!("{view} · {}", title(rest)));
            } else {
                marks.count(ui, view);
            }
        }
        if app.pairing.inspect.lens == 0
            && let (Some(rest), Some(camera)) = (face.as_deref(), camera)
            && draw_face(ui, app, &marks, area, camera, rest)
        {
            return;
        }
        if let Some(uv) = point {
            face_pair::crosshair(origin, size, uv);
            if let Some(Address::Other { rest, .. }) = &app.pairing.inspect.landed
                && let Some(pixel) = rest.strip_prefix("pixel/")
                && let Some((xy, _)) = pixel.rsplit('/').next().and_then(|s| s.split_once('@'))
            {
                let [x, y] = screen(area, uv);
                marks.chip(ui, [x + size::TOOL, y - size::TOOL], &xy.replace(',', ", "), t::TEXT);
            }
        }
    });
}

fn visible(uv: &[f32; 2]) -> bool {
    uv.iter().all(|n| (0.0..=1.0).contains(n))
}

fn screen(area: Area, uv: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| area.corners().0[i] + area.size()[i] * uv[i])
}

fn projected(app: &mut App, camera: &Camera, aspect: f32, rest: &str) -> Option<(Explained, Corners)> {
    // Instance vertices are in definition space. Only cluster vertices
    // can go straight through this camera.
    let at = inspect::FaceAddr::parse(rest).ok()?;
    if !matches!(at.area, inspect::Area::Cluster(_)) {
        return None;
    }
    let e = app.explain_face(rest).ok()?;
    let [a, b, c] = e.face.positions.map(|p| camera.project(p, aspect));
    let points = [a?, b?, c?];
    points.iter().flatten().all(|n| n.is_finite()).then_some((e, points))
}

/// Takes a press on a projected shared edge before the picture asks the game for a pick.
pub(crate) fn click_edge(app: &mut App, area: Area, camera: &Camera, point: [f32; 2]) -> bool {
    if app.pairing.inspect.lens != 0 {
        return false;
    }
    let Some(rest) = current(app) else { return false };
    let Some((face, points)) = projected(app, camera, area.width() / area.height(), &rest) else { return false };
    let marks = Over::new(area.corners().0, area.size());
    edge_under(&face, points, &marks, point).is_some_and(|i| app.choose_inspect_edge(&face, i).is_ok())
}

fn edge_under(face: &Explained, points: Corners, marks: &Over, point: [f32; 2]) -> Option<usize> {
    face.neighbours.iter().filter(|(_, other)| other.is_some()).filter_map(|(neighbour, _)| {
        let i = neighbour.edge as usize;
        let distance = marks.off_lines(&[[points[i], points[(i + 1) % 3]]], point);
        (distance <= t::space::ICON).then_some((i, distance))
    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

fn draw_face(ui: &Ui, app: &mut App, marks: &Over, area: Area, camera: &Camera, rest: &str) -> bool {
    let aspect = area.width() / area.height();
    let Some((e, face)) = projected(app, camera, aspect, rest) else { return false };
    select_edge(app, &e);
    let edge = app.pairing.inspect.edge;
    let Some((_, address)) = e.neighbours.iter().find(|(n, _)| n.edge as usize == edge) else { return false };
    let label = |rest: &str, points: Corners| {
        let middle = [0, 1].map(|i| (points[0][i] + points[1][i] + points[2][i]) / 3.0);
        let at = inspect::FaceAddr::parse(rest).ok()?;
        let words = format!("Face {}", at.triangle);
        let extent = [ui.calc_text_size(&words)[0].ceil() + 2.0 * t::space::WORD, size::TOOL];
        let centre = screen(area, middle);
        // Avoid hiding the selected edge under a label on a distant face.
        let fits = [0, 1].into_iter().all(|i| {
            let coords = points.map(|p| p[i]);
            let span = coords.into_iter().fold(f32::NEG_INFINITY, f32::max)
                - coords.into_iter().fold(f32::INFINITY, f32::min);
            span * area.size()[i] >= extent[i]
        });
        (visible(&middle) && fits).then(|| (words, [0, 1].map(|i| centre[i] - extent[i] * 0.5), extent))
    };
    let selected = label(rest, face);
    if let Some(next) = address.as_deref().and_then(|s| s.strip_prefix("game:"))
        && let Some((_, other)) = projected(app, camera, aspect, next)
    {
        marks.wash(&[other], theme::faded(t::LABEL, 0.04));
        marks.outline(&[other.to_vec()], true);
        if let Some((words, at, size)) = label(next, other)
            && selected.as_ref().is_none_or(|(_, p, s)| {
                (0..2).any(|i| at[i] + size[i] <= p[i] || p[i] + s[i] <= at[i])
            })
        {
            marks.chip(ui, at, &words, t::TEXT);
        }
    }
    marks.wash(&[face], t::MESH_FACE);
    marks.outline(&[face.to_vec()], false);
    marks.lines(&[[face[edge], face[(edge + 1) % 3]]], t::GOLD, true);
    let (a, b) = area.corners();
    if ui.is_window_hovered() && ui.is_mouse_hovering_rect(a, b) && !ui.io().key_shift()
        && let Some(near) = edge_under(&e, face, marks, ui.io().mouse_pos())
    {
        marks.lines(&[[face[near], face[(near + 1) % 3]]], t::GOLD, true);
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
    }
    marks.dots(&face, t::TEXT);
    if let Some((words, at, _)) = selected {
        marks.chip(ui, at, &words, t::LINK);
    }
    let seam = geometry_edit::mesh_edit::seams::Kind::LightmapSeam;
    if e.findings.iter().any(|finding| finding.kind == seam && table::on_edge(&e, finding, edge)) {
        let middle = [0, 1].map(|i| (face[edge][i] + face[(edge + 1) % 3][i]) * 0.5);
        if visible(&middle) {
            let [x, y] = screen(area, middle);
            marks.chip(ui, [x + t::space::ICON, y + t::space::ICON], table::finding_name(seam), t::GOLD);
        }
    }
    true
}
