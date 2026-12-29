//! The list of the pages, in their folders.

use super::Guide;
use crate::app::guide::{self, Shelf};
use crate::ui::guide::{icon, show};
use crate::ui::interact;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::{feedback, field};
use crate::ui::shell::Cx;

impl Guide {
    pub(super) fn tree(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.search(|bar| {
            let chord = crate::ui::kit::tips::Bound::Shell(crate::app::shortcuts::Command::SearchLeft).chord();
            let placeholder = format!("Search the guide ({chord})");
            interact::find_here(ui, interact::Panel::Page);
            field::search(ui, "guide-find", Tip::new("Search the guide", "Lists the pages that say these words"), &placeholder, &mut self.find, bar.width());
        });
        let find = self.find.trim().to_owned();
        if self.found.0 != find {
            self.found = (find.clone(), guide::saying(&find));
        }
        let found = self.found.1.clone();
        let fits = |id: &str| find.is_empty() || found.contains(&id);
        let rest = dock.rest();
        let [alone, folders] = [vec![Shelf::Alone], Shelf::FOLDERS.to_vec()].map(|s| s.into_iter().flat_map(guide::pages).any(fits));
        if !alone && !folders {
            if rest.draw(ui, |area| feedback::empty(ui, "guide-none", Icon::Search, "No page says that", "Try one word of it", Some(("Show all", "Empties the search")), area.size())) == Some(true) {
                self.find.clear();
            }
            return;
        }
        let mut to = None;
        let (page, focused) = (self.page, cx.focused);
        let row = |id: &'static str, depth: usize| {
            let key = format!("guide-page-{id}");
            let does = guide::topic_of(id).map(|t| t.lead).or(guide::read(id).map(|t| t.lead)).unwrap_or("Opens this page of the guide");
            Row::new(&key, guide::title(id)).tree(depth, None).icon(icon(id)).does(does).selected(id == page, focused).show(ui)
        };
        rest.scroll(ui, "##guide-list", |column| {
            column.space(space::GROUP);
            column.put(|_| {
                // Getting started stands over the folders, the rest under them.
                let alone = guide::pages(Shelf::Alone);
                let (over, under) = alone.split_at(1);
                for id in over.iter().filter(|id| fits(id)) {
                    to = row(id, 0).clicked.then_some(*id).or(to);
                }
                for shelf in Shelf::FOLDERS {
                    let pages: Vec<&'static str> = guide::pages(shelf).into_iter().filter(|id| fits(id)).collect();
                    if pages.is_empty() {
                        continue;
                    }
                    // A search opens every folder that holds a page of it.
                    let open = !find.is_empty() || !self.shut.contains(&shelf);
                    let (key, count) = (format!("guide-folder-{}", shelf.title()), pages.len().to_string());
                    let head = Row::new(&key, shelf.title()).tree(0, Some(open)).icon(if open { Icon::FolderOpen } else { Icon::Folder });
                    let hit = head.note(&count).does("Folds and opens the folder").show(ui);
                    if let Some(open) = hit.fold.or(hit.clicked.then_some(!open)) {
                        self.shut.retain(|s| *s != shelf);
                        if !open {
                            self.shut.push(shelf);
                        }
                    }
                    if open {
                        for id in pages {
                            to = row(id, 1).clicked.then_some(id).or(to);
                        }
                    }
                }
                for id in under.iter().filter(|id| fits(id)) {
                    to = row(id, 0).clicked.then_some(*id).or(to);
                }
            });
        });
        if let Some(id) = to {
            show(cx.app, id);
        }
    }
}
