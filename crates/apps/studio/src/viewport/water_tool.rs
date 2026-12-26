//! The Water tool over the World (docs/apps/studio/water.md): drag a
//! rectangle on the ground, drag its height by the handle over its centre
//! (Shift and the wheel raise and lower it too), drag a corner to resize it,
//! drag its body to move it, Delete removes it, and the look dialog picks
//! what it looks like. The panel also lists the level's own waters and
//! styles the picked water, placed or built-in. The state and the writes are `app::water`; the
//! water itself is the game's picture: a gesture lets go into a package
//! write and a reload of the level's world, so this draws only the outline
//! and the handles.

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::{Pointer, Press};
use crate::app::blockout::{axis_param, ground_hit};
use crate::app::water::{self as w, Drag, snap};
use crate::theme;
use crate::ui::controls;

const ACCENT: [f32; 4] = crate::theme::ACCENT;
const OUTLINE: [f32; 4] = [0.45, 0.80, 1.0, 0.95];
const GHOST: [f32; 4] = [0.45, 0.80, 1.0, 0.55];
const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// The water panel's width, pixels.
const PANEL_WIDTH: f32 = 304.0;
/// How far the water panel stays above the picture's foot (the day bar).
const PANEL_FOOT: f32 = 56.0;
/// How near a handle the pointer is to take it, pixels.
const HANDLE_REACH: f32 = 10.0;
/// How far one notch of Shift and the wheel moves the height, world units.
const WHEEL_STEP: f32 = 0.125;
/// The least a gesture moves a height, a corner or a body to count, world
/// units.
const LEAST: f32 = 0.01;

struct Screen<'a> {
    camera: &'a Camera,
    aspect: f32,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Screen<'_> {
    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.camera.project(p, self.aspect)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The pointer while the Water tool is in hand. Answers whether the tool
/// took it (the ordinary tools then skip this frame).
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !desk.water.on {
        return false;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let down = ui.is_mouse_down(MouseButton::Left);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];

    // A gesture in hand: follow the pointer, and let go with the button.
    if let Some(drag) = desk.water.drag.clone() {
        let next = follow(&desk.read(), pointer, &drag);
        desk.water.drag = Some(next.unwrap_or(drag));
        if press.released || !down {
            if let Some(done) = desk.water.drag.take() {
                if counts(desk.water, &done) {
                    desk.water_finish(done);
                } else if matches!(done, Drag::Rect { .. }) {
                    // A click that made no water may be on the level's own.
                    desk.water.pick_ray = Some(pointer.ray);
                }
            }
        }
        crate::perf::keep_drawing("water gesture");
        return true;
    }
    // The water panel is the tool's: a click on it starts no gesture.
    let mouse = ui.io().mouse_pos();
    if desk.water.panel.is_some_and(|(a, b)| mouse[0] >= a[0] && mouse[0] <= b[0] && mouse[1] >= a[1] && mouse[1] <= b[1]) {
        return true;
    }
    if press.cancel {
        return false;
    }
    if !inside {
        return false;
    }
    if (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) && desk.water.selected.is_some() {
        desk.water_remove_selected();
        return true;
    }
    // Shift and the wheel over the picked surface raise or lower it.
    let io = ui.io();
    if io.key_shift()
        && io.mouse_wheel() != 0.0
        && let Some(s) = desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)).cloned()
    {
        let height = snap(s.height + io.mouse_wheel().signum() * WHEEL_STEP);
        if let Err(e) = desk.water_set(&s.id, None, Some(height), None) {
            desk.error(e);
        }
        return true;
    }
    if !press.pressed {
        return false;
    }

    // A press: a handle of the picked surface, its body, another surface,
    // or bare ground for a new rectangle.
    let on = |p: Vec3| {
        pointer
            .camera
            .project(p, pointer.aspect)
            .is_some_and(|s| dist([s[0] * size[0], s[1] * size[1]], here) <= HANDLE_REACH)
    };
    let picked = desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)).cloned();
    if let Some(s) = &picked {
        if on(w::height_handle(s)) {
            desk.water.drag = Some(Drag::Height { id: s.id.clone(), height: s.height });
            return true;
        }
        if let Some(corner) = w::corners(s).iter().position(|c| on(*c)) {
            let c = w::corners(s)[corner];
            desk.water.drag = Some(Drag::Corner { id: s.id.clone(), corner, at: [c[0], c[1]] });
            return true;
        }
        if let Some(g) = ground_hit(&pointer.ray, s.height).filter(|g| s.covers([g[0], g[1]])) {
            desk.water.drag = Some(Drag::Move { id: s.id.clone(), grab: [g[0], g[1]], at: [g[0], g[1]] });
            return true;
        }
    }
    if let Some(id) = desk.water.pick(&pointer.ray) {
        let g = desk.water.doc().get(&id).and_then(|s| ground_hit(&pointer.ray, s.height));
        desk.water.select_placed(Some(id.clone()));
        if let Some(g) = g {
            desk.water.drag = Some(Drag::Move { id, grab: [g[0], g[1]], at: [g[0], g[1]] });
        }
        return true;
    }
    desk.water.deselect();
    if let Some(g) = desk.session.surface_hit_visible(&pointer.ray, desk.layers) {
        let from = [snap(g[0]), snap(g[1]), snap(g[2])];
        desk.water.drag = Some(Drag::Rect { from, to: from });
    } else {
        desk.water.pick_ray = Some(pointer.ray);
    }
    true
}

