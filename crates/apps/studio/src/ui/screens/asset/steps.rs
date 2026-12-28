//! The steps of an asset as a tree: what each has, and what is missing.

use std::collections::BTreeSet;

use asset_flow::{State, StepId};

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
                column.put(|_| {
                    let needed = match missing { 0 => "Nothing it needs is missing".to_owned(), 1 => "1 step needed".to_owned(), n => format!("{n} steps needed") };
                    let wait = if waits == 0 { String::new() } else { format!("  {waits} can wait") };
                    words::muted(ui, format!("{needed}{wait}"));
                });
            }));
        });
        let mut go = None;
        dock.rest().scroll(ui, "##asset-steps", |column| {
            column.put(|_| {
                let count = format!("{done} of {}", steps.len());
                Row::new("asset-root", &name).icon(Icon::Vehicle).tree(0, Some(true)).note(&count).show(ui);
                for step in all.iter().filter(|s| !only || s.state == State::Missing) {
                    let key = (id, step.id);
                    let unfolded = (step.id == now) != self.turned.contains(&key);
                    let fold = (!step.rows.is_empty()).then_some(unfolded);
                    let row = format!("asset-step-{}", crate::app::asset_docs::step_word(step.id));
                    let says = if step.id == StepId::TryIt { String::new() } else { note(&step.state) };
                    let hit = Row::new(&row, step.id.words()).icon(icon(step.id)).tree(1, fold).note(&says)
                        .selected(step.id == now, cx.focused).does("Goes to this step").show(ui);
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
                        let row = format!("{row}-{n}");
                        if Row::new(&row, &sentence(name)).tree(2, None).note(&note(state)).does("Goes to this step").show(ui).clicked {
                            go = Some(step.id);
                        }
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
