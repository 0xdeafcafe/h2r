//! A `look_proposal` item in History (docs/apps/studio/concepts.md,
//! "Flow 3", "Review"): the key painting beside the before and after
//! previews from the pinned camera, the exact patch, the conflicts kept out
//! of it, the impacted faces and the skipped regions, and each measured
//! region's outline overlay with the owner's **Confirm outline**. The
//! panel's Accept writes the look (`App::look_accept`) once every outline is
//! confirmed. Every button is a [`LookAction`]: only the window gives these.

use crate::ui::kit::button;
use crate::ui::kit::form::band;
use crate::ui::kit::layout::{Area, column};
use crate::ui::kit::row::{self, Table};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use std::path::Path;

use dear_imgui_rs::{TableColumnWidth::Stretch, Ui};

use super::small_picture::picture;
use super::map_list::MapListUi;
use crate::app::look::{LookAction, Proposal};
use crate::app::file_pictures::{FilePictures, Seen};
use crate::app::{Action, App};
use crate::viewport::Gpu;

/// The pictures on the GPU, by file.
pub struct LookUi {
    pictures: MapListUi,
    folded: std::collections::BTreeSet<(String, &'static str)>,
    read: FilePictures,
    /// Whether a file is read on a thread (`App::reads_kept_aside`).
    aside: bool,
}

impl Default for LookUi {
    fn default() -> Self {
        Self { pictures: MapListUi::default(), folded: Default::default(), read: FilePictures::at_most(32), aside: false }
    }
}

impl LookUi {
    fn image(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, key: &str, path: &Path, title: &str, height: f32) {
        let pic = match self.read.get(path, None, self.aside, picture) {
            Seen::Is(pic) => pic,
            Seen::Reading => return words::muted(ui, "The picture is being read"),
            Seen::Unreadable => {
                words::warning(ui, "Picture unavailable");
                tips::says(ui, path.display().to_string());
                return;
            }
        };
        let Some(tex) = self.pictures.picture(gpu, key, &pic) else {
            words::muted(ui, "Preview unavailable");
            return;
        };
        let width = ui.content_region_avail()[0].max(1.0);
        let scale = (width / pic.width.max(1) as f32).min(height / pic.height.max(1) as f32);
        let size = [(pic.width as f32 * scale).min(width), (pic.height as f32 * scale).min(height)];
        Area::here(ui, size).draw(ui, |area| {
            crate::ui::kit::tile::media_image(ui, tex, area.size());
            tips::last(ui, &Tip::new(title, "From the pinned camera").picture(Some(tex)));
        });
    }

    fn section(&mut self, ui: &Ui, id: &str, name: &'static str, count: usize) -> bool {
        if count == 0 { return false; }
        let key = (id.to_owned(), name);
        let mut open = !self.folded.contains(&key);
        if band(ui, &format!("look-{id}-{name}"), name, &count.to_string(), &mut open) {
            if open { self.folded.remove(&key); } else { self.folded.insert(key); }
        }
        open
    }

    fn previews(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, p: &Proposal) {
        let shots = [("Painting", &p.painting), ("Before", &p.before), ("After", &p.after)];
        let Some(t) = table(ui, "look-previews", &["Painting", "Before", "After"]) else { return };
        t.row(size::row());
        for (i, (name, path)) in shots.into_iter().enumerate() {
            t.cell(i);
            self.image(ui, gpu, &format!("look/{}/{name}", p.id), path, name, size::SCREEN_THUMB[1]);
        }
    }

    fn outlines(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, p: &Proposal, actions: &mut Vec<Action>, open: bool) {
        if !self.section(ui, &p.id, "Outlines", p.confirm.len()) { return; }
        words::wrapped(ui, "Green follows the painting. Red misses it. Check each outline against its surface.");
        let Some(t) = table(ui, "look-outlines", &["Surface", "Outline", "Your check"]) else { return };
        for slot in &p.confirm {
            t.row(size::row());
            t.cell(0);
            cell(ui, &slot.replace('/', " · "), slot);
            t.cell(1);
            if let Some(path) = p.outlines.get(slot) {
                self.image(ui, gpu, &format!("look/{}/outline/{slot}", p.id), path, slot, size::SCREEN_THUMB[1]);
            } else {
                words::wrapped(ui, "Swatch drawn on the painting");
            }
            t.cell(2);
            let mut on = p.confirmed.contains(slot);
            let off = (!open).then_some("This proposal is already accepted or discarded");
            let tip = Tip::new("Confirm outline", "Confirm that the outline sits on the named surface")
                .note(slot).key(Bound::Focused("Space"));
            if button::check(ui, &format!("look-confirm-{slot}"), &tip, &mut on, false, off) {
                actions.push(Action::Look(LookAction::Confirm { proposal: p.id.clone(), slot: slot.clone(), on }));
            }
        }
    }