/// `drag` moved to where the pointer is now; `None` when the pointer meets
/// nothing to move it to.
fn follow(desk: &Desk<'_>, pointer: &Pointer, drag: &Drag) -> Option<Drag> {
    match drag {
        Drag::Rect { from, .. } => {
            let g = desk.session.surface_hit_visible(&pointer.ray, desk.layers)?;
            Some(Drag::Rect { from: *from, to: [snap(g[0]), snap(g[1]), from[2]] })
        }
        Drag::Height { id, .. } => {
            let s = desk.water.doc().get(id)?;
            let t = axis_param(&pointer.ray, s.centre(), [0.0, 0.0, 1.0])?;
            Some(Drag::Height { id: id.clone(), height: snap(s.centre()[2] + t) })
        }
        Drag::Corner { id, corner, .. } => {
            let s = desk.water.doc().get(id)?;
            let g = ground_hit(&pointer.ray, s.height)?;
            Some(Drag::Corner { id: id.clone(), corner: *corner, at: [snap(g[0]), snap(g[1])] })
        }
        Drag::Move { id, grab, .. } => {
            let s = desk.water.doc().get(id)?;
            let g = ground_hit(&pointer.ray, s.height)?;
            Some(Drag::Move { id: id.clone(), grab: *grab, at: [grab[0] + snap(g[0] - grab[0]), grab[1] + snap(g[1] - grab[1])] })
        }
    }
}

/// Whether letting go of `drag` changes anything: a rectangle needs both
/// sides, the others a move.
fn counts(water: &w::Water, drag: &Drag) -> bool {
    match drag {
        Drag::Rect { from, to } => (to[0] - from[0]).abs() >= level_packs::water_authored::MIN_SIDE && (to[1] - from[1]).abs() >= level_packs::water_authored::MIN_SIDE,
        Drag::Height { id, height } => water.doc().get(id).is_some_and(|s| (s.height - height).abs() >= LEAST),
        Drag::Corner { id, corner, at } => water
            .doc()
            .get(id)
            .is_some_and(|s| w::corner_moved(s.rect, *corner, *at).iter().zip(s.rect).any(|(a, b)| (a - b).abs() >= LEAST)),
        Drag::Move { grab, at, .. } => (at[0] - grab[0]).abs() >= LEAST || (at[1] - grab[1]).abs() >= LEAST,
    }
}

/// The outline of each surface, and the picked one's handles, for the game
/// to draw in its own frame (`super::world_marks`).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !desk.water.on {
        return;
    }
    for s in desk.water.shown() {
        let picked = desk.water.selected.as_deref() == Some(s.id.as_str());
        marks.polyline(&s.ring(), true, if picked { ACCENT } else { OUTLINE }, 2.0);
    }
}

