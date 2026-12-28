//! The plan a block-out may be made from, over the World
//! (docs/apps/studio/blockout.md, "Sketch to terrain"): the Plan tool's
//! pointer, the sketch on the ground and each mark of the plan.

use dear_imgui_wgpu::ExternalTextureId;

use super::*;
use crate::viewport::Gpu;
use crate::viewport::bsp_area::{CHIP_FILL, CHIP_TEXT};

const PLAN: [f32; 4] = [0.45, 0.75, 1.0, 0.95];
const PLAN_QUIET: [f32; 4] = [0.75, 0.75, 0.75, 0.8];

/// The Plan tool's pointer (`app::plan_marks`): a drag on the ground makes
/// a region, clicks a path (a double-click or Enter ends it), a click a
/// point; a press on a mark's handle carries it; Delete removes the picked
/// mark; while the two-point scale is picked, clicks pick its points. Every
/// edit is an `Op` staged the way `plan.place` stages it.
pub(super) fn plan_input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, inside: bool, size: [f32; 2]) {
    use crate::app::plan_marks::{self as pm, DRAG_START, Drag as PlanDrag, snap2};
    use plan_gen::Section;
    let ground = if inside || desk.plan.tool.drag.is_some() { bo::ground_hit(&pointer.ray, 0.0) } else { None };
    let ground = ground.map(|g| [f64::from(g[0]), f64::from(g[1])]);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let mouse = ui.io().mouse_pos();
    let down = ui.is_mouse_down(MouseButton::Left);
    let t = &mut desk.plan.tool;

    if press.cancel {
        if t.drag.take().is_none() && std::mem::take(&mut t.path).is_empty() && t.scale.take().is_none() {
            t.picked = None;
        }
        return;
    }
    if t.kind == Some(Section::Paths)
        && t.path.len() >= 2
        && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
    {
        desk.plan_end_path();
        return;
    }
    if inside && t.drag.is_none() && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) {
        if let Some(id) = t.picked.clone() {
            desk.plan_gesture_shown(&pm::Op::Remove { id });
        }
        return;
    }

    if press.pressed && inside && t.drag.is_none() && let Some(g) = ground {
        // The two-point scale's clicks come first.
        if let Some(s) = t.scale.as_mut().filter(|s| s.points.len() < 2) {
            s.points.push(snap2(g));
            return;
        }
        // A press on a handle of the draft's marks carries it.
        let marks = desk.blockout.map().and_then(|m| desk.plan.draft_of(m)).and_then(|d| d.plan.as_ref());
        let handle = marks.and_then(|p| {
            pm::handles(p)
                .into_iter()
                .filter_map(|(id, i, at)| {
                    let s = pointer.camera.project([at[0] as f32, at[1] as f32, 0.02], pointer.aspect)?;
                    let d = dist([s[0] * size[0], s[1] * size[1]], here);
                    (d <= HANDLE_REACH).then_some((d, id, i, at))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let t = &mut desk.plan.tool;
        if let Some((_, id, handle, at)) = handle {
            t.picked = Some(id.clone());
            t.drag = Some(PlanDrag::Handle { id, handle, from: at, to: at });
            return;
        }
        match t.kind {
            Some(Section::Regions) => t.drag = Some(PlanDrag::Pending { from: g, screen: mouse }),
            Some(Section::Paths) => {
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    desk.plan_end_path();
                } else if t.path.last() != Some(&snap2(g)) {
                    t.path.push(snap2(g));
                }
            }
            Some(Section::Points) => {
                if let Err(e) = desk.plan_draw_point(g) {
                    desk.error(format!("plan: {e}"));
                }
            }
            None => {}
        }
        return;
    }

    let ended = press.released || !down;
    let Some(drag) = desk.plan.tool.drag.take() else { return };
    desk.plan.tool.drag = match drag {
        PlanDrag::Pending { from, screen } => {
            if ended {
                // A click on bare ground with the Region tool picks nothing.
                desk.plan.tool.picked = None;
                None
            } else if dist(mouse, screen) > DRAG_START {
                Some(PlanDrag::Rect { from, to: ground.unwrap_or(from) })
            } else {
                Some(PlanDrag::Pending { from, screen })
            }
        }
        PlanDrag::Rect { from, to } => {
            let to = ground.unwrap_or(to);
            if ended {
                if snap2(from) != snap2(to)
                    && let Err(e) = desk.plan_draw_rect(from, to)
                {
                    desk.error(format!("plan: {e}"));
                }
                None
            } else {
                Some(PlanDrag::Rect { from, to })
            }
        }
        PlanDrag::Handle { id, handle, from, to } => {
            let to = ground.map_or(to, snap2);
            if ended {
                if to != from
                    && let Err(e) = desk.plan_drop_handle(&id, handle, to)
                {
                    desk.error(format!("plan: {e}"));
                }
                None
            } else {
                Some(PlanDrag::Handle { id, handle, from, to })
            }
        }
    };
}

/// The sketch of the block-out's Plan bench draft (`app::plan_draft`) on
/// the GPU, uploaded again when its picture changes.
#[derive(Default)]
pub(crate) struct UnderlayTexture {
    shown: Option<(String, wgpu::Texture, ExternalTextureId)>,
}

impl UnderlayTexture {
    /// The texture of the sketch the Plan layer shows now, if any.
    pub(crate) fn sync(&mut self, gpu: &mut Gpu<'_>, desk: &Desk<'_>) -> Option<TextureId> {
        let want = desk
            .blockout
            .map()
            .filter(|_| desk.blockout.on && desk.plan.show)
            .and_then(|m| desk.plan.draft_of(m))
            .and_then(|d| d.underlay.as_ref());
        let Some(u) = want else {
            if let Some((_, _, id)) = self.shown.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            return None;
        };
        if self.shown.as_ref().is_none_or(|(digest, _, _)| *digest != u.digest) {
            if let Some((_, _, id)) = self.shown.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            let [w, h] = u.transform.size;
            let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("plan sketch"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Dear ImGui takes texels as sRGB-encoded already.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &u.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                extent,
            );
            let view = texture.create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).ok()?;
            self.shown = Some((u.digest.clone(), texture, id));
        }
        self.shown.as_ref().map(|(_, _, id)| id.texture_id())
    }
}

/// A round length near `about`: 1, 2 or 5 times a power of ten.
fn round_length(about: f64) -> f64 {
    let ten = 10f64.powf(about.max(1e-6).log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|k| k * ten).find(|l| *l <= about).unwrap_or(ten)
}

/// The draft's sketch on the ground (`underlay` is its texture), outlined,
/// with a scale bar in world units along its south edge.
fn paint_underlay(ui: &Ui, list: &DrawListMut<'_>, s: &Screen<'_>, u: &crate::app::plan_draft::Underlay, underlay: Option<TextureId>) {
    let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.01];
    let corners = u.transform.corners();
    let on_screen = corners.map(|c| s.at(ground(c)));
    if let (Some(tex), [Some(a), Some(b), Some(c), Some(d)]) = (underlay, on_screen) {
        list.add_image_quad(tex, a, b, c, d, [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 1.0, 1.0, 0.8]);
    }
    for i in 0..4 {
        line(list, s, ground(corners[i]), ground(corners[(i + 1) % 4]), PLAN_QUIET, 1.0);
    }
    let lo = |a: usize| corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
    let hi = |a: usize| corners.iter().map(|c| c[a]).fold(f64::NEG_INFINITY, f64::max);
    let length = round_length((hi(0) - lo(0)) * 0.25);
    let from = [lo(0) + length * 0.1, lo(1) + length * 0.1];
    let to = [from[0] + length, from[1]];
    line(list, s, ground(from), ground(to), CHIP_TEXT, 3.0);
    for end in [from, to] {
        line(list, s, ground([end[0], end[1] - length * 0.04]), ground([end[0], end[1] + length * 0.04]), CHIP_TEXT, 2.0);
    }
    if let Some(q) = s.at(ground(from)) {
        let text = format!("{length} world units");
        let at = [q[0], q[1] + 4.0];
        let size = ui.calc_text_size(&text);
        list.add_rect(at, [at[0] + size[0] + 6.0, at[1] + size[1] + 2.0], CHIP_FILL).filled(true).build();
        list.add_text([at[0] + 3.0, at[1] + 1.0], CHIP_TEXT, &text);
        crate::ui::kit::overlay::record_overlay(&text, at, size);
    }
}

