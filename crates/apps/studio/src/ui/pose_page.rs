//! The Pose page (docs/apps/studio/pose-studio.md): a full-width page of
//! the strip. Across the top the page's name, the character, **Choose
//! character...** (a grouped, searchable dialog of the map's posable
//! objects), Undo, Redo, Reset pose and Mirror pose. Under it three
//! columns: the bones (the Animation window's skeleton tree, reused) and
//! the presets; the stage, the posed character drawn by the native preview
//! with its bones over it and a gizmo on the selected one; and the selected
//! bone's dials, the face (mouth and lip sync) and the stage's look.
//!
//! Every control calls `app::pose` (the same functions `pose.*` calls), or
//! keys the pose document directly through the animation editor's own
//! keying, a drag being one undo step however long.
//!
//! The camera orbits on a left drag of the stage (a click picks the bone
//! under the pointer), pans on a middle or Shift drag and a two-finger
//! scroll (the wheel's x and y), zooms on a pinch (Ctrl or Cmd with the
//! wheel) and `=`/`-`; F frames the pose; it eases toward where it is sent.

use std::sync::Arc;

use anim_edit::{Gesture, angles_to_rotation, rotation_to_angles};
use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use map::{FourCC, TagId};
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview;
use tags::anim_keys::Kind;

use super::anim::skeleton::Skeleton;
use super::controls::{self, Dial, ViewState};
use crate::app::App;
use crate::app::anim::{AnimError, Drive, FacePose, node_label, parent_of};
use crate::app::pose::{self, Angle, Backdrop, Light, View};
use crate::app::pose_catalog;
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::viewport::Gpu;

/// The bones' and the inspector's columns.
const LEFT_W: f32 = 240.0;
const RIGHT_W: f32 = 300.0;
const CHARACTERS: &str = "Characters###pose-characters";
const SOUNDS: &str = "Sounds###pose-sounds";
/// How far the pointer moves before a press on the stage is a drag.
const SLACK: f32 = 3.0;
/// How fast the camera closes on where it is sent, per second.
const EASE: f32 = 14.0;
/// Pixels a unit of the wheel pans.
const WHEEL_PAN: f32 = 18.0;

/// The stage's renderer: the native preview's resident portrait (no mesh
/// upload per frame) and its texture, registered with the UI renderer.
struct Stage {
    portrait: preview::Portrait,
    id: ExternalTextureId,
    piece: Arc<preview::Piece>,
    size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PictureKey {
    doc: u64,
    object: TagId,
    revision: u64,
    weight: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    key: PictureKey,
    view: View,
    size: [u32; 2],
    backdrop: Backdrop,
    light: Light,
}

pub struct PoseUi {
    stage: Option<Stage>,
    picture: Option<(PictureKey, Result<FacePose, AnimError>)>,
    drawn: Option<Drawn>,
    /// Where the camera is: easing toward `app.pose.view`.
    shown: Option<View>,
    skeleton: Skeleton,
    preset_name: String,
    /// A dial or bar being dragged: one undo step for the whole drag.
    dial: Option<(Gesture, usize)>,
    gizmo: Option<Gesture>,
    /// What the gizmo moves: rotation or translation.
    channel: Kind,
    /// Whether the Face card is open.
    face_open: bool,
    /// A left press on the stage: where, and whether it became a drag.
    press: Option<([f32; 2], bool)>,
}

impl Default for PoseUi {
    fn default() -> Self {
        Self {
            stage: None,
            picture: None,
            drawn: None,
            shown: None,
            skeleton: Skeleton::default(),
            preset_name: String::new(),
            dial: None,
            gizmo: None,
            channel: Kind::Rotation,
            face_open: true,
            press: None,
        }
    }
}

impl PoseUi {
    fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(stage) = self.stage.take() {
            let _ = gpu.renderer.unregister_external_texture(stage.id);
        }
        self.drawn = None;
        self.picture = None;
    }
}

fn said(app: &mut App, r: Result<String, String>) {
    app.pose.said = Some(r);
}