/// The surfaces' outlines, the picked one's handles and the hint, over the
/// picture `camera` drew.
pub(crate) fn overlay(ui: &Ui, desk: &mut DeskMut<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    if !desk.water.on {
        return;
    }
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let shown = desk.water.shown();
    let making = matches!(desk.water.drag, Some(Drag::Rect { .. }));
    for (i, surface) in shown.iter().enumerate() {
        let picked = desk.water.selected.as_deref() == Some(surface.id.as_str());
        let ghost = making && i + 1 == shown.len();
        if !by_game {
            let ring: Vec<[f32; 2]> = surface.ring().into_iter().filter_map(|p| s.at(p)).collect();
            let colour = if ghost { GHOST } else if picked { ACCENT } else { OUTLINE };
            if ring.len() == 4 {
                for k in 0..4 {
                    list.add_line(ring[k], ring[(k + 1) % 4], colour).thickness(2.0).build();
                }
            }
        }
        if picked && !ghost {
            for c in w::corners(surface) {
                if let Some(p) = s.at(c) {
                    list.add_rect([p[0] - 4.0, p[1] - 4.0], [p[0] + 4.0, p[1] + 4.0], ACCENT).filled(true).build();
                    controls::record_overlay_block("water corner", [p[0] - 4.0, p[1] - 4.0], [8.0, 8.0]);
                }
            }
            // The height handle: a stem down to the ground under the
            // surface's centre, and a ring on the surface.
            let at = w::height_handle(surface);
            if let Some(p) = s.at(at) {
                if let Some(foot) = s.at([at[0], at[1], at[2] - 1.0]) {
                    list.add_line(p, foot, ACCENT).thickness(1.0).build();
                }
                list.add_circle(p, 7.0, ACCENT).thickness(2.0).build();
                list.add_circle(p, 2.5, ACCENT).filled(true).build();
                controls::record_overlay_block("water height handle", [p[0] - 7.0, p[1] - 7.0], [14.0, 14.0]);
            }
        }
    }
    if let Some(b) = desk.water.builtin_selected.as_deref().and_then(|id| desk.water.built_in.iter().find(|b| b.id == id))
        && let Some(p) = s.at(b.centre)
    {
        list.add_circle(p, 7.0, ACCENT).thickness(2.0).build();
        controls::record_overlay_block("built-in water", [p[0] - 7.0, p[1] - 7.0], [14.0, 14.0]);
    }
    let text = match (desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)), &desk.water.drag) {
        (_, Some(Drag::Height { height, .. })) => format!("Water height {height:.2} wu"),
        (Some(sel), _) => format!("{}: {} at height {:.2} wu. Drag the ring for height, Delete removes it", sel.id, sel.look, sel.height),
        (None, _) if desk.water.builtin_selected.is_some() => "Built-in water: pick its style in the Water panel".to_owned(),
        (None, _) => "Water: drag a rectangle on the ground (Esc puts the tool away)".to_owned(),
    };
    // Along the top between the tool strip (left) and the water panel
    // (right): the day bar sits along the bottom, so the hint covers nothing.
    let left = 10.0 + super::palette::WIDTH + 10.0;
    let right = if desk.water.panel.is_some() { PANEL_WIDTH + 20.0 } else { 10.0 };
    let shown_text = controls::fit_text(ui, &text, (size[0] - left - right).max(40.0));
    let [tw, th] = ui.calc_text_size(&shown_text);
    let at = [origin[0] + left, origin[1] + 10.0];
    list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + tw + 5.0, at[1] + th + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
    list.add_text(at, CHIP_TEXT, &shown_text);
    controls::record_overlay(&shown_text, at, [tw, th]);
}

/// The water panel, down the picture's right edge while the tool is in hand:
/// the level's surfaces as a list (pick one), the picked one's look (the
/// look dialog), its height and Remove. Each is what `water.tool`
/// `{select, picker}`, `water.set` and `water.remove` do (`app::water`).
pub(crate) fn panel(ui: &Ui, desk: &mut DeskMut<'_>, origin: [f32; 2], size: [f32; 2]) {
    use dear_imgui_rs::{StyleColor, StyleVar, WindowFlags};
    if !desk.water.on || size[0] < PANEL_WIDTH + 200.0 || size[1] < 200.0 {
        desk.water.panel = None;
        return;
    }
    let a = [origin[0] + size[0] - PANEL_WIDTH - 10.0, origin[1] + 10.0];
    // As tall as what it holds, up to the room above the day bar.
    let h = (size[1] - 10.0 - PANEL_FOOT).clamp(120.0, 360.0);
    // Until it is drawn, the most room it may take.
    if desk.water.panel.is_none() {
        desk.water.panel = Some((a, [a[0] + PANEL_WIDTH, a[1] + h]));
    }
    let flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_RESIZE
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING;
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::faded(theme::CANVAS, 0.94));
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(8.0));
    // Pinned to the viewport's top-right corner; it grows down and left.
    let host = controls::Host { pos: origin, size };
    controls::anchored_window(ui, "##water-panel", host, controls::Anchor::TopRight, [10.0, 10.0], flags)
        .size_constraints([PANEL_WIDTH, 0.0], [PANEL_WIDTH, h])
        .build(|| {
            // The pointer's no-gesture area is the panel as drawn.
            let (at, drawn) = (ui.window_pos(), ui.window_size());
            desk.water.panel = Some((at, [at[0] + drawn[0], at[1] + drawn[1]]));
            panel_body(ui, desk);
        });
}

