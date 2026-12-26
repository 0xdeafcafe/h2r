//! The stage: the posed character on the well, its bones over it, the
//! tool's handle on the selected bone (rings, arrows, the IK handle and
//! its pole, the Look point), toolbars and chips pinned in its corners
//! (`controls::dock::corner`), and the camera's mouse and the page's keys
//! (`keys::POSE`).
//!
//! ```text
//! ┌ stage, WELL ─────────────────────────────────────────────┐
//! │ [Rotate|Move|Look] [Local|World] [bones]   [Front … Frame] │
//! │                                                            │
//! │                    (the character)                         │
//! │                                                            │
//! │ [! the renderer's chip]                                [?] │
//! └────────────────────────────────────────────────────────────┘
//! ```

use super::*;
use native_render::frame_graph::targets::COLOUR_FORMAT;

/// How near the pointer must be to a bone's point or line to pick it.
const PICK: f32 = 9.0;
/// A bone's point.
const POINT: f32 = 3.0;
/// How big a framed bone is: the ball Shift+F frames.
const BONE_FRAME: f32 = 0.12;
/// The stage under which the view buttons fold into one menu.
const VIEWS_FOLD: f32 = 600.0;
/// The finished frames (none of their pipelines compiling) the game's
/// picture is drawn for in a row before the page keeps it: a frame that
/// reports no pipeline compiling can still lack a part whose pipeline
/// published at its end, so the page draws on until a frame has had one
/// before it, as `pose.render` reads the frame after its warm-up.
const SETTLE: u8 = 3;

/// The stage region `size` at the cursor: the well, the picture filling it.
pub(super) fn stage_region(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, size: [f32; 2]) {
    let _bg = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::WELL);
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([0.0, 0.0]));
    let still = dear_imgui_rs::WindowFlags::NO_SCROLLBAR | dear_imgui_rs::WindowFlags::NO_SCROLL_WITH_MOUSE;
    crate::theme::scroll_region(ui, "##pose-stage", size, still, dear_imgui_rs::ChildFlags::NONE, "the stage's canvas", || stage(ui, app, gpu, st, c));
}

/// The stage's camera and points this frame.
struct Seen {
    camera: Camera,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Seen {
    fn aspect(&self) -> f32 {
        self.size[0] / self.size[1]
    }

    /// `p` (model space) on the stage, `None` behind the camera.
    fn screen(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        let [u, v] = self.camera.project(p, self.aspect())?;
        Some([self.origin[0] + self.size[0] * u, self.origin[1] + self.size[1] * v])
    }

    /// Model units a point of the stage spans at the camera's target.
    fn units(&self) -> f32 {
        2.0 * self.camera.distance * (self.camera.fov_y * 0.5).tan() / self.size[1].max(1.0)
    }

    /// `p` moved by a drag of `d` points across the view.
    fn slide(&self, p: [f32; 3], d: [f32; 2]) -> [f32; 3] {
        let u = self.units();
        let [_, right, up] = self.camera.basis();
        std::array::from_fn(|k| p[k] + right[k] * d[0] * u - up[k] * d[1] * u)
    }
}

/// The stage: the picture, the bones over it, the tool's handle, the
/// corner bars, then the mouse and the keys.
pub(super) fn stage(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character) {
    let revision = app.anim_doc(c.doc).map_or(0, |d| d.revision());
    let key = PictureKey { doc: c.doc, object: c.object, revision, weight: app.pose.mouth.weight.to_bits() };
    if st.picture.as_ref().map(|p| p.0) != Some(key) {
        st.picture = Some((key, app.pose_picture()));
    }
    let Some((_, picture)) = &st.picture else {
        return;
    };
    let face = match picture {
        Ok(face) => face.clone(),
        Err(e) => {
            stage_failed(ui, app, "The pose could not be drawn", &e.to_string());
            return;
        }
    };
    let Some(model) = &face.pose.model else {
        stage_failed(ui, app, "The character has no model to pose", &face.pose.notes.join("; "));
        return;
    };
    let avail = ui.content_region_avail();
    let view_size = [avail[0].max(32.0), avail[1].max(32.0)];
    let scale = ui.io().display_framebuffer_scale();
    let size = [
        (view_size[0] * scale[0]).round().max(1.0) as u32,
        (view_size[1] * scale[1]).round().max(1.0) as u32,
    ];
    // The camera eases toward where it was sent.
    let goal = app.pose.view;
    let shown = st.shown.get_or_insert(goal);
    let t = 1.0 - (-ui.io().delta_time() * EASE).exp();
    shown.ease_to(&goal, t);
    if shown.settled(&goal) {
        *shown = goal;
    } else {
        crate::perf::keep_drawing("pose-camera");
    }
    let shown = *shown;
    let camera = shown.camera(model, size);

    let (light, background) = app.stage_lit(app.pose.light.rig, app.pose.background);
    let drawn = Drawn { key, view: shown, size, background, sky: 0, level: 0, light, lit: app.lit(), game: true };
    let image = match game_picture(app, gpu, st, c, model, &camera, drawn) {
        Some(id) => id,
        None => {
            // The preview stands in; the renderer's chip says why.
            let drawn = Drawn { game: false, ..drawn };
            // The renderer stays resident for one piece at one size.
            if st.stage.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece) || s.size != size) {
                if let Some(old) = st.stage.take() {
                    let _ = gpu.renderer.unregister_external_texture(old.id);
                }
                let portrait = preview::Portrait::new(gpu.device, gpu.queue, &model.piece, size);
                let view = portrait.texture().create_view(&Default::default());
                match gpu.renderer.register_external_texture(&view) {
                    Ok(id) => st.stage = Some(Stage { portrait, id, piece: Arc::clone(&model.piece), size }),
                    Err(_) => {
                        stage_failed(ui, app, "The stage could not be shown", "the GPU gave the stage no texture");
                        return;
                    }
                }
                st.drawn = None;
            }
            let stage = st.stage.as_mut().expect("made above");
            if st.drawn != Some(drawn) {
                let key_light = light.main_toward(&camera);
                stage.portrait.set_lit(drawn.lit);
                stage.portrait.render(gpu.device, gpu.queue, &model.nodes, model.sphere, &camera, key_light, app.pose.background.clear_f64());
                st.drawn = Some(drawn);
            }
            stage.id
        }
    };
    if app.pose.shown != st.notice {
        app.pose.shown = st.notice.clone();
    }
    ui.image(image.texture_id(), view_size);
    let hovered = ui.is_item_hovered();
    let origin = ui.item_rect_min();
    let seen = Seen { camera, origin, size: view_size };
    let host = [origin[0], origin[1], view_size[0], view_size[1]];
    let points = bone_points(ui, app, st, &face, &seen);
    let picked = app.pose.selected.and_then(|s| points.get(s).copied().flatten());
    // The key map open over the selected bone hides its gizmo and handles,
    // which would draw over the map.
    let under_map = st.keymap && picked.zip(st.keymap_at).is_some_and(|(p, r)| dock::inside_any(p, &[r]));
    let mut over = false;
    if !under_map {
        over = gizmo(ui, app, st, c, &face, &seen);
        over |= handles(ui, app, st, &seen, hovered && !over);
    }
    // The bars stand clear of the drawer over the stage's left.
    let clear = [host[0] + st.covered, host[1], host[2] - st.covered, host[3]];
    let bars = corner_bars(ui, app, st, clear, model.bounds, picked);
    let pointer = ui.io().mouse_pos();
    let on_picture = hovered && !over && !dock::inside_any(pointer, &bars);
    mouse(ui, app, st, &seen, &points, on_picture, model.bounds);
    stage_keys(ui, app, st, &face, model.bounds);
}

