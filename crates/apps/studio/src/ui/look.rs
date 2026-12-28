//! A `look_proposal` item in the Review panel (docs/apps/studio/concepts.md,
//! "Flow 3", "Review"): the key painting beside the before and after
//! previews from the pinned camera, the exact patch, the conflicts kept out
//! of it, the impacted faces and the skipped regions, and each measured
//! region's outline overlay with the owner's **Confirm outline**. The
//! panel's Accept writes the look (`App::look_accept`) once every outline is
//! confirmed. Every button is a [`LookAction`]: only the window gives these.

use crate::ui::kit::bar::{ActionGroup, action_group};
use crate::ui::kit::words;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::small_picture::picture;
use super::map_list::MapListUi;
use crate::app::look::LookAction;
use crate::app::map_pack::Picture;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::tips;
use crate::viewport::Gpu;

/// The tallest a preview is drawn.
const HEIGHT: f32 = 140.0;

/// The pictures on the GPU, by file.
#[derive(Default)]
pub struct LookUi {
    pictures: MapListUi,
    read: Vec<(PathBuf, Option<Arc<Picture>>)>,
}

impl LookUi {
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

    fn show(&mut self, row: &mut ActionGroup<'_>, gpu: &mut Gpu<'_>, key: &str, path: &Path, height: f32) {
        let Some(pic) = self.get(path) else {
            let words = format!("{} does not read", path.display());
            row.item(row.ui().calc_text_size(&words)[0], |ui| words::coloured(ui, theme::ERROR, &words));
            return;
        };
        let size = [pic.width as f32 * height / pic.height.max(1) as f32, height];
        match self.pictures.picture(gpu, key, &pic) {
            Some(tex) => row.item(size[0], |ui| crate::ui::kit::tile::media_image(ui, tex, size)),
            None => {
                let text = "(no picture)";
                row.item(row.ui().calc_text_size(text)[0], |ui| words::muted(ui, text));
            }
        }
    }
}

/// The proposal and the owner's confirmations. Whether Accept may run:
/// every outline confirmed and the proposal neither accepted nor dropped.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut LookUi, id: &str, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>) -> bool {
    let Some(p) = app.look.proposal(id).cloned() else {
        words::muted(ui, "This look is not in this session: generate it again (look.generate).");
        return false;
    };
    let v = p.json();
    crate::ui::kit::words::section(ui, "Look");
    words::muted(ui, format!("{} · set {} · {}", p.map, p.set, p.state()));
    words::muted(ui, "Painting · before · after, from the key's pinned camera");
    action_group(ui, |row| {
        st.show(row, gpu, &format!("look/{id}/painting"), &p.painting, HEIGHT);
        st.show(row, gpu, &format!("look/{id}/before"), &p.before, HEIGHT);
        st.show(row, gpu, &format!("look/{id}/after"), &p.after, HEIGHT);
    });
    crate::ui::kit::words::section(ui, "Patch");
    let rows = v["patch"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        words::muted(ui, "No change: the look writes only its file and receipt.");
    }
    // A material is a name; a mood's sun or fill is its fields.
    let value = |v: &serde_json::Value| match v {
        serde_json::Value::Null => "(none)".to_owned(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    for c in &rows {
        words::body(ui, format!(
            "{}: {} to {}",
            c["address"].as_str().unwrap_or_default(),
            value(&c["before"]),
            value(&c["after"])
        ));
    }
    for c in v["conflicts"].as_array().into_iter().flatten() {
        words::coloured(ui,
            theme::WARN,
            format!("Kept {}: {}", c["address"].as_str().unwrap_or_default(), c["why"].as_str().unwrap_or_default()),
        );
    }
    crate::ui::kit::words::section(ui, "Repaints");
    for i in v["impacts"].as_array().into_iter().flatten() {
        words::muted(ui, format!(
            "{} {}: {} to {} · {} face(s), {} hidden",
            i["brush"].as_str().unwrap_or_default(),
            i["role"].as_str().unwrap_or_default(),
            i["before"].as_str().unwrap_or_default(),
            i["after"].as_str().unwrap_or_default(),
            i["faces"].as_array().map_or(0, Vec::len),
            i["hidden"].as_u64().unwrap_or(0)
        ));
    }
    let skipped = v["skipped"].as_array().cloned().unwrap_or_default();
    if !skipped.is_empty() {
        crate::ui::kit::words::section(ui, "Skipped regions");
        for s in &skipped {
            words::wrapped(ui, format!(
                "{} {}: {}",
                s["brush"].as_str().unwrap_or_default(),
                s["role"].as_str().unwrap_or_default(),
                s["why"].as_str().unwrap_or_default()
            ));
        }
    }
    crate::ui::kit::words::section(ui, "Outlines");
    words::wrapped(ui, "Green outline pixels match the painting, red do not. Confirm each outline sits on the surface it names.");
    let open = p.receipt.is_none() && !p.discarded;
    for slot in &p.confirm {
        ui.separator();
        words::body(ui, slot);
        match p.outlines.get(slot) {
            Some(path) => action_group(ui, |row| st.show(row, gpu, &format!("look/{id}/outline/{slot}"), path, HEIGHT)),
            None => words::muted(ui, "A manual swatch: its polygon was drawn on the painting."),
        }
        let mut on = p.confirmed.contains(slot);
        let d = crate::ui::kit::touch::disabled::off_if(ui, !open, "This proposal is already accepted or discarded");
        if tips::told(ui, crate::ui::kit::button::inline::checkbox(ui, &format!("Confirm outline##look-confirm-{slot}"), &mut on), "Says the outline sits on the surface it names, which Accept needs") {
            actions.push(Action::Look(LookAction::Confirm { proposal: id.to_owned(), slot: slot.clone(), on }));
        }
        d.end();
    }
    ui.separator();
    let left = p.unconfirmed().len();
    if left > 0 && open {
        words::warning(ui, format!("{left} outline(s) to confirm before Accept."));
    }
    open && left == 0
}
