//! The Animation window shares the app's documents and pose pipeline with
//! `anim.*`. The timeline, Curves tab, and viewport key the same channels.
//! Layout (docs/apps/studio/animation-editor.md): the clip picker and the
//! document's saved state; the transport; the skeleton (searchable,
//! foldable) beside the posed model; the pose inspector; the timeline,
//! whose rows are the skeleton's; the checks.

use anim_edit::{AnimDoc, Gesture};
use dear_imgui_rs::{FocusedFlags, Key, MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use map::TagId;
use scenario_edit::geometry::{self, Camera, Mat4};
use tags::anim_keys::{Kind, Tolerance};
use tags::anim_sample::{NodeDefault, hamilton};

use super::controls;
use crate::app::anim::{
    AnimError, AnimInfo, AnimRead, DraftPlacement, GraphKey, HZ, PoseAnswer, PoseModel, PoseNode, RetargetOptions,
    Transport,
};
use crate::app::{App, Doc, ToolKind};
use crate::theme::{self, icon};
use crate::viewport::Gpu;

mod checks;
mod edit;
mod pose;
pub(crate) mod skeleton;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clip {
    Retail(usize),
    Draft(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PictureKey {
    clip: Clip,
    model: usize,
    frame: u32,
    revision: u64,
    base: Option<(usize, Option<u64>)>,
    /// The picture's pixel size: the room the view has.
    size: [u32; 2],
}

/// A posed model drawn to a texture the window shows.
pub(crate) struct Preview {
    pub(crate) id: ExternalTextureId,
    _texture: wgpu::Texture,
}

impl Preview {
    pub(crate) fn render(gpu: &mut Gpu<'_>, model: &PoseModel, size: [u32; 2]) -> Option<Self> {
        let texture = crate::app::anim::texture(gpu.device, gpu.queue, model, size);
        let view = texture.create_view(&Default::default());
        let id = gpu.renderer.register_external_texture(&view).ok()?;
        Some(Self { id, _texture: texture })
    }
}

struct Picture {
    key: PictureKey,
    main: Option<Preview>,
    base: Option<Preview>,
    pose: Result<PoseAnswer, AnimError>,
}

struct Gizmo {
    gesture: Gesture,
    camera: Camera,
}

pub struct AnimUi {
    info: Option<(GraphKey, Result<AnimInfo, AnimError>)>,
    clip: Clip,
    model: usize,
    base: Option<usize>,
    transport: Transport,
    read: Option<(usize, Result<AnimRead, AnimError>)>,
    picture: Option<Picture>,
    edit: edit::State,
    placement_doc: Option<u64>,
    placement: DraftPlacement,
    gizmo: Option<Gizmo>,
    name: String,
    new_frames: i32,
    clip_query: String,
    show_pose: bool,
    problem: Option<String>,
    skeleton: skeleton::Skeleton,
    inspector: pose::Inspector,
    checks: checks::Checks,
    /// The selected model's rest pose for this graph, by graph and model.
    rest: Option<(GraphKey, usize, RestPose)>,
    /// The Animations element the navigation last named (`animations[n]`)
    /// and the clip last sent to it: each side follows a change on the
    /// other once and never fights it.
    nav_clip: Option<usize>,
    sent_clip: Option<usize>,
}

type RestPose = Result<Option<(String, Vec<NodeDefault>)>, AnimError>;

impl Default for AnimUi {
    fn default() -> Self {
        Self {
            info: None,
            clip: Clip::Retail(0),
            model: 0,
            base: None,
            transport: Transport::default(),
            read: None,
            picture: None,
            edit: edit::State::default(),
            placement_doc: None,
            placement: Default::default(),
            gizmo: None,
            name: String::new(),
            new_frames: 30,
            clip_query: String::new(),
            show_pose: false,
            problem: None,
            skeleton: Default::default(),
            inspector: Default::default(),
            checks: Default::default(),
            rest: None,
            nav_clip: None,
            sent_clip: None,
        }
    }
}

impl AnimUi {
    fn pick(&mut self, clip: Clip, overlay: bool, info: &AnimInfo) {
        self.clip = clip;
        self.base = overlay
            .then(|| {
                info.animations
                    .iter()
                    .find(|a| a.kind == "base" && !a.aim_grid && a.error.is_none())
            })
            .flatten()
            .map(|a| a.index);
        self.transport.scrub(0.0, 0);
        self.edit.reset_selection();
        self.gizmo = None;
        self.problem = None;
    }

    fn clear_picture(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(picture) = self.picture.take() {
            for preview in picture.main.into_iter().chain(picture.base) {
                let _ = gpu.renderer.unregister_external_texture(preview.id);
            }
        }
    }
}

/// The window, when the Tags tool has an animation graph selected.
pub fn window(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut AnimUi) {
    app.anim.save_selection = None;
    let graph = (app.tool == ToolKind::Tags)
        .then(|| app.shown_tags().selected)
        .flatten()
        .and_then(|id| {
            // A tab opened as Tag data shows the field panel alone.
            if app.as_fields(id) {
                return None;
            }
            let entry = app.shown_tags().tag(id)?;
            (entry.group.0 == *b"jmad").then(|| (id, entry.name.clone()))
        });
    let Some((id, _name)) = graph else {
        st.clear_picture(gpu);
        st.gizmo = None;
        st.edit.end_pointer_edit();
        return;
    };
    super::frame::pane(ui.window("Animation###animation"), dear_imgui_rs::WindowFlags::empty()).build(|| {
        draw_graph(ui, app, gpu, st, id);
    });
}

pub(super) fn draw_graph(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut AnimUi, id: TagId) {
    app.anim.save_selection = None;
    body(ui, app, gpu, st, id);
    if !ui.is_mouse_down(MouseButton::Left) {
        st.gizmo = None;
        st.edit.end_pointer_edit();
    }
}

fn body(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut AnimUi, id: TagId) {
    let key = app.anim_graph_key(id);
    if st.info.as_ref().map(|i| &i.0) != Some(&key) {
        st.clear_picture(gpu);
        let info = app.anim_info(id);
        if let Ok(info) = &info {
            let overlay = info.animations.first().is_some_and(|a| a.kind == "overlay");
            st.pick(Clip::Retail(0), overlay, info);
        }
        st.info = Some((key, info));
        st.model = 0;
        st.clip_query.clear();
        st.read = None;
        st.nav_clip = None;
        // The clip a graph opens on is not a pick: it names no element.
        st.sent_clip = Some(0);
    }
    let info = match st.info.as_ref().map(|i| &i.1) {
        Some(Ok(info)) => info.clone(),
        Some(Err(e)) => {
            crate::ui::states::failed(ui, "The animations could not be read", e.to_string());
            if crate::theme::ButtonKind::Ghost.draw(ui, "Try again##anim-info") {
                st.info = None;
            }
            return;
        }
        None => return,
    };
    // The Animations table's element is the clip, both ways: an element
    // the navigation names picks its clip, and a clip picked here names
    // its element.
    let location = app.nav_location();
    let named = location.path.as_deref().and_then(clip_of_path).filter(|_| location.tag() == Some(id));
    if named != st.nav_clip {
        st.nav_clip = named;
        if let Some(i) = named
            && let Some(a) = info.animations.get(i)
            && st.clip != Clip::Retail(i)
        {
            st.pick(Clip::Retail(i), a.kind == "overlay", &info);
            st.sent_clip = Some(i);
        }
    }
    picker(ui, app, st, id, &info);
    if let Clip::Retail(i) = st.clip
        && st.sent_clip != Some(i)
        && st.nav_clip != Some(i)
    {
        st.sent_clip = Some(i);
        st.nav_clip = Some(i);
        app.dispatch(crate::app::Action::Navigate(crate::app::NavAction::Go { tag: id, path: Some(clip_path(i)), element: None }));
    }
    let (doc, source) = match st.clip {
        Clip::Draft(doc) => (Some(doc), None),
        Clip::Retail(index) => {
            let Some(animation) = info.animations.get(index) else {
                return;
            };
            if !animation.aim_grid && st.read.as_ref().map(|r| r.0) != Some(index) {
                st.read = Some((index, app.anim_read(id, index, Tolerance::DEFAULT)));
            }
            let read = st.read.as_ref().filter(|r| r.0 == index).map(|r| &r.1);
            let doc = match read {
                Some(Ok(read)) => match app.anim_open_read(id, read) {
                    Ok(doc) => Some(doc),
                    Err(e) => {
                        crate::ui::states::failed(ui, "The animation could not be opened", e.to_string());
                        None
                    }
                },
                Some(Err(e)) => {
                    crate::ui::states::failed(ui, "The animation could not be read", e.to_string());
                    None
                }
                _ => None,
            };
            (doc, Some(animation))
        }
    };
    if let Some(animation) = source
        .cloned()
        .or_else(|| doc.and_then(|d| app.anim_doc_info(d).ok().cloned()))
    {
        if let Some(doc) = doc
            && let Ok(status) = app.anim_doc_status(doc)
        {
            let (label, colour) = match status.state() {
                "source" => ("Source clip", theme::DIM),
                "saved" => ("Saved", theme::OK),
                "new" => ("New · unsaved", theme::WARN),
                _ => ("Unsaved changes", theme::WARN),
            };
            controls::same_line_if_fits(ui, label);
            ui.align_text_to_frame_padding();
            ui.text_colored(colour, label);
            ui.set_item_tooltip(status.text());
        }
        if animation.kind == "overlay" || info.users.len() > 1 {
            controls::same_line_if_fits(ui, "Preview     ");
            if let Some(_menu) = controls::menu(ui, "Preview", "anim-preview-options", "Model and overlay base") {
                if info.users.len() > 1 {
                    theme::section(ui, "Preview model");
                    let name = info.users.get(st.model).map_or("", |m| m.name.as_str());
                    if let Some(_combo) = theme::combo(ui, "##anim-model", name, 310.0) {
                        for (index, model) in info.users.iter().enumerate() {
                            if ui
                                .selectable_config(format!("{}##model-{index}", model.name))
                                .selected(st.model == index)
                                .build()
                            {
                                st.model = index;
                                st.gizmo = None;
                            }
                        }
                    }
                }
                if animation.kind == "overlay" {
                    theme::section(ui, "Overlay base");
                    overlay_picker(ui, st, &info);
                }
            }
        }
        if let Some(doc) = doc {
            // The graph's tab is the document (docs/apps/studio/studio-flow.md,
            // "Shared patterns"): its steps are this document's keys and the
            // tag's own writes, taken newest first.
            let can = app.doc_can(Doc::Tag(id));
            let width = ui.content_region_avail()[0];
            controls::same_line_if_fits(ui, "Undo  Redo  Move   Rotate   Scale          ");
            if let Some(action) = st.edit.controls(ui, id, can) {
                app.dispatch(action);
            }
            if width < 914.0 {
                controls::same_line_if_fits(ui, "Skeleton    Pose     ");
                if width >= 560.0 {
                    if let Some(which) =
                        controls::segmented(ui, &["Skeleton", "Pose"], "anim-side", usize::from(st.show_pose))
                    {
                        st.show_pose = which == 1;
                    }
                } else {
                    compact_tools(ui, app, st, &info, doc);
                }
            }
            if st.placement_doc != Some(doc) {
                st.placement_doc = Some(doc);
                st.placement = DraftPlacement::default();
            }
            let placement = if source.is_some() {
                None
            } else {
                controls::same_line_if_fits(ui, "Placement     ");
                if let Some(_menu) =
                    controls::menu(ui, "Placement", "anim-placement-menu", "Where Save puts the new clip")
                {
                    for (label, value) in [
                        ("Mode", &mut st.placement.mode),
                        ("Class", &mut st.placement.class),
                        ("Weapon type", &mut st.placement.weapon_type),
                        ("Action", &mut st.placement.action),
                    ] {
                        labelled(ui, label);
                        ui.set_next_item_width(212.0);
                        ui.input_text(format!("##anim-placement-{label}"), value).build();
                    }
                }
                Some(st.placement.clone())
            };
            app.anim.save_selection = Some((id, doc, placement));
        }
        transport(ui, st, animation.frames, animation.aim_grid);
        let Some(doc) = doc else {
            // An aim grid has no document: its picture alone.
            picture(ui, app, gpu, st, id, &info, None);
            return;
        };
        rig(ui, app, gpu, st, id, &info, doc);
        let _back = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
        crate::theme::inset_pane(ui, "##anim-track-dock", [0.0, 0.0], || {
            // The rig resolved this model's rest pose above. Empty tracks
            // use the same unkeyed values as the pose inspector.
            let context = edit::TrackContext {
                captured: app.pairing.input.captured(),
                overlay: app.anim_doc_overlay(doc).unwrap_or(false),
                rest: st.rest.as_ref().and_then(|(_, _, result)| result.as_ref().ok()?.as_ref())
                    .map(|(_, nodes)| nodes.as_slice()),
            };
            if let Ok(clip) = app.anim_doc_mut(doc) {
                let reduction =
                    source.and_then(|animation| st.read.as_ref().filter(|r| r.0 == animation.index)?.1.as_ref().ok());
                let rows = st.skeleton.rows(clip);
                st.edit.draw(ui, clip, &mut st.transport, reduction, &rows, context);
            }
            if st.edit.checking {
                checks(ui, app, st, &info, doc);
            }
        });
    }
}

fn checks(ui: &Ui, app: &mut App, st: &mut AnimUi, info: &AnimInfo, doc: u64) {
    st.checks.keep_for(doc);
    let (revision, nodes) = match app.anim_doc(doc) {
        Ok(clip) => (clip.revision(), clip.nodes().to_vec()),
        Err(_) => return,
    };
    let (run, jump) = st.checks.draw(ui, &nodes, revision, st.transport.looping);
    if run {
        let model = info.users.get(st.model).map(|m| m.name.as_str());
        st.checks.set(doc, revision, app.anim_check(doc, model));
    }
    if let Some(jump) = jump {
        st.edit.select_track(jump.node, st.edit.channel);
        if let Ok(clip) = app.anim_doc(doc) {
            st.skeleton.reveal(clip, jump.node);
            if let Some(frame) = jump.frame {
                st.transport.scrub(frame as f32, clip.frames());
            }
        }
    }
}

/// The model's rest pose for the selected model, read once per graph and
/// model ([`App::anim_rest`]).
fn rest_pose<'a>(app: &mut App, st: &'a mut AnimUi, info: &AnimInfo, doc: u64) -> &'a RestPose {
    let key = app.anim_graph_key(app.anim_doc_tag(doc).unwrap_or(TagId(0)));
    if st.rest.as_ref().map(|r| (&r.0, r.1)) != Some((&key, st.model)) {
        let model = info.users.get(st.model).map(|m| m.name.as_str());
        st.rest = Some((key, st.model, app.anim_rest(doc, model)));
    }
    &st.rest.as_ref().expect("set above").2
}

/// Reserve tracks before allocating the rest to the model. At laptop
/// widths the two side panes share one column. A very narrow dock uses
/// popovers so the canvas always has a usable width.
#[derive(Debug, Clone, Copy)]
struct RigLayout {
    height: f32,
    tree: f32,
    pose: f32,
    canvas: f32,
}

fn rig_layout([width, height]: [f32; 2], gap: f32, show_pose: bool) -> RigLayout {
    let tracks = (height * 0.31).clamp(128.0, 288.0);
    let both = width >= 914.0;
    let tree = if both || (width >= 560.0 && !show_pose) {
        (width * 0.18).clamp(186.0, 242.0)
    } else {
        0.0
    };
    let pose = if both || (width >= 560.0 && show_pose) {
        292.0
    } else {
        0.0
    };
    let gaps = usize::from(tree > 0.0) + usize::from(pose > 0.0);
    RigLayout {
        height: (height - tracks - 6.0).max(145.0).floor(),
        tree,
        pose,
        canvas: (width - tree - pose - gap * gaps as f32).floor().max(48.0),
    }
}

fn tree(ui: &Ui, app: &App, st: &mut AnimUi, doc: u64) {
    let Ok(clip) = app.anim_doc(doc) else { return };
    let rows = st.skeleton.rows(clip);
    if let Some(node) = st.skeleton.panel(ui, clip, &rows, st.edit.node) {
        st.edit.select_track(node, st.edit.channel);
    }
}

fn compact_tools(ui: &Ui, app: &mut App, st: &mut AnimUi, info: &AnimInfo, doc: u64) {
    if let Some(_popup) = controls::menu(ui, "Skeleton", "anim-tree-pop", "Select a node") {
        crate::theme::fixed_pane(ui, "##anim-small-tree", [232., 290.], || tree(ui, app, st, doc));
    }
    ui.same_line();
    if let Some(_popup) = controls::menu(ui, "Pose", "anim-pose-pop", "Edit the selected node") {
        let overlay = app.anim_doc_overlay(doc).unwrap_or(false);
        let rest = rest_pose(app, st, info, doc)
            .as_ref()
            .ok()
            .and_then(|r| r.as_ref().map(|(_, rest)| rest.clone()));
        if let Ok(clip) = app.anim_doc_mut(doc)
            && st.edit.node < clip.nodes().len()
        {
            let cx = pose::Context {
                channel: st.edit.channel,
                frame: (st.transport.frame.round() as usize).min(clip.frames().saturating_sub(1)),
                overlay,
                rest: rest.as_deref(),
            };
            crate::theme::fixed_pane(ui, "##anim-small-pose", [300., 320.], || {
                if let Some(kind) = st.inspector.draw(ui, clip, st.edit.node, &cx) {
                    st.edit.select_track(st.edit.node, kind);
                }
            });
        }
    }
}

fn rig(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut AnimUi, tag: TagId, info: &AnimInfo, doc: u64) {
    let Ok(clip) = app.anim_doc(doc) else {
        return;
    };
    let nodes = clip.nodes().len();
    if nodes == 0 {
        return;
    }
    if st.edit.node >= nodes {
        st.edit.select_track(0, st.edit.channel);
    }
    let overlay = app.anim_doc_overlay(doc).unwrap_or(false);
    let rest = match rest_pose(app, st, info, doc) {
        Ok(rest) => rest.as_ref().map(|(_, r)| r.clone()),
        Err(e) => {
            ui.text_colored(theme::WARN, format!("The model's rest pose: {e}"));
            None
        }
    };

    let avail = ui.content_region_avail();
    let layout = rig_layout(avail, ui.clone_style().item_spacing()[0], st.show_pose);
    let before = st.edit.node;
    if layout.tree > 0.0 {
        let _back = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
        crate::theme::inset_pane(ui, "##anim-rig-skeleton", [layout.tree, layout.height], || {
            tree(ui, app, st, doc);
        });
        ui.same_line();
    }
    crate::theme::fixed_pane(ui, "##anim-rig-view", [layout.canvas, layout.height], || picture(ui, app, gpu, st, tag, info, Some(doc)));
    if st.edit.node != before
        && let Ok(clip) = app.anim_doc(doc)
    {
        st.skeleton.reveal(clip, st.edit.node);
    }

    let captured = app.pairing.input.captured();
    let Ok(clip) = app.anim_doc_mut(doc) else {
        return;
    };
    let cx = pose::Context {
        channel: st.edit.channel,
        frame: (st.transport.frame.round() as usize).min(clip.frames().saturating_sub(1)),
        overlay,
        rest: rest.as_deref(),
    };
    if layout.pose > 0.0 {
        ui.same_line();
        let _back = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
        crate::theme::inset_pane(ui, "##anim-rig-pose", [layout.pose, layout.height], || {
            if let Some(kind) = st.inspector.draw(ui, clip, st.edit.node, &cx) {
                st.edit.select_track(st.edit.node, kind);
            }
        });
    }
    shortcuts(ui, st, clip, &cx, captured);
}

/// Pose shortcuts need document focus. Delete belongs to a hovered
/// track, which handles it after checking its current selection.
fn shortcuts(ui: &Ui, st: &mut AnimUi, clip: &mut AnimDoc, cx: &pose::Context, captured: bool) {
    let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
    if !super::cinematic_curves::shortcut_allowed(ui, focused, captured, true) {
        return;
    }
    let node = st.edit.node;
    let once = |key| ui.is_key_pressed_with_repeat(key, false);
    if once(Key::K) {
        if ui.io().key_shift() {
            st.inspector.key_scope(clip, node, pose::Scope::Node, cx);
        } else {
            st.inspector.key_channel(clip, node, st.edit.channel, cx);
        }
    } else if !ui.io().key_shift() {
        if once(Key::LeftBracket) {
            st.edit.step_key(clip, &mut st.transport, -1);
        } else if once(Key::RightBracket) {
            st.edit.step_key(clip, &mut st.transport, 1);
        }
    }
}

fn picker(ui: &Ui, app: &mut App, st: &mut AnimUi, tag: TagId, info: &AnimInfo) {
    // Review in the unsaved-edits list: the draft it named, picked.
    if let Some((id, retail)) = app.anim_take_review(tag) {
        let overlay = app.anim_doc_info(id).is_ok_and(|row| row.kind == "overlay");
        st.pick(retail.map_or(Clip::Draft(id), Clip::Retail), overlay, info);
    }
    let drafts = app.anim_docs(tag);
    let title = match st.clip {
        Clip::Retail(index) => info.animations.get(index).map(|row| row.name.as_str()),
        Clip::Draft(id) => app.anim_doc(id).ok().map(AnimDoc::name),
    };
    let width = ui.content_region_avail()[0];
    let combo_w = (width * 0.32).clamp(128.0, 420.0).min((width - 148.0).max(90.0));
    ui.align_text_to_frame_padding();
    ui.text_disabled("Clip");
    ui.same_line();
    if let Some(_combo) = theme::combo(ui, "##anim-clip", title.unwrap_or("Choose a clip"), combo_w) {
        if ui.is_window_appearing() {
            st.clip_query.clear();
            ui.set_keyboard_focus_here();
        }
        theme::search(
            ui,
            "##anim-clip-search",
            "Find clip",
            &mut st.clip_query,
            combo_w.max(250.0),
        );
        let query = st.clip_query.trim().to_lowercase();
        for row in &info.animations {
            if !row.name.to_lowercase().contains(&query) {
                continue;
            }
            let clip = Clip::Retail(row.index);
            let grid = if row.aim_grid { " · aim grid" } else { "" };
            if ui
                .selectable_config(format!(
                    "{} · {} · {} frames{grid}##retail-{}",
                    row.name, row.kind, row.frames, row.index
                ))
                .selected(st.clip == clip)
                .build()
            {
                st.pick(clip, row.kind == "overlay", info);
            }
            if let Some(e) = &row.error {
                ui.text_colored(theme::WARN, e);
            }
        }
        for id in drafts {
            if let Ok(row) = app.anim_doc_info(id) {
                if !row.name.to_lowercase().contains(&query) {
                    continue;
                }
                let clip = Clip::Draft(id);
                if ui
                    .selectable_config(format!(
                        "{} · {} · {} frames##draft-{id}",
                        row.name, row.kind, row.frames
                    ))
                    .selected(st.clip == clip)
                    .build()
                {
                    st.pick(clip, row.kind == "overlay", info);
                }
            }
        }
    }
    ui.set_item_tooltip(title.unwrap_or("Choose a clip"));
    ui.same_line();
    if let Some(_menu) = controls::menu(ui, "Create", "anim-create", "New animation, duplicate or retarget") {
        create_clip(ui, app, st, tag, info);
    }
}

fn create_clip(ui: &Ui, app: &mut App, st: &mut AnimUi, tag: TagId, info: &AnimInfo) {
    let combo_w = 240.0;
    labelled(ui, "Name");
    ui.set_next_item_width(combo_w);
    ui.input_text("##anim-draft", &mut st.name).build();
    labelled(ui, "Length");
    let mut frames = i64::from(st.new_frames);
    if theme::number_i64(ui, "##anim-new", &mut frames, 96.0, 1.0, 0, 100_000) {
        st.new_frames = frames as i32;
    }
    ui.same_line();
    ui.align_text_to_frame_padding();
    ui.text_disabled("frames");

    let mut made = None;
    if controls::action(ui, "New animation", "anim-new-clip") {
        made = Some(app.anim_new(tag, &st.name, st.new_frames.max(0) as usize));
    }
    ui.same_line();
    let duplicate_why = match st.clip {
        Clip::Draft(_) => None,
        Clip::Retail(index) => match info.animations.get(index) {
            Some(a) if a.aim_grid => Some("An aim grid cannot be duplicated"),
            Some(a) if a.error.is_some() => Some("This animation has an error, so it cannot be duplicated"),
            Some(_) => None,
            None => Some("Pick an animation first"),
        },
    };
    let disabled = theme::off(ui, duplicate_why);
    if controls::action(ui, "Duplicate", "anim-duplicate") {
        made = Some(match st.clip {
            Clip::Draft(id) => app.anim_duplicate_doc(id, &st.name),
            Clip::Retail(index) => app
                .anim_open(tag, index)
                .and_then(|id| app.anim_duplicate_doc(id, &st.name)),
        });
    }
    drop(disabled);
    ui.same_line();
    if controls::action(ui, "Retarget from…", "anim-retarget") {
        crate::ui::controls::open_popup_below(ui, "##anim-retarget-from");
    }
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##anim-retarget-from") {
        made = retarget_picker(ui, app, st, tag, info).or(made);
    }
    match made {
        Some(Ok(id)) => {
            let overlay = app.anim_doc_info(id).is_ok_and(|row| row.kind == "overlay");
            st.pick(Clip::Draft(id), overlay, info);
            st.name.clear();
            ui.close_current_popup();
        }
        Some(Err(e)) => st.problem = Some(e.to_string()),
        None => {}
    }
    if let Some(problem) = &st.problem {
        ui.text_colored(theme::WARN, problem);
    }
}

