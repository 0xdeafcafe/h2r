//! The Poses tab's **Save as animation** card
//! (docs/apps/studio/pose-studio.md, "Save as animation"): the clip's name,
//! the action it plays as, its length, where the graph lists it, and
//! **Save animation**, which goes to the edit target as every save does. It calls
//! `App::pose_save_animation`, as `pose.animation.save` does.

use super::*;
use crate::app::anim::DraftPlacement;
use crate::app::assets::CopyRefusal;
use crate::app::pose_clip::{FRAMES, MAX_FRAMES, action_for};

/// The card's fields.
pub(super) struct ClipForm {
    name: String,
    frames: usize,
    placement: DraftPlacement,
}

impl Default for ClipForm {
    fn default() -> Self {
        Self { name: String::new(), frames: FRAMES, placement: DraftPlacement::default() }
    }
}

/// Where the clip plays, on the menu: "Any" when nothing narrows it.
fn place(p: &DraftPlacement) -> String {
    let set: Vec<&str> = [&p.mode, &p.class, &p.weapon_type].into_iter().map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "any").collect();
    if set.is_empty() { "Any".to_owned() } else { set.join(", ") }
}

pub(super) fn clip_form(ui: &Ui, app: &mut App, form: &mut ClipForm) {
    let column = controls::field_column(ui, &[("Name", ""), ("Action", ""), ("Length", "frames"), ("Plays in", "")]);
    controls::field_row(ui, "Name", "", column, |w| {
        ui.set_next_item_width(w);
        ui.input_text("##pose-clip-name", &mut form.name).hint("Name the animation").build();
        ui.set_item_tooltip("The same name again writes this pose into the same animation");
    });
    let action = action_for(&form.name);
    controls::field_row(ui, "Action", "", column, |w| {
        ui.set_next_item_width(w);
        let hint = if action.is_empty() { "As the name" } else { action.as_str() };
        ui.input_text("##pose-clip-action", &mut form.placement.action).hint(hint).build();
        ui.set_item_tooltip("The action the game and scripts play it by");
    });
    let mut refused = None;
    controls::field_row(ui, "Length", "frames", column, |w| {
        let took = controls::sheet::integer(ui, "##pose-clip-frames", form.frames as i64, w, 1.0, 1, MAX_FRAMES as i64, None);
        if let Some(n) = took.taken {
            form.frames = usize::try_from(n).unwrap_or(FRAMES);
        }
        refused = took.refused;
        ui.set_item_tooltip("How long the pose is held: 30 frames a second");
    });
    if let Some(why) = refused {
        controls::field_note(ui, &why, column, Some(theme::ERROR));
    }
    controls::field_row(ui, "Plays in", "", column, |w| {
        let shown = place(&form.placement);
        if let Some(_menu) = controls::field_menu_w(ui, "Plays in", &shown, "pose-clip-place", "The mode, weapon class and weapon type it plays in", w) {
            let fields = controls::field_column(ui, &[("Mode", ""), ("Class", ""), ("Weapon type", "")]);
            for (label, id, value) in [
                ("Mode", "##pose-clip-mode", &mut form.placement.mode),
                ("Class", "##pose-clip-class", &mut form.placement.class),
                ("Weapon type", "##pose-clip-type", &mut form.placement.weapon_type),
            ] {
                ui.align_text_to_frame_padding();
                ui.text_disabled(label);
                ui.same_line_with_pos(fields + 24.0);
                ui.set_next_item_width(180.0);
                ui.input_text(id, value).hint("any").build();
            }
        }
    });
    let posed = app.pose_character().ok().map(|c| c.doc).and_then(|d| app.anim_doc(d).ok()).is_some_and(|d| d.channels().next().is_some());
    let off = if !posed {
        Some("Pose the character first")
    } else if form.name.trim().is_empty() {
        Some("Name the animation first")
    } else {
        None
    };
    let target = app.write_target_name();
    let pressed = controls::action_row(ui, column, |g| g.action_off("Save animation", "pose-clip-save", off));
    if off.is_none() {
        ui.set_item_tooltip("Save it as an animation of the character's graph");
    }
    controls::field_note(ui, &format!("Saves to {target}"), column, None);
    if !pressed {
        return;
    }
    let name = form.name.trim().to_owned();
    let saved = app.save_package(None).and_then(|package| {
        app.pose_save_animation(&name, form.frames, &form.placement, &package).map(|clip| clip.line(&name)).map_err(|e| match e {
            CopyRefusal::Params(why) | CopyRefusal::Refused(why) | CopyRefusal::Failed(why) => why,
        })
    });
    said(app, saved);
}
