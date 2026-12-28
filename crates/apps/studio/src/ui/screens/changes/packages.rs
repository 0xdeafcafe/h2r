//! The Packages pane: yours in the order they load, and the game's own.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, WindowHoveredFlags};

use super::command::{Ask, EARLIER, EXPORTS, LATER, ROW_DRAG, carried_rows};
use super::parts::{Pack, Ring, band, beside, counted};
use crate::app::App;
use crate::app::patch_store::UNSORTED_OFF;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::Cx;

const FIND: &str = "Find a package";

#[derive(Default)]
pub(super) struct Packages {
    find: String,
    shut: BTreeSet<&'static str>,
    ring: Ring,
}

/// Load `id` one place earlier (`by` is -1) or later among those that are
/// yours, or why it can't be. The game's own between them are passed.
pub(super) fn order(app: &App, packs: &[Pack], id: &str, by: isize) -> Result<Ask, &'static str> {
    let yours: Vec<&Pack> = packs.iter().filter(|p| p.local).collect();
    let at = yours.iter().position(|p| p.id == id).ok_or("The game says when its own load")?;
    let end = if by < 0 { "It is the first to load" } else { "It is the last to load, so what it sets stands" };
    let to = at.checked_add_signed(by).and_then(|n| yours.get(n)).ok_or(end)?;
    let set = app.package_set();
    let place = |id: &str| set.listed.iter().position(|l| l.id == id).ok_or("It is empty, so it does not load");
    Ok(Ask::Order(id.to_owned(), place(&to.id)? as i32 - place(id)? as i32))
}

/// Why a package can't be written to a file.
pub(super) fn no_export(pack: &Pack) -> Option<&'static str> {
    pack.why_fixed().or(pack.unsorted().then_some(UNSORTED_OFF))
}

/// What its switch says, and does.
pub(super) fn switch(pack: &Pack) -> (&'static str, &'static str) {
    if pack.on { ("Turn it off", "The game does without the package, and it stays here") } else { ("Turn it on", "The game gets the package again") }
}

impl Packages {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, packs: &[Pack], shown: &str) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| ask = self.tools(cx, area.width(), packs, shown));
        dock.top(size::SEARCH, |area| {
            search(ui, "changes-pack-find", Tip::new(FIND, "Lists only the packages with these words in their name"), FIND, &mut self.find, area.width());
        });
        dock.fill(|area| {
            ask = self.list(cx, area.size(), packs, shown).or(ask.take());
        });
        ask
    }

    fn tools(&self, cx: &Cx<'_, '_>, w: f32, packs: &[Pack], shown: &str) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        bar::ground(ui, w, size::PANE_TOOLS);
        bar::pane_tools(ui, w, 2.0 * size::TOOL, |end| match end {
            bar::End::Left => {
                if Tool::new("changes-new", Icon::New, "New package\u{2026}", "Makes a package, and saves go to it from then on").show(ui) {
                    ask = Some(Ask::New);
                }
                bar::next(ui);
                let off = (!cx.studio.dialogs).then_some("File pickers open in the window only");
                let does = "Reads a .h2pkg file, and says what it would do before it does it";
                if Tool::new("changes-import", Icon::Open, "Import a package\u{2026}", does).off(off).show(ui) {
                    ask = Some(Ask::Import);
                }
            }
            bar::End::Right => {
                let tools = [
                    ("changes-earlier", Icon::ToStart, "Load it earlier", "The ones after it have the last word on what both set", EARLIER, -1),
                    ("changes-later", Icon::ToEnd, "Load it later", "It has the last word on what both set", LATER, 1),
                ];
                for (n, (id, icon, name, does, key, by)) in tools.into_iter().enumerate() {
                    if n > 0 {
                        bar::next(ui);
                    }
                    let to = order(cx.app, packs, shown, by);
                    if Tool::new(id, icon, name, does).key(Bound::Panel(key)).off(to.as_ref().err().copied()).show(ui) {
                        ask = to.ok();
                    }
                }
            }
        });
        ask
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], packs: &[Pack], shown: &str) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        crate::ui::kit::row::Rows::default().actions().scroll(ui, "##changes-packs", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let needle = self.find.trim().to_lowercase();
            let fits = |p: &&Pack| p.name.to_lowercase().contains(&needle) || p.id.contains(&needle);
            for (id, words, local) in [("changes-yours", "Yours, in the order they load", true), ("changes-games", "With the game", false)] {
                let some: Vec<&Pack> = packs.iter().filter(|p| p.local == local).filter(fits).collect();
                if (some.is_empty() && !local) || !band(ui, &mut self.shut, id, words, &some.len().to_string()) {
                    continue;
                }
                if some.is_empty() {
                    words_in(ui, "No package of yours has those words in its name.");
                }
                for pack in some {
                    ask = self.one(cx, packs, pack, shown).or(ask.take());
                }
            }
            if drag::carries(ROW_DRAG) {
                drag::scroll_near_edge(ui);
            }
        });
        ask
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, packs: &[Pack], pack: &Pack, shown: &str) -> Option<Ask> {
        let ui = cx.ui;
        let id = format!("changes-pack-{}", pack.id);
        let of = if pack.working { "Saves go here" } else { "" };
        let note = match (pack.on, pack.local) {
            (false, _) => "off".to_owned(),
            (true, true) => pack.changes.to_string(),
            (true, false) => String::new(),
        };
        let holds = counted(pack.changes, "change");
        let does = match (&pack.why, pack.local) {
            (Some(why), _) => why.as_str(),
            (None, true) => holds.as_str(),
            (None, false) => "It comes with the game",
        };
        let mut row = Row::new(&id, &pack.name).list().icon(Icon::Package).of(of).note(&note).dim(!pack.on).selected(pack.id == shown, cx.focused).does(does);
        let (words, turns) = switch(pack);
        if !pack.fixed {
            row = row.eye(pack.on, words, turns);
        }
        let (_, [right, _]) = Area::here(ui, [ui.content_region_avail()[0], size::row()]).corners();
        let hit = row.show(ui);
        if drag::carries(ROW_DRAG) {
            if !ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) {
                return None;
            }
            let mut ask = None;
            drag::land(ui, hit.at.min, [right, hit.at.max[1]], |carried| {
                let (from, keys) = carried_rows(carried)?;
                if let Err(why) = move_destination(pack, &from, shown) {
                    return Some(Err(why.into()));
                }
                ask = Some(Ask::MoveTo { from, keys, to: pack.id.clone() });
                Some(Ok(format!("Pick {} in Move to", pack.name)))
            })?;
            return ask;
        }
        let mut ask = self.ring.came(&hit.at, &id).then(|| Ask::Page(pack.id.clone()));
        if hit.trail {
            ask = Some(Ask::Switch(pack.id.clone(), !pack.on));
        } else if hit.opened {
            ask = Some(Ask::Page(pack.id.clone()));
        }
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            ask = menu_of(cx, packs, pack).or(ask);
        }
        ask
    }

    /// The package `by` places on from the one shown.
    pub(super) fn step(&self, packs: &[Pack], shown: &str, by: isize) -> Option<Ask> {
        let ids: Vec<&str> = packs.iter().filter(|p| p.local).chain(packs.iter().filter(|p| !p.local)).map(|p| p.id.as_str()).collect();
        beside(&ids, Some(&shown), by).filter(|id| **id != shown).map(|id| Ask::Page((*id).to_owned()))
    }
}