/// The sources a retarget onto this graph can start from: every base
/// document of the session (any map) and this graph's retail clips.
/// Picking one makes a document on this graph's skeleton.
fn retarget_picker(
    ui: &Ui,
    app: &mut App,
    st: &mut AnimUi,
    tag: TagId,
    info: &AnimInfo,
) -> Option<Result<u64, AnimError>> {
    let mut source = None;
    for (id, name, kind, map) in app.anim_all_docs() {
        if kind == "overlay" {
            continue;
        }
        let from = map.map_or(String::new(), |m| format!(" · {m}"));
        if ui.selectable(format!("{name}{from}##retarget-draft-{id}")) {
            source = Some((Ok(id), name));
        }
    }
    ui.separator();
    for row in &info.animations {
        if row.kind == "base"
            && row.error.is_none()
            && !row.aim_grid
            && ui.selectable(format!("{}##retarget-retail-{}", row.name, row.index))
        {
            source = Some((app.anim_open(tag, row.index), row.name.clone()));
        }
    }
    let (opened, from_name) = source?;
    let name = if st.name.trim().is_empty() {
        format!("{from_name} retargeted")
    } else {
        st.name.clone()
    };
    let to_model = (info.users.len() > 1)
        .then(|| info.users.get(st.model).map(|m| m.name.clone()))
        .flatten();
    let made = opened.and_then(|doc| {
        app.anim_retarget(
            doc,
            tag,
            RetargetOptions {
                name: Some(&name),
                to_model: to_model.as_deref(),
                ..Default::default()
            },
        )
        .and_then(|made| {
            made.doc
                .ok_or_else(|| AnimError::Refused("the retarget made no document".to_owned()))
        })
    });
    ui.close_current_popup();
    Some(made)
}

