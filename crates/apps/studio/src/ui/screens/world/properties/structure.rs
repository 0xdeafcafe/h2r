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
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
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
            if let Some((at, turn)) = structures::transform(cx, at, turn, None) {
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
    if let Some((from, size, triangles)) = cx.app.standing.part(id) {
        shown(ui, "structure-from", Tip::new("From", "What it is all of, or a part of"), &from);
        shown(ui, "structure-size", Tip::new("Size", "Its width, its depth and its height"), &structures::size(size));
        shown(ui, "structure-faces", Tip::new("Triangles", "What it adds to the level's shape"), &crate::ui::kit::words::thousands(triangles));
        return;
    }
    let Some(is) = cx.app.standing.summary(id) else {
        #[cfg(feature = "native")]
        let words = "Your pack of structures does not have this one. Run h2 structures pack to build it from your disc";
        #[cfg(not(feature = "native"))]
        let words = "The level it comes from is not cut from your disc yet. Cut it in the Library, under Structures";
        return parts::lines(ui, Icon::Warning, theme::WARN, words);
    };
    shown(ui, "structure-from", Tip::new("From", "The level of your disc it is cut from"), &is.from);
    shown(ui, "structure-size", Tip::new("Size", "Its width, its depth and its height"), &structures::size(is.size));
    shown(ui, "structure-faces", Tip::new("Triangles", "What it adds to the level's shape"), &crate::ui::kit::words::thousands(is.triangles));
}

fn acts(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    land::action_row(ui, |w, buttons| {
        let each = halves(w, 3);
        if buttons.show(Button::new("structure-go", "Go to it", "Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).width(each)) {
            cx.actions.push(Action::FocusSelected);
        }
        if buttons.show(Button::new("structure-duplicate", "Duplicate", "Stands another one beside it").key(Bound::Shell(Command::Duplicate)).width(each)) {
            cx.actions.push(Action::Duplicate);
        }
        let delete = Button::new("structure-delete", "Delete", "Takes it out of the level").key(Bound::Shell(Command::Delete));
        if buttons.show(delete.width(each)) {
            cx.actions.push(Action::Delete);
        }
    });
}

/// The stage in a word or two, for the band's end.
fn note(stage: &Stage) -> &'static str {
    match stage {
        Stage::Built => "built",
        Stage::Building { .. } => "building",
        Stage::Failed(_) | Stage::TooMuch(_) => "not built",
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
        Stage::Unsaved | Stage::TooMuch(_) => (Icon::Warning, theme::WARN),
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
            land::action_row(ui, |w, buttons| {
                let each = halves(w, if outdated { 2 } else { 1 });
                if buttons.show(Button::new("structure-again", "Try again", "Builds the map with its structures again").tone(Tone::Primary).width(each)) {
                    cx.actions.push(Action::Stand(StandAction::Retry));
                }
                if outdated {
                    let does = "Your pack cuts one of the structures another way than this map has it: takes the pack's";
                    if buttons.show(Button::new("structure-renew", "Use my pack's cut", does).width(each)) {
                        cx.actions.push(Action::Stand(StandAction::Renew));
                    }
                }
            });
        }
        Stage::Built | Stage::Soon | Stage::Waits(_) | Stage::TooMuch(_) => {}
    }
}

#[cfg(all(test, feature = "native"))]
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
