//! The plan of a block-out (docs/apps/studio/blockout.md, "Sketch to
//! terrain"): marks drawn over a sketch from above, and the brushes that are
//! made from them.

use plan_gen::Section;

use crate::app::plan_draft::{Lineage, Status, status};
use crate::app::plan_marks::{Bench, Op, Row as Mark, kind_name};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// What a press in the picture draws, in the order of the list.
const DRAWS: [(&str, Option<Section>); 4] = [("Nothing", None), ("Regions", Some(Section::Regions)), ("Paths", Some(Section::Paths)), ("Points", Some(Section::Points))];

/// Whose the picture is that the page's picker was opened for.
#[cfg(not(feature = "native"))]
const SKETCH: &str = "blockout-sketch";

#[derive(Default)]
pub(super) struct Plan {
    /// Why the last thing asked for was refused.
    refused: Option<String>,
}

fn icon(section: Section) -> Icon {
    match section {
        Section::Regions => Icon::Marquee,
        Section::Paths => Icon::Path,
        Section::Points => Icon::Point,
    }
}

/// How a mark is used, in its row and its tooltip.
fn said(s: Status) -> (&'static str, &'static str) {
    match s {
        Status::Makes => ("makes brushes", "Brushes are made from it"),
        Status::Unsupported => ("kept", "It is kept in the plan. Nothing is made from it yet"),
        Status::Unread => ("not known", "No brush is made from a word that is not in the list"),
    }
}

/// Whose plan it is, and whether brushes may be made from it.
fn whose(b: &Bench) -> (Level, &'static str) {
    match b.lineage {
        None if b.proposal.is_some() => (Level::Info, "These brushes are proposed from the level's plan. Take them or leave them"),
        None => (Level::Info, "No plan yet. Pick what to draw, and draw it over the level"),
        Some(Lineage::Hand) => (Level::Info, "Drawn by hand"),
        Some(Lineage::Agent) if b.approved => (Level::Done, "Read from a sketch by an agent, and approved"),
        Some(Lineage::Agent) => (Level::Warning, "Read from a sketch by an agent. Approve it in Review first"),
    }
}

