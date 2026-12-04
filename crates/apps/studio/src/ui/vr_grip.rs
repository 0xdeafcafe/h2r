//! The native editor for a weapon's authored first-person VR pose.
use agent_proto::vr_grip::VrGripArm;
use dear_imgui_rs::Ui;

use crate::app::{Action, App, Doc};
use crate::play::{
    Play,
    grip::{CM_PER_UNIT, Outcome},
};

pub(super) fn draw(ui: &Ui, app: &mut App, doc: Doc, actions: &mut Vec<Action>, play: &mut Play) {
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

        ui.separator();
        ui.text("Barrel");
        ui.set_next_item_width(270.0);
        ui.input_float3("Axis", &mut draft.barrel.axis).build();
        active |= ui.is_item_active();
        ui.set_next_item_width(110.0);
        ui.input_float("Roll (°)", &mut draft.barrel.roll_deg);
        active |= ui.is_item_active();
        let mut muzzle = draft.barrel.tip.is_some();
        if ui.checkbox("Muzzle position", &mut muzzle) {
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
    ui.set_next_item_width(175.0);
    if let Some(_combo) = ui.begin_combo(label, name(*current)) {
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
