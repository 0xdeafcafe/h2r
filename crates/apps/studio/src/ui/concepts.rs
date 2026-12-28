//! A `concept_set` item in History: the board
//! (docs/apps/studio/concepts.md, "Flow 2", "The board"). One row a view:
//! its clay pass, then each candidate painting with its adherence and the
//! owner's buttons. **Key** makes a painting the set's key (mood and
//! default materials; one a set), **Pick** makes it its view's override (a
//! view other than the key's, only once there is a key), **Keep** and
//! **Drop** edit the selection. A paid cell whose billing is unknown, and
//! any other hold nobody will settle, gets **Charged** and **Not billed**
//! (`concept.settle`'s owner side). The panel's Accept publishes the kept
//! paintings into the package (`App::concept_accept`). Every button is a
//! [`ConceptAction`]: only the window gives these.

use crate::ui::kit::words;
use std::path::Path;

use dear_imgui_rs::Ui;

use super::small_picture::picture;
use super::map_list::MapListUi;
use crate::ai::budget;
use crate::app::concepts::{Cell, CellState, ConceptAction, Outcome, Set};
use crate::app::file_pictures::{FilePictures, Seen};
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::kit::{bar::action_group, button::{Button, ButtonKind}, layout::{self, Area}, row::Table, tips, tokens::{size, space}};
use crate::viewport::Gpu;

/// The pictures on the GPU, by file.
pub struct ConceptUi {
    pictures: MapListUi,
    read: FilePictures,
    /// Whether a file is read on a thread (`App::reads_kept_aside`).
    aside: bool,
}

impl Default for ConceptUi {
    fn default() -> Self {
        Self { pictures: MapListUi::default(), read: FilePictures::at_most(64), aside: false }
    }
}

impl ConceptUi {
    fn show(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, key: &str, path: &Path, width: f32) {
        let pic = match self.read.get(path, None, self.aside, picture) {
            Seen::Is(pic) => pic,
            Seen::Reading => return words::muted(ui, "The picture is being read"),
            Seen::Unreadable => {
                words::coloured(ui, theme::ERROR, format!("{} does not read", path.display()));
                return;
            }
        };
        let aspect = pic.width.max(1) as f32 / pic.height.max(1) as f32;
        let height = size::SCREEN_THUMB[1].min(width / aspect);
        let frame = Area::here(ui, [height * aspect, height]);
        match self.pictures.picture(gpu, key, &pic) {
            Some(tex) => {
                frame.draw(ui, |area| crate::ui::kit::tile::media_image(ui, tex, area.size()));
            }
            None => {
                words::muted(ui, "(no picture)");
            }
        }
    }
}

/// The set's board, with the owner's buttons. Whether Accept may run: a
/// painting kept and none still being painted.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut ConceptUi,
    id: &str,
    actions: &mut Vec<Action>,
    gpu: &mut Gpu<'_>,
) -> bool {
    st.aside = app.reads_kept_aside();
    app.concepts.poll();
    let pending = budget::pending(&app.ai.root());
    let Some(set) = app.concepts.set(id) else {
        words::muted(ui, "This set is not in this session: an accepted set is read back with concept.result.");
        return false;
    };
    layout::column(ui, |column| {
        column.gap(space::GROUP);
        column.put(|_| heading(ui, set));
        let settled = column.put(|_| board(ui, gpu, st, set, actions));
        column.put(|_| other_holds(ui, pending, &settled, actions));
        column.put(|width| summary(ui, set, width))
    })
}

fn heading(ui: &Ui, set: &Set) {
    let e = &set.estimate;
    crate::ui::kit::words::section(ui, "Concepts");
    words::muted(ui, format!(
        "{} · {} · {} · {} views × {}",
        e.map,
        e.source,
        e.generator,
        e.views.len(),
        e.candidates
    ));
    if e.briefing.unbriefed() {
        words::warning(ui, "Unbriefed: no approved reference card steered these paintings.");
    }
}

