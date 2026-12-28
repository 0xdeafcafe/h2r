//! The native editor for a weapon's authored first-person VR pose.
use crate::ui::kit::words;
use std::cell::Cell;

use crate::{theme::{self, icon}, ui::kit::number::ValueBar};
use crate::ui::kit::tips;
use vr_grip::{VrGripArm, VrGripDoc};
use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use serde_json::json;

use crate::app::bench_stage::StageView;
use crate::app::{Action, App, Doc};
use crate::ui::kit::{adjust::Dial, bar::{self, action_group, action_group_spaced}, tokens::space};
use crate::ui::kit::tools::Mark;
use crate::ui::kit::tools::ToolItem;
use crate::ui::kit::field::TextField;
use tips::Tip;
use crate::viewport::Gpu;
use crate::play::{
    Play,
    grip::{CM_PER_UNIT, Outcome},
};

thread_local! {
    /// The section of the pose that is open (an index of [`SECTIONS`]).
    static SECTION: Cell<usize> = const { Cell::new(0) };
}

/// The pose's sections, as icon tabs under the picture.
const SECTIONS: [(Mark, &str); 4] = [
    (Mark::Font(icon::CROSSHAIR), "Hand"),
    (Mark::Font(icon::USERS), "Support"),
    (Mark::Font(icon::ROTATE), "Barrel"),
    (Mark::Font(icon::MOVE), "Arms"),
];

/// The width of the direction ball.
const BALL: f32 = 96.0;

/// The pose, round its picture: a strip of commands, the weapon, the stage
/// picture, then the open section's controls.
pub(super) fn draw(ui: &Ui, app: &mut App, doc: Doc, actions: &mut Vec<Action>, play: &mut Play, view: &GripView) {
    let Some(grip) = app.vr_grip(doc) else { return };
    let mut draft = grip.draft.clone();
    let local = grip.local();

    crate::ui::kit::pane::window::body(ui, "##vr-pose-document", || {
        let invalid = draft.check().err();
        let preview_blocked = play.grip_preview_blocked(app);
        commands(ui, app, doc, actions, play, &draft, local, invalid.is_some(), preview_blocked.as_deref());

        let mut active = false;
        let tip = Tip::new("Weapon", "The path of the weapon tag this grip is for, as the game names it");
        let w = ui.content_region_avail()[0].min(420.0);
        TextField::new("grip-weapon", tip, "objects/weapons/...", w).show(ui, &mut draft.weapon);
        active |= ui.is_item_active();

        stage(ui, app, play, view);

        let open = SECTION.with(Cell::get).min(SECTIONS.len() - 1);
        if let Some(i) = crate::ui::kit::tools::icon_tabs(ui, "grip-section", &SECTIONS, open) {
            SECTION.with(|s| s.set(i));
        }
        let open = SECTION.with(Cell::get).min(SECTIONS.len() - 1);
        match open {
            0 => active |= cm_row(ui, "grip-contact", "Right hand contact", &mut draft.grip.p),
            1 => active |= support(ui, &mut draft),
            2 => active |= barrel(ui, &mut draft),
            _ => arms(ui, &mut draft),
        }

        if let Some(grip) = app.vr_grip_mut(doc) {
            grip.edit(draft.clone(), active);
        }
        if let Some(why) = &invalid {
            crate::ui::kit::feedback::copy_line(ui, "vr_grip-1", why, theme::ERROR);
        }
        if preview_blocked.is_none() {
            match play.grip.outcome() {
                Outcome::Sent => words::muted(ui, "Sending contact\u{2026}"),
                Outcome::Applied(_) => words::muted(ui, "Contact applied"),
                Outcome::Refused(why) => words::wrapped(ui, crate::plain::shown(why)),
                Outcome::Local(_) => {}
            }
        }
    });
}