fn overlay_picker(ui: &Ui, st: &mut AnimUi, info: &AnimInfo) {
    let label = st
        .base
        .and_then(|index| info.animations.get(index))
        .map_or("Rest pose", |row| row.name.as_str());
    if let Some(_combo) = crate::theme::combo(ui, "##anim-overlay-base", label, 310.0) {
        if ui
            .selectable_config("Rest pose##overlay-rest")
            .selected(st.base.is_none())
            .build()
        {
            st.base = None;
        }
        for row in &info.animations {
            if row.kind == "base"
                && row.error.is_none()
                && !row.aim_grid
                && ui
                    .selectable_config(format!("{}##overlay-base-{}", row.name, row.index))
                    .selected(st.base == Some(row.index))
                    .build()
            {
                st.base = Some(row.index);
            }
        }
    }
}

/// The label column of a `label  control` row.
const LABEL_COL: f32 = 96.0;

/// A row's label, the control after it on the same line at the column.
fn labelled(ui: &Ui, label: &str) {
    ui.align_text_to_frame_padding();
    ui.text_disabled(label);
    ui.same_line_with_pos(LABEL_COL);
}

/// A step button: a skip glyph on a 24 pt hit square (a chevron reads as
/// navigation).
fn step_button(ui: &Ui, id: &str, glyph: &str, tip: &str) -> bool {
    theme::icon_button(ui, glyph, id, tip, false)
}

