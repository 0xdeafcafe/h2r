//! The camera track editor (docs/apps/studio/camera-tracks.md, "The
//! editor"): a package `trak` source's tab. The pitch scrub, the side view
//! (each point's forward and up offset from the camera marker, with the
//! way it looks, draggable), the list of points (selectable, every value
//! typed), the checks, and the World controls (ride on the selected
//! placement, live preview on the paired game). The list, the side view,
//! the World handles and `camera_track.*` share one selection and one
//! undo (`app::assets::camera_track`).
use std::cell::Cell;

use dear_imgui_rs::{MouseButton, TableColumnFlags, TableColumnWidth, Ui};
use jma::camera_track::{self as ct, Point};

use crate::app::App;
use crate::app::assets::camera_track::{self as track, PointEdit};
use crate::theme;

thread_local! {
    /// The side view's drag runs (the World gizmo has its own).
    static SIDE_DRAG: Cell<bool> = const { Cell::new(false) };
    /// The table field being typed in and its value so far.
    static TYPED: Cell<Option<(usize, f32)>> = const { Cell::new(None) };
}

/// The side view's height, points.
const SIDE_H: f32 = 220.0;
/// How near the pointer picks a handle, points.
const PICK: f32 = 8.0;
/// Degrees a wheel notch scrubs.
const WHEEL_DEGREES: f32 = 5.0;

pub(super) fn draw(ui: &Ui, app: &mut App, asset: &str) {
    if app.camera_track_opened().as_deref() != Some(asset)
        && let Err(e) = app.camera_track_open(asset)
    {
        ui.text_colored(theme::ERROR, track::refusal_text(&e));
        return;
    }
    let (points, selected, pitch, anchor, live, said, key) = track::with(|e| {
        (
            e.track.points.clone(),
            e.selected,
            e.pitch,
            e.anchor,
            e.live.clone(),
            e.said.clone(),
            e.open.as_ref().map(|(_, k)| k.path.clone()).unwrap_or_default(),
        )
    });
    let findings = ct::check(&points);
    let errors = findings.iter().filter(|f| f.severity == ct::Severity::Error).count();
    ui.text(format!("trak:{key} · {} points", points.len()));
    ui.same_line();
    if errors > 0 {
        ui.text_colored(theme::ERROR, format!("{errors} check errors"));
    } else if findings.is_empty() {
        ui.text_colored(theme::OK, "check passes");
    } else {
        ui.text_colored(theme::WARN, format!("{} warnings", findings.len()));
    }
    controls(ui, app, asset, anchor.is_some(), live.as_deref(), &key);
    if let Some(s) = said {
        ui.text_disabled(s);
    }
    theme::group_header(ui, "Pitch");
    if let Some(p) = scrub_bar(ui, pitch) {
        crate::api::camera_track::scrub_at(p);
    }
    theme::group_header(ui, "Side view");
    side_view(ui, app, &points, selected, pitch);
    point_menu(ui, app, asset, "##ct-side-menu");
    theme::group_header(ui, "Points");
    list(ui, app, asset, &points, selected);
    if !findings.is_empty() {
        theme::group_header(ui, "Check");
        for f in &findings {
            let colour = if f.severity == ct::Severity::Error { theme::ERROR } else { theme::WARN };
            ui.text_colored(colour, &f.why);
        }
    }
}