/// The picture by the game's renderer (`app::pose_stage`), copied into the
/// stage's own texture: its id, or `None` when the preview stands in, the
/// renderer's chip ([`Notice`]) saying why. `drawn` is what the picture
/// shows; a picture already drawn for it is shown again unless a pipeline
/// was still compiling.
#[allow(clippy::too_many_arguments)]
fn game_picture(
    app: &App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn,
) -> Option<ExternalTextureId> {
    use crate::app::pose_stage::{Route, SkyRoute};
    let Some(ctx) = gpu.ctx else {
        st.notice = Notice::Preview("this window has no GPU context for the game's renderer".to_owned());
        return None;
    };
    let layer = match st.game.route(app, c, ctx) {
        Route::Game(layer) => layer,
        Route::Loading => {
            st.notice = Notice::Loading;
            crate::perf::keep_drawing("pose-game-load");
            return None;
        }
        Route::Preview(why) => {
            st.notice = Notice::Preview(why);
            return None;
        }
    };
    // The Sky background's sky, loaded off the UI thread; the character
    // stands over the clear until it is in, the card saying so.
    st.sky_line = None;
    if drawn.background.kind == crate::app::pose_background::Kind::Sky {
        match app.pose_sky_map() {
            None => st.sky_line = Some("Pick a map whose sky to show".to_owned()),
            Some(map) => match st.game.sky_route(app, &map, ctx, false) {
                SkyRoute::Ready => {}
                SkyRoute::Loading => {
                    st.sky_line = Some(format!("Loading {}'s sky\u{2026}", app.pose_sky_title(&map)));
                    crate::perf::keep_drawing("pose-sky-load");
                }
                SkyRoute::Failed(why) => st.sky_line = Some(format!("{}'s sky did not load: {why}", app.pose_sky_title(&map))),
            },
        }
    }
    // The Level background's level, loaded off the UI thread; the
    // character stands over the clear until it is in.
    st.level_line = None;
    if drawn.background.kind == crate::app::pose_background::Kind::Level {
        match app.pose_level_map() {
            None => st.level_line = Some("Pick a map whose level to stand in".to_owned()),
            Some(map) => match st.game.level_route(app, &map, app.pose.spot.as_ref(), ctx, false) {
                SkyRoute::Ready => {}
                SkyRoute::Loading => {
                    st.level_line = Some(format!("Loading {}\u{2026}", app.pose_sky_title(&map)));
                    crate::perf::keep_drawing("pose-level-load");
                }
                SkyRoute::Failed(why) => st.level_line = Some(format!("{} did not load: {why}", app.pose_sky_title(&map))),
            },
        }
    }
    let drawn = Drawn { sky: st.game.sky_id(), level: st.game.level_id(), ..drawn };
    if st.drawn == Some(drawn) && !st.game.warming && st.settled >= SETTLE {
        return st.game_target.as_ref().map(|t| t.id);
    }
    if st.drawn != Some(drawn) {
        st.settled = 0;
    }
    // A frame the game's renderer refused for this picture is not tried
    // again until the picture changes.
    if matches!(st.notice, Notice::Preview(_)) && st.drawn == Some(Drawn { game: false, ..drawn }) {
        return None;
    }
    let drew = match st.game.draw(ctx, &layer, model, camera, drawn.background, drawn.light, drawn.size) {
        Ok(drew) => drew,
        Err(why) => {
            st.notice = Notice::Preview(why);
            return None;
        }
    };
    if drew.warming {
        st.settled = 0;
        crate::perf::keep_drawing("pose-game");
    } else if drew.any {
        st.settled = st.settled.saturating_add(1);
        if st.settled < SETTLE {
            crate::perf::keep_drawing("pose-game-settle");
        }
    }
    if !drew.any {
        // Its pipelines are compiling: the preview stands in meanwhile.
        st.notice = Notice::Loading;
        return None;
    }
    // The first finished picture of a load and a size is read back: one
    // that holds none of the character is not the game's quality.
    if !drew.warming
        && let Err(why) = st.game.check(ctx, &layer, model, camera, drawn.background, drawn.light, drawn.size)
    {
        st.notice = Notice::Preview(why);
        return None;
    }
    let size = drawn.size;
    if st.game_target.as_ref().is_none_or(|t| t.size != size) {
        if let Some(old) = st.game_target.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pose stage (game)"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The frame's colour as the graph leaves it: gamma space, shown
            // as the World viewport shows its own (no sRGB decode).
            format: COLOUR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let Ok(id) = gpu.renderer.register_external_texture(&view) else {
            st.notice = Notice::Preview("the GPU gave the game's picture no texture".to_owned());
            return None;
        };
        st.game_target = Some(GameTarget { texture, view, id, size });
    }
    let target = st.game_target.as_ref().expect("made above");
    // The backdrop pass: the frame with the background behind it (the
    // sweep and its contact shadow, a colour, or the checker), opaque: the
    // game leaves its own data in the colour's alpha (Chief's pixels under
    // 1, some 0), so the picture is its RGB, not blended over the panel.
    let scene = crate::app::pose_stage::backdrop_scene(camera, size, model, &drawn.light);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if let Err(why) = st.game.encode_over(gpu.device, &mut encoder, &target.view, COLOUR_FORMAT, size, &drawn.background, &scene) {
        st.notice = Notice::Preview(why);
        return None;
    }
    gpu.queue.submit([encoder.finish()]);
    st.notice = Notice::Game(drew.gaps);
    st.drawn = Some(drawn);
    Some(target.id)
}

