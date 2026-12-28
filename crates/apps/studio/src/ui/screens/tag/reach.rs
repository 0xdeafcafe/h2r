//! **Edits apply to** (docs/apps/studio/click-to-edit.md, "Only here,
//! everywhere on this map, in every map"): the three things an edit of a tag
//! can be for, in the same words over every page that edits one. Its list
//! says what on the level uses the tag; the ones ticked there are what
//! **Only here** gives a copy of its own (`app/own_tags.rs`).

use std::sync::Arc;

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;
use tags::repo::TagKey;

use crate::app::frame::{Scope, plural};
use crate::app::graph::Address;
use crate::app::level_values::Reach;
use crate::app::map_tags::size_text;
use crate::app::own_tags::{self, Look, OwnAction, Use};
use crate::app::shell::Doc;
use crate::app::tag_doc::Access;
use crate::app::tag_tree::leaf;
use crate::app::{Action, App};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, note, search};
use crate::ui::kit::find::fits;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::tags::TagsUi;

pub(in crate::ui::screens) const WORDS: &str = "Edits apply to";
/// How wide the list of uses is, and how many of them it shows before it
/// scrolls and has a search.
const LIST_W: f32 = size::EMPTY_WIDTH;
const SHOWN: usize = 8;

/// What the edits of a tag are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Here,
    Map,
    Every,
}

impl For {
    fn words(self) -> &'static str {
        match self {
            For::Here => "Only here",
            For::Map => "Everywhere on this map",
            For::Every => "In every map",
        }
    }

    fn icon(self) -> Icon {
        match self {
            For::Here => Icon::Pin,
            For::Map => Icon::Level,
            For::Every => Icon::Package,
        }
    }

    fn short(self) -> &'static str {
        match self {
            For::Here => "Only here",
            For::Map => "This map",
            For::Every => "Every map",
        }
    }
}

/// The list while it is open.
#[derive(Default)]
pub(in crate::ui) struct Uses {
    typed: String,
    /// Its key was pressed: it opens in the next frame.
    asked: bool,
}

impl Uses {
    pub(super) fn ask(&mut self) {
        self.asked = true;
    }
}

/// What was picked in the list.
enum Did {
    To(Reach),
    Own,
    Back,
    Shared(TagId),
    Tick(Vec<Use>),
    Show(Use),
}

/// What **Only here** would do, or why it can't.
fn here_words(look: &Result<Arc<Look>, String>) -> Result<String, String> {
    let look = look.as_ref().map_err(Clone::clone)?;
    let plan = look.plan.as_ref().map_err(Clone::clone)?;
    let named = |u: &Use| look.uses.iter().position(|x| x == u).map_or("", |i| look.says[i].as_str());
    let meant = match plan.here.as_slice() {
        [one] => named(one).to_owned(),
        many => plural(many.len(), "thing", "things"),
    };
    Ok(match plan.others.len() {
        0 if plan.own => format!("It is for {meant} alone"),
        0 => "Nothing else on this map uses it, so there is nothing to copy: the same as Everywhere on this map".to_owned(),
        others => {
            let with = match plan.copies.len() {
                0 | 1 => String::new(),
                2 => ", with the tag between".to_owned(),
                n => format!(", with the {} tags between", n - 1),
            };
            let rest = if others == 1 { "The other keeps".to_owned() } else { format!("The {others} others keep") };
            format!("Gives {meant} a copy of its own{with}. {rest} this one. One step of Undo")
        }
    })
}

/// What a copy takes of the map's tag memory.
fn room_words(look: &Look) -> Option<String> {
    let room = look.room.filter(|r| r.needs > 0)?;
    let left = |bytes: i64| if bytes > 0 { size_text(u32::try_from(bytes).unwrap_or(u32::MAX)) } else { "none".to_owned() };
    let xbox = match room.xbox_left {
        Some(x) if x < 0 => ". Too much for the original Xbox".to_owned(),
        Some(x) => format!(", {} on the original Xbox", left(x)),
        None => String::new(),
    };
    Some(format!("A copy takes {} of tag memory, with {} left{xbox}", size_text(room.needs), left(room.left)))
}

