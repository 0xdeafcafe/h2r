//! The Map tags list's Path, Related and Similar arrangements
//! (`app::map_tags::Arrange`), and the row every arrangement shares: its
//! mark, hover card, gestures and menu (docs/apps/studio/frame.md, "Map tags").
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;
use tags::repo::TagKey;

use super::super::kit::button::{Button, Tone};
use super::super::kit::feedback;
use super::super::kit::icon::Icon;
use super::super::kit::menu::{self, MenuRow};
use super::super::kit::row::{Row, RowHit};
use super::super::kit::tokens::size;
use super::super::kit::touch::scroll;
use super::super::tag_explorer;
use super::super::tag_tree::{self, Node, Tag, Tree};
use super::super::tags::{class, preview};
use super::{Pick, Related};
use crate::app::graph::{Address, Index};
use crate::app::map_tags::{self, Arrange, MapTags, neighbors};
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::tag_tree::leaf;
use crate::app::{App, TagDoc};

/// What the rows asked for this frame.
#[derive(Default)]
pub(super) struct Out {
    pub pick: Option<Pick>,
    /// What Space peeks: the row under the pointer, a sound aside.
    pub hovered: Option<Address>,
    pub hovered_id: Option<TagId>,
}

/// What every row is drawn against.
pub(super) struct RowContext<'a> {
    pub index: Option<Arc<Index>>,
    pub here: Option<String>,
    pub marks: Option<&'a BTreeMap<String, &'static str>>,
    /// The tag in focus and what it is linked to.
    pub related: Option<(TagId, &'a Related)>,
    pub placed: &'a HashSet<TagId>,
    /// The tag in front.
    pub front: Option<TagId>,
    /// Whether the pane has the keyboard.
    pub focused: bool,
}

pub(super) fn address_of(t: &TagEntry) -> String {
    format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name)
}

fn key_of(t: &TagEntry) -> TagKey {
    TagKey::new(t.group, &t.name)
}