/// The page.
pub(super) fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi) {
    head(ui, app);
    characters_dialog(ui, app);
    sounds_dialog(ui, app);
    let Some(c) = app.pose.character.clone() else {
        st.clear(gpu);
        // No character yet: every map's characters in the body, searchable,
        // with no map to open first.
        if app.source().is_none() {
            controls::view_state_marked(
                ui,
                ViewState::NoSource,
                icon::RUN,
                "No disc or maps folder",
                "The Pose page lists the characters of every map of a disc or maps folder: open one from Home",
                None,
            );
            return;
        }
        let mut query = std::mem::take(&mut app.pose.characters.query);
        let mut picked = None;
        controls::card_filling(ui, "##pose-choose-card", controls::CardHead::new("Choose a character"), || {
            let width = ui.content_region_avail()[0];
            theme::search(ui, "pose-body-search", "Search every map's characters", &mut query, width);
            picked = catalog_list(ui, app, &query, 0.0, "pose-body");
        });
        app.pose.characters.query = query;
        if let Some((map, object)) = picked {
            pick(app, &map, object);
        }
        return;
    };
    if let Err(e) = app.anim_doc_tag(c.doc) {
        st.clear(gpu);
        controls::view_state_marked(ui, ViewState::Stale, icon::RUN, "The character is on another map", &e.to_string(), None);
        return;
    }
    let avail = ui.content_region_avail();
    let gap = ui.clone_style().item_spacing()[0];
    let h = avail[1].max(120.0);
    let mid_w = (avail[0] - LEFT_W - RIGHT_W - 2.0 * gap).max(160.0);
    theme::inset_pane(ui, "##pose-bones", [LEFT_W, h], || bones(ui, app, st, &c));
    ui.same_line();
    theme::fixed_pane(ui, "##pose-stage", [mid_w, h], || stage(ui, app, gpu, st, &c));
    ui.same_line();
    theme::inset_pane(ui, "##pose-inspect", [0.0, h], || inspect(ui, app, st, &c));
    if !ui.is_mouse_down(MouseButton::Left) {
        st.dial = None;
    }
}

/// The page's head (`controls::page_head`): the mark, **Pose**, the
/// character as its subtitle, and the pose's commands; then the last
/// message as the body's stat line. Undo and Redo are the app's (Cmd+Z,
/// Edit > Undo: `EditOwner::Pose`), so the head has none.
fn head(ui: &Ui, app: &mut App) {
    use controls::drawer::Act;
    let name = app.pose.character.as_ref().map(|c| c.name.clone());
    let mut acts = vec![Act::button("Choose character...", "pose-choose", ButtonKind::Secondary)
        .tip("Pick a character of the map the Tags tool shows")];
    if app.pose.character.is_some() {
        acts.push(Act::button("Reset pose", "pose-reset-all", ButtonKind::Secondary)
            .tip("Every bone back to the model's rest pose, one step"));
        acts.push(Act::button("Mirror pose", "pose-mirror-all", ButtonKind::Secondary)
            .tip("Swap the pose left for right across the character's middle"));
    }
    let right = controls::page_head::acts_width(ui, &acts);
    let mut band = controls::page_head(ui, (icon::RUN, theme::DIM), "Pose", name.as_deref().unwrap_or("No character"), right);
    let clicked = band.acts(&acts);
    band.end();
    match clicked {
        Some(0) => app.pose_open_picker(),
        Some(1) => {
            let r = app.pose_reset(None).map(|n| format!("Back to rest: {n} keys removed")).map_err(|e| e.to_string());
            said(app, r);
        }
        Some(2) => {
            let r = app.pose_mirror(None).map(|b| format!("Mirrored: {} bones", b.len())).map_err(|e| e.to_string());
            said(app, r);
        }
        _ => {}
    }
    if let Some(s) = &app.pose.said {
        let (text, colour) = match s {
            Ok(t) => (t.clone(), theme::DIM),
            Err(t) => (t.clone(), theme::ERROR),
        };
        controls::stat_line(ui, &[(text, colour)]);
    }
}