/// The stage's failed state: the cause and the way on.
fn stage_failed(ui: &Ui, app: &mut App, what: &str, cause: &str) {
    if controls::view_state(ui, ViewState::Failed, what, cause, Some(("Choose another", "pose-stage-choose"))) {
        app.pose_open_picker();
    }
}

/// A key pressed while the stage has the pointer and no field has the
/// keys, with no Cmd or Ctrl held.
pub(super) fn stage_key(ui: &Ui, key: Key) -> bool {
    let io = ui.io();
    !io.want_text_input()
        && !io.key_ctrl()
        && !io.key_super()
        && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
        && ui.is_key_pressed(key)
}

/// [`stage_key`] with Cmd (or Ctrl) held.
fn stage_cmd_key(ui: &Ui, key: Key) -> bool {
    let io = ui.io();
    !io.want_text_input()
        && (io.key_ctrl() || io.key_super())
        && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
        && ui.is_key_pressed(key)
}

/// Each bone's point on the stage (`None` off it), drawn unless the bones
/// are hidden: a line to its parent and a point, filled where the bone is
/// posed and a ring where it is at rest; the selected bone in the accent,
/// its children's lines at half strength; the one under the pointer bright,
/// named in a tooltip.
fn bone_points(ui: &Ui, app: &App, st: &PoseUi, face: &FacePose, seen: &Seen) -> Vec<Option<[f32; 2]>> {
    let nodes = &face.pose.nodes;
    let points: Vec<Option<[f32; 2]>> = nodes
        .iter()
        .map(|node| {
            let [x, y, z, _] = node.world?[3];
            let p = seen.screen([x, y, z])?;
            let inside = p[0] >= seen.origin[0] && p[1] >= seen.origin[1] && p[0] <= seen.origin[0] + seen.size[0] && p[1] <= seen.origin[1] + seen.size[1];
            inside.then_some(p)
        })
        .collect();
    if app.pose.bones_hidden {
        return points;
    }
    let selected = app.pose.selected;
    let dl = ui.get_window_draw_list();
    for (i, point) in points.iter().enumerate() {
        let Some([x, y]) = *point else { continue };
        if let Ok(parent) = usize::try_from(nodes[i].parent)
            && let Some(Some(p)) = points.get(parent)
        {
            let (colour, thick) = if st.hover == Some(i) {
                (theme::ACCENT_BRIGHT, 2.0)
            } else if selected == Some(parent) {
                (theme::faded(theme::ACCENT, 0.5), 1.0)
            } else if selected == Some(i) {
                (theme::ACCENT, 2.0)
            } else {
                (theme::LINE_HOVER, 1.0)
            };
            dl.add_line(*p, [x, y], colour).thickness(thick).build();
        }
    }
    for (i, point) in points.iter().enumerate() {
        let Some(at) = *point else { continue };
        let colour = if selected == Some(i) {
            theme::ACCENT
        } else if st.hover == Some(i) {
            theme::ACCENT_BRIGHT
        } else {
            theme::LINE_HOVER
        };
        let posed = app.pose_keyed(i).is_ok_and(|k| k[0] || k[1]);
        let r = if selected == Some(i) { POINT + 1.0 } else { POINT };
        dl.add_circle(at, r, theme::WELL).filled(true).build();
        if posed || selected == Some(i) {
            dl.add_circle(at, r, colour).filled(true).build();
        } else {
            dl.add_circle(at, r, colour).thickness(1.5).build();
        }
    }
    for pin in &app.pose.pins {
        if let Some([x, y]) = seen.screen(pin.at) {
            dl.add_rect([x - 4.0, y - 4.0], [x + 4.0, y + 4.0], theme::WARN).thickness(1.5).build();
        }
    }
    points
}