impl RowContext<'_> {
    /// How the tag is shared, in words.
    fn reach(&self, t: &TagEntry) -> String {
        let maps = self.index.as_ref().and_then(|ix| ix.reach(&Address::tag(&key_of(t))));
        match maps {
            Some(maps) if maps.len() == 1 && Some(&maps[0]) == self.here.as_ref() => {
                " · This scenario only: an edit stays in this scenario".to_owned()
            }
            Some(maps) => {
                format!(" · shared by {} maps: an edit is This scenario's until the scope chip says All scenarios", maps.len())
            }
            None => String::new(),
        }
    }

    /// How the tag is linked to the one under the pointer.
    fn relation(&self, t: &TagEntry) -> Option<&'static str> {
        let (of, r) = self.related?;
        if of == t.id {
            None
        } else if r.users.contains(&t.id) {
            Some("uses it")
        } else if r.used.contains(&t.id) {
            Some("used by it")
        } else {
            None
        }
    }

    /// How the tag is changed: in this session, else by a package.
    fn changed(&self, doc: &TagDoc, t: &TagEntry) -> Option<&'static str> {
        if doc.is_changed(t.id) { Some("Edited") } else { self.marks.and_then(|m| m.get(&address_of(t)).copied()) }
    }

    /// A tag's row, `depth` levels in, and everything it does. At its right
    /// is how it is linked to the tag under the pointer; else `about`, why
    /// the row is listed; else the game it was converted from; else `rest`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn row(&self, ui: &Ui, doc: &TagDoc, t: &TagEntry, id: &str, depth: usize, rest: &str, about: &str, out: &mut Out) {
        let words = crate::app::kinds::file_name(leaf(&t.name), t.group);
        let changed = self.changed(doc, t);
        let label = t.group_label();
        let note = match (self.relation(t), label.split_once('·')) {
            (Some(relation), _) => relation,
            _ if !about.is_empty() => about,
            (None, Some((_, game))) => game.trim(),
            _ => rest,
        };
        let front = self.front == Some(t.id);
        let hit = Row::new(id, &words)
            .icon(class::icon(t.group))
            .tree(depth, None)
            .note(note)
            .selected(front || self.placed.contains(&t.id), front && self.focused)
            .changed(changed.is_some())
            .dim(t.access != Access::Edit && changed.is_none())
            .show(ui);
        self.gestures(ui, t, &words, changed, about, &hit, out);
    }

    /// Called right after the row's item: drag, hover card, clicks and menu.
    #[allow(clippy::too_many_arguments)]
    fn gestures(&self, ui: &Ui, t: &TagEntry, words: &str, changed: Option<&str>, about: &str, hit: &RowHit, out: &mut Out) {
        let address = address_of(t);
        super::super::interact::drag_source(ui, words, || crate::app::interact::Payload::Tag(address.clone()));
        if ui.is_item_hovered() {
            // Space auditions a sound, so it is not offered to Studio's peek key.
            let sound = matches!(preview::peek_kind(t.group), preview::PeekKind::Sound { .. });
            out.hovered = Address::parse(&address).ok().filter(|_| !sound);
            out.hovered_id = Some(t.id);
            let about = if about.is_empty() { String::new() } else { format!("{about}\n") };
            let changed = changed.map_or(String::new(), |c| format!("{c} · "));
            let note = format!(
                "{about}{changed}{} · {}{}\nClick shows it · Double click keeps the tab · Cmd+click opens it beside · Drag to place",
                t.group_label(),
                map_tags::size_text(t.size),
                self.reach(t)
            );
            preview::offer(ui, &key_of(t), &note);
        }
        if hit.opened {
            out.pick = Some(Pick::Tab { address: address.clone(), id: t.id });
        } else if hit.clicked {
            let io = ui.io();
            out.pick = Some(if io.key_ctrl() || io.key_super() { Pick::Beside(t.id) } else { Pick::Edit(t.id) });
        }
        if let Some(_menu) = menu::context(ui, &format!("map-tag-{}", t.name), &hit.at) {
            if MenuRow::new("map-tag-open", "Open in a tab").does("Keeps the tag in a tab of its own").icon(Icon::Open).show(ui) {
                out.pick = Some(Pick::Tab { address: address.clone(), id: t.id });
            }
            if MenuRow::new("map-tag-copy", "Copy path").does("Copies the tag's path").icon(Icon::Copy).show(ui) {
                super::super::interact::set_system_text(ui, &t.name);
            }
            if MenuRow::new("map-tag-library", "Open in Tags").does("Shows it among every level's tags").icon(Icon::Folder).show(ui) {
                out.pick = Some(Pick::Reveal(address.clone()));
            }
            menu::rule(ui);
            if MenuRow::new("map-tag-uses", "Find uses").does("Lists only the tags that reach it").icon(Icon::Search).show(ui) {
                out.pick = Some(Pick::Uses(t.id));
            }
            if MenuRow::new("map-tag-related", "Show Related to this").does("What it uses, and what uses it").show(ui) {
                out.pick = Some(Pick::Show(Arrange::Related, key_of(t)));
            }
            if MenuRow::new("map-tag-similar", "Show Similar to this").does("Tags of its class that resemble it").show(ui) {
                out.pick = Some(Pick::Show(Arrange::Similar, key_of(t)));
            }
        }
    }
}

/// Show `arrange`. Coming to Related or Similar from the other arrangements
/// centers on the active tag; between the two the anchor stays.
pub(super) fn choose(view: &mut MapTags, arrange: Arrange) {
    if arrange.anchored() && !view.arrange.anchored() {
        view.anchor = None;
    }
    view.arrange = arrange;
}

/// The anchor's tag. It is kept while the map holds it, whatever is opened
/// next; without one the `active` tag becomes it.
pub(super) fn settle(view: &mut MapTags, tags: &[TagEntry], active: Option<TagId>) -> Option<TagId> {
    let held = view.anchor.as_ref().and_then(|key| tags.iter().find(|t| key_of(t) == *key));
    if let Some(t) = held {
        return Some(t.id);
    }
    let t = active.and_then(|id| tags.iter().find(|t| t.id == id));
    view.anchor = t.map(key_of);
    t.map(|t| t.id)
}

/// One line of an anchored list.
enum Line {
    Head(String),
    Tag { index: usize, about: String },
}