/// Every map's posable objects, a group per map (the one shown first),
/// each by kind and name; the one on the page is marked. While maps are
/// still read a progress line heads the list. The pick, if one was made.
fn catalog_list(ui: &Ui, app: &mut App, query: &str, height: f32, id: &str) -> Option<(String, TagId)> {
    let first = app.shown_map_name().map(str::to_owned);
    let on = app.pose.character.as_ref().map(|c| (first.clone(), c.object));
    let cat = app.pose_catalog();
    let (reading, read, total) = (cat.reading(), cat.maps.len(), cat.total);
    let groups = pose_catalog::by_map(&cat.maps, query, first.as_deref());
    if reading {
        crate::ui::states::loading_step(ui, &format!("Reading the maps' characters: {read} of {total}"));
    }
    if groups.is_empty() && !reading {
        crate::ui::states::empty(
            ui,
            if query.trim().is_empty() {
                "No map of the source has an object whose model has a skeleton and an animation graph"
            } else {
                "No character matches"
            },
        );
        return None;
    }
    let mut picked = None;
    // A height of 0 fills what is left of the window.
    let size = if height > 0.0 { [0.0, height.max(80.0)] } else { [0.0, 0.0] };
    theme::fixed_pane(ui, &format!("##{id}-list"), size, || {
        let inner = ui.content_region_avail()[0];
        for g in &groups {
            theme::list_caption(ui, g.map);
            for r in &g.rows {
                let mut four = [b' '; 4];
                for (o, b) in four.iter_mut().zip(r.group.bytes()) {
                    *o = b;
                }
                let (glyph, colour) = theme::type_glyph::tag(FourCC(four));
                let short = r.name.rsplit(['\\', '/']).next().unwrap_or(&r.name);
                let current = on.as_ref().is_some_and(|(m, o)| {
                    *o == r.object && m.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(g.map))
                });
                let item = controls::MenuItem::new((), format!("{id}-{}-{:x}", g.map, r.object.0), glyph, short, r.name.clone())
                    .colour(colour)
                    .current(current);
                if controls::rich_row(ui, &item, inner) {
                    picked = Some((g.map.to_owned(), r.object));
                }
            }
        }
    });
    picked
}

/// Put a picked character on the page and say how it went.
fn pick(app: &mut App, map: &str, object: TagId) {
    let r = app.pose_pick(map, object).map(|c| format!("{} is on the page", c.name)).map_err(|e| e.to_string());
    said(app, r);
}

/// The picker: a search, then every map's posable objects by map
/// ([`catalog_list`]). A pick opens it.
fn characters_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.pose.characters.open;
    let mut query = std::mem::take(&mut app.pose.characters.query);
    let mut picked = None;
    controls::dialog(ui, CHARACTERS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-character-search", "Search characters", &mut query, width);
        let height = (ui.content_region_avail()[1] - theme::control_h() - 8.0).max(160.0);
        picked = catalog_list(ui, app, &query, height, "pose-character");
        controls::ghost(ui, "Close", "pose-character-close")
    });
    app.pose.characters.open = want;
    app.pose.characters.query = query;
    if let Some((map, object)) = picked {
        app.pose.characters.open = false;
        pick(app, &map, object);
    }
}

/// The lip-sync sound's picker: the map's sounds by folder.
fn sounds_dialog(ui: &Ui, app: &mut App) {
    let picker = &mut app.pose.sounds;
    let mut want = picker.open;
    let mut query = std::mem::take(&mut picker.query);
    let rows = picker.rows.take();
    let on = app.pose.mouth.sound.as_ref().map(|s| s.0);
    let mut picked = None;
    controls::dialog(ui, SOUNDS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-sound-search", "Search sounds", &mut query, width);
        let rows = match &rows {
            Some(Ok(rows)) => rows.as_slice(),
            Some(Err(why)) => {
                crate::ui::states::empty(ui, why);
                return controls::ghost(ui, "Close", "pose-sound-close");
            }
            None => &[],
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let shown: Vec<&(TagId, String)> =
            rows.iter().filter(|(_, n)| words.iter().all(|w| n.to_lowercase().contains(w.as_str()))).collect();
        if shown.is_empty() {
            crate::ui::states::empty(ui, if rows.is_empty() { "This map has no sounds" } else { "No sound matches" });
        }
        let folder = |n: &str| n.rsplit_once(['\\', '/']).map_or(String::new(), |(f, _)| f.to_owned());
        let mut count = shown.len();
        count += shown.windows(2).filter(|w| folder(&w[0].1) != folder(&w[1].1)).count() + 1;
        theme::bounded_list(ui, "##pose-sound-list", width, 38.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            let mut last: Option<String> = None;
            for (id, name) in &shown {
                let f = folder(name);
                if last.as_deref() != Some(f.as_str()) {
                    theme::list_caption(ui, if f.is_empty() { "Sounds" } else { &f });
                    last = Some(f);
                }
                let short = name.rsplit(['\\', '/']).next().unwrap_or(name);
                let item = controls::MenuItem::new((), format!("pose-sound-{:x}", id.0), icon::SOUND, short, name.clone())
                    .current(on == Some(*id));
                if controls::rich_row(ui, &item, inner) {
                    picked = Some(*id);
                }
            }
        });
        controls::ghost(ui, "Close", "pose-sound-close")
    });
    let picker = &mut app.pose.sounds;
    picker.open = want;
    picker.query = query;
    picker.rows = rows;
    if let Some(sound) = picked {
        app.pose.sounds.open = false;
        let r = app.pose_lipsync(sound, 0).map(|w| match w {
            Some(_) => "The mouth follows the sound's lip-sync curve".to_owned(),
            None => "The sound has no lip-sync curve: the mouth stays closed".to_owned(),
        });
        said(app, r);
    }
}