/// The bones under `at`, nearest first: a bone's point, or the line to its
/// parent, within [`PICK`].
fn bones_under(face: &FacePose, points: &[Option<[f32; 2]>], at: [f32; 2]) -> Vec<usize> {
    let mut hits: Vec<(usize, f32)> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let Some(p) = *p else { continue };
        let mut d = ((at[0] - p[0]).powi(2) + (at[1] - p[1]).powi(2)).sqrt();
        if let Ok(parent) = usize::try_from(face.pose.nodes[i].parent)
            && let Some(Some(q)) = points.get(parent)
        {
            // A line counts a little behind a point, so a joint wins.
            d = d.min(segment_distance(at, *q, p) + 2.0);
        }
        if d <= PICK {
            hits.push((i, d));
        }
    }
    hits.sort_by(|a, b| a.1.total_cmp(&b.1));
    hits.into_iter().map(|(i, _)| i).collect()
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len > 0.0 { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
}

/// The selected bone's model-space position, as drawn.
fn bone_at(face: &FacePose, node: usize) -> Option<[f32; 3]> {
    let [x, y, z, _] = face.pose.nodes.get(node)?.world?[3];
    Some([x, y, z])
}

/// The tool's gizmo on the selected bone: rings (Rotate) or arrows (Move),
/// on a hand or a foot with Move the IK handle (the limb reaches to it). A
/// drag is one undo step. Whether the pointer is on it.
fn gizmo(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character, face: &FacePose, seen: &Seen) -> bool {
    let Some(node) = app.pose.selected else {
        return false;
    };
    if app.pose.tool == Tool::Look {
        return false;
    }
    let Some(world) = face.pose.nodes.get(node).and_then(|n| n.world) else {
        return false;
    };
    let ik = app.pose.tool == Tool::Move && app.pose_limb(node).is_some();
    let g = ui.guizmo();
    let _id = g.push_id_str("pose-gizmo");
    g.set_drawlist_window();
    g.set_rect(seen.origin[0], seen.origin[1], seen.size[0], seen.size[1]);
    g.set_orthographic(false);
    let view = geometry::flat(&seen.camera.view());
    let projection = geometry::flat(&seen.camera.proj(seen.aspect()));
    let (op, mode) = match (app.pose.tool, app.pose.space) {
        (Tool::Rotate, Space::Local) => (Operation::ROTATE, Mode::Local),
        (Tool::Rotate, Space::World) => (Operation::ROTATE, Mode::World),
        // The IK handle moves the hand through the scene, not along its
        // own axes.
        (_, _) if ik => (Operation::TRANSLATE, Mode::World),
        (_, Space::Local) => (Operation::TRANSLATE, Mode::Local),
        (_, Space::World) => (Operation::TRANSLATE, Mode::World),
    };
    let mut matrix = geometry::flat(&world);
    let snap = ui.io().key_shift();
    let config = g.manipulate_config(&view, &projection, &mut matrix).operation(op).mode(mode);
    let changed = if snap && op == Operation::ROTATE { config.snap([5.0f32; 3]).build() } else { config.build() };
    let using = g.is_using();
    let over = g.is_over() || using;
    if (changed || using) && st.gizmo.is_none() {
        st.gizmo = app.anim_doc_mut(c.doc).ok().map(|d| d.begin_gesture());
    }
    if changed {
        let before = app.pose_serial();
        let result = if ik {
            let target = [matrix[12], matrix[13], matrix[14]];
            app.pose_ik(node, target, None, st.gizmo).map_err(|e| e.to_string())
        } else {
            let parent = usize::try_from(face.pose.nodes[node].parent).ok().and_then(|p| face.pose.nodes.get(p)).and_then(|n| n.world);
            let channel = if op == Operation::TRANSLATE { Kind::Translation } else { Kind::Rotation };
            let gesture = st.gizmo;
            let r = match app.anim_doc_mut(c.doc) {
                Ok(doc) => crate::ui::anim::parent_local(matrix, parent)
                    .and_then(|local| crate::ui::anim::key_gizmo(doc, node, channel, 0, local, None, gesture)),
                Err(e) => Err(e.to_string()),
            };
            let verb = if channel == Kind::Translation { "Move" } else { "Rotate" };
            app.pose_title(before, format!("{verb} {}", app.pose_bone_name(node)));
            // A turned or moved bone carries the pinned ends with it.
            if r.is_ok()
                && let Some(g) = gesture
            {
                let _ = app.pose_hold_pins(g, Some(node));
            }
            r.map(|_| ())
        };
        if let Err(e) = result {
            app.pose.said = Some(Err(e));
        }
    }
    if !using {
        st.gizmo = None;
    }
    if over || using {
        readout(ui, app, face, node, seen, ik);
    }
    over
}

/// The chip beside the gizmo while it is used or under the pointer: the
/// bone's turn, or for the IK handle where the hand is.
fn readout(ui: &Ui, app: &App, face: &FacePose, node: usize, seen: &Seen, ik: bool) {
    let Some(at) = bone_at(face, node).and_then(|p| seen.screen(p)) else {
        return;
    };
    let name = app.pose_bone_name(node);
    let text = if ik {
        format!("{name} (IK)")
    } else if app.pose.tool == Tool::Move {
        let t = app.pose_local(node).map_or([0.0; 3], |(_, t)| t);
        format!("{name}  {:.3}  {:.3}  {:.3}", t[0], t[1], t[2])
    } else {
        let a = app.pose_local(node).map_or([0.0; 3], |(r, _)| rotation_to_angles(r));
        format!("{name}  Y {:.0}\u{b0}  P {:.0}\u{b0}  R {:.0}\u{b0}", a[0], a[1], a[2])
    };
    dock::corner_at(ui, "##pose-readout", [at[0], at[1], 0.0, 0.0], Anchor::TopLeft, [64.0, 48.0], || {
        controls::readout(ui, &text, Some(theme::TEXT));
    });
}

