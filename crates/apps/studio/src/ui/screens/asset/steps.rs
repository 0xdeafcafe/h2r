//! The steps of an asset as a tree: what each has, and what is missing.

use std::collections::BTreeSet;

use asset_flow::{State, Step, StepId};

use super::act;
use crate::app::asset_docs::AssetAction;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::feedback;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Steps {
    /// The steps opened or shut by hand, against what they would be.
    turned: BTreeSet<(u64, StepId)>,
    was: Option<(u64, StepId)>,
}

pub(super) fn icon(step: StepId) -> Icon {
    match step {
        StepId::Concept => Icon::Picture,
        StepId::Model => Icon::Mesh,
        StepId::Materials => Icon::Material,
        StepId::Physics => Icon::Wheel,
        StepId::Damage => Icon::Split,
        StepId::Effects => Icon::Effect,
        StepId::Sounds => Icon::Sound,
        StepId::TryIt => Icon::Play,
    }
}

/// `objects\vehicles\warthog\warthog` of an address, as `warthog`.
pub(super) fn leaf(address: &str) -> String {
    address.rsplit(['\\', '/', ':']).next().unwrap_or(address).replace('_', " ")
}

fn note(state: &State) -> String {
    match state {
        State::Done => "Done".into(),
        State::Missing => "Missing".into(),
        State::CanWait => "Can wait".into(),
        State::Borrowed(from) => format!("From {}", leaf(from)),
    }
}

/// What is said of a step in the tree. The one that is open says what it
/// lacks under it, so it says nothing itself until it is done.
fn step_says(step: &Step, now: StepId) -> String {
    if step.id == StepId::TryIt || step.id == now && step.state != State::Done {
        return String::new();
    }
    if step.id == StepId::Model && step.state == State::Missing && !step.faults.is_empty() {
        // The model is there.
        return format!("{} to fix", step.faults.len());
    }
    note(&step.state)
}

/// What is said of one of a step's parts. `tries`: there are pictures to
/// pick from.
fn part_says(step: StepId, part: usize, state: &State, tries: bool) -> String {
    match (step, state) {
        (StepId::Model, State::Missing) => "Stuck to body".into(),
        (StepId::Concept, State::Missing) if part == 0 && tries => "Pick one".into(),
        _ => note(state),
    }
}

/// `row` with how it stands at its right: a green tick, or `says`.
fn stands<'a>(row: Row<'a>, state: &State, says: &'a str) -> Row<'a> {
    if says.is_empty() {
        return row;
    }
    match state {
        State::Done => row.sign(Icon::Done, says),
        State::Missing => row.state(says, t::GOLD),
        State::CanWait | State::Borrowed(_) => row.note(says),
    }
}

/// How many steps are missing, and how many can wait.
fn foot(missing: usize, waits: usize) -> [String; 2] {
    let needed = match missing {
        0 => "Nothing it needs is missing".to_owned(),
        1 => "1 step needed".to_owned(),
        n => format!("{n} steps needed"),
    };
    [needed, if waits == 0 { String::new() } else { format!("{waits} can wait") }]
}