fn board(ui: &Ui, gpu: &mut Gpu<'_>, st: &mut ConceptUi, set: &Set, actions: &mut Vec<Action>) -> Vec<String> {
    let e = &set.estimate;
    let key_view = set.key.as_deref().and_then(|k| k.split_once('/')).map(|(v, _)| v);
    let samples = e.samples();
    let columns = samples.len() + 1;
    let mut settled: Vec<String> = Vec::new();
    if let Some(table) = Table::plain(ui, format!("##concept-board-{}", set.id), columns, [0.0; 2]) {
        table.row(0.0);
        table.next_cell();
        words::muted(ui, "View · clay");
        for s in &samples {
            table.next_cell();
            words::muted(ui, s);
        }
        for v in &e.views {
            table.row(0.0);
            table.next_cell();
            let pick = set.picks.get(&v.name);
            layout::column(ui, |column| {
                column.gap(space::GROUP);
                column.put(|width| {
                    let title = match (key_view == Some(v.name.as_str()), pick) {
                        (true, _) => format!("{} (key)", v.name),
                        (false, Some(p)) => format!("{} (pick {})", v.name, p.split_once('/').map_or(p.as_str(), |(_, s)| s)),
                        (false, None) => v.name.clone(),
                    };
                    words::body(ui, words::fit(ui, &title, width));
                });
                column.put(|width| st.show(ui, gpu, &format!("concepts/{}/{}/clay", set.id, v.name), &v.clay.path, width));
            });
            for cell in set.cells.iter().filter(|c| c.view == v.name) {
                table.next_cell();
                if cell.billing == Some("unknown") {
                    settled.push(set.dispatch_id(&cell.address()));
                }
                layout::column(ui, |column| {
                    column.put(|width| painting(ui, gpu, st, set, cell, key_view, actions, width));
                });
            }
        }
    }
    settled
}

#[allow(clippy::too_many_arguments)]
fn painting(
    ui: &Ui, gpu: &mut Gpu<'_>, st: &mut ConceptUi, set: &Set,
    cell: &Cell, key_view: Option<&str>, actions: &mut Vec<Action>, width: f32,
) {
    let id = &set.id;
    let pick = set.picks.get(&cell.view);
    let at = cell.address();
    let is_key = set.key.as_deref() == Some(at.as_str());
    let is_pick = pick == Some(&at);
    words::body(ui, format!(
        "{}{}",
        cell.state.name(),
        if is_key {
            " · key"
        } else if is_pick {
            " · pick"
        } else if cell.kept {
            " · kept"
        } else {
            ""
        }
    ));
    if is_pick && tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Clear pick##concept-clear-pick-{}", cell.view), crate::ui::kit::button::ButtonKind::Ghost).show(ui), "Leaves this view with no painting chosen for it") {
        actions.push(Action::Concept(ConceptAction::Pick {
            set: id.to_owned(),
            view: cell.view.clone(),
            cell: None,
        }));
    }
    if let Some(why) = &cell.reason {
        words::wrapped(ui, crate::plain::shown(why));
    }
    if cell.billing == Some("unknown") {
        let dispatch = set.dispatch_id(&at);
        words::warning(ui, "Billing unknown: was this call billed?");
        action_group(ui, |row| {
            if row.show(Button::from_label(&format!("Charged##concept-charged-{at}"), ButtonKind::Secondary).does("Counts this call's price against the budget: the provider did bill it")) {
                actions.push(Action::Concept(ConceptAction::Settle {
                    dispatch: dispatch.clone(),
                    outcome: Outcome::Charged,
                }));
            }
            if row.show(Button::from_label(&format!("Not billed##concept-released-{at}"), ButtonKind::Secondary).does("Gives this call's price back to the budget: the provider did not bill it")) {
                actions.push(Action::Concept(ConceptAction::Settle { dispatch, outcome: Outcome::Released }));
            }
        });
    }
    let Some(made) = &cell.made else { return };
    layout::column_wide(ui, width, |column| {
        column.space(space::GROUP);
        column.put(|width| st.show(ui, gpu, &format!("concepts/{id}/{at}"), &made.painting, width));
        column.space(space::GROUP);
    });
    let a = &made.adherence;
    words::muted(ui, match a.score {
        Some(s) => format!("Adherence {s:.2} ({:.2}/{:.2})", a.source_matched, a.painting_matched),
        None => a.why.clone().unwrap_or_default(),
    });
    if cell.state != CellState::Ready {
        return;
    }
    if is_key {
        if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Clear key##concept-clear-key-{at}"), crate::ui::kit::button::ButtonKind::Danger).show(ui), "Leaves the board with no painting to make the material look from") {
            actions.push(Action::Concept(ConceptAction::Key { set: id.to_owned(), cell: None }));
        }
        return;
    }
    action_group(ui, |row| {
        if row.show(Button::from_label(&format!("{} Key##concept-key-{at}", icon::CHECK), ButtonKind::Secondary).does("Makes the material look follow this painting, and keeps it")) {
            actions.push(Action::Concept(ConceptAction::Key { set: id.to_owned(), cell: Some(at.clone()) }));
        }
        // A pick overrides the key in another view, so it waits
        // for a key.
        if key_view.is_some() && key_view != Some(cell.view.as_str()) && !is_pick {
            if row.show(Button::from_label(&format!("Pick##concept-pick-{at}"), ButtonKind::Primary).does("Chooses this painting for its view, in place of the board's key, and keeps it")) {
                actions.push(Action::Concept(ConceptAction::Pick {
                    set: id.to_owned(),
                    view: cell.view.clone(),
                    cell: Some(at.clone()),
                }));
            }
        }
        if !is_pick {
            let label = if cell.kept {
                format!("{} Drop##concept-keep-{at}", icon::CLOSE)
            } else {
                format!("Keep##concept-keep-{at}")
            };
            if row.show(Button::from_label(label.as_ref(), ButtonKind::Secondary).does("Whether Accept saves this painting in the package")) {
                actions.push(Action::Concept(ConceptAction::Keep {
                    set: id.to_owned(),
                    cell: at.clone(),
                    keep: !cell.kept,
                }));
            }
        }
    });
}