/// Undo, redo, flip, deselect, ride on the selection, live preview.
fn controls(ui: &Ui, app: &mut App, asset: &str, anchored: bool, live: Option<&str>, key: &str) {
    if theme::button(ui, "Undo##ct", theme::ButtonKind::Secondary) {
        let r = app.camera_track_undo(false).map(drop);
        report(app, r);
    }
    ui.same_line();
    if theme::button(ui, "Redo##ct", theme::ButtonKind::Secondary) {
        let r = app.camera_track_undo(true).map(drop);
        report(app, r);
    }
    ui.same_line();
    if theme::button(ui, "Flip##ct", theme::ButtonKind::Secondary) {
        edit(app, asset, &PointEdit::Flip);
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Conjugate every orientation: a Halo 1 track's pitch falls, the engine's must rise");
    }
    ui.same_line();
    if theme::button(ui, "Deselect##ct", theme::ButtonKind::Secondary) {
        track::with(|e| e.selected = None);
    }
    let ride = if anchored { "Ride on the selected placement again##ct" } else { "Ride on the selected placement##ct" };
    if theme::button(ui, ride, theme::ButtonKind::Secondary) {
        match app.camera_track_anchor_from_selection() {
            Some(a) => track::with(|e| e.anchor = Some(a)),
            None => app.error("Camera track: select a unit or vehicle placement in World first"),
        }
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Draws the track in World from the placement's origin and facing, with a handle a point");
    }
    if anchored {
        ui.same_line();
        if theme::button(ui, "Hide in World##ct", theme::ButtonKind::Ghost) {
            track::with(|e| e.anchor = None);
        }
    }
    ui.same_line();
    let mut on = live.is_some();
    let label = match live {
        Some(onto) => format!("Live on the paired game ({onto})##ct-live"),
        None => "Live on the paired game##ct-live".to_owned(),
    };
    if theme::checkbox(ui, &label, &mut on) {
        let onto = on.then(|| key.to_owned());
        track::with(|e| e.live = onto);
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Each edit is written onto the paired game's loaded track of this path (camera_track.select {live} picks another), so its third-person camera follows");
    }
}

fn report(app: &mut App, r: Result<(), crate::app::assets::CopyRefusal>) {
    if let Err(e) = r {
        let why = track::refusal_text(&e);
        app.error(format!("Camera track: {why}"));
        track::with(|s| s.said = Some(why));
    }
}

fn edit(app: &mut App, asset: &str, e: &PointEdit) {
    let r = app.camera_track_edit(asset, e).map(drop);
    report(app, r);
}

/// The pitch, -90 to 90 degrees, as a bar the pointer drags.
fn scrub_bar(ui: &Ui, pitch: f32) -> Option<f32> {
    let width = (ui.content_region_avail()[0] - 90.0).max(60.0);
    let h = theme::control_h();
    ui.invisible_button("##ct-pitch", [width, h]);
    let [x, y] = ui.item_rect_min();
    let (x, w) = (x + 5.0, (ui.item_rect_size()[0] - 10.0).max(1.0));
    let cy = y + h * 0.5;
    let frac = ((pitch + 90.0) / 180.0).clamp(0.0, 1.0);
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, cy - 2.0], [x + w, cy + 2.0], theme::INPUT).rounding(2.0).filled(true).build();
    dl.add_line([x + w * 0.5, cy - 5.0], [x + w * 0.5, cy + 5.0], theme::DIM).build();
    dl.add_circle([x + w * frac, cy], 5.0, theme::OK).filled(true).build();
    let mut out = None;
    if ui.is_item_active() {
        let f = ((ui.io().mouse_pos()[0] - x) / w).clamp(0.0, 1.0);
        out = Some(f * 180.0 - 90.0);
    }
    if ui.is_item_hovered() {
        let wheel = ui.io().mouse_wheel();
        if wheel != 0.0 {
            out = Some(pitch + wheel * WHEEL_DEGREES);
        }
    }
    ui.same_line();
    let mut v = pitch;
    ui.set_next_item_width(80.0);
    if ui.input_float("##ct-pitch-exact", &mut v) && v.is_finite() {
        out = Some(v);
    }
    out.map(|p| p.clamp(-90.0, 90.0))
}