fn panel_body(ui: &Ui, desk: &mut DeskMut<'_>) {
    theme::group_header(ui, "Water");
    let new_style = desk.water.new_style();
    let new_label = format!("New water · {}", style_label(new_style));
    if let Some(_menu) = controls::menu(ui, &new_label, "water-new-style", "Style for the next rectangles you draw") {
        for (style, label) in w::STYLES {
            if ui.selectable_config(label).selected(style == new_style).build()
                && let Err(why) = desk.water_set_new_style(style)
            {
                desk.error(why);
            }
        }
    }
    let count = desk.water.built_in.len();
    if count > 0
        && let Some(_menu) = controls::menu(ui, &format!("All built-in water ({count})"), "water-area-style",
            "Change every built-in water surface in the loaded area. Placed water stays as it is.")
    {
        theme::menu_group(ui, "Apply to all in this area", 210.0);
        for (style, label) in w::STYLES {
            let all = desk.water.built_in.iter().all(|b| desk.water.style_of(&b.id) == style);
            if ui.selectable_config(label).selected(all).build()
                && let Err(why) = desk.water_set_built_in_style(style)
            {
                desk.error(why);
            }
        }
    }
    // The picked water first, so its style is in view however long the
    // lists under it are.
    picked_body(ui, desk);
    let rows: Vec<(String, String, f32)> =
        desk.water.doc().surfaces.iter().map(|s| (s.id.clone(), s.look.clone(), s.height)).collect();
    if rows.is_empty() {
        controls::note(ui, "No placed water yet: drag a rectangle on the ground", Some(theme::DIM));
    } else {
        theme::group_header(ui, "Placed");
    }
    for (id, look, height) in &rows {
        let on = desk.water.selected.as_deref() == Some(id.as_str());
        let style = style_label(desk.water.style_of(&w::placed_key(id)));
        let row = controls::fit_text(ui, &format!("{style}  {id}  {height:.2}  {look}"), (ui.content_region_avail()[0] - 8.0).max(40.0));
        if ui.selectable_config(format!("{row}###water-surface-{id}")).selected(on).build() {
            desk.water.select_placed(Some(id.clone()));
        }
        ui.set_item_tooltip(format!("{id}: {look} at height {height:.2} wu"));
    }
    let built_in = desk.water.built_in.clone();
    if !built_in.is_empty() {
        theme::group_header(ui, "Built into the level");
    }
    for water in &built_in {
        let (id, look) = (&water.id, &water.look);
        let on = desk.water.builtin_selected.as_deref() == Some(id.as_str());
        let style = style_label(desk.water.style_of(id));
        let row = controls::fit_text(ui, &format!("{style}  {}  {look}", builtin_name(id)), (ui.content_region_avail()[0] - 8.0).max(40.0));
        if ui.selectable_config(format!("{row}###water-builtin-{id}")).selected(on).build()
            && let Err(e) = desk.water_select_builtin(id)
        {
            desk.error(e);
        }
        ui.set_item_tooltip(format!("{id}  {look}\nLast game load · {}", style_label(&water.loaded_style)));
    }
}

fn style_label(style: &str) -> &str {
    w::STYLES.iter().find(|(id, _)| *id == style).map_or(style, |(_, label)| *label)
}

/// A built-in water's short name from its id `bsp:<checksum>:<index>`.
fn builtin_name(id: &str) -> String {
    format!("level water {}", id.rsplit(':').next().unwrap_or(id))
}

