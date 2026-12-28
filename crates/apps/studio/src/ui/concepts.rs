//! A `concept_set` item in the Review panel: the board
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
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::small_picture::picture;
use super::map_list::MapListUi;
use crate::ai::budget;
use crate::app::concepts::{CellState, ConceptAction, Outcome};
use crate::app::map_pack::Picture;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::kit::{row::Table, tips};
use crate::viewport::Gpu;

/// The tallest a clay or a painting is drawn on the board.
const HEIGHT: f32 = 112.0;

/// The pictures on the GPU, by file.
#[derive(Default)]
pub struct ConceptUi {
    pictures: MapListUi,
    read: Vec<(PathBuf, Option<Arc<Picture>>)>,
}

impl ConceptUi {
    fn get(&mut self, path: &Path) -> Option<Arc<Picture>> {
        if let Some((_, p)) = self.read.iter().find(|(f, _)| f == path) {
            return p.clone();
        }
        let p = picture(path);
        self.read.push((path.to_owned(), p.clone()));
        if self.read.len() > 64 {
            self.read.remove(0);
        }
        p
    }

    fn show(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, key: &str, path: &Path) {
        let Some(pic) = self.get(path) else {
            words::coloured(ui, theme::ERROR, format!("{} does not read", path.display()));
            return;
        };
        let size = [pic.width as f32 * HEIGHT / pic.height.max(1) as f32, HEIGHT];
        match self.pictures.picture(gpu, key, &pic) {
            Some(tex) => {
                crate::ui::kit::tile::media_image(ui, tex, size);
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
    app.concepts.poll();
    let pending = budget::pending(&app.ai.root());
    let Some(set) = app.concepts.set(id) else {
        words::muted(ui, "This set is not in this session: an accepted set is read back with concept.result.");
        return false;
    };
    let e = &set.estimate;
    theme::section(ui, "Concepts");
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
    let key_view = set.key.as_deref().and_then(|k| k.split_once('/')).map(|(v, _)| v.to_owned());
    let samples = e.samples();
    let columns = samples.len() + 1;
    let mut settled: Vec<String> = Vec::new();
    if let Some(table) = Table::plain(ui, format!("##concept-board-{id}"), columns, [0.0; 2]) {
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
            words::body(ui, match (key_view.as_deref() == Some(v.name.as_str()), pick) {
                (true, _) => format!("{} (key)", v.name),
                (false, Some(p)) => format!("{} (pick {})", v.name, p.split_once('/').map_or(p.as_str(), |(_, s)| s)),
                (false, None) => v.name.clone(),
            });
            st.show(ui, gpu, &format!("concepts/{id}/{}/clay", v.name), &v.clay.path);
            for cell in set.cells.iter().filter(|c| c.view == v.name) {
                table.next_cell();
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
                if is_pick && tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Clear pick##concept-clear-pick-{}", v.name), crate::ui::kit::button::ButtonKind::Ghost).show(ui), "Leaves this view with no painting chosen for it") {
                    actions.push(Action::Concept(ConceptAction::Pick {
                        set: id.to_owned(),
                        view: v.name.clone(),
                        cell: None,
                    }));
                }
                if let Some(why) = &cell.reason {
                    words::wrapped(ui, crate::plain::shown(why));
                }
                if cell.billing == Some("unknown") {
                    let dispatch = set.dispatch_id(&at);
                    settled.push(dispatch.clone());
                    words::warning(ui, "Billing unknown: was this call billed?");
                    if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Charged##concept-charged-{at}"), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Counts this call's price against the budget: the provider did bill it") {
                        actions.push(Action::Concept(ConceptAction::Settle {
                            dispatch: dispatch.clone(),
                            outcome: Outcome::Charged,
                        }));
                    }
                    ui.same_line();
                    if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Not billed##concept-released-{at}"), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Gives this call's price back to the budget: the provider did not bill it") {
                        actions.push(Action::Concept(ConceptAction::Settle { dispatch, outcome: Outcome::Released }));
                    }
                }
                let Some(made) = &cell.made else { continue };
                st.show(ui, gpu, &format!("concepts/{id}/{at}"), &made.painting);
                let a = &made.adherence;
                words::muted(ui, match a.score {
                    Some(s) => format!("Adherence {s:.2} ({:.2}/{:.2})", a.source_matched, a.painting_matched),
                    None => a.why.clone().unwrap_or_default(),
                });
                if cell.state != CellState::Ready {
                    continue;
                }
                if is_key {
                    if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Clear key##concept-clear-key-{at}"), crate::ui::kit::button::ButtonKind::Danger).show(ui), "Leaves the board with no painting to make the material look from") {
                        actions.push(Action::Concept(ConceptAction::Key { set: id.to_owned(), cell: None }));
                    }
                    continue;
                }
                if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("{} Key##concept-key-{at}", icon::CHECK), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Makes the material look follow this painting, and keeps it") {
                    actions.push(Action::Concept(ConceptAction::Key { set: id.to_owned(), cell: Some(at.clone()) }));
                }
                // A pick overrides the key in another view, so it waits
                // for a key.
                if key_view.is_some() && key_view.as_deref() != Some(v.name.as_str()) && !is_pick {
                    ui.same_line();
                    if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Pick##concept-pick-{at}"), crate::ui::kit::button::ButtonKind::Primary).show(ui), "Chooses this painting for its view, in place of the board's key, and keeps it") {
                        actions.push(Action::Concept(ConceptAction::Pick {
                            set: id.to_owned(),
                            view: v.name.clone(),
                            cell: Some(at.clone()),
                        }));
                    }
                }
                if !is_pick {
                    ui.same_line();
                    let label = if cell.kept {
                        format!("{} Drop##concept-keep-{at}", icon::CLOSE)
                    } else {
                        format!("Keep##concept-keep-{at}")
                    };
                    if tips::told(ui, crate::ui::kit::button::Button::from_label(label.as_ref(), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Whether Accept saves this painting in the package") {
                        actions.push(Action::Concept(ConceptAction::Keep {
                            set: id.to_owned(),
                            cell: at.clone(),
                            keep: !cell.kept,
                        }));
                    }
                }
            }
        }
    }
    // Holds nobody will settle that are not a cell above: another run's.
    let others: Vec<_> = pending.iter().filter(|r| !settled.contains(&r.id)).collect();
    if !others.is_empty() {
        theme::section(ui, "Paid holds to settle");
        for r in others {
            words::body(ui, format!("{} · {} · ${:.3} held", r.id, r.provider, r.usd));
            if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Charged##concept-hold-charged-{}", r.id), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Counts this call's price against the budget: the provider did bill it") {
                actions.push(Action::Concept(ConceptAction::Settle { dispatch: r.id.clone(), outcome: Outcome::Charged }));
            }
            ui.same_line();
            if tips::told(ui, crate::ui::kit::button::Button::from_label(&format!("Not billed##concept-hold-released-{}", r.id), crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Gives this call's price back to the budget: the provider did not bill it") {
                actions.push(Action::Concept(ConceptAction::Settle { dispatch: r.id.clone(), outcome: Outcome::Released }));
            }
        }
    }
    ui.separator();
    let kept = set.cells.iter().filter(|c| c.kept).count();
    let picks: Vec<&str> = set.picks.values().map(String::as_str).collect();
    words::muted(ui, match &set.key {
        Some(k) if picks.is_empty() => format!("Kept {kept} · Key: {k}. Accept writes them into the package."),
        Some(k) => format!("Kept {kept} · Key: {k} · Picks: {}. Accept writes them into the package.", picks.join(", ")),
        None => format!("Kept {kept} · no key. Accept saves the set without a key."),
    });
    kept > 0 && !set.running()
}