/// The stage's own handles: the pole of the limb the IK handle moves, and
/// the Look tool's point. A drag of either is one undo step. Whether the
/// pointer is on one (or one is dragged).
fn handles(ui: &Ui, app: &mut App, st: &mut PoseUi, seen: &Seen, free: bool) -> bool {
    let io = ui.io();
    let pointer = io.mouse_pos();
    let delta = io.mouse_delta();
    let dl = ui.get_window_draw_list();
    let near = |p: [f32; 2]| (pointer[0] - p[0]).abs() <= PICK && (pointer[1] - p[1]).abs() <= PICK;
    // A drag under way.
    if let Some(drag) = st.drag {
        if !ui.is_mouse_down(MouseButton::Left) {
            st.drag = None;
        } else if delta != [0.0, 0.0] {
            match drag {
                Drag::Pole { end, at, gesture } => {
                    let pole = seen.slide(at, delta);
                    st.drag = Some(Drag::Pole { end, at: pole, gesture });
                    if let Ok(world) = app.pose_world()
                        && let Some(&(_, target)) = world.get(end)
                    {
                        let r = app.pose_ik(end, target, Some(pole), Some(gesture));
                        if let Err(e) = r {
                            app.pose.said = Some(Err(e.to_string()));
                        }
                    }
                }
                Drag::Look { at, gesture } => {
                    let to = seen.slide(at, delta);
                    st.drag = Some(Drag::Look { at: to, gesture });
                    if let Err(e) = app.pose_look(to, Some(gesture)) {
                        app.pose.said = Some(Err(e.to_string()));
                    }
                }
            }
        }
    }
    let mut over = st.drag.is_some();
    match app.pose.tool {
        Tool::Move => {
            let Some(end) = app.pose.selected else { return over };
            let Some(l) = app.pose_limb(end) else { return over };
            let Ok(pole) = app.pose_pole(l) else { return over };
            let world = app.pose_world().unwrap_or_default();
            let (Some(p), Some(joint)) = (seen.screen(pole), world.get(l.lower).and_then(|w| seen.screen(w.1))) else {
                return over;
            };
            let hot = near(p) || matches!(st.drag, Some(Drag::Pole { .. }));
            dl.add_line(joint, p, theme::faded(theme::ACCENT, 0.6)).thickness(1.0).build();
            let r = if hot { 6.0 } else { 5.0 };
            let diamond = [[p[0], p[1] - r], [p[0] + r, p[1]], [p[0], p[1] + r], [p[0] - r, p[1]]];
            for k in 0..4 {
                dl.add_line(diamond[k], diamond[(k + 1) % 4], if hot { theme::ACCENT_BRIGHT } else { theme::ACCENT }).thickness(2.0).build();
            }
            if near(p) && free {
                over = true;
                ui.tooltip_text(format!("Pole: where {} points; drag it", node_label(&app.pose_nodes().unwrap_or(&[]).to_vec(), l.lower)));
                if ui.is_mouse_clicked(MouseButton::Left)
                    && let Some(doc) = app.pose.character.as_ref().map(|c| c.doc)
                    && let Ok(d) = app.anim_doc_mut(doc)
                {
                    st.drag = Some(Drag::Pole { end: l.end, at: pole, gesture: d.begin_gesture() });
                }
            }
        }
        Tool::Look => {
            let Ok(point) = app.pose_look_point() else { return over };
            let nodes = app.pose_nodes().map(<[_]>::to_vec).unwrap_or_default();
            let Some((head, _)) = crate::app::pose_ik::head_and_neck(&nodes) else { return over };
            let world = app.pose_world().unwrap_or_default();
            let (Some(p), Some(h)) = (seen.screen(point), world.get(head).and_then(|w| seen.screen(w.1))) else {
                return over;
            };
            let hot = near(p) || matches!(st.drag, Some(Drag::Look { .. }));
            let colour = if hot { theme::ACCENT_BRIGHT } else { theme::ACCENT };
            dl.add_line(h, p, theme::faded(colour, 0.7)).thickness(1.0).build();
            dl.add_circle(p, 7.0, colour).thickness(2.0).build();
            dl.add_circle(p, 2.0, colour).filled(true).build();
            if near(p) && free {
                over = true;
                ui.tooltip_text("Look: drag the point and the head and neck turn to it");
                if ui.is_mouse_clicked(MouseButton::Left)
                    && let Some(doc) = app.pose.character.as_ref().map(|c| c.doc)
                    && let Ok(d) = app.anim_doc_mut(doc)
                {
                    st.drag = Some(Drag::Look { at: point, gesture: d.begin_gesture() });
                }
            }
        }
        Tool::Rotate => {}
    }
    over
}