/// The picked water: where it is from, its style, and for a placed surface
/// its look, height and Remove.
fn picked_body(ui: &Ui, desk: &mut DeskMut<'_>) {
    let placed = desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)).cloned();
    let built_in = desk.water.builtin_selected.as_deref().and_then(|id| desk.water.built_in.iter().find(|b| b.id == id)).cloned();
    match (&placed, &built_in) {
        (Some(s), _) => controls::note(ui, &format!("Selected · {}", s.id), None),
        (None, Some(b)) => controls::note(ui, &format!("Selected · {}", builtin_name(&b.id)), None),
        (None, None) => {
            controls::note(ui, "Pick a surface to style it individually", Some(theme::DIM));
            return;
        }
    }
    style_selector(ui, desk);
    if let Some(b) = built_in {
        controls::note(ui, &format!("Look: {}. It cannot be moved or removed", b.look), Some(theme::DIM));
        return;
    }
    let Some(s) = placed else { return };
    let (id, look, height) = (s.id, s.look, s.height);
    let fit = controls::fit_text(ui, &format!("Look: {look}"), (ui.content_region_avail()[0] - 30.0).max(40.0));
    if controls::picker(ui, &fit, "water-panel-look") {
        desk.water.picker = true;
    }
    ui.set_item_tooltip("Pick what this water looks like; the level's own looks come first");
    // The height is a field: written when the entry is left or Enter is
    // pressed, so typing makes one edit and one undo step.
    let mut value = match &desk.water.height_draft {
        Some((d, v)) if *d == id => *v,
        _ => height,
    };
    ui.text_colored(theme::DIM, "Height");
    ui.same_line();
    ui.set_next_item_width(90.0);
    if ui.input_float("##water-panel-height", &mut value) && value.is_finite() {
        desk.water.height_draft = Some((id.clone(), value));
    }
    ui.set_item_tooltip("The water's height, in world units");
    if ui.is_item_deactivated_after_edit()
        && let Some((_, v)) = desk.water.height_draft.take()
        && (v - height).abs() > f32::EPSILON
        && let Err(e) = desk.water_set(&id, None, Some(v), None)
    {
        desk.error(e);
    }
    if controls::ghost(ui, "Remove", "water-panel-remove") {
        desk.water_remove_selected();
    }
    ui.set_item_tooltip("Delete this water surface");
}

/// Original and the three games side by side, one click each.
fn style_selector(ui: &Ui, desk: &mut DeskMut<'_>) {
    let Some(key) = desk.water.selected_key() else { return };
    let current = w::STYLES.iter().position(|(s, _)| *s == desk.water.style_of(&key)).unwrap_or(0);
    let labels = w::STYLES.map(|(_, label)| label);
    if let Some(i) = controls::segmented(ui, &labels, "water-style", current)
        && i != current
        && let Err(e) = desk.water_set_style(w::STYLES[i].0)
    {
        desk.error(e);
    }
}

/// The look dialog: the looks the level offers, the picked one marked. It
/// opens with `water.tool {picker: true}` or the palette's Look, and shuts
/// with a pick, Esc or a click away.
pub(crate) fn looks_popup(ui: &Ui, desk: &mut DeskMut<'_>) {
    if !desk.water.on {
        desk.water.picker = false;
        return;
    }
    if desk.water.picker && !ui.is_popup_open("water-looks") {
        ui.open_popup("water-looks");
    }
    let popup = {
        let _style = crate::theme::popup_style(ui);
        crate::ui::controls::begin_popup_below(ui, "water-looks")
    };
    let Some(_popup) = popup else {
        desk.water.picker = false;
        return;
    };
    if ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
        desk.water.picker = false;
        return;
    }
    crate::theme::menu_group(ui, "Water look", 260.0);
    let current = desk
        .water
        .selected
        .as_deref()
        .and_then(|id| desk.water.doc().get(id))
        .map_or_else(|| desk.read().water_look(), |s| s.look.clone());
    let mut pick = None;
    for look in desk.read().water_looks() {
        if ui.selectable_config(format!("{look}###water-look-{look}")).selected(look == current).build() {
            pick = Some(look);
        }
    }
    if let Some(look) = pick {
        if let Err(e) = desk.water_pick_look(&look) {
            desk.error(e);
        }
        ui.close_current_popup();
        desk.water.picker = false;
    }
}
