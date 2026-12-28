//! The areas of the globals, in the pane at the left: pressing one shows
//! its values.

use std::collections::BTreeSet;

use game_values::areas::{self, Area as Page, Body, Home, PARTS};

use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(in crate::ui::screens::tag) struct Tree {
    shut: BTreeSet<&'static str>,
}

fn part_icon(name: &str) -> Icon {
    match name {
        "Players" => Icon::Players,
        "Enemies and allies" => Icon::Skull,
        "The world" => Icon::Material,
        "Multiplayer" => Icon::Flag,
        _ => Icon::Settings,
    }
}

fn icon(id: &str) -> Icon {
    match id {
        "movement" => Icon::Path,
        "aim" => Icon::Target,
        "hands" => Icon::Camera,
        "difficulty" => Icon::Graph,
        "fright" => Icon::Show,
        "materials" => Icon::Material,
        "armour" => Icon::Grid,
        "crashes" => Icon::Vehicle,
        "grenades" => Icon::Effect,
        "items" => Icon::Weapon,
        "spawns" => Icon::Home,
        "announcer" => Icon::Chat,
        "teams" | "colours" => Icon::Colour,
        "sound" => Icon::Sound,
        "hud" => Icon::Device,
        "loading" => Icon::Picture,
        _ => Icon::Settings,
    }
}

/// How many things an area lists, for one that is a list.
fn count(cx: &Cx<'_, '_>, page: &Page) -> usize {
    match page.body {
        Body::Armour => cx.app.globals_count(Home::Globals, areas::DAMAGES),
        _ => page.lists.iter().map(|l| cx.app.globals_count(l.home, l.path)).sum(),
    }
}

impl Tree {
    pub(in crate::ui::screens::tag) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.search(|area| {
            let tip = Tip::new("Find in the globals", "Shows only the areas with these words, or with a value that has them");
            search(ui, "globals-search", tip, "Find in the globals", &mut cx.app.globals.search, area.width());
        });
        let words = cx.app.globals.search.trim().to_owned();
        let front = cx.app.globals_area().id;
        pane.fill(|room| {
            room.scroll(ui, "##globals-tree", |body| body.put(|_| {
                let mut any = false;
                for part in PARTS {
                    let shown: Vec<&'static Page> = part.areas.iter().filter(|a| words.is_empty() || a.found(&words)).collect();
                    if shown.is_empty() {
                        continue;
                    }
                    any = true;
                    let open = !words.is_empty() || !self.shut.contains(part.name);
                    let hit = Row::new(&format!("globals-part-{}", part.name), part.name).tree(0, Some(open)).icon(part_icon(part.name)).does("Folds and opens its areas").show(ui);
                    match hit.fold.or((hit.clicked || hit.opened).then_some(!open)) {
                        Some(true) => _ = self.shut.remove(part.name),
                        Some(false) => _ = self.shut.insert(part.name),
                        None => {}
                    }
                    for page in shown.into_iter().filter(|_| open) {
                        let changed = cx.app.globals_changed(page);
                        let n = if changed > 0 { changed } else { count(cx, page) };
                        let note = if n > 0 { n.to_string() } else { String::new() };
                        let does = if changed > 0 { "Shows its values. The number is how many are changed" } else { "Shows its values" };
                        let hit = Row::new(&format!("globals-area-{}", page.id), page.name)
                            .tree(1, None)
                            .icon(icon(page.id))
                            .note(&note)
                            .change(if changed > 0 { Change::Level } else { Change::None })
                            .selected(page.id == front, cx.focused)
                            .does(does)
                            .show(ui);
                        if hit.clicked || hit.opened {
                            cx.app.globals.area = Some(page.id);
                            cx.app.globals.find.clear();
                        }
                    }
                }
                if !any {
                    feedback::quiet(ui, "No area by that name", ui.content_region_avail());
                }
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_area_has_a_picture_of_its_own_kind() {
        for page in areas::all() {
            assert_ne!(icon(page.id), Icon::Settings, "{} has the icon of one nobody drew", page.id);
        }
        for part in &PARTS[..PARTS.len() - 1] {
            assert_ne!(part_icon(part.name), Icon::Settings, "{}", part.name);
        }
    }
}