/// **Edits apply to**, `width` wide, for tag `id`. `key` opens it, where the
/// page has one for it.
pub(in crate::ui::screens) fn draw(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, width: f32, key: Bound, actions: &mut Vec<Action>) {
    let Some((tag_key, access)) = app.shown_tags().tag(id).map(|t| (TagKey::new(t.group, &t.name), t.access.clone())) else { return };
    let address = Address::tag(&tag_key);
    let browsed = app.browsing().map(str::to_owned);
    let set = app.frame.chain.current().filter(|l| l.address == address).map(|l| l.scope.clone());
    let scope = match &browsed {
        Some(map) => Scope::Level(map.clone()),
        None => set.unwrap_or_else(|| app.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned()))),
    };
    let level = match &scope {
        Scope::Level(map) => Some(map.clone()),
        Scope::Everywhere => app.loaded_map().map(str::to_owned),
    };
    // The last choice made for the level holds for every tag of it.
    let tag = crate::app::edit_lines::tag_ref(app.shown_tags(), id).unwrap_or_default();
    let shared = if browsed.is_none() { own_tags::shared_of(&app.tags, id) } else { None };
    let at = if shared.is_some() {
        For::Here
    } else if level.is_some() && app.reach_in_force(app.shown_of(), &tag) == Reach::Level {
        For::Map
    } else {
        For::Every
    };
    let off = match &access {
        Access::Read(why) | Access::None(why) => Some(&**why),
        Access::Edit => None,
    };
    let map = level.as_deref().map(|m| app.name_of_map(m));
    // Keep room for the scope icon and the list arrow.
    let text_room = width - space::FIELD - 14.0 - space::ICON - 16.0;
    let label = match (at, map.as_deref()) {
        (For::Map, Some(name)) => format!("Only {name}"),
        (For::Every, _) => "Every level".to_owned(),
        _ => at.words().to_owned(),
    };
    let shown = [label.as_str(), at.short()].into_iter().find(|words| ui.calc_text_size(words)[0] <= text_room).unwrap_or("");
    let tip = Tip::new(WORDS, "What an edit of this tag changes: one thing, all that uses it on this map, or every map. Its list says what uses it")
        .note(at.words())
        .key(key);
    let mut did = None;
    Combo::new("tag-reach", tip, shown, width)
        .bar()
        .icon(at.icon())
        .change(if at == For::Every { Change::None } else { Change::Level })
        .off(off)
        .open(std::mem::take(&mut st.reach.asked))
        .list(ui, || {
            let look = app.own_look(id, None);
            let list = List { at, shared, browsed: browsed.is_some(), map: map.as_deref(), key };
            did = list.draw(ui, app, &mut st.reach, id, &look);
        });
    let (reach, to) = match did {
        None => return,
        Some(Did::To(Reach::Everywhere)) => (Reach::Everywhere, Scope::Everywhere),
        Some(Did::To(Reach::Level)) => {
            let Some(map) = level else { return };
            (Reach::Level, Scope::Level(map))
        }
        Some(Did::Own) => return actions.push(Action::Own(OwnAction::Make { tag: id, here: None })),
        Some(Did::Back) => return actions.push(Action::Own(OwnAction::Share(id))),
        Some(Did::Shared(tag) | Did::Show(Use::Structure { tag, .. } | Use::Tag { tag })) => return actions.push(Action::OpenDoc(Doc::Tag(tag))),
        Some(Did::Tick(here)) => return app.pick_use(id, here),
        Some(Did::Show(Use::Placed { block, index })) => {
            actions.extend([Action::Select(Some((block, index))), Action::FocusSelected]);
            if let Err(why) = app.open_world() {
                app.error(why);
            }
            return;
        }
        Some(Did::Show(Use::Level { .. })) => return,
    };
    if let Err(why) = app.set_reach(reach) {
        st.panel.problem = Some(why);
    }
    if to != scope {
        st.set_scope(app, &tag_key, to);
    }
}

