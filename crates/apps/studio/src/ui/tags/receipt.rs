//! The bands under a tag's head (docs/apps/studio/tag-editing.md, "Save
//! and live"), each until it is answered or closed:
//!
//! - the last Save's receipt, with its journal change and the build's
//!   applied, skipped, needs export and failed outcomes;
//! - a draft of the map that was never saved: **Restore 3 unsaved
//!   changes** or **Discard** (`App::restore_draft`, `discard_draft`);
//! - a write into data other tags share: the tags named, **Edit both**
//!   (remembered for the tab) or **Cancel** (`App::answer_shared`).

use crate::ui::kit::words;
use std::path::PathBuf;

use dear_imgui_rs::Ui;

use super::shared_band::{self, band};
use crate::app::frame::Scope;
use crate::app::graph::Address;
use crate::app::tag_changes::{NEEDS, SaveReceipt};
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::screens::changes::moving::{Move, Rename};

/// The bands' memory: the receipt closed, and the recovered draft's line
/// count (read once per file).
#[derive(Default)]
pub struct Bands {
    closed: Option<SaveReceipt>,
    recovered: Option<(PathBuf, usize)>,
    rename: Option<Rename>,
    moving: Option<Move>,
    error: Option<String>,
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
fn lines_in(path: &std::path::Path) -> usize {
    hostfs::read_to_string(path)
        .ok()
        .and_then(|text| ::workspace::parse_edits(&text).ok())
        .map_or(0, |edits| edits.iter().map(|(e, _)| e.set.len() + e.block.len()).sum())
}

/// The receipt's lines, in order: the tone, the words and the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    /// Show the changes in this state in the Changes lens.
    Show,
    ExportMap,
    SaveAgain,
}

/// The receipt as lines (module docs): what each count says and offers.
/// `name` is the package's display name (`App::package_name`).
pub fn receipt_lines(r: &SaveReceipt, name: &str) -> Vec<(&'static str, String, Act)> {
    let mut out = Vec::new();
    if let Some(change) = &r.change {
        let reach = if r.reach.is_empty() { String::new() } else { format!(" · {}", r.reach) };
        out.push(("ok", format!("{} Saved “{}” to {name}{reach}", theme::icon::CHECK, change.name), Act::None));
    } else if r.applied > 0 || r.clean() {
        out.push(("ok", format!("{} Saved {} to {}", theme::icon::CHECK, changes(r.applied), name), Act::None));
    }
    if !r.skipped.is_empty() {
        out.push(("warn", format!("{} {} skipped: {}", theme::icon::SKIP_FORWARD, r.skipped.len(), r.skipped.join("; ")), Act::Show));
    }
    if !r.needs_export.is_empty() {
        out.push((
            "warn",
            format!("{} {} need {NEEDS}: {}", theme::icon::ALERT_TRIANGLE, r.needs_export.len(), r.needs_export.join("; ")),
            Act::ExportMap,
        ));
    }
    if !r.failed.is_empty() {
        out.push(("error", format!("{} {} failed: {}", theme::icon::CLOSE, r.failed.len(), r.failed.join("; ")), Act::SaveAgain));
    }
    for e in &r.elsewhere {
        out.push(("faint", e.clone(), Act::None));
    }
    out
}

/// The bands for the tag `t`, at the cursor.
pub fn bands(ui: &Ui, app: &mut App, st: &mut super::TagsUi, t: &TagEntry, actions: &mut Vec<Action>) {
    if app.browsing().is_some() {
        return;
    }
    recovered(ui, app, &mut st.bands);
    shared_band::draw(ui, app, t, actions);
    if let Some(why) = app.tag_refusal(t.id) {
        let words = format!("The edit was not made: {why}");
        band(ui, || feedback::message(ui, Level::Error, &words, ui.content_region_avail()[0]));
    }
    receipt(ui, app, st);
}