/// The scrub bar: a 4 pt `INPUT` track, the played part `ACCENT`, a 10 pt
/// round `TEXT` grab. Returns the frame dragged to.
fn scrub_bar(ui: &Ui, id: &str, at: f32, last: f32, width: f32) -> Option<f32> {
    let h = theme::control_h();
    ui.invisible_button(id, [width.max(40.0), h]);
    // The knob is 5 pt out from its centre: the track stops 5 pt short of
    // each side so the knob stays inside the item.
    let [x, y] = ui.item_rect_min();
    let (x, w) = (x + 5.0, (ui.item_rect_size()[0] - 10.0).max(1.0));
    let cy = y + h * 0.5;
    let frac = if last > 0.0 { (at / last).clamp(0.0, 1.0) } else { 0.0 };
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, cy - 2.0], [x + w, cy + 2.0], theme::INPUT)
        .rounding(2.0)
        .filled(true)
        .build();
    dl.add_rect([x, cy - 2.0], [x + w * frac, cy + 2.0], theme::ACCENT)
        .rounding(2.0)
        .filled(true)
        .build();
    dl.add_circle([x + w * frac, cy], 5.0, theme::TEXT).filled(true).build();
    (ui.is_item_active() && last > 0.0).then(|| {
        let f = ((ui.io().mouse_pos()[0] - x) / w).clamp(0.0, 1.0);
        (f * last).round()
    })
}