/// The strip: undo and redo, save, and the contact preview on a paired game.
#[allow(clippy::too_many_arguments)]
fn commands(
    ui: &Ui,
    app: &mut App,
    doc: Doc,
    actions: &mut Vec<Action>,
    play: &mut Play,
    draft: &VrGripDoc,
    local: bool,
    invalid: bool,
    blocked: Option<&str>,
) {
    let (can_undo, can_redo) = app.doc_can(doc);
    let dirty = app.doc_dirty(doc);
    let bad = invalid.then_some("The pose is not valid: see the note under it");
    let history = [
        ToolItem::new(Mark::Font(icon::UNDO), "grip-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(icon::REDO), "grip-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
    ];
    let save = [ToolItem::new(Mark::Font(icon::SAVE), "grip-save", if local { "Save pose" } else { "Save to package" })
        .off(bad.or((!dirty).then_some("Nothing to save")))];
    let preview = [ToolItem::new(Mark::Font(icon::PLAY), "grip-preview", "Preview the contact in the game").off(bad.or(blocked))];
    action_group(ui, |row| {
        let toolbar_width = 4.0 * crate::ui::kit::tokens::density::control_h() + 2.0 * bar::strip_rule_width() + space::FIELD;
        match row.item(toolbar_width, |ui| crate::ui::kit::tools::icon_toolbar(ui, &[history.as_slice(), save.as_slice(), preview.as_slice()])) {
            Some((0, 0)) => actions.push(Action::UndoDoc(doc)),
            Some((0, _)) => actions.push(Action::RedoDoc(doc)),
            Some((1, _)) => actions.push(Action::SaveVrGrip(doc)),
            Some((2, _)) => play.grip_preview(app, draft),
            _ => {}
        }
        if let Some(why) = blocked {
            row.item(ui.calc_text_size(why)[0], |ui| {
                ui.align_text_to_frame_padding();
                words::muted(ui, why);
            });
        }
    });
}

/// The support hand: its idle palm and the foregrip's adjustment, how
/// fast the aim settles, and the shoulder. Whether a bar is held.
fn support(ui: &Ui, draft: &mut VrGripDoc) -> bool {
    let mut active = false;
    let on = draft.grip.support.is_some();
    if crate::ui::kit::button::switch(ui, "Support hand", "grip-support", on) {
        draft.grip.support = (!on).then_some(vr_grip::VrGripSupport {
            retail_palm: draft.grip.p,
            offset: [0.0; 3],
            settle_s: 0.0,
            shoulder: None,
        });
    }
    tips::says(ui, "The left hand steadies the weapon at the foregrip");
    let Some(support) = &mut draft.grip.support else {
        words::muted(ui, "One hand: the weapon is held by the contact alone");
        return active;
    };
    active |= cm_row(ui, "grip-palm", "Idle palm", &mut support.retail_palm);
    active |= cm_row(ui, "grip-foregrip", "Foregrip adjustment", &mut support.offset);
    let settle = ValueBar { label: "Aim settling", lo: 0.0, hi: super::props::window(support.settle_s, 1.0), decimals: 2, unit: "s" };
    tips::told(ui, crate::ui::kit::number::value_bar(ui, "grip-settle", &mut support.settle_s, 160.0, settle), "How long the gun takes to settle on where it is aimed");
    active |= ui.is_item_active();
    let shouldered = support.shoulder.is_some();
    if tips::told(ui, crate::ui::kit::button::switch(ui, "Shoulder contact", "grip-shoulder", shouldered), "Lets the stock rest on the shoulder, which steadies the gun") {
        support.shoulder = (!shouldered).then_some([0.0; 3]);
    }
    if let Some(contact) = &mut support.shoulder {
        active |= cm_row(ui, "grip-stock", "Stock", contact);
    }
    active
}

/// The barrel: its direction on a ball, the roll on a dial, and the muzzle.
/// Whether a control is held.
fn barrel(ui: &Ui, draft: &mut VrGripDoc) -> bool {
    let mut active = false;
    let (mut yaw, mut pitch) = axis_angles(draft.barrel.axis);
    action_group(ui, |row| {
        let turned = row.item(BALL, |ui| tips::told(ui, crate::ui::kit::adjust::direction_ball(ui, "grip-axis", &mut yaw, &mut pitch, BALL, -90.0), "Barrel: drag to point the gun out of the hand another way"));
        if turned {
            draft.barrel.axis = angles_axis(yaw, pitch);
        }
        active |= ui.is_item_active();
        let roll = Dial { label: "Roll", lo: -180.0, hi: 180.0, unit: "\u{b0}", decimals: 0, compass: true };
        let turned = row.item(roll.width(ui), |ui| tips::told(ui, crate::ui::kit::adjust::dial(ui, "grip-roll", &mut draft.barrel.roll_deg, roll), "How far the gun is turned about its barrel"));
        active |= turned || ui.is_item_active();
    });
    let muzzle = draft.barrel.tip.is_some();
    if tips::told(ui, crate::ui::kit::button::switch(ui, "Muzzle position", "grip-muzzle", muzzle), "Sets where shots leave the gun, in place of the model's own muzzle") {
        draft.barrel.tip = (!muzzle).then_some([0.0; 3]);
    }
    if let Some(tip) = draft.barrel.tip.as_mut() {
        active |= cm_row(ui, "grip-tip", "Muzzle", tip);
    }
    active
}

/// What each first-person arm does: drawn with the weapon, hidden, or
/// hidden while its controller is untracked.
fn arms(ui: &Ui, draft: &mut VrGripDoc) {
    for (label, id, arm) in [("Right arm", "grip-arm-right", &mut draft.arms.right), ("Left arm", "grip-arm-left", &mut draft.arms.left)] {
        words::coloured(ui, theme::DIM, label);
        let at = ARMS.iter().position(|a| *a == *arm).unwrap_or(0);
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Rigid", "Hidden", "Untracked"], &["Always draws the arm, held to the gun", "Never draws the arm", "Draws the arm, but not while its controller is lost"], id, at) {
            *arm = ARMS[i];
        }

    }
}