/// The Plan layer (`app::blockout_plan`): the Plan bench draft's sketch
/// when it has one, then each mark of the draft's staged plan (else the
/// package's plan) on the ground, labelled with its id and tip, and in
/// place with why when the latest proposal makes nothing of it
/// (unsupported, unread, a conflict); the brushes that proposal adds or
/// changes as wire.
pub(super) fn paint_plan(ui: &Ui, list: &DrawListMut<'_>, s: &Screen<'_>, desk: &Desk<'_>, underlay: Option<TextureId>) {
    use crate::app::blockout_plan::drawn;
    use plan_gen::Status;
    let p = desk.plan;
    let Some(map) = desk.blockout.map().filter(|_| p.show) else {
        return;
    };
    let draft = desk.plan.draft_of(map);
    if let Some(u) = draft.and_then(|d| d.underlay.as_ref()) {
        paint_underlay(ui, list, s, u, underlay);
    }
    let package = p.plan.as_ref().filter(|_| p.map.as_deref() == Some(map));
    if p.tool.active() {
        paint_plan_tool(list, s, &p.tool, draft.and_then(|d| d.plan.as_ref()));
    }
    let Some(plan) = draft.and_then(|d| d.plan.as_ref()).or(package) else {
        return;
    };
    let ready = p.ready(map).and_then(|g| g.outcome.as_ref().ok());
    let ground = |q: [f32; 2]| [q[0], q[1], 0.02];
    for m in drawn(plan, ready.map(|r| &r.receipt)) {
        let colour = match m.status {
            Some(Status::Unsupported | Status::Unread) => PLAN_QUIET,
            Some(Status::Conflict) => CUT,
            _ => PLAN,
        };
        for w in m.points.windows(2) {
            line(list, s, ground(w[0]), ground(w[1]), colour, 2.0);
        }
        if let (true, Some(first), Some(last)) = (m.closed && m.points.len() > 2, m.points.first(), m.points.last()) {
            line(list, s, ground(*last), ground(*first), colour, 2.0);
        }
        if let [at] = m.points.as_slice() {
            for d in [[0.3, 0.0], [0.0, 0.3]] {
                line(list, s, ground([at[0] - d[0], at[1] - d[1]]), ground([at[0] + d[0], at[1] + d[1]]), colour, 2.0);
            }
        }
        if let Some(q) = m.points.first().and_then(|q| s.at(ground(*q))) {
            let at = [q[0] + 4.0, q[1] - 16.0];
            list.add_text(at, colour, &m.label);
            crate::ui::kit::overlay::record_overlay(&m.label, at, ui.calc_text_size(&m.label));
        }
    }
    if let Some(r) = ready {
        for b in r.receipt.changed.iter().filter_map(|id| r.document.brush(id)) {
            wire_box(list, s, brush_corners(b), PLAN, 1.5);
        }
    }
}