/// The bones (the skeleton tree, searchable and foldable) and the presets,
/// a card each (`controls::card`); the presets take the column's foot.
fn bones(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    let Ok(doc) = app.anim_doc(c.doc) else {
        return;
    };
    let rows = st.skeleton.rows(doc);
    let selected = app.pose.selected.unwrap_or(usize::MAX);
    let tree_h = (ui.content_region_avail()[1] * 0.5).max(160.0);
    let mut picked = None;
    controls::card(ui, "##pose-bones-card", controls::CardHead::new("Bones").count(doc.nodes().len()), || {
        theme::fixed_pane(ui, "##pose-skeleton", [0.0, tree_h], || {
            picked = st.skeleton.panel(ui, doc, &rows, selected);
        });
    });
    if let Some(n) = picked {
        app.pose.selected = Some(n);
    }
    let saved = app.pose_presets().map_or(0, <[_]>::len);
    let mut head = controls::CardHead::new("Presets");
    if saved > 0 {
        head = head.count(saved);
    }
    controls::card_filling(ui, "##pose-presets-card", head, || presets(ui, app, st));
}

/// A name and **Save**, then a row per preset that applies it.
fn presets(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let width = ui.content_region_avail()[0];
    let save_w = theme::action_width(ui, "Save", theme::ButtonKind::Secondary);
    ui.set_next_item_width((width - save_w - ui.clone_style().item_spacing()[0]).max(60.0));
    ui.input_text("##pose-preset-name", &mut st.preset_name).hint("Name this pose").build();
    ui.same_line();
    let off = st.preset_name.trim().is_empty().then_some("Name the preset first");
    if controls::action_off(ui, "Save", "pose-preset-save", off) {
        let name = st.preset_name.clone();
        let r = app.pose_preset_save(&name).map(|p| format!("Saved {}: {} bones", p.name, p.nodes.len()));
        said(app, r);
    }
    ui.set_item_tooltip("Keep the posed bones as a preset, by bone name, for any character");
    let list = match app.pose_presets() {
        Ok(list) => list.to_vec(),
        Err(why) => {
            crate::ui::states::empty(ui, &why);
            return;
        }
    };
    if list.is_empty() {
        crate::ui::states::empty(ui, "No presets yet: pose the character and save one");
        return;
    }
    let mut apply = None;
    theme::fixed_pane(ui, "##pose-presets", [0.0, 0.0], || {
        let inner = ui.content_region_avail()[0];
        for p in &list {
            let item = controls::MenuItem::new((), format!("pose-preset-{}", p.name), icon::RUN, p.name.clone(), format!("{} bones · made on {}", p.nodes.len(), p.from));
            if controls::rich_row(ui, &item, inner) {
                apply = Some(p.name.clone());
            }
        }
    });
    if let Some(name) = apply {
        let r = app.pose_preset_apply(&name).map(|(n, missing)| {
            if missing.is_empty() {
                format!("Applied {name}: {n} bones")
            } else {
                format!("Applied {name}: {n} bones; this skeleton lacks {}", missing.join(", "))
            }
        });
        said(app, r);
    }
}