/// The word for what a mark is, from the list its kind has.
fn tip(cx: &Cx<'_, '_>, id: &str, field: Tip<'_>, section: Section, now: &str) -> Option<&'static str> {
    let words = section.vocabulary();
    let names: Vec<String> =
        words.iter().map(|w| if status(section, w) == Status::Makes { w.replace('-', " ") } else { format!("{}, not made yet", w.replace('-', " ")) }).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let on = words.iter().position(|w| *w == now).unwrap_or(words.len());
    land::one_of(cx.ui, id, field, &names, on).map(|n| words[n])
}

impl Plan {
    fn told<T>(&mut self, done: Result<T, String>) {
        self.refused = done.err();
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(map) = cx.app.blockout.map().map(str::to_owned) else {
            land::say(ui, Level::Info, "Turn block-out on in a level of yours to plan it");
            return;
        };
        let b = cx.app.plan_bench(&map);
        if let Some(why) = &self.refused {
            land::say(ui, Level::Error, why);
        }
        let (level, words) = whose(&b);
        land::say(ui, level, words);
        let names = DRAWS.map(|d| d.0);
        let on = DRAWS.iter().position(|d| d.1 == b.tool.kind).unwrap_or(0);
        if let Some(n) = land::one_of(ui, "plan-tool", Tip::new("Draw", "What a press in the picture draws, seen from above"), &names, on) {
            cx.app.plan_tool(DRAWS[n].1);
        }
        if let Some(kind) = b.tool.kind {
            let field = Tip::new("The next is", "What the next mark stands for");
            if let Some(to) = tip(cx, "plan-new-tip", field, kind, b.tool.tip(kind)) {
                cx.app.plan.tool.set_tip(kind, to);
            }
        }
        if let Some(hint) = b.tool.hint() {
            land::say(ui, Level::Info, &hint);
        }
        for mark in &b.rows {
            self.mark(cx, mark, b.tool.picked.as_deref() == Some(mark.id.as_str()));
        }
        self.sketch(cx, &b);
        self.make(cx, &b);
    }

    fn mark(&mut self, cx: &mut Cx<'_, '_>, mark: &Mark, on: bool) {
        let ui = cx.ui;
        let (note, does) = said(mark.status);
        let id = format!("plan-mark-{}", mark.id);
        let row = Row::new(&id, &mark.id).list().icon(icon(mark.section)).note(note).selected(on, cx.focused).does(does);
        let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes this mark out of the plan").show(ui);
        if hit.trail {
            let done = cx.app.desk_mut().plan_gesture(&Op::Remove { id: mark.id.clone() });
            return self.told(done);
        }
        if hit.clicked {
            cx.app.plan.tool.picked = Some(mark.id.clone());
        }
        if on {
            let name = format!("This {}", kind_name(mark.section));
            if let Some(to) = tip(cx, "plan-mark-tip", Tip::new(&name, "What the picked mark stands for"), mark.section, &mark.tip) {
                let done = cx.app.desk_mut().plan_gesture(&Op::Tip { id: mark.id.clone(), tip: to.to_owned() });
                self.told(done);
            }
        }
    }

    /// The picture that is drawn over, and how large it is in the level.
    fn sketch(&mut self, cx: &mut Cx<'_, '_>, b: &Bench) {
        let ui = cx.ui;
        let words = match b.sketch {
            Some(([w, h], each)) => format!("Over a sketch {:.1} by {:.1} units", f64::from(w) * each, f64::from(h) * each),
            None => "Over no sketch. A picture of the level from above can be laid under the plan".to_owned(),
        };
        land::say(ui, Level::Info, &words);
        #[cfg(feature = "native")]
        let none = (!cx.studio.dialogs).then_some("Files cannot be picked here");
        #[cfg(not(feature = "native"))]
        let none = None;
        let (mut bring, mut size) = (false, false);
        land::action_row(ui, |w, buttons| {
            let half = land::half(w);
            bring = buttons.show(Button::new("plan-import", "Bring in a sketch", "A picture to draw over: PNG or JPEG").width(half).off(none));
            let off = b.sketch.is_none().then_some("Bring in a sketch first");
            size = buttons.show(Button::new("plan-scale", "Set its size", "Press two points of it that are a known length apart").width(half).off(off));
        });
        #[cfg(not(feature = "native"))]
        {
            if bring {
                cx.app.ask_picture(SKETCH);
            }
            if let Some(file) = cx.app.picked_picture(SKETCH) {
                let done = cx.app.plan_import_sketch(&file);
                self.told(done);
            }
        }
        #[cfg(feature = "native")]
        if bring && let Some(file) = FileDialog::new().set_title("Choose a sketch").add_filter("PNG or JPEG", &["png", "jpg", "jpeg"]).pick_file() {
            let done = cx.app.plan_import_sketch(&file);
            self.told(done);
        }
        if size {
            cx.app.plan_scale_start();
        }
        let Some(pick) = b.tool.scale.as_ref() else { return };
        let both = pick.points.len() == 2;
        if both {
            let mut length = pick.length;
            let field = Tip::new("They are", "How far apart the two points are in the level");
            let mut changed = false;
            land::property(ui, "plan-scale-length", field, None, |w| {
                changed = Number::new("plan-scale-length", field, w).ends([0.01, 10_000.0]).step(0.05, 2).unit("units").show(ui, &mut length);
            });
            if changed && let Some(s) = cx.app.plan.tool.scale.as_mut() {
                s.length = length.max(0.01);
            }
        }
        let mut answer = None;
        land::action_row(ui, |w, buttons| {
            let half = land::half(w);
            let off = (!both).then_some("Press the two points in the picture first");
            if buttons.show(Button::new("plan-scale-apply", "Use it", "Makes the sketch that large").tone(Tone::Primary).width(half).off(off)) {
                answer = Some(true);
            }
            if buttons.show(Button::new("plan-scale-cancel", "Cancel", "Leaves the sketch as large as it is").width(half)) {
                answer = Some(false);
            }
        });
        match answer {
            Some(true) => {
                let done = cx.app.plan_scale_apply();
                self.told(done);
            }
            Some(false) => cx.app.plan.tool.scale = None,
            None => {}
        }
    }

    /// The brushes made from the marks, shown before they are taken.
    fn make(&mut self, cx: &mut Cx<'_, '_>, b: &Bench) {
        let ui = cx.ui;
        let mut asked = false;
        land::action_row(ui, |w, buttons| {
            let does = "Makes brushes from the marks, to look at before they are taken";
            asked = buttons.show(Button::new("plan-generate", "Make the brushes", does).width(land::half(w)).off(b.generate_off));
        });
        if asked {
            let done = cx.app.plan_bench_generate();
            self.told(done);
        }
        let Some(p) = &b.proposal else { return };
        land::say(ui, if p.ready { Level::Info } else { Level::Warning }, &p.line);
        if !p.ready {
            return;
        }
        let mut take = None;
        land::action_row(ui, |w, buttons| {
            let half = land::half(w);
            if buttons.show(Button::new("plan-accept", "Take them", "Puts these brushes in the level, as one step of Undo").tone(Tone::Primary).width(half)) {
                take = Some(true);
            }
            if buttons.show(Button::new("plan-discard", "Leave them", "Puts these brushes away. The marks stay").width(half)) {
                take = Some(false);
            }
        });
        if let Some(take) = take {
            let done = if take { cx.app.plan_accept(p.id).map(drop) } else { cx.app.plan_discard(p.id).map(drop) };
            self.told(done.map_err(|e| e.message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_that_makes_nothing_says_so() {
        assert_eq!(said(Status::Makes).0, "makes brushes");
        assert!(said(Status::Unsupported).1.contains("Nothing is made"));
        assert_ne!(said(Status::Unread).0, said(Status::Unsupported).0);
    }

    #[test]
    fn every_kind_of_mark_can_be_drawn() {
        for section in Section::ALL {
            assert!(DRAWS.iter().any(|d| d.1 == Some(section)), "{}", kind_name(section));
        }
    }
}
