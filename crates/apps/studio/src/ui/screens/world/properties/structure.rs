//! A ready-made structure that stands in the map: where, and how far the
//! map is with being built with it (docs/apps/studio/structure-pack.md,
//! "Moved by hand").

use scenario_edit::geometry::{Vec3, sub};

use super::placed::halves;
use super::shown;
use crate::app::Action;
use crate::app::shortcuts::Command;
use crate::app::standing::{Stage, StandAction};
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::{Change, Number, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::{land, parts, structures};
use crate::ui::shell::Cx;

pub(super) struct Structure {
    open: [bool; 2],
}

impl Default for Structure {
    fn default() -> Self {
        Self { open: [true; 2] }
    }
}

impl Structure {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(s) = cx.app.session.selected_stood() else { return };
        let (id, name, at, yaw) = (s.id, s.name.clone(), s.position, s.yaw);
        let across = (!s.bounds.is_empty()).then(|| sub(s.bounds.max, s.bounds.min));
        form::band(ui, "structure", &name, &format!("structure {id}"), &mut self.open[0]);
        if self.open[0] {
            facts(cx, id, across);
            let turn = degrees(yaw);
            if let Some((at, turn)) = place(cx, at, turn) {
                cx.actions.push(Action::Stand(StandAction::Drag { id, at, turn }));
            }
            acts(cx);
        }
        let stage = cx.app.stage();
        form::band(ui, "structure-build", "In the map", note(&stage), &mut self.open[1]);
        if self.open[1] {
            build(cx, &stage);
        }
    }
}

/// `yaw` as the pane has it: degrees, from 0 up to 360.
fn degrees(yaw: f32) -> f32 {
    let turn = (yaw.to_degrees() * 100.0).round() / 100.0;
    turn.rem_euclid(360.0) + 0.0
}

/// What the pack says of it, or the map of a building, which is `across`.
fn facts(cx: &Cx<'_, '_>, id: u32, across: Option<Vec3>) {
    let ui = cx.ui;
    if let Some(b) = cx.app.standing.building(id) {
        shown(ui, "structure-from", Tip::new("From", "The file the Building tool made it from"), &b.file);
        match across {
            Some(across) => shown(ui, "structure-size", Tip::new("Size", "Its width, its depth and its height"), &structures::size(across)),
            None => parts::lines(ui, Icon::Warning, theme::WARN, "This machine does not have its shape. Make it again with the Building tool"),
        }
        return;
    }
    let Some(is) = cx.app.standing.summary(id) else {
        let words = "Your pack of structures does not have this one. Run h2 structures pack to build it from your disc";
        return parts::lines(ui, Icon::Warning, theme::WARN, words);
    };
    shown(ui, "structure-from", Tip::new("From", "The level of your disc it is cut from"), &is.from);
    shown(ui, "structure-size", Tip::new("Size", "Its width, its depth and its height"), &structures::size(is.size));
    shown(ui, "structure-faces", Tip::new("Triangles", "What it adds to the level's shape"), &theme::thousands(is.triangles));
}

/// Its place and its turn, when either was changed.
fn place(cx: &Cx<'_, '_>, mut at: Vec3, mut turn: f32) -> Option<(Vec3, f32)> {
    let ui = cx.ui;
    let mut changed = false;
    let tip = Tip::new("Position", "Where its middle stands on the ground").note("World units");
    land::property(ui, "structure-at", tip, None, |width| {
        let field = Vector { id: "structure-at", tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
        changed |= field.show(ui, &mut at).changed;
    });
    let tip = Tip::new("Turn", "Which way its front faces, round from X towards Y").note("Degrees");
    land::property(ui, "structure-turn", tip, None, |w| {
        changed |= Number::new("structure-turn", tip, w).step(0.5, 1).unit("\u{b0}").show(ui, &mut turn);
    });
    changed.then_some((at, turn))
}

fn acts(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    land::acts(ui, |w| {
        let each = halves(w, 3);
        if Button::new("structure-go", "Go to it", "Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).width(each).show(ui) {
            cx.actions.push(Action::FocusSelected);
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        if Button::new("structure-duplicate", "Duplicate", "Stands another one beside it").key(Bound::Shell(Command::Duplicate)).width(each).show(ui) {
            cx.actions.push(Action::Duplicate);
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let delete = Button::new("structure-delete", "Delete", "Takes it out of the level").key(Bound::Shell(Command::Delete));
        if delete.tone(Tone::Danger).width(each).show(ui) {
            cx.actions.push(Action::Delete);
        }
    });
}

/// The stage in a word or two, for the band's end.
fn note(stage: &Stage) -> &'static str {
    match stage {
        Stage::Built => "built",
        Stage::Building { .. } => "building",
        Stage::Failed(_) => "not built",
        Stage::Soon | Stage::Unsaved | Stage::Waits(_) => "waits",
    }
}

/// How far a build is that takes as long as the last one did. None with none
/// to go by; it is never full before it is done.
fn part(secs: f32, took: Option<f32>) -> Option<f32> {
    took.filter(|took| *took > 0.0).map(|took| (secs / took).min(0.95))
}

fn build(cx: &mut Cx<'_, '_>, stage: &Stage) {
    let ui = cx.ui;
    let (icon, ink) = match stage {
        Stage::Built => (Icon::Done, theme::OK),
        Stage::Failed(_) => (Icon::Error, theme::ERROR),
        Stage::Unsaved => (Icon::Warning, theme::WARN),
        Stage::Soon | Stage::Building { .. } | Stage::Waits(_) => (Icon::Info, theme::TEXT),
    };
    let took = cx.app.structures_took();
    let mut words = stage.words();
    if let (Stage::Building { .. }, Some(took)) = (stage, took) {
        words.push_str(&format!(". The last build took {took:.0} s"));
    }
    parts::lines(ui, icon, ink, &words);
    match stage {
        Stage::Building { secs, .. } => land::progress(ui, part(*secs, took)),
        Stage::Unsaved => land::acts(ui, |w| {
            let save = Button::new("structure-save", "Save and build", "Saves the map, which is then built again with its structures");
            if save.tone(Tone::Primary).width(w).show(ui) {
                cx.actions.push(Action::Save);
            }
        }),
        Stage::Failed(_) => {
            let outdated = cx.app.structures_outdated();
            land::acts(ui, |w| {
                let each = halves(w, if outdated { 2 } else { 1 });
                if Button::new("structure-again", "Try again", "Builds the map with its structures again").tone(Tone::Primary).width(each).show(ui) {
                    cx.actions.push(Action::Stand(StandAction::Retry));
                }
                if outdated {
                    ui.same_line_with_spacing(0.0, space::WORD);
                    let does = "Your pack cuts one of the structures another way than this map has it: takes the pack's";
                    if Button::new("structure-renew", "Use my pack's cut", does).width(each).show(ui) {
                        cx.actions.push(Action::Stand(StandAction::Renew));
                    }
                }
            });
        }
        Stage::Built | Stage::Soon | Stage::Waits(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_never_full_before_it_is_done() {
        assert_eq!(part(5.0, None), None);
        assert_eq!(part(5.0, Some(20.0)), Some(0.25));
        assert_eq!(part(60.0, Some(20.0)), Some(0.95));
    }

    #[test]
    fn a_turn_is_shown_once_round() {
        assert_eq!(degrees(0.0), 0.0);
        assert_eq!(degrees(-std::f32::consts::FRAC_PI_2), 270.0);
        assert_eq!(degrees(std::f32::consts::TAU), 0.0);
    }
}