fn recovered(ui: &Ui, app: &mut App, b: &mut Bands) {
    let Some(path) = app.recovered_draft().map(std::path::Path::to_path_buf) else {
        b.recovered = None;
        return;
    };
    let n = match &b.recovered {
        Some((p, n)) if *p == path => *n,
        _ => {
            let n = lines_in(&path);
            b.recovered = Some((path, n));
            n
        }
    };
    let mut answer = None;
    band(ui, || {
        words::warning(ui, "This map has a draft that was not saved.");
        let words = format!("Restore {} unsaved", changes(n));
        crate::ui::kit::bar::action_group(ui, |row| {
            if row.show(Button::new("tag-draft-restore", &words, "Puts the draft back on the map's tags, one undo step a line")) {
                answer = Some(true);
            }
            if row.show(Button::new("tag-draft-discard", "Discard", "Throws the draft away. The packages stay as they are")) {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) => match app.restore_draft() {
            Ok(n) => app.info(format!("restored {}", changes(n))),
            Err(e) => app.error(e),
        },
        Some(false) => app.discard_draft(),
        None => {}
    }
}

/// **Applies to: this map (lockout) ▾**: where the tag's saves apply, in
/// words, with the other choice in its menu. A pick moves what this
/// package saved for the tag to the other reach, and the tag's next saves
/// follow it. The tag in front, where it was reached from and the reach
/// picked, when one was.
fn applies_to(ui: &Ui, app: &mut App) -> Option<(::tags::repo::TagKey, Scope, Scope)> {
    let link = app.drawn_link()?;
    let (address, scope) = (link.address.clone(), link.scope.clone());
    let Address::Tag { key, .. } = &address else { return None };
    let maps = app.index().ok().and_then(|ix| ix.reach(&address)).map(|m| m.len());
    let here = match &scope {
        Scope::Level(m) => Some(m.clone()),
        Scope::Everywhere => app.loaded_map().map(str::to_owned),
    };
    let text = format!("Applies to: {}", crate::app::changes::applies_words(&scope, maps));
    let mut rows = Vec::new();
    if let Some(m) = &here {
        let level = Scope::Level(m.clone());
        rows.push(
            crate::ui::kit::menu::rich::MenuItem::new(level.clone(), "tag-reach-level", theme::icon::MAP, capitalise(&crate::app::changes::applies_words(&level, maps)), "Its saves change this map's tag alone")
                .current(scope == level)
                .row(),
        );
    }
    rows.push(
        crate::ui::kit::menu::rich::MenuItem::new(Scope::Everywhere, "tag-reach-all", theme::icon::LAYERS, capitalise(&crate::app::changes::applies_words(&Scope::Everywhere, maps)), "Its saves change the tag on every map that holds it")
            .current(scope == Scope::Everywhere)
            .row(),
    );
    let picked = crate::ui::kit::menu::rich::rich_menu(ui, &text, "tag-receipt-reach", "Where this tag's saves apply", || rows)?;
    (picked != scope).then(|| (key.clone(), scope, picked))
}

/// `every map (3)` as a menu row starts it: `Every map (3)`.
fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn receipt(ui: &Ui, app: &mut App, st: &mut super::TagsUi) {
    let Some(r) = app.save_receipt().cloned() else { return };
    if st.bands.closed.as_ref() == Some(&r) {
        return;
    }
    let lines = receipt_lines(&r, &app.package_name(&r.package));
    let mut act = None;
    let mut close = false;
    let mut reach = None;
    let (mut rename, mut moving, mut show) = (false, false, false);
    band(ui, || {
        for (i, (tone, words, a)) in lines.iter().enumerate() {
            let _id = ui.push_id(i as i32);
            let colour = match *tone {
                "ok" => theme::OK,
                "warn" => theme::WARN,
                "error" => theme::ERROR,
                _ => theme::FAINT,
            };
            {
                let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::look_colour(colour));
                words::wrapped(ui, words);
            }
            let said = match a {
                Act::None => None,
                Act::Show if r.change.is_some() => Some(("Show skipped", "Shows in Changes what was left out")),
                Act::Show => Some(("Show in Changes", "Shows what was saved on the Changes page")),
                Act::ExportMap => Some(EXPORT),
                Act::SaveAgain => Some(("Save again", "Tries what failed once more")),
            };
            if let Some((words, does)) = said
                && Button::new("tag-receipt-act", words, does).show(ui)
            {
                act = Some(a.clone());
            }
        }
        if let Some(error) = &st.bands.error {
            let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::look_colour(theme::ERROR));
            words::wrapped(ui, error);
        }
        crate::ui::kit::bar::action_group(ui, |row| {
            let mut press = |id: &str, words: &str, does: &str| {
                let button = Button::new(id, words, does);
                row.item(button.natural(ui), |ui| button.show(ui))
            };
            if r.change.is_some() {
                rename = press("tag-receipt-rename", "Rename", "Gives this change another name");
                moving = press("tag-receipt-move", "Move…", "Puts this change in another package");
                show = press("tag-receipt-history", "Show in Changes", "Shows this change on the Changes page");
            }
            close = press("tag-receipt-close", "Close", "Puts this message away");
        });
        if r.applied > 0 {
            reach = applies_to(ui, app);
        }
    });
    if let Some(change) = &r.change {
        if rename {
            st.bands.error = None;
            st.bands.rename = Some(Rename::new(change.clone()));
        }
        if moving {
            st.bands.error = None;
            match Move::save(app, change) {
                Ok(dialog) => st.bands.moving = Some(dialog),
                Err(error) => st.bands.error = Some(error),
            }
        }
        if show {
            app.open_change(&change.package, &change.id);
        }
        if let Some(renamed) = Rename::ask(&mut st.bands.rename, ui, app) {
            app.rename_save_receipt(change, renamed.name);
        }
        close |= Move::ask(&mut st.bands.moving, ui, app);
    }
    if let Some((key, from, to)) = reach {
        let tag = ::workspace::edits::key_text(&key);
        match app.reach_saved(&r.package, &tag, &crate::app::changes::scope_maps(&from), crate::app::changes::scope_maps(&to)) {
            Ok(_) => st.set_scope(app, &key, to),
            Err(e) => app.error(e),
        }
    }
    match act {
        Some(Act::Show) => {
            st.changes_view.only = Some(crate::ui::screens::tag::changes::Only::Skipped);
            if let Some(link) = app.drawn_link_mut() {
                link.lens = "changes".into();
            }
        }
        Some(Act::ExportMap) => app.ask_export(),
        Some(Act::SaveAgain) => app.dispatch(Action::Save),
        Some(Act::None) | None => {}
    }
    if close {
        st.bands.closed = Some(r);
        st.bands.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_receipt_counts_each_outcome_apart_with_its_action() {
        let r = SaveReceipt {
            package: "tag-b".into(),
            reach: "this map only".into(),
            applied: 12,
            skipped: vec!["p-0003 (object.flags of weap:x): expected 0, map has 4".into()],
            needs_export: vec!["weap:x sounds: length 78 to 80".into(), "weap:x parts: grown".into()],
            failed: Vec::new(),
            elsewhere: vec!["also changed by tag-a (2)".into()],
            change: None,
        };
        let lines = receipt_lines(&r, "tag-b");
        assert_eq!(lines[0].1, format!("{} Saved 12 changes to tag-b", theme::icon::CHECK));
        let unsorted = SaveReceipt { package: crate::app::patch_store::SCRATCH.into(), applied: 1, ..SaveReceipt::default() };
        assert_eq!(receipt_lines(&unsorted, "Unsorted")[0].1, format!("{} Saved 1 change to Unsorted", theme::icon::CHECK));
        assert_eq!((lines[1].0, &lines[1].2), ("warn", &Act::Show));
        assert!(lines[2].1.starts_with(&format!("{} 2 need Export map", theme::icon::ALERT_TRIANGLE)));
        assert_eq!(lines[2].2, Act::ExportMap);
        assert_eq!(lines[3], ("faint", "also changed by tag-a (2)".to_owned(), Act::None));
        let failed = SaveReceipt { package: "p".into(), failed: vec!["writing p: disk full".into()], ..SaveReceipt::default() };
        let lines = receipt_lines(&failed, "p");
        assert_eq!(lines.len(), 1, "nothing applied: no Saved line: {lines:?}");
        assert_eq!(lines[0].2, Act::SaveAgain);
    }

    #[test]
    fn the_tag_save_receipt_names_its_journal_change() {
        let change = crate::app::package_journal::ChangeRef {
            package: "scratch".into(), id: "c-0003".into(), name: "Tune BR spread".into(),
        };
        let r = SaveReceipt {
            package: change.package.clone(), change: Some(change), reach: "every map".into(), applied: 3,
            ..SaveReceipt::default()
        };
        assert_eq!(receipt_lines(&r, "Unsorted")[0].1,
            format!("{} Saved “Tune BR spread” to Unsorted · every map", theme::icon::CHECK));
    }
}
