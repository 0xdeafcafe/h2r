//! The native editor for a weapon's authored first-person VR pose.
use crate::theme;
use agent_proto::vr_grip::VrGripArm;
use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use serde_json::json;

use crate::app::bench_stage::StageView;
use crate::app::{Action, App, Doc};
use crate::ui::controls;
use crate::viewport::Gpu;
use crate::play::{
    Play,
    grip::{CM_PER_UNIT, Outcome},
};

pub(super) fn draw(ui: &Ui, app: &mut App, doc: Doc, actions: &mut Vec<Action>, play: &mut Play, view: &GripView) {
    let Some(grip) = app.vr_grip(doc) else { return };
    let mut draft = grip.draft.clone();
    let local = grip.local();

    crate::theme::panel_body(ui, "##vr-pose-document", || {
        ui.text("VR pose");
        ui.text_disabled("Weapon root · Locked animation");

        let mut active = false;
        ui.set_next_item_width(420.0);
        ui.input_text("Weapon tag", &mut draft.weapon).build();
        active |= ui.is_item_active();

        ui.separator();
        ui.text("Right hand");
        active |= centimetres(ui, "Contact (cm)", &mut draft.grip.p);

        let mut supported = draft.grip.support.is_some();
        if theme::checkbox(ui, &"Support hand", &mut supported) {
            draft.grip.support = supported.then_some(agent_proto::vr_grip::VrGripSupport {
                retail_palm: draft.grip.p, offset: [0.0; 3], settle_s: 0.0, shoulder: None,
            });
        }
        if let Some(support) = &mut draft.grip.support {
            active |= centimetres(ui, "Idle support palm (cm)", &mut support.retail_palm);
            active |= centimetres(ui, "Foregrip adjustment (cm)", &mut support.offset);
            ui.input_float("Aim settling time (s)", &mut support.settle_s);
            active |= ui.is_item_active();
            let mut shouldered = support.shoulder.is_some();
            if theme::checkbox(ui, &"Shoulder contact", &mut shouldered) {
                support.shoulder = shouldered.then_some([0.0; 3]);
            }
            if let Some(contact) = &mut support.shoulder {
                active |= centimetres(ui, "Stock (cm)", contact);
            }
        }

        ui.separator();
        ui.text("Barrel");
        ui.set_next_item_width(270.0);
        ui.input_float3("Axis", &mut draft.barrel.axis).build();
        active |= ui.is_item_active();
        ui.set_next_item_width(110.0);
        ui.input_float("Roll (°)", &mut draft.barrel.roll_deg);
        active |= ui.is_item_active();
        let mut muzzle = draft.barrel.tip.is_some();
        if theme::checkbox(ui, &"Muzzle position", &mut muzzle) {
            draft.barrel.tip = muzzle.then_some([0.0; 3]);
        }
        if let Some(tip) = draft.barrel.tip.as_mut() {
            active |= centimetres(ui, "Muzzle (cm)", tip);
        }

        ui.separator();
        ui.text("First-person arms");
        arm(ui, "Right arm", &mut draft.arms.right);
        arm(ui, "Left arm", &mut draft.arms.left);

        let invalid = draft.check().err();
        if let Some(grip) = app.vr_grip_mut(doc) {
            grip.edit(draft.clone(), active);
        }

        ui.separator();
        let (can_undo, can_redo) = app.doc_can(doc);
        {
            let _disabled = ui.begin_disabled_with_cond(!can_undo);
            if ui.button("Undo") {
                actions.push(Action::UndoDoc(doc));
            }
        }
        ui.same_line();
        {
            let _disabled = ui.begin_disabled_with_cond(!can_redo);
            if ui.button("Redo") {
                actions.push(Action::RedoDoc(doc));
            }
        }
        ui.same_line();
        {
            let _disabled = ui.begin_disabled_with_cond(invalid.is_some() || !app.doc_dirty(doc));
            if ui.button(if local {
                "Save pose"
            } else {
                "Save to package"
            }) {
                actions.push(Action::SaveVrGrip(doc));
            }
        }
        if let Some(why) = &invalid {
            ui.text_wrapped(why);
        }
        ui.separator();
        stage(ui, app, play, view);
        let preview_blocked = play.grip_preview_blocked(app);
        {
            let _disabled =
                ui.begin_disabled_with_cond(invalid.is_some() || preview_blocked.is_some());
            if ui.button("Preview contact in game") {
                play.grip_preview(app, &draft);
            }
        }
        if let Some(why) = preview_blocked {
            ui.text_disabled(why);
        } else {
            match play.grip.outcome() {
                Outcome::Sent => ui.text_disabled("Sending contact…"),
                Outcome::Applied(_) => ui.text_disabled("Contact applied"),
                Outcome::Refused(why) => ui.text_wrapped(why),
                Outcome::Local(_) => {}
            }
        }
    });
}

/// The stage: Draft, Game or Diff of the grip, and the picture of the one
/// chosen. Draft is the default and needs no game; Game and Diff are for a
/// paired game and say why they are off when there is none.
fn stage(ui: &Ui, app: &mut App, play: &Play, view: &GripView) {
    ui.text("Stage");
    let paired = play.is_paired();
    const VIEWS: [StageView; 3] = [StageView::Draft, StageView::Game, StageView::Diff];
    let on = VIEWS.iter().position(|v| *v == app.bench_stage.view).unwrap_or(0);
    let none = (!paired).then_some("Needs a paired game: Draft is Studio's own render.");
    if let Some(i) = controls::segmented_off(ui, &["Draft", "Game", "Diff"], &[None, none, none], "grip-stage", on) {
        app.bench_stage.view = VIEWS[i];
    }
    if let Some(why) = &view.note {
        ui.text_disabled(why);
    }
    if let Some(why) = &view.error {
        ui.text_wrapped(why);
    }
    if let Some((_, _, id, size)) = &view.shown {
        let width = ui.content_region_avail()[0].clamp(160.0, size[0] as f32);
        ui.image(id.texture_id(), [width, width * size[1] as f32 / size[0] as f32]);
        ui.text_disabled("Side (left) and top (right). Trigger hand in blue, support palm in green, shoulder in purple.");
    }
}