/// The toolbars and chips pinned in the stage's corners: the tool, the
/// axes and the bones (top left), the views (top right), the renderer's
/// chip (bottom left) and the key map (bottom right). Their rectangles.
fn corner_bars(ui: &Ui, app: &mut App, st: &mut PoseUi, host: [f32; 4], bounds: Option<([f32; 3], [f32; 3])>, picked: Option<[f32; 2]>) -> Vec<[f32; 4]> {
    let mut bars = Vec::new();
    let limbs = app.pose_nodes().map_or(0, |n| crate::app::pose_ik::limbs(n).len());
    let has_head = app.pose_nodes().is_ok_and(|n| crate::app::pose_ik::head_and_neck(n).is_some());
    bars.push(dock::corner(ui, "##pose-tools", host, Anchor::TopLeft, || {
        let move_tip = if limbs > 0 {
            keys::tip("Move: arrows; on a hand or a foot the IK handle", "move")
        } else {
            keys::tip("Move: arrows (this skeleton has no hand or foot for IK)", "move")
        };
        let rotate_tip = keys::tip("Rotate: rings on the bone; Shift snaps to 5\u{b0}", "rotate");
        let look_tip = if has_head { keys::tip("Look: a point the head and neck turn to", "look") } else { "Look (this skeleton has no head bone)".to_owned() };
        let tools = [(Mark::Font(icon::ROTATE), rotate_tip.as_str()), (Mark::Font(icon::MOVE), move_tip.as_str()), (Mark::Font(icon::EYE), look_tip.as_str())];
        let at = Tool::ALL.iter().position(|t| *t == app.pose.tool).unwrap_or(0);
        if let Some(i) = controls::icon_segmented(ui, "pose-tool", &tools, at) {
            app.pose.tool = Tool::ALL[i];
        }
        ui.same_line();
        let space = usize::from(app.pose.space == Space::World);
        if let Some(i) = controls::segmented(ui, &["Local", "World"], "pose-space", space) {
            app.pose.space = if i == 1 { Space::World } else { Space::Local };
        }
        ui.set_item_tooltip(keys::tip("The gizmo's axes: the bone's own or the scene's", "space"));
        ui.same_line();
        let mut shown = !app.pose.bones_hidden;
        if controls::icon_toggle(ui, Mark::Font(icon::TREE), "pose-bones-shown", &keys::tip("Show the bones", "bones"), &mut shown) {
            app.pose.bones_hidden = !shown;
        }
    }));
    let narrow = host[2] < VIEWS_FOLD;
    bars.push(dock::corner(ui, "##pose-views", host, Anchor::TopRight, || {
        let mut sent = None;
        if narrow {
            if let Some(_menu) = controls::menu(ui, "View", "pose-views-menu", "Turn the camera to a view, or frame the character") {
                for (i, a) in Angle::ALL.iter().enumerate() {
                    if controls::option_row(ui, keys::tip(a.label(), a.name()), false) {
                        sent = Some(i);
                    }
                }
                if controls::option_row(ui, keys::tip("Frame", "frame"), false) {
                    sent = Some(Angle::ALL.len());
                }
            }
        } else {
            for (i, a) in Angle::ALL.iter().enumerate() {
                if controls::ghost(ui, a.label(), &format!("pose-angle-{}", a.name())) {
                    sent = Some(i);
                }
                ui.set_item_tooltip(keys::tip(&format!("{} view", a.label()), a.name()));
                ui.same_line();
            }
            if controls::ghost(ui, "Frame", "pose-frame") {
                sent = Some(Angle::ALL.len());
            }
            ui.set_item_tooltip(keys::tip("Frame the character", "frame"));
        }
        match sent {
            Some(i) if i < Angle::ALL.len() => app.pose.view.turn_to(Angle::ALL[i]),
            Some(_) => app.pose.view.frame(bounds),
            None => {}
        }
    }));
    // While the Level background's level loads, a 2 pt activity line along
    // the stage's top, the card and the chip saying which.
    let level_loading = st.level_line.clone().filter(|l| l.starts_with("Loading"));
    if level_loading.is_some() {
        ui.get_window_draw_list().add_rect([host[0], host[1]], [host[0] + host[2], host[1] + 2.0], theme::ACTIVITY).filled(true).build();
    }
    // An empty corner bar would draw as a bare strip: with no chip to show
    // there is none, and the key map stands on the corner itself.
    let pins = app.pose.pins.len();
    let quiet = (matches!(&st.notice, Notice::None) || matches!(&st.notice, Notice::Game(gaps) if gaps.is_empty())) && level_loading.is_none();
    let chips = if quiet && pins == 0 {
        [host[0] + dock::CORNER_INSET, host[1] + host[3] - dock::CORNER_INSET, 0.0, 0.0]
    } else {
        dock::corner(ui, "##pose-chips", host, Anchor::BottomLeft, || {
        let mut first = true;
        let mut next = |ui: &Ui| {
            if !std::mem::take(&mut first) {
                ui.same_line();
            }
        };
        if let Some(line) = &level_loading {
            next(ui);
            controls::count_badge(ui, Mark::Font(icon::MAP), line);
            ui.set_item_tooltip("The level loads off the stage's thread; the character stands over the clear until it is in");
        }
        match &st.notice {
            Notice::None => {}
            Notice::Game(gaps) if gaps.is_empty() => {}
            Notice::Game(gaps) => {
                next(ui);
                let n = gaps.len();
                controls::count_badge(ui, Mark::Font(icon::ALERT_TRIANGLE), &format!("{n} {} not as in game", if n == 1 { "part" } else { "parts" }));
                crate::ui::controls::tooltip_data(ui, &gaps);
            }
            Notice::Loading => {
                next(ui);
                controls::count_badge(ui, Mark::Font(icon::ALERT_TRIANGLE), "Preview quality while the game's renderer loads");
                ui.set_item_tooltip("The game's renderer is loading the character and its shaders; the preview stands in");
            }
            Notice::Preview(why) => {
                next(ui);
                controls::count_badge(ui, Mark::Font(icon::ALERT_TRIANGLE), "Shown in preview quality");
                ui.set_item_tooltip(format!("Shown in preview quality: {why}"));
                ui.same_line();
                if theme::button(ui, "Try again##pose-renderer-retry", ButtonKind::Secondary) {
                    st.game.retry();
                    st.notice = Notice::None;
                    st.drawn = None;
                }
            }
        }
        if pins > 0 {
            next(ui);
            controls::count_badge(ui, Mark::Drawn(theme::tool_glyph::ToolGlyph::Pin), &format!("{pins} pinned"));
            ui.set_item_tooltip("Pinned hands and feet stay where they are while the body moves (P)");
        }
        })
    };
    bars.push(chips);
    let help = dock::corner(ui, "##pose-help", host, Anchor::BottomRight, || {
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(icon::COMMAND), "pose-keymap", keys::tip("Keys and mouse", "keys")).on(st.keymap)) {
            st.keymap = !st.keymap;
        }
    });
    bars.push(help);
    st.keymap_at = None;
    if st.keymap {
        // Over the half of the stage the selected bone is not in, above
        // that corner's bar, so the bone and its gizmo stay in sight.
        let left = picked.is_some_and(|p| p[0] > host[0] + host[2] * 0.5);
        let (anchor, under) = if left { (Anchor::BottomLeft, chips) } else { (Anchor::BottomRight, help) };
        let mut closed = false;
        let map = dock::corner_at(ui, "##pose-keymap", host, anchor, [dock::CORNER_INSET, dock::CORNER_INSET + under[3] + 4.0], || closed = key_map(ui, host));
        if closed {
            st.keymap = false;
        } else {
            st.keymap_at = Some(map);
            bars.push(map);
        }
    }
    bars
}