/// The stage: the angle buttons, the picture with the bones over it and a
/// gizmo on the selected bone, the camera's mouse and keys.
fn stage(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character) {
    for a in Angle::ALL {
        if controls::ghost(ui, a.label(), &format!("pose-angle-{}", a.name())) {
            app.pose.view.turn_to(a);
        }
        ui.same_line();
    }
    let frame = controls::ghost(ui, "Frame", "pose-frame");
    ui.set_item_tooltip("Frame the pose (F)");
    ui.same_line();
    let on = usize::from(st.channel == Kind::Translation);
    if let Some(i) = controls::segmented(ui, &["Rotate", "Move"], "pose-gizmo-mode", on) {
        st.channel = if i == 1 { Kind::Translation } else { Kind::Rotation };
    }
    ui.set_item_tooltip("What the gizmo on the selected bone does");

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
            crate::ui::states::failed(ui, "The pose could not be drawn", e.to_string());
            return;
        }
    };
    let Some(model) = &face.pose.model else {
        for note in &face.pose.notes {
            ui.text_disabled(note);
        }
        return;
    };
    let avail = ui.content_region_avail();
    let view_size = [avail[0].max(32.0), avail[1].max(32.0)];
    let scale = ui.io().display_framebuffer_scale();
    let size = [
        (view_size[0] * scale[0]).round().max(1.0) as u32,
        (view_size[1] * scale[1]).round().max(1.0) as u32,
    ];
    if frame || stage_key(ui, Key::F) {
        app.pose.view.frame(model.bounds);
    }
    if stage_key(ui, Key::Equal) {
        app.pose.view.zoom_by(0.85);
    }
    if stage_key(ui, Key::Minus) {
        app.pose.view.zoom_by(1.0 / 0.85);
    }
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
                crate::ui::states::failed(ui, "The stage could not be shown", "the GPU gave the stage no texture");
                return;
            }
        }
        st.drawn = None;
    }
    let drawn = Drawn { key, view: shown, size, backdrop: app.pose.backdrop, light: app.pose.light };
    let stage = st.stage.as_mut().expect("made above");
    if st.drawn != Some(drawn) {
        let key_light = app.pose.light.key(&camera);
        stage.portrait.render(gpu.device, gpu.queue, &model.nodes, model.sphere, &camera, key_light, app.pose.backdrop.colour());
        st.drawn = Some(drawn);
    }
    ui.image(stage.id.texture_id(), view_size);
    let hovered = ui.is_item_hovered();
    let origin = ui.item_rect_min();
    let positions = bone_points(ui, &face, &camera, origin, view_size, app.pose.selected);
    let over = gizmo(ui, app, st, c, &face, &camera, origin, view_size);
    mouse(ui, app, st, &camera, &positions, hovered && !over, view_size);
}

/// A key pressed while the stage's window has the pointer and no field
/// has the keys.
fn stage_key(ui: &Ui, key: Key) -> bool {
    let io = ui.io();
    !io.want_text_input()
        && !io.key_ctrl()
        && !io.key_super()
        && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
        && ui.is_key_pressed(key)
}

/// Each bone's point on the stage (`None` off it), drawn: a line to its
/// parent and a dot, the selected one bright.
fn bone_points(
    ui: &Ui,
    face: &FacePose,
    camera: &Camera,
    origin: [f32; 2],
    size: [f32; 2],
    selected: Option<usize>,
) -> Vec<Option<[f32; 2]>> {
    let aspect = size[0] / size[1];
    let nodes = &face.pose.nodes;
    let points: Vec<Option<[f32; 2]>> = nodes
        .iter()
        .map(|node| {
            let [x, y, z, _] = node.world?[3];
            let [u, v] = camera.project([x, y, z], aspect)?;
            ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([origin[0] + size[0] * u, origin[1] + size[1] * v])
        })
        .collect();
    let dl = ui.get_window_draw_list();
    for (i, point) in points.iter().enumerate() {
        let Some([x, y]) = *point else { continue };
        if let Ok(parent) = usize::try_from(nodes[i].parent)
            && let Some(Some(p)) = points.get(parent)
        {
            dl.add_line(*p, [x, y], theme::ACCENT).build();
        }
        let (r, colour) = if selected == Some(i) { (3.5, theme::WIDGET_FOCUS) } else { (2.0, theme::DIM) };
        dl.add_rect([x - r, y - r], [x + r, y + r], colour).filled(true).build();
    }
    points
}