/// The Plan tool's marks in hand (`app::plan_marks`): every handle of the
/// draft's marks, the picked mark's in the accent, and the gesture under
/// way: the rectangle, the path's points, the handle carried, the scale's
/// two points.
fn paint_plan_tool(list: &DrawListMut<'_>, s: &Screen<'_>, t: &crate::app::plan_marks::Tool, plan: Option<&plan_gen::Plan>) {
    use crate::app::plan_marks::{Drag as PlanDrag, handles};
    let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.02];
    let square = |q: [f64; 2], colour: [f32; 4]| {
        if let Some(p) = s.at(ground(q)) {
            let r = handle_rect(p);
            list.add_rect([r[0], r[1]], [r[2], r[3]], crate::theme::BG).filled(true).build();
            list.add_rect([r[0] + 1.0, r[1] + 1.0], [r[2] - 1.0, r[3] - 1.0], colour).filled(true).build();
        }
    };
    if let Some(plan) = plan {
        for (id, _, at) in handles(plan) {
            square(at, if t.picked.as_deref() == Some(id.as_str()) { ACCENT } else { PLAN });
        }
    }
    match &t.drag {
        Some(PlanDrag::Rect { from, to }) => {
            let c = [[from[0], from[1]], [to[0], from[1]], [to[0], to[1]], [from[0], to[1]]];
            for i in 0..4 {
                line(list, s, ground(c[i]), ground(c[(i + 1) % 4]), GHOST, 2.0);
            }
        }
        Some(PlanDrag::Handle { from, to, .. }) => {
            line(list, s, ground(*from), ground(*to), GHOST, 1.0);
            square(*to, GHOST);
        }
        _ => {}
    }
    for w in t.path.windows(2) {
        line(list, s, ground(w[0]), ground(w[1]), GHOST, 2.0);
    }
    for q in &t.path {
        square(*q, GHOST);
    }
    if let Some(pick) = &t.scale {
        for w in pick.points.windows(2) {
            line(list, s, ground(w[0]), ground(w[1]), CHIP_TEXT, 2.0);
        }
        for q in &pick.points {
            square(*q, CHIP_TEXT);
        }
    }
}