/// `engine_sound` as `Engine sound`.
pub(super) fn sentence(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

impl Steps {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let (all, now, only, name) = (open.steps(), open.step, open.missing_only, open.asset().name.clone());
        let tries = !open.asset().concept.tries.is_empty();
        let bumps = open.loaded().is_some().then(|| if open.asset().model.bumps.is_some() { "Your own" } else { "Automatic" });
        if self.was != Some((id, now)) {
            // A step that is gone to opens, whatever was done to it before.
            self.turned.remove(&(id, now));
            self.was = Some((id, now));
        }
        let steps: Vec<_> = all.iter().filter(|s| s.id != StepId::TryIt).collect();
        let count = |state: fn(&State) -> bool| steps.iter().filter(|s| state(&s.state)).count();
        let done = count(|s| matches!(s, State::Done | State::Borrowed(_)));
        let missing = count(|s| *s == State::Missing);
        let waits = count(|s| *s == State::CanWait);

        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| {
            area.pad(Pad::sides(space::ICON, 0.0)).draw(ui, |_| {
                if let Some(at) = tabs::segmented_tips(ui, &["Every step", "Missing only"], &["Shows all the steps", "Shows only the steps it needs and does not have"], "asset-steps-shown", usize::from(only))
                    && let Ok(open) = cx.app.asset_docs.get_mut(id)
                {
                    open.missing_only = at == 1;
                }
            });
        });
        dock.bottom(size::BODY_LINE + 3.0 * space::EDGE + space::ICON, |area| {
            area.pad(Pad::all(space::EDGE)).draw(ui, |_| layout::column(ui, |column| {
                column.gap(space::EDGE);
                column.put(|w| layout::across(ui, [w, space::ICON], &vec![Len::REST; steps.len()], 2.0, |n, cell| {
                    cell.paint(match steps[n].state {
                        State::Done | State::Borrowed(_) => t::OK,
                        State::Missing => t::GOLD,
                        State::CanWait => t::SELECTED_IDLE,
                    });
                }));
                let says = foot(missing, waits);
                let wide = ui.calc_text_size(&says[1])[0].ceil();
                column.put(|w| layout::across(ui, [w, size::BODY_LINE], &[Len::REST, Len::Is(wide)], space::EDGE, |n, cell| {
                    cell.draw(ui, |cell| words::paragraph(ui, &says[n], [t::TEXT, t::DIM][n], cell.width()));
                }));
            }));
        });
        let mut go = None;
        dock.rest().scroll(ui, "##asset-steps", |column| {
            column.put(|_| {
                let count = format!("{done} of {}", steps.len());
                Row::new("asset-root", &name).icon(Icon::Vehicle).tree(0, Some(true)).strong().note(&count).show(ui);
                for step in all.iter().filter(|s| !only || s.state == State::Missing) {
                    let key = (id, step.id);
                    let unfolded = (step.id == now) != self.turned.contains(&key);
                    let fold = (!step.rows.is_empty()).then_some(unfolded);
                    let row = format!("asset-step-{}", crate::app::asset_docs::step_word(step.id));
                    let says = step_says(step, now);
                    let line = Row::new(&row, step.id.words()).icon(icon(step.id)).tree(1, fold).selected(step.id == now, true);
                    let hit = stands(line, &step.state, &says).does("Goes to this step").show(ui);
                    if hit.fold.is_some() {
                        if !self.turned.remove(&key) {
                            self.turned.insert(key);
                        }
                    } else if hit.clicked || hit.opened {
                        go = Some(step.id);
                    }
                    if fold != Some(true) {
                        continue;
                    }
                    for (n, (name, state)) in step.rows.iter().enumerate() {
                        let (row, name, says) = (format!("{row}-{n}"), sentence(name), part_says(step.id, n, state, tries));
                        if stands(Row::new(&row, &name).tree(2, None), state, &says).does("Goes to this step").show(ui).clicked {
                            go = Some(step.id);
                        }
                    }
                    if let Some(says) = bumps.filter(|_| step.id == StepId::Model)
                        && Row::new("asset-step-model-bumps", "Shape it bumps with").tree(2, None).note(says).does("Goes to this step").show(ui).clicked
                    {
                        go = Some(step.id);
                    }
                }
                if only && missing == 0 {
                    feedback::empty(ui, "asset-none-missing", Icon::Done, "Nothing is missing", "", None, [ui.content_region_avail()[0], size::ROW * 4.0]);
                }
            });
        });
        if let Some(step) = go {
            act(cx, AssetAction::Step { id, step });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_flow::Fault;

    fn step(id: StepId, state: State, faults: usize) -> Step {
        let fault = Fault { words: "It has holes".into(), why: String::new(), fix: None, stops: true };
        Step { id, state, rows: Vec::new(), faults: vec![fault; faults] }
    }

    #[test]
    fn a_step_says_what_it_lacks_unless_it_is_open() {
        let model = step(StepId::Model, State::Missing, 2);
        assert_eq!(step_says(&model, StepId::Concept), "2 to fix");
        assert_eq!(step_says(&model, StepId::Model), "");
        assert_eq!(step_says(&step(StepId::Model, State::Missing, 0), StepId::Concept), "Missing");
        assert_eq!(step_says(&step(StepId::Concept, State::Done, 0), StepId::Concept), "Done");
        assert_eq!(step_says(&step(StepId::Sounds, State::CanWait, 0), StepId::Model), "Can wait");
        assert_eq!(step_says(&step(StepId::TryIt, State::Missing, 0), StepId::Model), "");
    }

    #[test]
    fn a_part_says_what_is_wrong_with_it() {
        assert_eq!(part_says(StepId::Model, 4, &State::Missing, false), "Stuck to body");
        assert_eq!(part_says(StepId::Concept, 0, &State::Missing, true), "Pick one");
        assert_eq!(part_says(StepId::Concept, 0, &State::Missing, false), "Missing");
        assert_eq!(part_says(StepId::Concept, 1, &State::Missing, true), "Missing");
        assert_eq!(part_says(StepId::Physics, 0, &State::Borrowed("jmad:objects\\vehicles\\warthog\\warthog".into()), false), "From warthog");
    }

    #[test]
    fn the_foot_counts_what_is_needed_and_what_can_wait() {
        assert_eq!(foot(3, 3), ["3 steps needed", "3 can wait"]);
        assert_eq!(foot(1, 0), ["1 step needed", ""]);
        assert_eq!(foot(0, 1), ["Nothing it needs is missing", "1 can wait"]);
    }
}