/// The gizmo on the selected bone: a drag keys its rotation or translation
/// (as the page's channel says), one undo step. Whether the pointer is on
/// it.
#[allow(clippy::too_many_arguments)]
fn gizmo(
    ui: &Ui,
    app: &mut App,
    st: &mut PoseUi,
    c: &pose::Character,
    face: &FacePose,
    camera: &Camera,
    origin: [f32; 2],
    size: [f32; 2],
) -> bool {
    let Some(node) = app.pose.selected else {
        return false;
    };
    let Some(world) = face.pose.nodes.get(node).and_then(|n| n.world) else {
        return false;
    };
    let g = ui.guizmo();
    let _id = g.push_id_str("pose-gizmo");
    g.set_drawlist_window();
    g.set_rect(origin[0], origin[1], size[0], size[1]);
    g.set_orthographic(false);
    let aspect = size[0] / size[1];
    let view = geometry::flat(&camera.view());
    let projection = geometry::flat(&camera.proj(aspect));
    let op = if st.channel == Kind::Translation { Operation::TRANSLATE } else { Operation::ROTATE };
    let mut matrix = geometry::flat(&world);
    let changed = g.manipulate_config(&view, &projection, &mut matrix).operation(op).mode(Mode::Local).build();
    let over = g.is_over() || g.is_using();
    let Ok(doc) = app.anim_doc_mut(c.doc) else {
        return over;
    };
    if (changed || g.is_using()) && st.gizmo.is_none() {
        st.gizmo = Some(doc.begin_gesture());
    }
    if changed {
        let parent = usize::try_from(face.pose.nodes[node].parent).ok().and_then(|p| face.pose.nodes.get(p)).and_then(|n| n.world);
        let before = doc.step_serial();
        let result = super::anim::parent_local(matrix, parent)
            .and_then(|local| super::anim::key_gizmo(doc, node, st.channel, 0, local, None, st.gizmo));
        let verb = if st.channel == Kind::Translation { "Move" } else { "Rotate" };
        app.pose_title(before, format!("{verb} {}", app.pose_bone_name(node)));
        if let Err(e) = result {
            app.pose.said = Some(Err(e));
        }
    }
    if !g.is_using() {
        st.gizmo = None;
    }
    over
}

/// The camera's mouse on the stage, and a click picking a bone.
fn mouse(ui: &Ui, app: &mut App, st: &mut PoseUi, camera: &Camera, points: &[Option<[f32; 2]>], hovered: bool, size: [f32; 2]) {
    let io = ui.io();
    let pointer = io.mouse_pos();
    let [dx, dy] = io.mouse_delta();
    let view = &mut app.pose.view;
    if hovered {
        if ui.is_mouse_clicked(MouseButton::Left) {
            st.press = Some((pointer, false));
        }
        let (wx, wy) = (io.mouse_wheel_h(), io.mouse_wheel());
        if wx != 0.0 || wy != 0.0 {
            if io.key_ctrl() || io.key_super() {
                view.zoom_by(0.92f32.powf(wy));
            } else {
                view.pan_by(camera, -wx * WHEEL_PAN, wy * WHEEL_PAN, size[1]);
            }
        }
        if ui.is_mouse_down(MouseButton::Right) && (dx != 0.0 || dy != 0.0) {
            view.orbit(dx, dy);
        }
        if ui.is_mouse_down(MouseButton::Middle) && (dx != 0.0 || dy != 0.0) {
            view.pan_by(camera, dx, dy, size[1]);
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
                if io.key_shift() {
                    view.pan_by(camera, dx, dy, size[1]);
                } else {
                    view.orbit(dx, dy);
                }
            }
        }
        return;
    }
    st.press = None;
    if !dragged {
        let nearest = points
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let p = (*p)?;
                let d = (from[0] - p[0]).powi(2) + (from[1] - p[1]).powi(2);
                (d <= 81.0).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = nearest {
            app.pose.selected = Some(i);
        }
    }
}