fn transport(ui: &Ui, st: &mut AnimUi, frames: usize, aim_grid: bool) {
    let width = ui.content_region_avail()[0];
    if aim_grid {
        ui.text_disabled("Aim grid · scrub the cells");
    } else {
        // One strip: play, step back and on, Loop, speed.
        let (glyph, tip) = if st.transport.playing {
            (icon::STOP, "Stop")
        } else {
            (icon::PLAY, "Play")
        };
        if theme::icon_button(ui, glyph, "anim-play", tip, st.transport.playing) {
            st.transport.toggle(frames);
        }
        ui.same_line();
        if step_button(ui, "anim-step-back", icon::SKIP_BACK, "Step back one frame") {
            st.transport.step(-1, frames);
        }
        ui.same_line();
        if step_button(ui, "anim-step-on", icon::SKIP_FORWARD, "Step on one frame") {
            st.transport.step(1, frames);
        }
        ui.same_line();
        crate::theme::checkbox(ui, "Loop##anim-loop", &mut st.transport.looping);
        ui.same_line();
        if let Some(_combo) = crate::theme::combo(ui, "##anim-speed", &format!("{}x", st.transport.speed), 96.0) {
            for speed in Transport::SPEEDS {
                if ui
                    .selectable_config(format!("{speed}x##anim-speed-{speed}"))
                    .selected(st.transport.speed == speed)
                    .build()
                {
                    st.transport.speed = speed;
                }
            }
        }
    }
    if width >= 510.0 {
        ui.same_line();
    }
    let caption = format!(
        "frame {} of {} · {:.2} s",
        st.transport.frame.round() as usize,
        frames.saturating_sub(1),
        st.transport.frame / HZ
    );
    let caption_w = ui.calc_text_size(&caption)[0];
    let spacing = ui.clone_style().item_spacing()[0];
    if let Some(f) = scrub_bar(
        ui,
        "##anim-scrub",
        st.transport.frame,
        frames.saturating_sub(1) as f32,
        ui.content_region_avail()[0] - caption_w - spacing,
    ) {
        st.transport.scrub(f, frames);
    }
    ui.same_line();
    ui.align_text_to_frame_padding();
    ui.text_disabled(caption);
    st.transport.advance(ui.io().delta_time(), frames);
}