/// The key map's padding round its title and rows.
const MAP_PAD: [f32; 2] = [10.0, 8.0];

/// The key map: its title and how to close it (the close button, Esc or
/// ?), then every key of `keys::POSE` and the mouse, two columns where
/// the stage is wide enough, [`MAP_PAD`] in from its edge. Whether the
/// close button was pressed.
fn key_map(ui: &Ui, host: [f32; 4]) -> bool {
    let rows: Vec<(String, &str)> = keys::POSE
        .iter()
        .map(|k| (crate::ui::tags::keys::platform(k.keys), k.words))
        .chain(keys::MOUSE.iter().map(|(k, w)| ((*k).to_owned(), *w)))
        .collect();
    let cap_w = rows.iter().map(|(k, _)| ui.calc_text_size(k)[0]).fold(0.0f32, f32::max) + 12.0;
    let words_w = rows.iter().map(|(_, w)| ui.calc_text_size(w)[0]).fold(0.0f32, f32::max);
    let col_w = cap_w + words_w + 16.0;
    let two = host[2] - 2.0 * dock::CORNER_INSET - 2.0 * MAP_PAD[0] - 16.0 >= 2.0 * col_w;
    let per = if two { rows.len().div_ceil(2) } else { rows.len() };
    let line = ui.text_line_height_with_spacing();
    let room = (host[3] - 140.0).max(line * 4.0);
    let height = (per as f32 * line).min(room);
    let width = if two { 2.0 * col_w } else { col_w };
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + MAP_PAD[0], y + MAP_PAD[1]]);
    let mut closed = false;
    ui.group(|| {
        let close = theme::control_h();
        ui.align_text_to_frame_padding();
        {
            let _bold = theme::push_bold(ui);
            ui.text("Keys and mouse");
        }
        let hint = "Esc or ? closes";
        let hint_w = ui.calc_text_size(hint)[0];
        ui.same_line_with_pos(width - close - 6.0 - hint_w);
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::FAINT, hint);
        ui.same_line_with_pos(width - close);
        closed = theme::icon_button(ui, icon::CLOSE, "pose-keymap-close", "Close the key map (Esc or ?)", false);
        theme::fixed_pane(ui, "##pose-keymap-rows", [width, height], || {
            let x0 = ui.cursor_pos()[0];
            let y0 = ui.cursor_pos()[1];
            for (i, (cap, words)) in rows.iter().enumerate() {
                let (col, row) = if two { (i / per, i % per) } else { (0, i) };
                let x = x0 + col as f32 * col_w;
                let w = ui.calc_text_size(cap)[0];
                ui.set_cursor_pos([x + cap_w - 12.0 - w, y0 + row as f32 * line]);
                ui.text_colored(theme::DIM, cap);
                ui.same_line_with_pos(x + cap_w);
                ui.text(words);
            }
        });
    });
    // The padding right of and under the rows.
    let end = ui.item_rect_max();
    ui.set_cursor_screen_pos([x, end[1]]);
    ui.dummy([end[0] - x + MAP_PAD[0], MAP_PAD[1] - 4.0]);
    closed
}

