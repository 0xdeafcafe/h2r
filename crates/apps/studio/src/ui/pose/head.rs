//! The page's head (`controls::page_head`) and its stat line.

use super::*;

/// The page's head (`controls::page_head`): the mark, **Pose**, and the
/// character and the map it came from as the subtitle; then a message the
/// page said (a failure, a save, a reset) as the body's stat line. The
/// head holds no commands: Change… is the Character card's, Reset pose and
/// Mirror pose the Whole pose card's, and Undo and Redo the app's (Cmd+Z,
/// Edit > Undo: a step of the graph's document, `EditOwner::Doc`).
pub(super) fn head(ui: &Ui, app: &mut App) {
    let subtitle = match &app.pose.character {
        Some(c) => match &c.map {
            Some(map) => format!("{} \u{b7} {map}", short_name(&c.name)),
            None => short_name(&c.name).to_owned(),
        },
        None => "No character".to_owned(),
    };
    let band = controls::page_head(ui, (icon::RUN, theme::DIM), "Pose", &subtitle, 0.0);
    band.end();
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