fn picture(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut AnimUi, tag: TagId, info: &AnimInfo, doc: Option<u64>) {
    let model = info.users.get(st.model).map(|m| m.name.as_str());
    let revision = doc.and_then(|id| app.anim_doc(id).ok()).map_or(0, AnimDoc::revision);
    let base = st.base.map(|index| {
        let revision = app
            .anim_opened(tag, index)
            .and_then(|id| app.anim_doc(id).ok())
            .map(AnimDoc::revision);
        (index, revision)
    });
    let at = st.transport.frame.round() as u32;
    // The canvas fits its pane even when comparing an overlay to the base.
    let scale = ui.io().display_framebuffer_scale();
    let avail = ui.content_region_avail();
    let mut view = [avail[0].max(32.0), avail[1].max(32.0)];
    if st.base.is_some() {
        view[0] = (view[0] - 12.0) * 0.5;
    }
    let size = [
        (view[0] * scale[0]).round().max(1.0) as u32,
        (view[1] * scale[1]).round().max(1.0) as u32,
    ];
    let key = PictureKey {
        size,
        clip: st.clip,
        model: st.model,
        frame: at,
        revision,
        base,
    };
    if st.picture.as_ref().map(|p| p.key) != Some(key) {
        let mut pose = match (doc, st.base, st.clip) {
            (Some(doc), Some(base), _) => app.anim_doc_pose_over(doc, at as f32, base, model),
            (Some(doc), None, _) => app.anim_doc_pose(doc, at as f32, None, model),
            (None, _, Clip::Retail(index)) => app.anim_pose(tag, index, at as f32, None, model),
            (None, _, Clip::Draft(_)) => return,
        };
        let mut main = None;
        let mut base = None;
        if let Ok(answer) = &mut pose
            && let Some(posed) = &mut answer.model
        {
            if let Some(drag) = &st.gizmo {
                posed.camera = drag.camera;
            } else if let Some(bounds) = posed.bounds {
                posed.camera = scenario_edit::native_view::preview::framing_fill(
                    bounds,
                    posed.camera.yaw,
                    posed.camera.pitch,
                    size,
                    0.88,
                );
            }
            main = Preview::render(gpu, posed, size);
            if let Some(index) = st.base {
                let comparison = match app.anim_opened(tag, index) {
                    Some(base) => app.anim_doc_pose(base, at as f32, None, model),
                    None => app.anim_pose(tag, index, at as f32, None, model),
                };
                if let Ok(answer) = comparison
                    && let Some(mut reference) = answer.model
                {
                    reference.camera = posed.camera;
                    base = Preview::render(gpu, &reference, size);
                }
            }
        }
        st.clear_picture(gpu);
        st.picture = Some(Picture { key, main, base, pose });
    }
    let Some(picture) = &st.picture else {
        return;
    };
    let answer = match &picture.pose {
        Ok(answer) => answer,
        Err(e) => {
            crate::ui::states::failed(ui, "The pose could not be drawn", e.to_string());
            return;
        }
    };
    if let (Some(main), Some(model)) = (&picture.main, &answer.model) {
        let size = view;
        let base_origin = ui.cursor_screen_pos();
        if let Some(base) = &picture.base {
            ui.image(base.id.texture_id(), size);
            ui.same_line();
        }
        let origin = ui.cursor_screen_pos();
        ui.image(main.id.texture_id(), size);
        if picture.base.is_some() {
            let dl = ui.get_window_draw_list();
            for (at, label) in [(base_origin, "Base"), (origin, "Overlay")] {
                dl.add_text([at[0] + 6.0, at[1] + 6.0], theme::TEXT, label);
            }
        }
        if let Some(doc) = doc
            && let Ok(doc) = app.anim_doc_mut(doc)
        {
            gizmo(
                ui,
                &mut st.edit,
                &mut st.gizmo,
                &mut st.transport,
                doc,
                answer,
                model.camera,
                origin,
                size,
            );
        }
    } else {
        for note in &answer.notes {
            ui.text_disabled(note);
        }
        if answer.model.is_some() {
            crate::ui::states::failed(
                ui,
                "The model texture could not be shown",
                "the GPU gave the preview no texture",
            );
        }
    }
}