/// The side view: forward to the right, up up, the camera marker a cross
/// at the origin, the track through the points, each point's look and the
/// scrubbed camera in green. A handle drags its forward and up offset; the
/// wheel scrubs the pitch; a right click opens the point's menu.
fn side_view(ui: &Ui, app: &mut App, points: &[Point], selected: Option<usize>, pitch: f32) {
    let width = ui.content_region_avail()[0].max(120.0);
    ui.invisible_button("##ct-side", [width, SIDE_H]);
    let [x0, y0] = ui.item_rect_min();
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    // Bounds over the points and the marker, square, with a margin.
    let (mut lo, mut hi) = ([0.0f32, 0.0], [0.0f32, 0.0]);
    for p in points {
        lo = [lo[0].min(p.position[0]), lo[1].min(p.position[2])];
        hi = [hi[0].max(p.position[0]), hi[1].max(p.position[2])];
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0) * 1.25;
    let scale = (width.min(SIDE_H) / span).max(1.0);
    let centre = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let mid = [x0 + width * 0.5, y0 + SIDE_H * 0.5];
    let to = |f: f32, u: f32| [mid[0] + (f - centre[0]) * scale, mid[1] - (u - centre[1]) * scale];
    let from = |s: [f32; 2]| [centre[0] + (s[0] - mid[0]) / scale, centre[1] - (s[1] - mid[1]) / scale];
    let dl = ui.get_window_draw_list();
    dl.add_rect([x0, y0], [x0 + width, y0 + SIDE_H], theme::INPUT).filled(true).build();
    let origin = to(0.0, 0.0);
    dl.add_line([origin[0] - 6.0, origin[1]], [origin[0] + 6.0, origin[1]], theme::WARN).thickness(2.0).build();
    dl.add_line([origin[0], origin[1] - 6.0], [origin[0], origin[1] + 6.0], theme::WARN).thickness(2.0).build();
    dl.add_text([origin[0] + 6.0, origin[1] + 2.0], theme::DIM, "marker");
    dl.add_text([x0 + 6.0, y0 + 4.0], theme::DIM, "forward to the right, up is up");
    let screen: Vec<[f32; 2]> = points.iter().map(|p| to(p.position[0], p.position[2])).collect();
    for w in screen.windows(2) {
        dl.add_line(w[0], w[1], theme::ACCENT).thickness(2.0).build();
    }
    for (i, (p, s)) in points.iter().zip(&screen).enumerate() {
        let picked = selected == Some(i);
        let colour = if picked { theme::TEXT } else { theme::ACCENT };
        let r = p.pitch();
        let look = [s[0] + r.cos() * 18.0, s[1] - r.sin() * 18.0];
        dl.add_line(*s, look, colour).thickness(if picked { 2.0 } else { 1.0 }).build();
        dl.add_circle(*s, if picked { 5.5 } else { 4.0 }, colour).filled(true).build();
        dl.add_text([s[0] + 7.0, s[1] - 14.0], theme::DIM, format!("{i}"));
    }
    if let Some(o) = track::sample(points, pitch) {
        let s = to(o[0], o[2]);
        let r = pitch.to_radians();
        dl.add_line(s, [s[0] + r.cos() * 30.0, s[1] - r.sin() * 30.0], theme::OK).thickness(2.0).build();
        dl.add_circle(s, 4.0, theme::OK).build();
    }
    let mouse = ui.io().mouse_pos();
    let near = screen
        .iter()
        .enumerate()
        .map(|(i, s)| (i, (s[0] - mouse[0]).hypot(s[1] - mouse[1])))
        .filter(|(_, d)| *d <= PICK)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i);
    if hovered && ui.is_mouse_clicked(MouseButton::Left) {
        track::with(|e| e.selected = near);
        if let Some(i) = near {
            app.camera_track_gesture(i, points[i].position);
            SIDE_DRAG.with(|d| d.set(true));
        }
    }
    if hovered
        && ui.is_mouse_clicked(MouseButton::Right)
        && let Some(i) = near
    {
        track::with(|e| e.selected = Some(i));
        ui.open_popup("##ct-side-menu");
    }
    if hovered {
        let wheel = ui.io().mouse_wheel();
        if wheel != 0.0 {
            crate::api::camera_track::scrub_at(pitch + wheel * WHEEL_DEGREES);
        }
    }
    let dragging = SIDE_DRAG.with(Cell::get);
    if dragging && active && let Some(i) = selected {
        let [f, u] = from(mouse);
        let left = points.get(i).map_or(0.0, |p| p.position[1]);
        app.camera_track_gesture(i, [f, left, u]);
    }
    if dragging && !active {
        SIDE_DRAG.with(|d| d.set(false));
        app.camera_track_end_gesture();
    }
}