/// The Plan layer's lines in world space ([`world`]); the same marks as
/// [`paint_plan`] and [`paint_underlay`] draw.
pub(super) fn plan_world(desk: &Desk<'_>, marks: &mut crate::viewport::world_marks::Marks) {
    use crate::app::blockout_plan::drawn;
    use crate::app::plan_marks::Drag as PlanDrag;
    use plan_gen::Status;
    let p = desk.plan;
    let Some(map) = desk.blockout.map().filter(|_| p.show) else {
        return;
    };
    let draft = desk.plan.draft_of(map);
    if let Some(u) = draft.and_then(|d| d.underlay.as_ref()) {
        let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.01];
        let corners = u.transform.corners();
        for i in 0..4 {
            marks.line(ground(corners[i]), ground(corners[(i + 1) % 4]), PLAN_QUIET, 1.0);
        }
        let lo = |a: usize| corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
        let hi = |a: usize| corners.iter().map(|c| c[a]).fold(f64::NEG_INFINITY, f64::max);
        let length = round_length((hi(0) - lo(0)) * 0.25);
        let from = [lo(0) + length * 0.1, lo(1) + length * 0.1];
        let to = [from[0] + length, from[1]];
        marks.line(ground(from), ground(to), CHIP_TEXT, 3.0);
        for end in [from, to] {
            marks.line(ground([end[0], end[1] - length * 0.04]), ground([end[0], end[1] + length * 0.04]), CHIP_TEXT, 2.0);
        }
    }
    let package = p.plan.as_ref().filter(|_| p.map.as_deref() == Some(map));
    if p.tool.active() {
        let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.02];
        let t = &p.tool;
        match &t.drag {
            Some(PlanDrag::Rect { from, to }) => {
                let c = [[from[0], from[1]], [to[0], from[1]], [to[0], to[1]], [from[0], to[1]]];
                for i in 0..4 {
                    marks.line(ground(c[i]), ground(c[(i + 1) % 4]), GHOST, 2.0);
                }
            }
            Some(PlanDrag::Handle { from, to, .. }) => marks.line(ground(*from), ground(*to), GHOST, 1.0),
            _ => {}
        }
        for w in t.path.windows(2) {
            marks.line(ground(w[0]), ground(w[1]), GHOST, 2.0);
        }
        if let Some(pick) = &t.scale {
            for w in pick.points.windows(2) {
                marks.line(ground(w[0]), ground(w[1]), CHIP_TEXT, 2.0);
            }
        }
    }
    let Some(plan) = draft.and_then(|d| d.plan.as_ref()).or(package) else {
        return;
    };
    let ready = p.ready(map).and_then(|g| g.outcome.as_ref().ok());
    let ground = |q: [f32; 2]| [q[0], q[1], 0.02];
    for m in drawn(plan, ready.map(|r| &r.receipt)) {
        let colour = match m.status {
            Some(Status::Unsupported | Status::Unread) => PLAN_QUIET,
            Some(Status::Conflict) => CUT,
            _ => PLAN,
        };
        let points: Vec<Vec3> = m.points.iter().map(|q| ground(*q)).collect();
        marks.polyline(&points, m.closed, colour, 2.0);
        if let [at] = m.points.as_slice() {
            for d in [[0.3, 0.0], [0.0, 0.3]] {
                marks.line(ground([at[0] - d[0], at[1] - d[1]]), ground([at[0] + d[0], at[1] + d[1]]), colour, 2.0);
            }
        }
    }
    if let Some(r) = ready {
        for b in r.receipt.changed.iter().filter_map(|id| r.document.brush(id)) {
            marks.wire_box(brush_corners(b), PLAN, 1.5);
        }
    }
}