/// A drop picks another local package, including one that is switched off.
fn move_destination(pack: &Pack, from: &str, shown: &str) -> Result<(), &'static str> {
    if from != shown {
        return Err("The package you started from is no longer shown");
    }
    if pack.id == from {
        return Err("The changes are already in this package");
    }
    pack.why_fixed().map_or(Ok(()), Err)
}

/// The right-click menu of a package.
fn menu_of(cx: &mut Cx<'_, '_>, packs: &[Pack], pack: &Pack) -> Option<Ask> {
    let ui = cx.ui;
    let id = || pack.id.clone();
    let mut ask = None;
    if MenuRow::new("changes-pack-page", "Open its page").icon(Icon::Open).does("Shows what is in it, its words and its picture").key(Bound::Own("Return")).show(ui) {
        ask = Some(Ask::Page(id()));
    }
    let off = pack.why_fixed().or(pack.working.then_some("Saves go here already"));
    if MenuRow::new("changes-pack-here", "Save here").icon(Icon::Pin).does("What you save from here on goes in this package").off(off).show(ui) {
        ask = Some(Ask::SaveHere(id()));
    }
    let (words, does) = switch(pack);
    if MenuRow::new("changes-pack-on", words).icon(Icon::Show).does(does).off(pack.fixed.then_some("The game always has it")).show(ui) {
        ask = Some(Ask::Switch(id(), !pack.on));
    }
    menu::rule(ui);
    for (row, words, icon, key, by) in [("changes-pack-earlier", "Load it earlier", Icon::ToStart, EARLIER, -1), ("changes-pack-later", "Load it later", Icon::ToEnd, LATER, 1)] {
        let to = order(cx.app, packs, &pack.id, by);
        let does = "What loads last has the last word on what both set";
        if MenuRow::new(row, words).icon(icon).does(does).key(Bound::Panel(key)).off(to.as_ref().err().copied()).show(ui) {
            ask = to.ok();
        }
    }
    menu::rule(ui);
    if MenuRow::new("changes-pack-export", "Export").icon(Icon::Download).does(EXPORTS).off(no_export(pack)).show(ui) {
        ask = Some(Ask::Export(id()));
    }
    ask
}