/// What the stage shows: the picture on the GPU, and what is asked of it.
#[derive(Default)]
pub(crate) struct GripView {
    /// The picture's key, its texture, its id and its size.
    shown: Option<(String, wgpu::Texture, ExternalTextureId, [u32; 2])>,
    /// The grip, as text, and the view the picture was asked for.
    asked: Option<String>,
    note: Option<String>,
    error: Option<String>,
}

impl GripView {
    /// Once a frame, before the windows: draws the open grip's Draft again
    /// when it changed (through `model.grip_draft`, the renderer of
    /// `model.render`), or asks for and follows the game's capture for Game
    /// and Diff (`bench.stage`, which is the same call an agent makes).
    pub(crate) fn service(&mut self, app: &mut App, api: &mut crate::api::Api, gpu: &mut Gpu<'_>, paired: bool) {
        let Some(grip) = app.front_doc().and_then(|d| app.vr_grip(d)) else { return };
        let draft = grip.draft.clone();
        if !paired && app.bench_stage.view != StageView::Draft {
            app.bench_stage.view = StageView::Draft;
        }
        let view = app.bench_stage.view;
        let text = serde_json::to_string(&draft).unwrap_or_default();
        let key = format!("{}|{text}", view.id());
        let out = studio_proto::output_dir().join("bench").join("inline_vr_grip_draft.png");
        let (params, from) = match view {
            StageView::Draft => {
                if self.asked.as_deref() == Some(key.as_str()) {
                    return;
                }
                (
                    json!({"view": "draft", "tool": "vr_grip", "out": out.display().to_string()}),
                    "draft",
                )
            }
            StageView::Game | StageView::Diff => {
                // One capture a press: a change of the grip does not ask for another.
                let ask = format!("{}|{}", view.id(), draft.weapon);
                if self.asked.as_deref() == Some(ask.as_str()) && app.bench_stage.job.is_none() {
                    return;
                }
                self.asked = Some(ask);
                let diff = studio_proto::output_dir().join("bench").join("inline_vr_grip_diff.png");
                (
                    json!({
                        "view": view.id(),
                        "tool": "vr_grip",
                        "out": out.display().to_string(),
                        "preview": {"what": "weapon", "target": draft.weapon},
                        "compare": {"out": diff.display().to_string()},
                    }),
                    "stage",
                )
            }
        };
        if from == "draft" {
            self.asked = Some(key);
        }
        self.note = None;
        let answer = match api.call(app, studio_proto::method::BENCH_STAGE, params) {
            Ok(a) => a,
            Err(e) => {
                self.error = Some(format!("No {} picture: {}", view.id(), e.message));
                return;
            }
        };
        self.error = None;
        let path = match view {
            StageView::Draft => answer["draft"]["path"].as_str(),
            StageView::Game => answer["capture"].as_str(),
            StageView::Diff => answer["diff"]["out"].as_str(),
        };
        match (path, answer["state"].as_str()) {
            (Some(path), _) => self.show(gpu, path, format!("{}|{path}|{}", view.id(), app.bench_stage.asked)),
            (None, Some(state)) => self.note = Some(format!("The game's capture is {state}.")),
            (None, None) => {}
        }
    }

    fn show(&mut self, gpu: &mut Gpu<'_>, path: &str, key: String) {
        let shown_key = self.shown.as_ref().map(|s| s.0.as_str());
        // A Draft is drawn again over the same path: its key is the grip.
        let key = if path.ends_with("inline_vr_grip_draft.png") { format!("{key}|{:?}", self.asked) } else { key };
        if shown_key == Some(key.as_str()) {
            return;
        }
        let decoded = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| bitmap_edit::decode_png(&b).map_err(|e| e.to_string()));
        let (w, h, rgba) = match decoded {
            Ok(d) => d,
            Err(e) => {
                self.error = Some(format!("{path}: {e}"));
                return;
            }
        };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vr grip stage"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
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
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        match gpu.renderer.register_external_texture(&view) {
            Ok(id) => self.shown = Some((key, texture, id, [w, h])),
            Err(e) => self.error = Some(format!("vr grip picture: {e}")),
        }
    }
}

fn centimetres(ui: &Ui, label: &str, position: &mut [f32; 3]) -> bool {
    let mut cm = position.map(|value| value * CM_PER_UNIT);
    ui.set_next_item_width(270.0);
    if ui.input_float3(label, &mut cm).build() {
        for (value, cm) in position.iter_mut().zip(cm) {
            if *value * CM_PER_UNIT != cm {
                *value = cm / CM_PER_UNIT;
            }
        }
    }
    ui.is_item_active()
}

fn arm(ui: &Ui, label: &str, current: &mut VrGripArm) {
    let name = |value| match value {
        VrGripArm::Rigid => "Rigid",
        VrGripArm::Hide => "Hidden",
        VrGripArm::HideUntracked => "Hide when untracked",
    };
    ui.text(label);
    ui.same_line();
    if let Some(_combo) = theme::combo(ui, &format!("##{label}"), name(*current), 175.0) {
        for option in [VrGripArm::Rigid, VrGripArm::Hide, VrGripArm::HideUntracked] {
            if ui
                .selectable_config(name(option))
                .selected(option == *current)
                .build()
            {
                *current = option;
            }
        }
    }
}
