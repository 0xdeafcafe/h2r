//! A `concept_set` item in the Review panel (docs/apps/studio/concepts.md,
//! "Flow 2"): the clay pass beside each painting, its adherence, and the
//! owner's picks. **Key** makes a painting the key (and keeps it), **Keep**
//! and **Drop** edit the selection; the panel's Accept publishes the kept
//! paintings into the package (`App::concept_accept`). Every button is a
//! [`ConceptAction`]: only the window gives these.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::image_gen::picture;
use super::map_list::MapListUi;
use crate::app::concepts::{CellState, ConceptAction};
use crate::app::map_pack::Picture;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// The tallest a clay or a painting is drawn.
const HEIGHT: f32 = 160.0;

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
        if self.read.len() > 32 {
            self.read.remove(0);
        }
        p
    }

    fn show(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, key: &str, path: &Path) {
        let Some(pic) = self.get(path) else {
            ui.text_colored(theme::ERROR, format!("{} does not read", path.display()));
            return;
        };
        let size = [pic.width as f32 * HEIGHT / pic.height.max(1) as f32, HEIGHT];
        match self.pictures.picture(gpu, key, &pic) {
            Some(tex) => {
                ui.image(tex, size);
            }
            None => {
                ui.text_disabled("(no picture)");
            }
        }
    }
}

/// The set's cells, clay beside each painting, with the owner's buttons.
/// Whether Accept may run: a painting kept and none still being painted.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut ConceptUi,
    id: &str,
    actions: &mut Vec<Action>,
    gpu: &mut Gpu<'_>,
) -> bool {
    app.concepts.poll();
    let Some(set) = app.concepts.set(id) else {
        ui.text_disabled("This set is not in this session: an accepted set is read back with concept.result.");
        return false;
    };
    let e = &set.estimate;
    theme::section(ui, "Concepts");
    ui.text_disabled(format!("{} · {} · {}", e.map, e.source, e.generator));
    if e.briefing.unbriefed() {
        ui.text_colored(theme::WARN, "Unbriefed: no approved reference card steered these paintings.");
    }
    let clay = e.clay.path.clone();
    for cell in &set.cells {
        ui.separator();
        let key = set.key.as_deref() == Some(cell.sample.as_str());
        ui.text(format!(
            "{}{} · {}",
            cell.sample,
            if key { " (key)" } else if cell.kept { " (kept)" } else { "" },
            cell.state.name()
        ));
        if let Some(why) = &cell.reason {
            ui.text_wrapped(why);
        }
        let Some(made) = &cell.made else { continue };
        st.show(ui, gpu, "concepts/clay", &clay);
        ui.same_line();
        st.show(ui, gpu, &format!("concepts/{id}/{}", cell.sample), &made.painting);
        let a = &made.adherence;
        let line = match a.score {
            Some(s) => format!("Adherence {s:.2} (clay {:.2}, painting {:.2})", a.source_matched, a.painting_matched),
            None => a.why.clone().unwrap_or_default(),
        };
        ui.text_disabled(line);
        if cell.state != CellState::Ready {
            continue;
        }
        let sample = cell.sample.clone();
        if !key && ui.button(format!("{} Key##concept-key-{sample}", icon::CHECK)) {
            actions.push(Action::Concept(ConceptAction::Choose { set: id.to_owned(), sample: Some(sample.clone()) }));
        }
        if key {
            if ui.button(format!("Clear key##concept-clear-{sample}")) {
                actions.push(Action::Concept(ConceptAction::Choose { set: id.to_owned(), sample: None }));
            }
        } else {
            ui.same_line();
            let label = if cell.kept {
                format!("{} Drop##concept-keep-{sample}", icon::CLOSE)
            } else {
                format!("Keep##concept-keep-{sample}")
            };
            if ui.button(label) {
                actions.push(Action::Concept(ConceptAction::Keep { set: id.to_owned(), sample, keep: !cell.kept }));
            }
        }
    }
    ui.separator();
    let kept = set.cells.iter().filter(|c| c.kept).count();
    ui.text_disabled(match &set.key {
        Some(k) => format!("Kept {kept} · Key: {k}. Accept writes them into the package."),
        None => format!("Kept {kept} · no key. Accept saves the set without a key."),
    });
    kept > 0 && !set.running()
}