/// The selected bone's dials, the face and the stage's look, a card each
/// (`controls::card`).
fn inspect(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    use controls::drawer::Act;
    match app.pose.selected {
        None => {
            controls::card(ui, "##pose-bone-card", controls::CardHead::new("Bone"), || {
                crate::ui::states::empty(ui, "Pick a bone in the list or on the stage");
            });
        }
        Some(node) => {
            // The bone's name heads its card; Reset is the card's command.
            let title = app.pose_bone_name(node);
            let posed = app.pose_keyed(node).unwrap_or([false; 2]);
            let rest = (!posed[0] && !posed[1]).then_some("The bone is at rest");
            let acts = [Act::button("Reset", "pose-reset-bone", ButtonKind::Ghost).off(rest).tip("This bone back to the model's rest, one step")];
            let head = controls::CardHead::new(&title).acts(&acts);
            if controls::card(ui, "##pose-bone-card", head, || bone(ui, app, st, c, node)).is_some() {
                let r = app.pose_reset(Some(node)).map(|_| format!("{title} is back at rest")).map_err(|e| e.to_string());
                said(app, r);
            }
        }
    }
    let mut open = st.face_open;
    controls::card(ui, "##pose-face-card", controls::CardHead::new("Face").fold(&mut open), || face(ui, app, st));
    st.face_open = open;
    controls::card(ui, "##pose-stage-card", controls::CardHead::new("Stage"), || stage_look(ui, app));
}

/// The stage's backdrop and key light.
fn stage_look(ui: &Ui, app: &mut App) {
    let at = Backdrop::ALL.iter().position(|b| *b == app.pose.backdrop).unwrap_or(0);
    let labels: Vec<&str> = Backdrop::ALL.iter().map(|b| b.label()).collect();
    if let Some(i) = controls::segmented(ui, &labels, "pose-backdrop", at) {
        app.pose.backdrop = Backdrop::ALL[i];
    }
    ui.set_item_tooltip("What the character stands against");
    let at = Light::ALL.iter().position(|l| *l == app.pose.light).unwrap_or(0);
    let labels: Vec<&str> = Light::ALL.iter().map(|l| l.label()).collect();
    if let Some(i) = controls::segmented(ui, &labels, "pose-light", at) {
        app.pose.light = Light::ALL[i];
    }
    ui.set_item_tooltip("Where the key light comes from: over the camera, above, or behind for a rim");
}

fn bone(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character, node: usize) {
    let Ok(nodes) = app.pose_nodes().map(<[_]>::to_vec) else {
        return;
    };
    let other = pose::opposite(&nodes, node);
    if let Some(p) = parent_of(&nodes, node) {
        controls::readout(ui, &format!("under {}", node_label(&nodes, p)), None);
    }
    let Ok((rotation, translation)) = app.pose_local(node) else {
        return;
    };
    let posed = app.pose_keyed(node).unwrap_or([false; 2]);
    let mut angles = rotation_to_angles(rotation);
    let mut turned = false;
    for (k, name) in ["Yaw", "Pitch", "Roll"].iter().enumerate() {
        if k > 0 {
            ui.same_line();
        }
        let d = Dial { label: name, lo: -180.0, hi: 180.0, unit: "\u{b0}", decimals: 0, compass: false };
        turned |= controls::dial(ui, &format!("pose-turn-{k}"), &mut angles[k], d);
    }
    if !posed[0] {
        controls::readout(ui, "Rotation: the model's rest", None);
    }
    // The bars run a model's reach either side of the bone's rest.
    let reach = c.rest.iter().flat_map(|r| r.translation).fold(0.25f32, |a, v| a.max(v.abs() * 2.0));
    let rest = c.rest.get(node).map_or([0.0; 3], |r| r.translation);
    let mut moved = translation;
    let mut shifted = false;
    let width = ui.content_region_avail()[0];
    for (k, name) in ["X", "Y", "Z"].iter().enumerate() {
        let bar = ValueBar { label: name, lo: rest[k] - reach, hi: rest[k] + reach, decimals: 3, unit: "" };
        shifted |= theme::value_bar(ui, &format!("pose-move-{k}"), &mut moved[k], width, bar);
    }
    if turned || shifted {
        let gesture = match st.dial {
            Some((g, n)) if n == node => Some(g),
            _ => None,
        };
        if let Ok(doc) = app.anim_doc_mut(c.doc) {
            let gesture = gesture.unwrap_or_else(|| doc.begin_gesture());
            let before = doc.step_serial();
            st.dial = Some((gesture, node));
            let r = if turned {
                doc.set_key_during_gesture(node, Kind::Rotation, 0, angles_to_rotation(angles), None, Some(gesture))
            } else {
                let [x, y, z] = moved;
                doc.set_key_during_gesture(node, Kind::Translation, 0, [x, y, z, 0.0], None, Some(gesture))
            };
            let verb = if turned { "Rotate" } else { "Move" };
            app.pose_title(before, format!("{verb} {}", app.pose_bone_name(node)));
            if let Err(e) = r {
                app.pose.said = Some(Err(e));
            }
        }
    }
    let mirror = other.map(|o| format!("Mirror to {}", node_label(&nodes, o)));
    let label = mirror.as_deref().unwrap_or("Mirror");
    if controls::action_off(ui, label, "pose-mirror-bone", other.is_none().then_some("No bone on the other side")) {
        let r = app.pose_mirror(Some(node)).map(|_| "Mirrored onto the other side".to_owned()).map_err(|e| e.to_string());
        said(app, r);
    }
}

