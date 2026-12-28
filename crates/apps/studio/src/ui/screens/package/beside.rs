//! The Package pane (docs/apps/studio/design/package.md, "Beside a
//! document"): what is in the package saves go to, as a tree, beside the
//! document in front.

use std::collections::BTreeSet;

use serde_json::Value;

use super::items::{changed, grouped, levels, name, open};
use super::kinds::is;
use crate::app::package_doc::PaneRead;
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};

#[derive(Default)]
pub(in crate::ui::screens) struct Beside {
    kept: PaneRead,
    find: String,
    shut: BTreeSet<&'static str>,
}

impl Beside {
    fn tree(&mut self, cx: &mut Cx<'_, '_>, package: &str, read: &Value) {
        let ui = cx.ui;
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        let count = items.len().to_string();
        let page = "The package saves go to. Opens its page";
        if Row::new("package-beside", package).icon(Icon::Package).tree(0, None).note(&count).does(page).show(ui).clicked {
            open_page(cx, read["id"].as_str().unwrap_or_default());
        }
        let groups = grouped(items, &self.find);
        if groups.is_empty() {
            feedback::empty(
                ui,
                "package-beside-none",
                Icon::Search,
                "Nothing in it by that name",
                "Try its kind, or the tag it changes",
                None,
                [cx.room[0], 6.0 * size::ROW],
            );
        }
        for (group, rows) in groups {
            let shown = !self.shut.contains(group);
            let (id, held) = (format!("package-beside-{group}"), rows.len().to_string());
            let hit = Row::new(&id, group).icon(Icon::Folder).tree(1, Some(shown)).note(&held).does("Folds and opens these").show(ui);
            if hit.fold.unwrap_or(shown != hit.clicked) {
                self.shut.remove(group);
            } else {
                self.shut.insert(group);
            }
            if !shown {
                continue;
            }
            for (index, item) in rows {
                let kind = is(item["kind"].as_str().unwrap_or_default());
                let wrong = item["edits_error"].as_str();
                let on = format!("{}, on {}", kind.words, levels(&item["maps"]));
                let does = match wrong.map(str::to_owned).or_else(|| changed(item)) {
                    Some(lines) => format!("{on}. Opens it where it is edited\n{lines}"),
                    None => format!("{on}. Opens it where it is edited"),
                };
                let icon = if wrong.is_some() { Icon::Warning } else { kind.icon };
                let row = format!("package-beside-item-{index}");
                if Row::new(&row, &name(item)).icon(icon).tree(2, None).note(kind.words).does(&does).show(ui).clicked {
                    open(cx, item);
                }
            }
        }
    }
}

fn open_page(cx: &mut Cx<'_, '_>, id: &str) {
    cx.actions.push(Action::OpenAsset { asset: format!("package:{id}"), map: None });
}

impl SharedPane for Beside {
    fn pane(&self) -> Pane {
        Pane::new("package", "Package", Icon::Package, Place::Left).size(size::LEFT.0)
    }

    /// Every page has it. On a package's own its tab is the list of them,
    /// and what the package has is the page.
    fn beside(&self, _: &App, page: Page) -> bool {
        page != Page::Doc(Doc::Package)
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let working = cx.app.working_summary();
        // Read again on a thread when any package was written.
        let read = cx.app.package_beside(&mut self.kept, &working.id);
        let waits = read.is_none();
        let read = read.flatten();
        let empty = read.as_ref().is_none_or(|r| r["items"].as_array().is_none_or(Vec::is_empty));
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |area| {
            bar::pane_tools(ui, area.width(), 0.0, |end| {
                if end == bar::End::Right {
                    return;
                }
                let none = if waits { Some("It is being read") } else { read.is_none().then_some("Nothing is saved in it yet") };
                if Tool::new("package-beside-page", Icon::Open, "Open its page", "What it changes, before and after, its words and the ways it goes to others").off(none).show(ui) {
                    open_page(cx, &working.id);
                }
                bar::next(ui);
                if Tool::new("package-beside-past", Icon::Clock, "Its history", "Everything that was done to it, and the way to undo each").off(none).show(ui) {
                    cx.app.changes_past(&working.id);
                }
            });
        });
        pane.search(|area| {
            let tip = Tip::new("Find in the package", "Shows only what has these words, by name, kind or tag");
            search(ui, "package-beside-find", tip, "Find in the package", &mut self.find, area.width());
        });
        pane.fill(|area| match read.filter(|_| !empty) {
            Some(read) => crate::ui::kit::row::Rows::default().rooted().scroll(ui, "##package-beside-rows", area.size(), || self.tree(cx, &working.name, &read)),
            None if waits => feedback::quiet(ui, &format!("Reading {}\u{2026}", working.name), area.size()),
            None => {
                let words = format!("Nothing is in {} yet", working.name);
                feedback::empty(ui, "package-beside-nothing", Icon::Package, &words, "What you save goes in it", None, area.size());
            }
        });
    }
}