fn gizmo(
    ui: &Ui,
    edit: &mut edit::State,
    drag: &mut Option<Gizmo>,
    transport: &mut Transport,
    doc: &mut AnimDoc,
    answer: &PoseAnswer,
    camera: Camera,
    origin: [f32; 2],
    size: [f32; 2],
) {
    let aspect = size[0] / size[1];
    let hovered = ui.is_item_hovered();
    let clicked = ui.is_mouse_clicked(MouseButton::Left);
    let mouse = ui.io().mouse_pos();
    let positions = answer
        .nodes
        .iter()
        .map(|node| {
            let [x, y, z, _] = node.world?[3];
            let [u, v] = camera.project([x, y, z], aspect)?;
            ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v))
                .then_some([origin[0] + size[0] * u, origin[1] + size[1] * v])
        })
        .collect::<Vec<_>>();
    let dl = ui.get_window_draw_list();
    for (i, point) in positions.iter().enumerate() {
        let Some([x, y]) = *point else { continue };
        if let Ok(parent) = usize::try_from(answer.nodes[i].parent)
            && let Some(Some(p)) = positions.get(parent)
        {
            dl.add_line(*p, [x, y], theme::ACCENT).build();
        }
        let colour = if edit.node == i {
            theme::WIDGET_FOCUS
        } else {
            theme::DIM
        };
        dl.add_rect([x - 2.0, y - 2.0], [x + 2.0, y + 2.0], colour)
            .filled(true)
            .build();
    }
    drop(dl);

    let mut over = false;
    if let Some(node) = answer.nodes.get(edit.node)
        && let Some(world) = node.world
    {
        let g = ui.guizmo();
        let _id = g.push_id_str("animation-pose");
        g.set_drawlist_window();
        g.set_rect(origin[0], origin[1], size[0], size[1]);
        g.set_orthographic(false);
        let view = geometry::flat(&camera.view());
        let projection = geometry::flat(&camera.proj(aspect));
        let op = match edit.channel {
            Kind::Translation => Operation::TRANSLATE,
            Kind::Rotation => Operation::ROTATE,
            Kind::Scale => Operation::SCALE_UNIFORM,
        };
        let mut matrix = geometry::flat(&world);
        let changed = g
            .manipulate_config(&view, &projection, &mut matrix)
            .operation(op)
            .mode(Mode::Local)
            .build();
        over = g.is_over() || g.is_using();
        if (changed || g.is_using()) && drag.is_none() {
            transport.scrub(answer.frame, doc.frames());
            *drag = Some(Gizmo {
                gesture: doc.begin_gesture(),
                camera,
            });
        }
        if changed {
            let parent = usize::try_from(node.parent)
                .ok()
                .and_then(|p| answer.nodes.get(p))
                .and_then(|n| n.world);
            let result = parent_local(matrix, parent).and_then(|local| {
                key_gizmo(
                    doc,
                    edit.node,
                    edit.channel,
                    answer.frame as usize,
                    local,
                    answer.base_nodes.as_ref().and_then(|n| n.get(edit.node)),
                    drag.as_ref().map(|drag| drag.gesture),
                )
            });
            edit.record_result(result);
        }
        if !g.is_using() {
            *drag = None;
        }
    }
    if hovered && clicked && !over {
        let nearest = positions
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let p = (*p)?;
                let d = (mouse[0] - p[0]).powi(2) + (mouse[1] - p[1]).powi(2);
                (d <= 64.0).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = nearest {
            edit.select_track(i, edit.channel);
        }
    }
}

/// The world matrix has only rigid transforms and uniform scale. Invert the
/// parent basis directly so a gizmo edits the child in its own local space.
pub(crate) fn parent_local(world: [f32; 16], parent: Option<Mat4>) -> Result<[f32; 16], String> {
    let Some(parent) = parent else {
        return Ok(world);
    };
    let xyz = |c: [f32; 4]| [c[0], c[1], c[2]];
    let [x, y, z, pos] = parent.map(xyz);
    let scale2 = geometry::dot(x, x);
    if !(scale2 > 0.0 && scale2.is_finite()) {
        return Err("The parent has a degenerate scale".to_owned());
    }
    let mut local = world;
    for c in 0..4 {
        let start = 4 * c;
        let mut v = [world[start], world[start + 1], world[start + 2]];
        if c == 3 {
            v = geometry::sub(v, pos);
        }
        for (r, axis) in [x, y, z].into_iter().enumerate() {
            local[start + r] = geometry::dot(axis, v) / scale2;
        }
    }
    Ok(local)
}