/// The stage's mouse: the wheel zooms toward the pointer, a left drag on
/// nothing orbits (with Space or Shift it pans, with Alt it turns the key
/// light), a right or middle drag pans; a click picks the bone under the
/// pointer (Alt cycles through the bones under it) or, on nothing,
/// deselects; a double-click frames the bone or the character.
fn mouse(ui: &Ui, app: &mut App, st: &mut PoseUi, seen: &Seen, points: &[Option<[f32; 2]>], on_picture: bool, bounds: Option<([f32; 3], [f32; 3])>) {
    let io = ui.io();
    let pointer = io.mouse_pos();
    let [dx, dy] = io.mouse_delta();
    let face = match &st.picture {
        Some((_, Ok(f))) => f.clone(),
        _ => return,
    };
    let under = if on_picture { bones_under(&face, points, pointer) } else { Vec::new() };
    st.hover = if st.press.is_some_and(|p| p.1) { None } else { under.first().copied() };
    if on_picture {
        if let Some(h) = st.hover
            && st.drag.is_none()
        {
            ui.tooltip_text(app.pose_bone_name(h));
        }
        if ui.is_mouse_double_clicked(MouseButton::Left) {
            match under.first() {
                Some(&b) => {
                    app.pose.selected = Some(b);
                    if let Some(p) = bone_at(&face, b) {
                        app.pose.view.frame_on(p, BONE_FRAME);
                    }
                }
                None => app.pose.view.frame(bounds),
            }
            st.press = None;
            return;
        }
        if ui.is_mouse_clicked(MouseButton::Left) {
            st.press = Some((pointer, false));
        }
        let wheel = io.mouse_wheel();
        if wheel != 0.0 {
            let centre = [seen.origin[0] + seen.size[0] * 0.5, seen.origin[1] + seen.size[1] * 0.5];
            let offset = [pointer[0] - centre[0], pointer[1] - centre[1]];
            app.pose.view.zoom_toward(&seen.camera, 0.88f32.powf(wheel), offset, seen.size[1]);
        }
        let panning = ui.is_mouse_down(MouseButton::Right) || ui.is_mouse_down(MouseButton::Middle);
        if panning && (dx != 0.0 || dy != 0.0) {
            app.pose.view.pan_by(&seen.camera, dx, dy, seen.size[1]);
        }
    }
    let Some((from, dragged)) = st.press else {
        return;
    };
    if ui.is_mouse_down(MouseButton::Left) {
        let moved = (pointer[0] - from[0]).abs() > SLACK || (pointer[1] - from[1]).abs() > SLACK;
        if moved || dragged {
            st.press = Some((from, true));
            if dx != 0.0 || dy != 0.0 {
                if io.key_alt() {
                    // Alt-drag turns the key light: across is round, up and
                    // down is its height.
                    let key = &mut app.pose.light.rig.key;
                    key.yaw = (key.yaw + dx * KEY_TURN).rem_euclid(360.0);
                    key.pitch = (key.pitch - dy * KEY_TURN).clamp(-90.0, 90.0);
                } else if io.key_shift() || ui.is_key_down(Key::Space) {
                    app.pose.view.pan_by(&seen.camera, dx, dy, seen.size[1]);
                } else {
                    app.pose.view.orbit(dx, dy);
                }
            }
        }
        return;
    }
    st.press = None;
    if dragged {
        return;
    }
    let under = bones_under(&face, points, from);
    let pick = if io.key_alt() {
        // Alt-click: the next bone under the pointer after the selected one.
        match app.pose.selected.and_then(|s| under.iter().position(|&b| b == s)) {
            Some(k) => under.get((k + 1) % under.len().max(1)).copied(),
            None => under.first().copied(),
        }
    } else {
        under.first().copied()
    };
    app.pose.selected = pick;
}

/// The page's keys on the stage (`keys::POSE`).
fn stage_keys(ui: &Ui, app: &mut App, st: &mut PoseUi, face: &FacePose, bounds: Option<([f32; 3], [f32; 3])>) {
    let io = ui.io();
    let (shift, alt) = (io.key_shift(), io.key_alt());
    for (key, tool) in [(Key::E, Tool::Rotate), (Key::W, Tool::Move), (Key::Q, Tool::Look)] {
        if stage_key(ui, key) {
            app.pose.tool = tool;
        }
    }
    if stage_key(ui, Key::X) {
        app.pose.space = if app.pose.space == Space::Local { Space::World } else { Space::Local };
    }
    if stage_key(ui, Key::H) {
        app.pose.bones_hidden = !app.pose.bones_hidden;
    }
    if stage_key(ui, Key::L) {
        app.pose.light.step(shift);
    }
    if stage_key(ui, Key::F) {
        match (shift, app.pose.selected.and_then(|b| bone_at(face, b))) {
            (true, Some(p)) => app.pose.view.frame_on(p, BONE_FRAME),
            _ => app.pose.view.frame(bounds),
        }
    }
    for (key, angle) in [(Key::Key1, Angle::Front), (Key::Key2, Angle::Side), (Key::Key3, Angle::ThreeQuarter), (Key::Key4, Angle::Back)] {
        if stage_key(ui, key) {
            app.pose.view.turn_to(angle);
        }
    }
    if stage_key(ui, Key::Key0) {
        app.pose.view.reset();
    }
    if stage_key(ui, Key::Equal) {
        app.pose.view.zoom_by(0.85);
    }
    if stage_key(ui, Key::Minus) {
        app.pose.view.zoom_by(1.0 / 0.85);
    }
    if stage_key(ui, Key::Slash) && shift {
        st.keymap = !st.keymap;
    }
    if stage_key(ui, Key::Escape) {
        if st.keymap {
            st.keymap = false;
        } else {
            app.pose.selected = None;
        }
    }
    for (key, step) in [
        (Key::LeftBracket, pose::Step::Parent),
        (Key::RightBracket, pose::Step::Child),
        (Key::UpArrow, pose::Step::Previous),
        (Key::DownArrow, pose::Step::Next),
        (Key::Tab, pose::Step::Opposite),
    ] {
        if stage_key(ui, key) {
            let _ = app.pose_select_step(step);
        }
    }
    let Some(node) = app.pose.selected else {
        return;
    };
    if stage_key(ui, Key::P) {
        let on = !app.pose.pins.iter().any(|p| p.end == node);
        let name = app.pose_bone_name(node);
        let r = app.pose_pin(node, on).map(|on| if on { format!("{name} is pinned") } else { format!("{name} is free") }).map_err(|e| e.to_string());
        said(app, r);
    }
    if stage_key(ui, Key::R) && alt {
        if shift {
            reset_pose(app);
        } else {
            reset_bone(app, node);
        }
    }
    if stage_key(ui, Key::M) {
        if shift {
            mirror_pose(app);
        } else {
            mirror_bone(app, node);
        }
    }
    let step = if shift { 10.0 } else { 1.0 };
    for (key, axis, sign) in [(Key::LeftArrow, 2, 1.0), (Key::RightArrow, 2, -1.0), (Key::UpArrow, 1, 1.0), (Key::DownArrow, 1, -1.0)] {
        if stage_cmd_key(ui, key) {
            let name = app.pose_bone_name(node);
            if let Err(e) = app.pose_nudge(node, axis, sign * step) {
                app.pose.said = Some(Err(e.to_string()));
            } else {
                app.pose.said = Some(Ok(format!("Nudged {name} {}\u{b0}", sign * step)));
            }
        }
    }
}
