//! The list at the left: ours, then the game's, in their folders. A press
//! on a folder shows what is in it, a press on a screen picks it.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::{NO_DISC, fits, open, root_words, same};
use crate::app::ui_screens::browse::{self, Browse, Folder, Item, Root};
use crate::app::ui_screens::gallery::RetailTree;
use crate::app::{Action, Pick};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

pub(super) struct List {
    /// The folders that are open, as [`Browse::path`] writes them.
    open: BTreeSet<String>,
    /// Bring the picked one into view when it is next drawn.
    follow: bool,
}

impl Default for List {
    fn default() -> Self {
        Self { open: [Root::Ours, Root::Retail].map(|r| r.name().to_owned()).into(), follow: false }
    }
}

/// What every row needs to know.
struct Now<'a> {
    at: &'a Browse,
    /// A folder is what was pressed last, not a screen.
    folder: bool,
    pick: Option<Pick>,
    edited: Vec<String>,
    /// Something is searched for: every folder is open.
    finding: bool,
}

/// A screen of ours starts in its first state.
fn pick_of(root: Root, item: &Item) -> Pick {
    match root {
        Root::Ours => {
            let state = browse::ours_tree().states.get(&item.name).and_then(|s| s.first()).cloned().unwrap_or_default();
            Pick::Native { screen: item.name.clone(), state }
        }
        Root::Retail => Pick::retail(item.name.clone()),
    }
}

impl List {
    /// Open every folder down to `at`, and go to the one picked there.
    pub(super) fn unfold(&mut self, at: &Browse) {
        self.open.insert(at.root.name().to_owned());
        for (n, _) in at.folder.match_indices('/').chain([(at.folder.len(), "")]) {
            self.open.insert(Browse { root: at.root, folder: at.folder[..n].to_owned() }.path());
        }
        self.follow = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, at: &Browse, find: &str) {
        let ui = cx.ui;
        let retail: Option<Arc<RetailTree>> = cx.app.ui_screens.retail_tree();
        let now = Now {
            at,
            folder: cx.app.ui_screens.gallery.at.is_some() || cx.app.ui_screens.pick.is_none(),
            pick: cx.app.ui_screens.pick.clone(),
            edited: cx.app.ui_screens.edit.dirty_screens(),
            finding: !find.trim().is_empty(),
        };
        let room = cx.room;
        scroll(ui, "##ui-screens-list", room, || {
            for (root, tree) in [(Root::Ours, Some(&browse::ours_tree().tree)), (Root::Retail, retail.as_ref().map(|r| &r.tree))] {
                let found = tree.filter(|_| now.finding).map(|t| t.filtered(&|i| fits(&i.name, find)));
                let shown = found.as_ref().or(tree);
                self.folder(cx, &now, root, shown, root_words(root), "", 0);
                if root == Root::Retail && shown.is_none() {
                    words_in(ui, cx.app.ui_screens.disc_error().unwrap_or(NO_DISC));
                }
            }
            if let Some(why) = cx.app.ui_screens.ingame_error() {
                let words = format!("The screens a level shows did not read. {why}");
                feedback::message(ui, Level::Warning, &words, ui.content_region_avail()[0]);
            }
        });
    }

    fn folder(&mut self, cx: &mut Cx<'_, '_>, now: &Now<'_>, root: Root, tree: Option<&Folder>, words: &str, folder: &str, depth: usize) {
        let ui = cx.ui;
        let this = Browse { root, folder: folder.to_owned() };
        let path = this.path();
        let of = tree.map_or(0, Folder::count);
        let is_open = now.finding || self.open.contains(&path);
        let icon = match (depth, root) {
            (0, Root::Ours) => Icon::Layers,
            (0, Root::Retail) => Icon::Disc,
            _ => Icon::Folder,
        };
        let (id, count) = (format!("ui-in-{path}"), of.to_string());
        let row = Row::new(&id, words)
            .tree(depth, (of > 0).then_some(is_open))
            .icon(icon)
            .dim(of == 0)
            .note(&count)
            .does("Shows its screens")
            .selected(now.folder && *now.at == this, cx.focused);
        let hit = row.show(ui);
        if let Some(to) = hit.fold {
            if to {
                self.open.insert(path)
            } else {
                self.open.remove(&path)
            };
        }
        if hit.clicked {
            cx.actions.push(Action::UiBrowse(Some(this)));
        }
        let Some(tree) = tree.filter(|_| is_open) else { return };
        for sub in &tree.folders {
            self.folder(cx, now, root, Some(sub), &sub.label, &sub.id, depth + 1);
        }
        for item in &tree.items {
            self.item(cx, now, root, item, depth + 1);
        }
    }

    fn item(&mut self, cx: &mut Cx<'_, '_>, now: &Now<'_>, root: Root, item: &Item, depth: usize) {
        let ui = cx.ui;
        let pick = pick_of(root, item);
        let on = now.pick.as_ref().is_some_and(|p| same(p, &pick));
        let edited = root == Root::Ours && now.edited.contains(&item.name);
        let id = format!("ui-pick-{}", item.name);
        let does = if edited { "It has changes that are not saved" } else { item.name.as_str() };
        let hit = Row::new(&id, &item.label).tree(depth, None).icon(Icon::Picture).changed(edited).does(does).selected(on && !now.folder, cx.focused).show(ui);
        if on && std::mem::take(&mut self.follow) && !ui.is_item_visible() {
            ui.set_scroll_here_y(0.5);
        }
        if hit.clicked && !(on && !now.folder) {
            cx.actions.push(Action::UiPick(if on { now.pick.clone().unwrap_or(pick.clone()) } else { pick.clone() }));
        }
        if hit.opened {
            open(cx, now.pick.as_ref().filter(|_| on).unwrap_or(&pick));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_down_to_the_one_picked_is_opened() {
        let mut list = List::default();
        list.unfold(&Browse { root: Root::Retail, folder: "game_shell/main_menu".into() });
        for path in ["retail", "retail/game_shell", "retail/game_shell/main_menu"] {
            assert!(list.open.contains(path), "{path}: {:?}", list.open);
        }
        let before = list.open.len();
        list.unfold(&Browse::root(Root::Ours));
        assert_eq!(list.open.len(), before, "the root was open");
    }
}
