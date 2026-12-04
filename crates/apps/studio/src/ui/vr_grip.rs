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
        ui.separator();
        draft_picture(ui, &draft);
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

/// The Draft: the weapon, the hand and the contact drawn from `doc`, no game
/// needed, redrawn from the document each frame (`app::grip_draft`).
/// **Preview contact in game** below is the Game view of the same grip.
fn draft_picture(ui: &Ui, doc: &agent_proto::VrGripDoc) {
    use crate::app::grip_draft::{BACKGROUND, Draft, Prim, SIZE, imgui_colour};
    ui.text("Draft");
    ui.text_disabled("Side (left) and top (right). Barrel, hand box and thumb, contact.");
    let origin = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0].clamp(160.0, SIZE[0] as f32);
    let k = width / SIZE[0] as f32;
    ui.dummy([width, SIZE[1] as f32 * k]);
    let dl = ui.get_window_draw_list();
    let at = |p: [f32; 2]| [origin[0] + p[0] * k, origin[1] + p[1] * k];
    dl.add_rect(origin, at([SIZE[0] as f32, SIZE[1] as f32]), imgui_colour(BACKGROUND))
        .filled(true)
        .build();
    let Some(draft) = Draft::of(doc) else {
        ui.text_disabled("No draft: fix the grip's problem above.");
        return;
    };
    for prim in &draft.prims {
        match *prim {
            Prim::Line { a, b, width, colour } => {
                dl.add_line(at(a), at(b), imgui_colour(colour)).thickness(width * k).build();
            }
            Prim::Disc { c, r, colour } => {
                dl.add_circle(at(c), r * k, imgui_colour(colour)).filled(true).build();
            }
            Prim::Square { c, half, colour } => {
                dl.add_rect(
                    at([c[0] - half, c[1] - half]),
                    at([c[0] + half, c[1] + half]),
                    imgui_colour(colour),
                )
                .filled(true)
                .build();
            }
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