/// The mouth: what drives it, its weight by hand, and a sound's lip sync.
fn face(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let drive = st.picture.as_ref().and_then(|p| p.1.as_ref().ok()).map(|f| f.drive.clone());
    let line = match &drive {
        Some(Drive::Talk) | Some(Drive::Overlay) => "The mouth: the graph's talk overlay, as the game blends it".to_owned(),
        Some(Drive::Jaw(name)) => format!("The mouth: bone {name} turned (schematic, not the game's)"),
        Some(Drive::None) | None => "No talk overlay or jaw bone: the mouth does not move".to_owned(),
    };
    controls::note(ui, &line, None);
    let width = ui.content_region_avail()[0];
    let mut weight = app.pose.mouth.weight;
    let bar = ValueBar { label: "Mouth", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
    if theme::value_bar(ui, "pose-mouth", &mut weight, width, bar) {
        let _ = app.pose_mouth(weight.clamp(0.0, 1.0));
    }
    ui.set_item_tooltip("Open the mouth by hand: 0 closed, 1 open");
    if controls::action(ui, "Sound...", "pose-sound-choose") {
        app.pose.sounds.open = true;
        app.pose.sounds.rows = Some(Ok(app.pose_sounds()));
    }
    ui.set_item_tooltip("Drive the mouth from a sound's lip-sync curve");
    let Some((sound, name)) = app.pose.mouth.sound.clone() else {
        return;
    };
    ui.same_line();
    let short = name.rsplit(['\\', '/']).next().unwrap_or(&name).to_owned();
    controls::readout(ui, &short, None);
    let state = app.sound_state();
    let playing = state.playing && state.tag == Some(sound);
    if playing {
        let _ = app.pose_lipsync(sound, state.position_ms);
        crate::perf::keep_drawing("pose-lipsync");
    }
    let length_ms = app.pose.mouth.ticks.map(|t| t as u64 * 1000 / u64::from(tags::sound::MOUTH_HZ));
    if controls::action(ui, if playing { "Stop" } else { "Play" }, "pose-sound-play") {
        if playing {
            app.sound_stop();
        } else {
            let from = app.pose.mouth.at_ms;
            let from = if length_ms.is_some_and(|l| from + 50 >= l) { 0 } else { from };
            if let Err(e) = app.sound_play(sound, 0, 0, from) {
                app.pose.said = Some(Err(e.to_string()));
            }
        }
    }
    let Some(length) = length_ms.filter(|l| *l > 0) else {
        controls::note(ui, "No lip-sync curve: the mouth stays closed", None);
        return;
    };
    ui.same_line();
    let mut at = app.pose.mouth.at_ms as f32;
    let bar = ValueBar { label: "At", lo: 0.0, hi: length as f32, decimals: 0, unit: "ms" };
    if theme::value_bar(ui, "pose-sound-at", &mut at, ui.content_region_avail()[0], bar) {
        if playing {
            app.sound_stop();
        }
        let _ = app.pose_lipsync(sound, at.max(0.0) as u64);
    }
    ui.set_item_tooltip("Scrub the sound: the mouth takes the curve's weight there");
}