struct List<'a> {
    at: For,
    /// The shared tag this one is a copy of.
    shared: Option<TagId>,
    /// The tag is of a level that is not the one open.
    browsed: bool,
    /// The level's name.
    map: Option<&'a str>,
    key: Bound,
}

impl List<'_> {
    fn draw(&self, ui: &Ui, app: &App, st: &mut Uses, id: TagId, look: &Result<Arc<Look>, String>) -> Option<Did> {
        if ui.is_window_appearing() {
            st.typed.clear();
        }
        let mut did = None;
        menu::group(ui, WORDS);
        let (does, why) = match here_words(look) {
            Ok(does) => (does, None),
            Err(why) => ("Gives one thing on the level a copy of its own to change".to_owned(), Some(why)),
        };
        // A copy that only this one has is that already.
        let done = self.at == For::Here && look.as_ref().is_ok_and(|l| l.plan.as_ref().is_ok_and(|p| p.others.is_empty()));
        let off = why.as_deref().filter(|_| self.at != For::Here);
        let row = MenuRow::new("tag-reach-here", For::Here.words()).does(&does).radio(self.at == For::Here).key(self.key).off(off);
        if row.show(ui) && why.is_none() && !done {
            did = Some(Did::Own);
        }
        let copy = self.shared.map(|_| "This tag is a copy for what is ticked below. Back to shared gives that the tag the rest have");
        let on = self.map.unwrap_or("this map");
        let does = format!("All that uses the tag on {on} changes. Other maps keep it as it is");
        let off = copy.or(self.map.is_none().then_some("Open a level to keep an edit to it alone"));
        if MenuRow::new("tag-reach-map", For::Map.words()).does(&does).radio(self.at == For::Map).off(off).show(ui) {
            did = Some(Did::To(Reach::Level));
        }
        let off = copy.or(self.browsed.then_some("A tag of a level that is not open is kept for that level alone"));
        let does = "Every map that has the tag changes, but for values a map has of its own. The package holds the edit";
        if MenuRow::new("tag-reach-every", For::Every.words()).does(does).radio(self.at == For::Every).off(off).show(ui) {
            did = Some(Did::To(Reach::Everywhere));
        }
        if let Some(shared) = self.shared {
            menu::rule(ui);
            let name = app.tags.tag(shared).map_or("the shared tag", |t| leaf(&t.name));
            let does = format!("Gives it {name} again, and drops this copy and what was changed of it. One step of Undo");
            let refusal = app.own_refusal();
            if MenuRow::new("tag-reach-back", "Back to shared").does(&does).icon(Icon::Undo).off(refusal.as_deref()).show(ui) {
                did = Some(Did::Back);
            }
            if MenuRow::new("tag-reach-shared", "Open the shared tag").does("Opens the tag this one was copied from").icon(Icon::Open).show(ui) {
                did = Some(Did::Shared(shared));
            }
        }
        let Ok(look) = look else { return did };
        menu::rule(ui);
        let head = match look.uses.len() {
            0 => format!("Nothing on {on} uses it"),
            n => format!("{} it on {on}", plural(n, "thing uses", "things use")),
        };
        menu::group(ui, &head);
        did = did.or(uses(ui, st, id, look));
        match (&look.plan, room_words(look)) {
            (Err(why), _) if !look.uses.is_empty() => feedback::explain(ui, Level::Info, why, LIST_W),
            (Ok(plan), Some(words)) if !plan.copies.is_empty() => feedback::explain(ui, Level::Info, &words, LIST_W),
            _ => {}
        }
        did
    }
}