/// Convert an orthonormal basis using its largest quaternion component,
/// which remains well-conditioned even for a half-turn or at Euler lock.
fn matrix_rotation([x, y, z]: [[f32; 3]; 3], scale: f32) -> [f32; 4] {
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = [x, y, z].map(|c| c.map(|v| v / scale));
    let candidates = [
        1.0 + xx - yy - zz,
        1.0 - xx + yy - zz,
        1.0 - xx - yy + zz,
        1.0 + xx + yy + zz,
    ];
    let i = (0..4)
        .max_by(|&a, &b| candidates[a].total_cmp(&candidates[b]))
        .expect("four components");
    let largest = candidates[i].sqrt() * 0.5;
    let d = 4.0 * largest;
    match i {
        0 => [largest, (xy + yx) / d, (xz + zx) / d, (yz - zy) / d],
        1 => [(xy + yx) / d, largest, (yz + zy) / d, (zx - xz) / d],
        2 => [(xz + zx) / d, (yz + zy) / d, largest, (xy - yx) / d],
        _ => [(yz - zy) / d, (zx - xz) / d, (xy - yx) / d, largest],
    }
}

/// Store the same local channel as an RPC key. An overlay key is relative
/// to the base's local channel at this frame.
pub(crate) fn key_gizmo(
    doc: &mut AnimDoc,
    node: usize,
    kind: Kind,
    frame: usize,
    local: [f32; 16],
    base: Option<&PoseNode>,
    gesture: Option<Gesture>,
) -> Result<bool, String> {
    let value = match kind {
        Kind::Translation => {
            let delta = base.map_or([0.0; 3], |base| base.translation);
            [local[12] - delta[0], local[13] - delta[1], local[14] - delta[2], 0.0]
        }
        Kind::Rotation | Kind::Scale => {
            let x = [local[0], local[1], local[2]];
            let y = [local[4], local[5], local[6]];
            let z = [local[8], local[9], local[10]];
            let sign = geometry::dot(x, geometry::cross(y, z)).signum();
            let scale = geometry::dot(x, x).sqrt() * sign;
            if !scale.is_finite() || scale == 0.0 {
                return Err("The node has a degenerate scale".to_owned());
            }
            if kind == Kind::Scale {
                [scale / base.map_or(1.0, |base| base.scale), 0.0, 0.0, 0.0]
            } else {
                let q = matrix_rotation([x, y, z], scale);
                match base {
                    Some(base) => {
                        let [x, y, z, w] = base.rotation;
                        hamilton([-x, -y, -z, w], q)
                    }
                    None => q,
                }
            }
        }
    };
    doc.set_key_during_gesture(node, kind, frame, value, None, gesture)
}

/// The Animations element a field path is in: `animations[12]` and
/// `animations[12].name` are clip 12.
fn clip_of_path(path: &str) -> Option<usize> {
    let rest = path.strip_prefix("animations[")?;
    let (n, _) = rest.split_once(']')?;
    n.parse().ok()
}

/// The Animations element of clip `i`.
fn clip_path(i: usize) -> String {
    format!("animations[{i}]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_edit::{Node, angles_to_rotation};
    use tags::anim_keys::distance;
    use tags::anim_sample::NodeTransform;

    /// The Motion lens's clip and the Animations table's element name
    /// each other: a path in element n is clip n, and clip n is that element.
    #[test]
    fn a_clip_and_its_animations_element_name_each_other() {
        assert_eq!(clip_of_path("animations[12]"), Some(12));
        assert_eq!(clip_of_path("animations[892].weight"), Some(892));
        assert_eq!(clip_of_path(&clip_path(7)), Some(7));
        assert_eq!(clip_of_path("modes[0].classes[1]"), None);
        assert_eq!(clip_of_path("animations"), None);
        assert_eq!(clip_of_path("animations[x]"), None);
    }

    #[test]
    fn rig_reserves_the_timeline_and_shares_the_side_on_laptops() {
        let big = super::rig_layout([1260., 680.], 6., false);
        assert!(big.height >= 440. && big.canvas > 690.);
        assert!(big.tree > 0. && big.pose > 0.);
        for width in [400., 559., 560., 680., 914., 1260.] {
            for pose in [false, true] {
                let r = super::rig_layout([width, 350.], 6., pose);
                let gaps = usize::from(r.pose > 0.) + usize::from(r.tree > 0.);
                assert!(r.canvas + r.tree + r.pose + 6. * gaps as f32 <= width);
                assert!(r.canvas > 250. && r.height + 128. <= 350.);
                assert_eq!(
                    gaps,
                    if width < 560. {
                        0
                    } else if width < 914. {
                        1
                    } else {
                        2
                    }
                );
            }
        }
    }

    #[test]
    fn gizmo_rotation_is_local_and_relative_to_the_overlay_base() {
        let basis = angles_to_rotation([10.0, 31.0, -15.0]);
        let delta = angles_to_rotation([20.0, 90.0, -18.0]);
        let local = NodeTransform {
            rotation: hamilton(basis, delta),
            translation: [1.0, 0.0, 0.0],
            scale: -2.0,
            ..NodeTransform::default()
        }
        .matrix();
        let parent = NodeTransform {
            rotation: angles_to_rotation([60.0, 2.0, 20.0]),
            translation: [1.0, 2.0, 3.0],
            scale: 0.66,
            ..NodeTransform::default()
        }
        .matrix();
        let world = geometry::flat(&geometry::mul(&parent, &local));
        let local = parent_local(world, Some(parent)).unwrap();
        let mut clip = AnimDoc::new("invented".to_owned(), 1, vec![Node { name: None, parent: -1 }]).unwrap();
        let base = PoseNode {
            name: None,
            parent: -1,
            rotation: basis,
            translation: [0.0; 3],
            scale: 1.0,
            has: [true; 3],
            world: None,
        };
        key_gizmo(&mut clip, 0, Kind::Rotation, 0, local, Some(&base), None).unwrap();
        let stored = clip.key(0, Kind::Rotation, 0).unwrap().value;
        assert!(distance(Kind::Rotation, stored, delta) < 0.00001);
    }
}