type Neighbors = Vec<(&'static str, Vec<(TagId, String)>)>;

struct PathTree {
    key: (u64, usize, MapTags),
    tree: Tree,
    /// The document's tag index by row address.
    at: HashMap<String, usize>,
}

#[derive(Default)]
pub(super) struct State {
    /// The tag last clicked in the list: active when no tag is in front.
    pub last: Option<TagId>,
    path: Option<PathTree>,
    /// Folders open, and while words open them all, the ones shut.
    folds: tag_tree::Folds,
    /// The active tag last revealed in the path tree.
    revealed: Option<TagId>,
    scroll_to: Option<TagId>,
    neighbors: Option<((u64, TagId, Arrange), Neighbors, bool)>,
}

impl State {
    /// Read the lists again.
    pub(super) fn forget(&mut self) {
        (self.path, self.neighbors) = (None, None);
    }

    /// Open the folders above a tag and scroll to it.
    pub(super) fn reveal(&mut self, t: &TagEntry) {
        self.folds.reveal(tag_tree::folders_of(&t.name));
        self.scroll_to = Some(t.id);
    }

    /// The tags as a tree of their paths' folders, `foot` left under it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn path(
        &mut self,
        ui: &Ui,
        app: &App,
        only: Option<&HashSet<TagId>>,
        cx: &RowContext<'_>,
        active: Option<TagId>,
        foot: f32,
        out: &mut Out,
    ) {
        let doc = &app.tags;
        let view = &app.frame.map_tags;
        let key = (doc.rev(), doc.tags().len(), view.clone());
        if self.path.as_ref().is_none_or(|p| p.key != key) {
            let mut at = HashMap::new();
            let rows: Vec<Tag> = doc
                .tags()
                .iter()
                .enumerate()
                .filter(|(_, t)| only.is_none_or(|set| set.contains(&t.id)) && view.admits(t))
                .map(|(i, t)| {
                    let address = address_of(t);
                    at.insert(address.clone(), i);
                    Tag { path: t.name.clone(), group: crate::app::kinds::normalise_group(&tags::defs::fourcc_text(t.group)), address }
                })
                .collect();
            let tree = Tree::build(&rows);
            self.path = Some(PathTree { key, tree, at });
        }
        // Words open every match's folders; new words open them again.
        self.folds.set_filter(&view.text);
        if let Some(t) = active.and_then(|id| doc.tag(id))
            && self.revealed != Some(t.id)
        {
            self.revealed = Some(t.id);
            self.reveal(t);
        }
        let Some(path) = &self.path else { return };
        let folds = &self.folds;
        let rows = folds.rows(&path.tree);
        let target = self.scroll_to.take().and_then(|of| {
            let t = doc.tag(of)?;
            path.tree.position(&rows, &address_of(t))
        });
        let mut toggle = None;
        scroll(ui, "##sidebar-tags-path", [0.0, tag_explorer::list_height(ui, foot)], || {
            if let Some(row) = target {
                tag_explorer::scroll_to(ui, row);
            }
            if rows.is_empty() {
                tag_explorer::heading(ui, "No tags match");
            }
            for i in ListClipper::new(rows.len()).items_height(size::ROW).begin(ui).iter() {
                let row = rows[i];
                match &path.tree.nodes[row.node] {
                    Node::Folder { name, path: folder, count, .. } => {
                        let open = folds.is_open(folder);
                        let count = super::super::library::grouped(*count);
                        let icon = if open { Icon::FolderOpen } else { Icon::Folder };
                        let id = format!("sidebar-tags-dir-{folder}");
                        let hit = Row::new(&id, name).icon(icon).note(&count).tree(row.depth, Some(open)).show(ui);
                        if hit.clicked || hit.fold.is_some() {
                            toggle = Some(folder.clone());
                        }
                    }
                    Node::Tag { address, .. } => {
                        let Some(t) = path.at.get(address).and_then(|&i| doc.tags().get(i)) else { continue };
                        let code = crate::app::kinds::group_code_text(t.group);
                        cx.row(ui, doc, t, &format!("sidebar-tags-{address}"), row.depth, &code, "", out);
                    }
                }
            }
        });
        if let Some(folder) = toggle {
            self.folds.toggle(&folder);
        }
    }

    /// The anchor's neighbors, with the button that re-centers them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn neighbors(
        &mut self,
        ui: &Ui,
        app: &App,
        only: Option<&HashSet<TagId>>,
        cx: &RowContext<'_>,
        anchor: Option<TagId>,
        active: Option<TagId>,
        foot: f32,
        out: &mut Out,
    ) {
        let doc = &app.tags;
        let view = &app.frame.map_tags;
        let Some(of) = anchor.and_then(|id| doc.tag(id)) else {
            let area = [ui.content_region_avail()[0], tag_explorer::list_height(ui, foot)];
            feedback::empty(ui, "sidebar-tags-none", Icon::Label, "No tag to start from", "Open or click a tag to list its neighbors", None, area);
            return;
        };
        let title = format!("{} of {}", view.arrange.label(), leaf(&of.name));
        let hit = Row::new("sidebar-tags-of", &title).icon(class::icon(of.group)).list().does("Shows it").show(ui);
        preview::offer(ui, &key_of(of), "The tag this list is about");
        if hit.clicked {
            out.pick = Some(Pick::Edit(of.id));
        }
        if let Some(now) = active.and_then(|id| doc.tag(id))
            && now.id != of.id
        {
            let words = format!("Centre on {}", leaf(&now.name));
            let does = "Lists the neighbors of the tag in front";
            if Button::new("sidebar-tags-center", &words, does).tone(Tone::Link).beside_field().show(ui) {
                out.pick = Some(Pick::Show(view.arrange, key_of(now)));
            }
        }

        let key = (doc.rev(), of.id, view.arrange);
        if self.neighbors.as_ref().is_none_or(|(k, ..)| *k != key) {
            let scenario = app.session.scenario();
            let (found, incomplete): (Neighbors, bool) = if view.arrange == Arrange::Related {
                let found = neighbors::related(doc, scenario, of.id);
                let rows = |list: &[neighbors::Relation]| list.iter().map(|r| (r.id, r.via_text())).collect();
                (vec![("Uses", rows(&found.uses)), ("Used by", rows(&found.used_by))], found.incomplete)
            } else {
                let found = neighbors::similar(of.id, doc.tags(), |id| {
                    doc.tag_refs(id, scenario).links.iter().map(|l| l.tag).collect()
                });
                (vec![("Similar", found.into_iter().map(|s| (s.id, s.why)).collect())], false)
            };
            self.neighbors = Some((key, found, incomplete));
        }
        let Some((_, found, incomplete)) = &self.neighbors else { return };
        if *incomplete {
            tag_explorer::heading(ui, "The reference walk was cut short");
        }
        let at: HashMap<TagId, usize> = doc.tags().iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let mut lines = Vec::new();
        for (head, list) in found {
            let rows: Vec<Line> = list
                .iter()
                .filter_map(|(id, about)| {
                    let index = *at.get(id)?;
                    let t = &doc.tags()[index];
                    (only.is_none_or(|set| set.contains(id)) && view.admits(t))
                        .then(|| Line::Tag { index, about: about.clone() })
                })
                .collect();
            lines.push(Line::Head(format!("{head}  {}", rows.len())));
            lines.extend(rows);
        }
        scroll(ui, "##sidebar-tags-neighbors", [0.0, tag_explorer::list_height(ui, foot)], || {
            for i in ListClipper::new(lines.len()).items_height(size::ROW).begin(ui).iter() {
                match &lines[i] {
                    Line::Head(head) => tag_explorer::heading(ui, head),
                    Line::Tag { index, about } => {
                        let t = &doc.tags()[*index];
                        cx.row(ui, doc, t, &format!("sidebar-tags-row-{i}-{:08x}", t.id.0), 0, "", about, out);
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, name: &str) -> TagEntry {
        TagEntry {
            id: TagId(id),
            group: map::FourCC(*b"weap"),
            name: name.into(),
            address: 0,
            size: 0,
            access: Access::Edit,
            bsp: None,
            elsewhere: None,
            format: Default::default(),
        }
    }

    #[test]
    fn the_anchor_stays_while_neighbors_are_previewed() {
        let tags = vec![entry(1, "a\\one"), entry(2, "a\\two")];
        let mut view = MapTags::default();
        choose(&mut view, Arrange::Related);
        assert_eq!(settle(&mut view, &tags, Some(TagId(1))), Some(TagId(1)));
        // A neighbor comes to the front: the list does not move.
        assert_eq!(settle(&mut view, &tags, Some(TagId(2))), Some(TagId(1)));
        choose(&mut view, Arrange::Similar);
        assert_eq!(settle(&mut view, &tags, Some(TagId(2))), Some(TagId(1)));
        // Leaving for the tree and coming back centers on the active tag.
        choose(&mut view, Arrange::Path);
        choose(&mut view, Arrange::Related);
        assert_eq!(settle(&mut view, &tags, Some(TagId(2))), Some(TagId(2)));
        // Another map without the anchor lets it go.
        assert_eq!(settle(&mut view, &tags[..1], None), None);
        assert_eq!(view.anchor, None);
    }
}
