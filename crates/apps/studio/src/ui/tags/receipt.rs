//! A save leaves a short notice. The foot leads to its account in Changes.
//! Only a pending edit or recovery needs space at the field being edited.
#[cfg(feature = "native")]
use std::path::PathBuf;

use dear_imgui_rs::Ui;

use crate::app::tag_changes::SaveReceipt;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips;
use crate::ui::kit::tokens::size;
use crate::ui::screens::changes::moving::{Move, Rename};
use crate::ui::shell::{Cell, Cx};

#[derive(Default)]
pub struct Bands {
    seen: Option<SaveReceipt>,
    #[cfg(feature = "native")]
    recovered: Option<(PathBuf, usize)>,
    related: String,
    rename: Option<Rename>,
    moving: Option<Move>,
}

/// The way to keep what no package can hold: its button and what it does.
const EXPORT: (&str, &str) = if cfg!(feature = "native") {
    ("Export map\u{2026}", "Writes the whole map to a file, with what no package can hold")
} else {
    ("Save a patched copy\u{2026}", "Downloads the whole map as a patched file, with what no package can hold")
};

/// `1 change`, `3 changes`.
fn changes(n: usize) -> String {
    if n == 1 { "1 change".to_owned() } else { format!("{n} changes") }
}

/// The lines of a recovery file: a patch's `set` and `block` lines.
#[cfg(feature = "native")]
fn lines_in(path: &std::path::Path) -> usize {
    hostfs::read_to_string(path)
        .ok()
        .and_then(|text| ::workspace::parse_edits(&text).ok())
        .map_or(0, |edits| edits.iter().map(|(e, _)| e.set.len() + e.block.len()).sum())
}

/// A partial save must never look like an unqualified success.
fn outcome(r: &SaveReceipt) -> String {
    let mut parts = Vec::new();
    if r.applied != 0 || r.clean() || r.change.is_some() {
        parts.push(format!("Saved {}", changes(r.applied)));
    }
    for (count, label) in [
        (r.skipped.len(), "skipped"),
        (r.needs_export.len(), "to export"),
        (r.failed.len(), "failed"),
    ] {
        if count > 0 {
            parts.push(format!("{count} {label}"));
        }
    }
    parts.join(" · ")
}

/// The status bar's press opens the Changes pane, including from Bytes.
pub(in crate::ui) fn foot(app: &App) -> Option<Cell> {
    let r = app.save_receipt()?;
    Some(Cell {
        id: "tag-save-outcome",
        words: outcome(r),
        does: "Shows the last save, its destination and any changes left out",
        acts: true,
    })
}

pub fn bands(ui: &Ui, app: &mut App, st: &mut super::TagsUi, t: &TagEntry, actions: &mut Vec<Action>) {
    if app.rests() {
        return;
    }
    if matches!(t.access, crate::app::tag_doc::Access::Read(crate::app::tag_doc::TOO_SHORT)) {
        super::related_editable(ui, app, t, &mut st.bands.related);
    }
    super::shared_band::draw(ui, app, t, actions);
    if app.browsing().is_none() && let Some(why) = app.tag_refusal(t.id) {
        let words = format!("Could not make this edit. {}", crate::plain::reason(why));
        feedback::message(ui, Level::Error, &words, ui.content_region_avail()[0]);
        tips::says(ui, why);
    }
    let last = app.save_receipt();
    if st.bands.seen.as_ref() != last {
        if let Some(r) = last {
            crate::ui::toast::push(outcome(r));
        }
        st.bands.seen = last.cloned();
    }
}

#[cfg(feature = "native")]
pub(in crate::ui) fn recovered(ui: &Ui, app: &mut App, b: &mut Bands, pressed: bool, at: [f32; 2]) {
    const MENU: &str = "##tag-draft-options";
    let Some(path) = app.recovered_draft() else {
        b.recovered = None;
        return;
    };
    if pressed {
        menu::open_at(ui, MENU, Some(crate::ui::kit::popup_anchor::Rect { min: at, max: at }));
    }
    let Some(_menu) = menu::popup(ui, MENU) else { return };
    let n = match &b.recovered {
        Some((p, n)) if p == path => *n,
        _ => {
            let n = lines_in(path);
            b.recovered = Some((path.to_owned(), n));
            n
        }
    };
    let label = if n == 0 { "Unsaved draft for this map".into() } else { format!("Unsaved draft for this map · {}", changes(n)) };
    menu::group(ui, &label);
    if MenuRow::new("tag-draft-restore", "Restore draft").does("Restores the edits to this level, with one undo step per change").show(ui) {
        match app.restore_draft() {
            Ok(n) => app.info(format!("Restored {}", changes(n))),
            Err(e) => app.error(e),
        }
    }
    if MenuRow::new("tag-draft-discard", "Discard draft").does("Deletes the unsaved draft and leaves the packages alone").show(ui) {
        app.discard_draft();
    }
}