    fn patch(&mut self, ui: &Ui, p: &Proposal) {
        let plan = &p.plan;
        if plan.changes.is_empty() {
            words::muted(ui, "Only the look file and receipt will be written.");
        }
        if self.section(ui, &p.id, "Patch", plan.changes.len())
            && let Some(t) = table(ui, "look-patch", &["Setting", "Before", "After"])
        {
            for c in &plan.changes {
                t.row(size::row());
                t.cell(0);
                cell(ui, setting(&c.address), &c.address);
                t.cell(1);
                material(ui, c.before.as_deref().unwrap_or("None"));
                t.cell(2);
                material(ui, &c.after);
            }
        }
        if self.section(ui, &p.id, "Kept", plan.conflicts.len())
            && let Some(t) = table(ui, "look-kept", &["Setting", "Stays as", "Why"])
        {
            for c in &plan.conflicts {
                t.row(size::row());
                t.cell(0);
                cell(ui, setting(&c.address), &c.address);
                t.cell(1);
                material(ui, c.current.as_deref().unwrap_or("None"));
                t.cell(2);
                let why = match c.kind {
                    "authored" => "Set by hand",
                    "hand_edit" => "Edited since the last look",
                    "suppressed" => "Would repaint a kept face",
                    _ => &c.why,
                };
                cell(ui, why, &c.why);
            }
        }
        if self.section(ui, &p.id, "Repaints", plan.impacts.len())
            && let Some(t) = table(ui, "look-repaints", &["Surface", "Before", "After", "Faces", "Hidden"])
        {
            for edit in &plan.impacts {
                t.row(size::row());
                t.cell(0);
                let surface = format!("{} · {}", edit.brush, edit.role);
                cell(ui, &surface, "Surface whose material changes");
                t.cell(1);
                material(ui, &edit.before);
                t.cell(2);
                material(ui, &edit.after);
                t.cell(3);
                row::cell_right(ui, &edit.faces.len().to_string());
                t.cell(4);
                row::cell_right(ui, &edit.faces.len().saturating_sub(edit.visible.len()).to_string());
            }
        }
        let report = p.json();
        if let Some(skipped) = report["skipped"].as_array()
            && self.section(ui, &p.id, "Skipped regions", skipped.len())
            && let Some(t) = table(ui, "look-skipped", &["Surface", "Why"])
        {
            for s in skipped {
                let surface = format!("{} · {}", s["brush"].as_str().unwrap_or_default(), s["role"].as_str().unwrap_or_default());
                t.row(size::row());
                t.cell(0);
                cell(ui, &surface, "This surface stays as it is");
                t.cell(1);
                let reason = s["why"].as_str().unwrap_or("Could not measure this region");
                cell(ui, reason, reason);
            }
        }
    }
}

fn table<'a>(ui: &'a Ui, id: &str, headings: &[&str]) -> Option<Table<'a>> {
    let table = Table::data(ui, id, headings.len(), [0.0; 2])?;
    for &name in headings {
        let share = if matches!(name, "Faces" | "Hidden") { 0.48 } else { 1.0 };
        table.column(name, Some(Stretch(share)));
    }
    if headings.len() == 5 { table.head(&[3, 4]); } else { table.head(&[]); }
    Some(table)
}

fn setting(address: &str) -> &str {
    match address {
        "mood.sun" => "Sun",
        "mood.fill" => "Fill light",
        _ => address.strip_prefix("materials.").unwrap_or(address),
    }
}

fn material(ui: &Ui, value: &str) {
    // The full tag or lighting values stay available even in a narrow drawer.
    let name = value.rsplit(['/', '\\']).next().unwrap_or(value);
    if value.starts_with('{') && let Ok(v) = serde_json::from_str::<serde_json::Value>(value) {
        let direction = match (v["azimuth"].as_f64(), v["elevation"].as_f64()) {
            (Some(a), Some(e)) => format!("{a}° / {e}° · "),
            _ => String::new(),
        };
        let colour = v["color"].as_array().into_iter().flatten().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let shown = format!("{direction}Intensity {} · RGB {colour}", v["intensity"]);
        cell(ui, &shown, "Sun angles are azimuth and elevation. Colour is red, green and blue.");
    } else {
        cell(ui, &name.replace('_', " "), value);
    }
}

fn cell(ui: &Ui, value: &str, detail: &str) {
    let width = ui.content_region_avail()[0].max(1.0);
    words::body(ui, words::fit_middle(ui, value, width));
    tips::last(ui, &Tip::new(value, detail));
}

/// The owner's confirmations are reversible until the proposal closes.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut LookUi, id: &str, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>) -> bool {
    st.aside = app.reads_kept_aside();
    let Some(p) = app.look.proposal(id) else {
        words::muted(ui, "Generate this look again to review it in this session.");
        return false;
    };
    let open = p.receipt.is_none() && !p.discarded;
    let left = p.unconfirmed().len();
    column(ui, |page| {
        page.gap(space::icon());
        page.put(|_| words::muted(ui, format!("{} · set {} · {}", p.map, p.set, p.state())));
        page.put(|_| st.previews(ui, gpu, p));
        if left > 0 && open {
            page.put(|_| words::warning(ui, crate::app::frame::plural(left, "outline to confirm before Accept", "outlines to confirm before Accept")));
        }
        page.put(|_| st.outlines(ui, gpu, p, actions, open));
        page.put(|_| st.patch(ui, p));
    });
    open && left == 0
}