fn other_holds(ui: &Ui, pending: Vec<budget::Reservation>, settled: &[String], actions: &mut Vec<Action>) {
    // Holds nobody will settle that are not a cell above: another run's.
    let others: Vec<_> = pending.iter().filter(|r| !settled.contains(&r.id)).collect();
    if !others.is_empty() {
        crate::ui::kit::words::section(ui, "Paid holds to settle");
        for r in others {
            words::body(ui, format!("{} · {} · ${:.3} held", r.id, r.provider, r.usd));
            action_group(ui, |row| {
                if row.show(Button::from_label(&format!("Charged##concept-hold-charged-{}", r.id), ButtonKind::Secondary).does("Counts this call's price against the budget: the provider did bill it")) {
                    actions.push(Action::Concept(ConceptAction::Settle { dispatch: r.id.clone(), outcome: Outcome::Charged }));
                }
                if row.show(Button::from_label(&format!("Not billed##concept-hold-released-{}", r.id), ButtonKind::Secondary).does("Gives this call's price back to the budget: the provider did not bill it")) {
                    actions.push(Action::Concept(ConceptAction::Settle { dispatch: r.id.clone(), outcome: Outcome::Released }));
                }
            });
        }
    }
}

fn summary(ui: &Ui, set: &Set, width: f32) -> bool {
    crate::ui::kit::start::rule(ui, width);
    let kept = set.cells.iter().filter(|c| c.kept).count();
    let picks: Vec<&str> = set.picks.values().map(String::as_str).collect();
    words::muted(ui, match &set.key {
        Some(k) if picks.is_empty() => format!("Kept {kept} · Key: {k}. Accept writes them into the package."),
        Some(k) => format!("Kept {kept} · Key: {k} · Picks: {}. Accept writes them into the package.", picks.join(", ")),
        None => format!("Kept {kept} · no key. Accept saves the set without a key."),
    });
    kept > 0 && !set.running()
}