fn destination(r: &SaveReceipt, package: &str) -> String {
    let mut parts = Vec::new();
    if let Some(change) = &r.change {
        parts.push(change.name.as_str());
    }
    parts.push(package);
    if !r.reach.is_empty() {
        parts.push(&r.reach);
    }
    parts.join(" · ")
}

/// One row above the filter in Changes. Its scope is the saved change's.
/// The scope of the next edit stays in the document bar.
pub(in crate::ui) fn in_changes(cx: &mut Cx<'_, '_>) {
    const MENU: &str = "##tag-save-actions";
    let ui = cx.ui;
    let app = &mut *cx.app;
    let st = &mut cx.studio.tags;
    let Some(r) = app.save_receipt() else { return };
    if cx.room[1] < size::row() {
        return;
    }
    let where_to = destination(r, &app.package_name(&r.package));
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.top(size::row(), |row| {
        let icon = if !r.failed.is_empty() { Icon::Error } else if !r.clean() { Icon::Warning } else { Icon::Done };
        let hit = Row::new("tag-last-save", &outcome(r)).list().icon(icon)
            .does(&where_to).trail(Icon::More, "Last save", "Shows the destination and actions for this save").show_width(ui, row.width());
        if hit.clicked || hit.opened || hit.trail {
            menu::open_below(ui, MENU, false);
        }
    });
    cx.room = dock.rest().size();
    if let Some(_menu) = menu::popup(ui, MENU) {
        let r = r.clone();
        menu::group(ui, &where_to);
        if let Some(change) = &r.change {
            if MenuRow::new("tag-receipt-history", "Show in History").does("Opens this change in the package history").show(ui) {
                app.open_change(&change.package, &change.id);
            }
            if MenuRow::new("tag-receipt-rename", "Rename…").does("Gives this change another name").show(ui) {
                st.bands.rename = Some(Rename::new(change.clone()));
            }
            if MenuRow::new("tag-receipt-move", "Move…").does("Moves this change to another package").show(ui) {
                match Move::save(app, change) {
                    Ok(dialog) => st.bands.moving = Some(dialog),
                    Err(error) => app.error(error),
                }
            }
        }
        if !r.skipped.is_empty() && MenuRow::new("tag-receipt-skipped", "Show skipped")
            .does(&r.skipped.join("\n")).show(ui)
        {
            st.changes_view.all = true;
            st.changes_view.only = Some(crate::ui::screens::tag::changes::Only::Skipped);
        }
        if !r.needs_export.is_empty() && MenuRow::new("tag-receipt-export", EXPORT.0)
            .does(&format!("{}\n{}", EXPORT.1, r.needs_export.join("\n"))).show(ui)
        {
            app.ask_export();
        }
        if !r.failed.is_empty() && MenuRow::new("tag-receipt-retry", "Save again")
            .does(&format!("Tries to save the remaining edits\n{}", r.failed.join("\n"))).show(ui)
        {
            app.dispatch(Action::Save);
        }
        for detail in &r.elsewhere {
            menu::group(ui, &crate::plain::said(detail));
        }
        menu::rule(ui);
        MenuRow::new("tag-receipt-close", "Close").does("Closes this list and keeps the last save in Changes").show(ui);
    }
    if let Some(renamed) = Rename::ask(&mut st.bands.rename, ui, app)
        && let Some(change) = app.save_receipt().and_then(|r| r.change.clone())
        && renamed.id == change.id
    {
        app.rename_save_receipt(&change, renamed.name);
    }
    Move::ask(&mut st.bands.moving, ui, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_save_counts_and_a_failed_write_never_claim_complete_success() {
        let r = SaveReceipt {
            applied: 1, skipped: vec!["flags".into()], needs_export: vec!["a".into(), "b".into()],
            failed: vec!["write".into()], ..SaveReceipt::default()
        };
        assert_eq!(outcome(&r), "Saved 1 change · 1 skipped · 2 to export · 1 failed");
        assert_eq!(outcome(&SaveReceipt { failed: r.failed, ..SaveReceipt::default() }), "1 failed");
    }

    #[test]
    fn destination_names_the_journal_change_and_the_reach_at_save_time() {
        let change = crate::app::package_journal::ChangeRef {
            package: "scratch".into(), id: "c-0003".into(), name: "Tune spread".into(),
        };
        let r = SaveReceipt { change: Some(change), reach: "every map".into(), applied: 3, ..SaveReceipt::default() };
        assert_eq!(destination(&r, "Unsorted"), "Tune spread · Unsorted · every map");
    }
}