/// What uses the tag, a row each: ticked is what **Only here** is for.
fn uses(ui: &Ui, st: &mut Uses, id: TagId, look: &Look) -> Option<Did> {
    if look.uses.len() > SHOWN {
        let tip = Tip::new("Find what uses it", "Shows only those with these words");
        search(ui, "tag-reach-find", tip, "Find", &mut st.typed, LIST_W);
    }
    let typed = st.typed.trim();
    let hits: Vec<usize> = (0..look.uses.len()).filter(|i| typed.is_empty() || fits(&look.says[*i], typed).is_some()).collect();
    if hits.is_empty() {
        if !look.uses.is_empty() {
            note(ui, "None by that name");
        }
        return None;
    }
    let first = hits.iter().position(|i| look.here.contains(&look.uses[*i]));
    let opening = ui.is_window_appearing();
    let mut did = None;
    crate::ui::kit::row::Rows::default().actions().scroll(ui, "##tag-reach-uses", [LIST_W, hits.len().min(SHOWN) as f32 * size::row()], || {
        if let Some(first) = first.filter(|_| opening) {
            ui.set_scroll_y(first as f32 * size::row());
        }
        for n in ListClipper::new(hits.len()).items_height(size::row()).begin(ui).iter() {
            let i = hits[n];
            let of = &look.uses[i];
            let on = look.here.contains(of);
            let off = (!of.takes_own()).then_some("The level itself names it, and that can't have a tag of its own");
            let row_id = format!("tag-reach-use-{}-{i}", id.0);
            let does = if on { "Only here is for this one" } else { "Tick it to have Only here be for this one" };
            let row = Row::new(&row_id, &look.says[i]).list().tick(on).does(does).off(off);
            let row = match of {
                Use::Placed { .. } => row.trail_on_hover(Icon::Level, "Show in the World", "Selects it and goes there"),
                Use::Structure { .. } | Use::Tag { .. } => row.trail_on_hover(Icon::Open, "Open", "Opens what names it"),
                Use::Level { .. } => row,
            };
            let hit = row.show(ui);
            if hit.trail {
                did = Some(Did::Show(of.clone()));
            } else if hit.clicked && of.takes_own() {
                let mut here = look.here.clone();
                if on {
                    here.retain(|u| u != of);
                } else {
                    here.push(of.clone());
                }
                did = Some(Did::Tick(here));
            }
        }
    });
    if matches!(did, Some(Did::Show(_))) {
        ui.close_current_popup();
    }
    did
}

#[cfg(test)]
mod tests {
    use scenario_edit::BlockKind;

    use super::*;
    use crate::app::own_tags::{NewTag, Plan, Room};

    fn row(index: usize) -> Use {
        Use::Placed { block: BlockKind::Weapons, index }
    }

    fn look(others: usize, copies: usize) -> Look {
        let uses: Vec<Use> = (0..=others).map(row).collect();
        let copies = (0..copies).map(|n| NewTag { like: TagId(n as u32), path: String::new(), bytes: 1024 }).collect();
        let plan = Plan { tag: TagId(1), here: vec![row(0)], others: uses[1..].to_vec(), own: false, copies, points: Vec::new() };
        Look {
            tag: TagId(1),
            says: (0..uses.len()).map(|n| format!("Weapon {n}")).collect(),
            uses: Arc::new(uses),
            here: vec![row(0)],
            plan: Ok(plan),
            room: Some(Room { needs: 2048, limit: 1 << 20, left: 4096, xbox_left: Some(-1) }),
            shared: None,
        }
    }

    #[test]
    fn only_here_says_who_gets_a_copy_and_who_keeps_the_tag() {
        let words = here_words(&Ok(Arc::new(look(3, 2)))).unwrap();
        assert_eq!(words, "Gives Weapon 0 a copy of its own, with the tag between. The 3 others keep this one. One step of Undo");
        assert!(here_words(&Ok(Arc::new(look(0, 0)))).unwrap().starts_with("Nothing else on this map uses it"));
        assert_eq!(here_words(&Err("no".into())).unwrap_err(), "no");
        let refused = Look { plan: Err("pick one".into()), ..look(1, 0) };
        assert_eq!(here_words(&Ok(Arc::new(refused))).unwrap_err(), "pick one");
    }

    #[test]
    fn the_memory_a_copy_takes_is_said_for_both_machines() {
        let words = room_words(&look(1, 2)).unwrap();
        assert!(words.starts_with("A copy takes ") && words.ends_with("Too much for the original Xbox"), "{words}");
        let nothing = Look { room: None, ..look(1, 0) };
        assert_eq!(room_words(&nothing), None);
    }
}
