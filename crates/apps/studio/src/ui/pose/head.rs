//! The page's head (`controls::page_head`) and its stat line.

use super::*;

/// The page's head (`controls::page_head`): the mark, **Pose**, the
/// character and its map as the subtitle, and the pose's commands; then
/// the last message as the body's stat line. Undo and Redo are the app's
/// (Cmd+Z, Edit > Undo: `EditOwner::Pose`), so the head has none.
pub(super) fn head(ui: &Ui, app: &mut App) {
    use controls::drawer::Act;
    let subtitle = match &app.pose.character {
        Some(c) => match app.shown_map_name() {
            Some(map) => format!("{} \u{b7} {map}", short_name(&c.name)),
            None => short_name(&c.name).to_owned(),
        },
        None => "No character".to_owned(),
    };
    let reset = keys::tip("Every bone back to the model's rest pose, one step", "reset_pose");
    let mirror = keys::tip("Swap the pose left for right across the character's middle", "mirror_pose");
    let mut acts = vec![Act::button("Change character\u{2026}", "pose-choose", ButtonKind::Secondary)
        .tip("Pick a character of any map of the source")];
    if app.pose.character.is_some() {
        acts.push(Act::button("Reset pose", "pose-reset-all", ButtonKind::Secondary).tip(&reset));
        acts.push(Act::button("Mirror pose", "pose-mirror-all", ButtonKind::Secondary).tip(&mirror));
    }
    let right = controls::page_head::acts_width(ui, &acts);
    let mut band = controls::page_head(ui, (icon::RUN, theme::DIM), "Pose", &subtitle, right);
    let clicked = band.acts(&acts);
    band.end();
    match clicked {
        Some(0) => app.pose_open_picker(),
        Some(1) => reset_pose(app),
        Some(2) => mirror_pose(app),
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

/// Every bone back to rest, one step, said in the stat line.
pub(super) fn reset_pose(app: &mut App) {
    let r = app.pose_reset(None).map(|n| format!("Back to rest: {n} keys removed")).map_err(|e| e.to_string());
    said(app, r);
}

/// The pose mirrored, one step, said in the stat line.
pub(super) fn mirror_pose(app: &mut App) {
    let r = app.pose_mirror(None).map(|b| format!("Mirrored: {} bones", b.len())).map_err(|e| e.to_string());
    said(app, r);
}