/// The selected point's menu: add a point before or after it, remove it,
/// or trade its offset with a neighbour's (the pitch stays in order).
pub(crate) fn point_menu(ui: &Ui, app: &mut App, asset: &str, id: &str) {
    let Some(_p) = ui.begin_popup(id) else {
        return;
    };
    let Some(i) = track::with(|e| e.selected) else {
        return;
    };
    let n = track::with(|e| e.track.points.len());
    ui.text_disabled(format!("Point {i} of {n}"));
    if ui.selectable_config("Add a point after").build() {
        edit(app, asset, &PointEdit::Insert { after: Some(i) });
    }
    if ui.selectable_config("Add a point before").build() {
        let after = i.checked_sub(1);
        edit(app, asset, &PointEdit::Insert { after });
    }
    if ui.selectable_config("Remove the point").build() {
        edit(app, asset, &PointEdit::Remove(i));
    }
    if i > 0 && ui.selectable_config("Trade offsets with the point before").build() {
        edit(app, asset, &PointEdit::Swap(i - 1));
    }
    if i + 1 < n && ui.selectable_config("Trade offsets with the point after").build() {
        edit(app, asset, &PointEdit::Swap(i));
    }
}

/// Every point: its index (a click selects it), pitch and offset, each typed.
fn list(ui: &Ui, app: &mut App, asset: &str, points: &[Point], selected: Option<usize>) {
    let (change, menu) = rows(ui, points, selected);
    if menu {
        ui.open_popup("##ct-list-menu");
    }
    point_menu(ui, app, asset, "##ct-list-menu");
    if let Some(c) = change {
        edit(app, asset, &c);
    }
}

/// The table of points: the edit a typed value made (on leaving the
/// field, so a value is one undo step) and whether a row was right-clicked.
fn rows(ui: &Ui, points: &[Point], selected: Option<usize>) -> (Option<PointEdit>, bool) {
    let Some(_t) = ui.begin_table_with_flags("##ct-points", 5, theme::table_flags()) else {
        return (None, false);
    };
    ui.table_setup_column("#", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(0.5)));
    for head in ["Pitch °", "Forward", "Left", "Up"] {
        ui.table_setup_column(head, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    }
    theme::table_head(ui, &[1, 2, 3, 4]);
    let (mut change, mut menu) = (None, false);
    for (i, p) in points.iter().enumerate() {
        ui.table_next_row();
        ui.table_next_column();
        if ui.selectable_config(format!("{i}##ct-row-{i}")).selected(selected == Some(i)).build() {
            track::with(|e| e.selected = Some(i));
        }
        if ui.is_item_clicked_with_button(MouseButton::Right) {
            track::with(|e| e.selected = Some(i));
            menu = true;
        }
        ui.table_next_column();
        if let Some(d) = typed(ui, &format!("##ct-pitch-{i}"), i * 4, p.pitch().to_degrees()) {
            change = Some(PointEdit::One { index: i, position: None, pitch: Some(d.clamp(-90.0, 90.0)), orientation: None });
        }
        for k in 0..3 {
            ui.table_next_column();
            if let Some(v) = typed(ui, &format!("##ct-pos-{i}-{k}"), i * 4 + 1 + k, p.position[k]) {
                let mut position = p.position;
                position[k] = v;
                change = Some(PointEdit::One { index: i, position: Some(position), pitch: None, orientation: None });
            }
        }
    }
    (change, menu)
}

/// A typed value, given back once the field is left after an edit (`cell`
/// names the field among the table's).
fn typed(ui: &Ui, label: &str, cell: usize, value: f32) -> Option<f32> {
    let mut v = TYPED.with(Cell::get).filter(|(c, _)| *c == cell).map_or(value, |(_, v)| v);
    ui.set_next_item_width(-1.0);
    if ui.input_float(label, &mut v) && v.is_finite() {
        TYPED.with(|t| t.set(Some((cell, v))));
    }
    if !ui.is_item_deactivated_after_edit() {
        return None;
    }
    TYPED.with(|t| t.take()).filter(|(c, _)| *c == cell).map(|(_, v)| v)
}