const ARMS: [VrGripArm; 3] = [VrGripArm::Rigid, VrGripArm::Hide, VrGripArm::HideUntracked];

/// A point of the weapon's frame (world units) as three short bars in
/// centimetres under a caption: their span, shared, widens when a value
/// outgrows it. Whether a bar is held.
fn cm_row(ui: &Ui, id: &str, caption: &str, position: &mut [f32; 3]) -> bool {
    words::coloured(ui, theme::DIM, caption);
    let cm = position.map(|value| value * CM_PER_UNIT);
    let half = cm.iter().map(|v| super::props::window(*v, 25.0)).fold(0.0, f32::max);
    let gap = space::icon();
    let width = ((ui.content_region_avail()[0] - 2.0 * gap) / 3.0).clamp(48.0, 96.0);
    let mut active = false;
    action_group_spaced(ui, gap, |row| {
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let mut v = cm[i];
            let bar = ValueBar { label: axis, lo: -half, hi: half, decimals: 1, unit: "cm" };
            let changed = row.item(width, |ui| tips::told(ui, crate::ui::kit::number::value_bar(ui, &format!("{id}-{axis}"), &mut v, width, bar), format!("How far along {axis} it sits from the gun's own place")));
            if changed {
                position[i] = v / CM_PER_UNIT;
            }
            active |= ui.is_item_active();
        }
    });
    active
}

/// The direction of `axis` as yaw (counter-clockwise from +x seen from
/// above, 0 to 360) and pitch (up from the horizon), in degrees.
fn axis_angles(axis: [f32; 3]) -> (f32, f32) {
    let len = axis.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len.is_nan() || len <= 1e-6 {
        return (0.0, 0.0);
    }
    let a = axis.map(|c| c / len);
    (a[1].atan2(a[0]).to_degrees().rem_euclid(360.0), a[2].clamp(-1.0, 1.0).asin().to_degrees())
}

/// The unit axis that looks along `yaw` and `pitch` (degrees).
fn angles_axis(yaw: f32, pitch: f32) -> [f32; 3] {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
}

/// The stage: Draft, Game or Diff of the grip, and the picture of the one
/// chosen. Draft is the default and needs no game; Game and Diff are for a
/// paired game and say why they are off when there is none.
fn stage(ui: &Ui, app: &mut App, play: &Play, view: &GripView) {
    let paired = play.is_paired();
    const VIEWS: [StageView; 3] = [StageView::Draft, StageView::Game, StageView::Diff];
    let on = VIEWS.iter().position(|v| *v == app.bench_stage.view).unwrap_or(0);
    let none = (!paired).then_some("Needs a paired game: Draft is ick's own render.");
    if let Some(i) = crate::ui::kit::tabs::segmented_all(ui, &["Draft", "Game", "Diff"], &["The grip as set here, drawn by ick", "The grip as the running game draws it", "Lights up where the two pictures differ"], &[None, none, none], "grip-stage", on) {
        app.bench_stage.view = VIEWS[i];
    }
    if let Some(why) = &view.note {
        words::muted(ui, why);
    }
    if let Some(why) = &view.error {
        words::wrapped(ui, crate::plain::shown(why));
    }
    if let Some((_, _, id, size)) = &view.shown {
        let width = ui.content_region_avail()[0].clamp(160.0, size[0] as f32);
        ui.image(id.texture_id(), [width, width * size[1] as f32 / size[0] as f32]);
        words::muted(ui, "Side (left) and top (right). Trigger hand in blue, support palm in green, shoulder in purple.");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_reads_back_as_the_axis_it_came_from() {
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.6, 0.0, 0.8], [0.0, -0.6, -0.8]] {
            let (yaw, pitch) = axis_angles(axis);
            let back = angles_axis(yaw, pitch);
            for i in 0..3 {
                assert!((back[i] - axis[i]).abs() < 1e-4, "{axis:?} came back {back:?}");
            }
        }
        assert_eq!(axis_angles([0.0; 3]), (0.0, 0.0));
        // A long axis keeps its direction, not its length.
        assert!((axis_angles([0.0, 5.0, 0.0]).0 - 90.0).abs() < 1e-4);
    }

    #[test]
    fn the_sections_have_distinct_marks() {
        for (i, (mark, _)) in SECTIONS.iter().enumerate() {
            assert!(SECTIONS[..i].iter().all(|(m, _)| m != mark));
        }
    }
}
