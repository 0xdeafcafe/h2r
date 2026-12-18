//! The Map tags list's Path, Related and Similar arrangements
//! (`app::map_tags::Arrange`), and the row every arrangement shares: its
//! mark, hover card, gestures and menu (docs/apps/studio/frame.md, "Map tags").
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, StyleVar, Ui};
use map::TagId;
use tags::repo::TagKey;

use super::super::tag_tree::{self, Node, Tag, Tree};
use super::super::tags::preview;
use super::{Pick, Related};
use crate::app::graph::{Address, Index};
use crate::app::map_tags::{self, Arrange, MapTags, neighbors};
use crate::app::tag_doc::TagEntry;
use crate::app::{App, TagDoc};
use crate::theme::{self, icon};

/// What the rows asked for this frame.
#[derive(Default)]
pub(super) struct Out {
    pub pick: Option<Pick>,
    /// What Space peeks: the row under the pointer, a sound aside.
    pub hovered: Option<Address>,
    pub hovered_id: Option<TagId>,
}

/// The mark of a tag no other map holds. A narrow row leaves it to the
/// hover card, which says the same in full.
fn scope_mark(only_here: bool, narrow: bool) -> Option<&'static str> {
    (only_here && !narrow).then_some("This scenario only")
}

/// What every row is drawn against.
pub(super) struct RowContext<'a> {
    pub index: Option<Arc<Index>>,
    pub here: Option<String>,
    pub marks: Option<&'a BTreeMap<String, &'static str>>,
    /// The tag in focus and what it is linked to.
    pub related: Option<(TagId, &'a Related)>,
    pub placed: &'a HashSet<TagId>,
    /// The tag edited under the list.
    pub front: Option<TagId>,
    /// Too narrow for the scope mark and type note: the hover card has both.
    pub narrow: bool,
}

pub(super) fn address_of(t: &TagEntry) -> String {
    format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name)
}

fn key_of(t: &TagEntry) -> TagKey {
    TagKey::new(t.group, &t.name)
}

impl RowContext<'_> {
    /// How the tag is shared: whether only this map holds it, and the words.
    fn reach(&self, t: &TagEntry) -> (bool, String) {
        let maps = self.index.as_ref().and_then(|ix| ix.reach(&Address::tag(&key_of(t))));
        match maps {
            Some(maps) if maps.len() == 1 && Some(&maps[0]) == self.here.as_ref() => {
                (true, " · This scenario only: an edit stays in this scenario".to_owned())
            }
            Some(maps) => (
                false,
                format!(" · shared by {} maps: an edit is This scenario's until the scope chip says All scenarios", maps.len()),
            ),
            None => (false, String::new()),
        }
    }

    /// The row's one mark, and whether the row is highlighted.
    pub(super) fn mark(&self, doc: &TagDoc, t: &TagEntry) -> (Option<&'static str>, bool) {
        let relation = self.related.and_then(|(of, r)| {
            if of == t.id {
                None
            } else if r.users.contains(&t.id) {
                Some("uses it")
            } else if r.used.contains(&t.id) {
                Some("used by it")
            } else {
                None
            }
        });
        let mark = if relation.is_some() {
            relation
        } else if doc.is_changed(t.id) {
            Some("Edited")
        } else if let Some(mark) = self.marks.and_then(|m| m.get(&address_of(t)).copied()) {
            Some(mark)
        } else {
            scope_mark(self.reach(t).0, self.narrow)
        };
        (mark, self.placed.contains(&t.id) || self.front == Some(t.id) || relation.is_some())
    }

    /// Everything a tag row does, called right after the row's item: drag,
    /// hover card (with `about`, why the row is listed), clicks and menu.
    pub(super) fn gestures(&self, ui: &Ui, t: &TagEntry, about: &str, clicked: bool, out: &mut Out) {
        let address = address_of(t);
        let leaf = crate::app::tag_tree::leaf(&t.name);
        let keep = super::super::library::double_click(ui)
            || (ui.is_item_focused() && ui.is_key_pressed(dear_imgui_rs::Key::Enter));
        super::super::interact::drag_source(ui, leaf, || crate::app::interact::Payload::Tag(address.clone()));
        if ui.is_item_hovered() {
            // Space auditions a sound, so it is not offered to Studio's peek key.
            let sound = matches!(preview::peek_kind(t.group), preview::PeekKind::Sound { .. });
            out.hovered = Address::parse(&address).ok().filter(|_| !sound);
            out.hovered_id = Some(t.id);
            let about = if about.is_empty() { String::new() } else { format!("{about}\n") };
            let note = format!(
                "{about}{} · {}{}\nClick previews · Double-click keeps the tab · Drag to place",
                t.group_label(),
                map_tags::size_text(t.size),
                self.reach(t).1
            );
            preview::offer(ui, &key_of(t), &note);
        }
        if keep {
            out.pick = Some(Pick::Tab { address: address.clone(), id: t.id });
        } else if clicked {
            let io = ui.io();
            out.pick = Some(if io.key_ctrl() || io.key_super() { Pick::Beside(t.id) } else { Pick::Edit(t.id) });
        }
        if let Some(_menu) = super::super::controls::context_menu(ui, &format!("map-tag-{}", t.name)) {
            if theme::MenuEntry::new("Open in a tab").icon(icon::FILE).show(ui) {
                out.pick = Some(Pick::Tab { address: address.clone(), id: t.id });
            }
            if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
                super::super::interact::set_system_text(ui, &t.name);
            }
            if theme::MenuEntry::new("Open in Tags").icon(icon::TREE).show(ui) {
                out.pick = Some(Pick::Reveal(address.clone()));
            }
            if theme::MenuEntry::new("Find uses").icon(icon::SEARCH).show(ui) {
                out.pick = Some(Pick::Uses(t.id));
            }
            if theme::MenuEntry::new("Show Related to this").icon(icon::LAYERS).show(ui) {
                out.pick = Some(Pick::Show(Arrange::Related, key_of(t)));
            }
            if theme::MenuEntry::new("Show Similar to this").icon(icon::LAYERS).show(ui) {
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

/// The arrangement switch: the drawer kit's segments, as the drawer
/// panels' filters; on a panel too narrow for them, the compact segmented
/// control that fits its width.
pub(super) fn switch(ui: &Ui, view: &mut MapTags, id: &str) {
    use super::super::controls::{self, drawer};
    let labels = Arrange::ALL.map(Arrange::label);
    let segments: [drawer::Segment<'_>; 4] = labels.map(|l| (l, None));
    let at = Arrange::ALL.iter().position(|a| *a == view.arrange).unwrap_or(0);
    let picked = if drawer::segments_width(ui, &segments) <= ui.content_region_avail()[0] {
        drawer::segments(ui, id, &segments, at)
    } else {
        controls::segmented(ui, &labels, id, at)
    };
    if let Some(i) = picked {
        choose(view, Arrange::ALL[i]);
    }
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
    /// Open the folders above the active tag and scroll to it.
    fn reveal(&mut self, t: &TagEntry) {
        self.folds.reveal(tag_tree::folders_of(&t.name));
        self.scroll_to = Some(t.id);
    }

    /// The tags as a tree of their paths' folders.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn path(
        &mut self,
        ui: &Ui,
        app: &App,
        only: Option<&HashSet<TagId>>,
        cx: &RowContext<'_>,
        active: Option<TagId>,
        id: &str,
        reserve: f32,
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
        let current = active.and_then(|id| doc.tag(id));
        if let Some(t) = current {
            if self.revealed != Some(t.id) {
                self.revealed = Some(t.id);
                self.reveal(t);
            }
            if super::super::controls::ghost(ui, "Reveal current", &format!("{id}-reveal")) {
                self.reveal(t);
            }
        }
        let Some(path) = &self.path else { return };
        ui.text_disabled(map_tags::count_text(path.tree.total, doc.tags().len()));
        let folds = &self.folds;
        let rows = folds.rows(&path.tree);
        let target = self.scroll_to.take().and_then(|of| {
            let t = doc.tag(of)?;
            path.tree.position(&rows, &address_of(t))
        });
        let mut toggle = None;
        let dense = theme::density(ui, theme::Density::Compact);
        theme::panel_body_above(ui, &format!("##{id}-path"), reserve, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
            if let Some(row) = target {
                ui.set_scroll_y((row as f32 * theme::row_h() - ui.window_size()[1] * 0.4).max(0.0));
            }
            if rows.is_empty() {
                ui.text_disabled("No tags match");
            }
            for i in ListClipper::new(rows.len()).begin(ui).iter() {
                let row = rows[i];
                match &path.tree.nodes[row.node] {
                    Node::Folder { name, path: folder, count, .. } => {
                        let count = super::super::library::grouped(*count);
                        let hit = theme::tree_row(
                            ui,
                            &format!("##{id}-dir-{folder}"),
                            theme::TreeRow {
                                depth: row.depth,
                                open: Some(folds.is_open(folder)),
                                selected: false,
                                icon: None,
                                label: name,
                                note: None,
                                trailing: Some(&count),
                            },
                        );
                        if hit {
                            toggle = Some(folder.clone());
                        }
                    }
                    Node::Tag { name, address, .. } => {
                        let Some(t) = path.at.get(address).and_then(|&i| doc.tags().get(i)) else { continue };
                        let (mark, selected) = cx.mark(doc, t);
                        let code = path.tree.has_adjacent_namesake(&rows, i)
                            .then(|| crate::app::kinds::group_code_text(t.group));
                        let kind = t.group_label();
                        let clicked = theme::tree_row(
                            ui,
                            &format!("##{id}-{address}"),
                            theme::TreeRow {
                                depth: row.depth,
                                open: None,
                                selected: selected || current.is_some_and(|c| c.id == t.id),
                                icon: Some(super::muted(theme::type_glyph::tag(t.group))),
                                label: name,
                                note: if code.is_some() { mark } else { (!cx.narrow).then_some(&*kind) },
                                trailing: code.as_deref().or(mark),
                            },
                        );
                        cx.gestures(ui, t, "", clicked, out);
                    }
                }
            }
        });
        drop(dense);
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
        id: &str,
        reserve: f32,
        out: &mut Out,
    ) {
        let doc = &app.tags;
        let view = &app.frame.map_tags;
        let Some(of) = anchor.and_then(|id| doc.tag(id)) else {
            ui.text_wrapped("Open or click a tag to list its neighbors.");
            return;
        };
        ui.align_text_to_frame_padding();
        let title = format!("{} of {}", view.arrange.label(), crate::app::tag_tree::leaf(&of.name));
        ui.text(super::super::controls::fit_text(ui, &title, ui.content_region_avail()[0]));
        preview::offer(ui, &key_of(of), "The tag this list is about");
        if let Some(now) = active.and_then(|id| doc.tag(id))
            && now.id != of.id
        {
            let label = format!("Centre on {}", crate::app::tag_tree::leaf(&now.name));
            let label = super::super::controls::fit_text(ui, &label, ui.content_region_avail()[0] - 16.0);
            if super::super::controls::ghost(ui, &label, &format!("{id}-center")) {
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
            ui.text_disabled("The reference walk was cut short");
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
            lines.push(Line::Head(format!("{head}  ({})", rows.len())));
            lines.extend(rows);
        }
        let dense = theme::density(ui, theme::Density::Compact);
        theme::panel_body_above(ui, &format!("##{id}-neighbors"), reserve, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
            for i in ListClipper::new(lines.len()).begin(ui).iter() {
                match &lines[i] {
                    Line::Head(head) => {
                        theme::tree_row(
                            ui,
                            &format!("##{id}-head-{i}"),
                            theme::TreeRow {
                                depth: 0,
                                open: None,
                                selected: false,
                                icon: None,
                                label: head,
                                note: None,
                                trailing: None,
                            },
                        );
                    }
                    Line::Tag { index, about } => {
                        let t = &doc.tags()[*index];
                        let (mark, selected) = cx.mark(doc, t);
                        let clicked = theme::tree_row(
                            ui,
                            &format!("##{id}-row-{i}-{:08x}", t.id.0),
                            theme::TreeRow {
                                depth: 0,
                                open: None,
                                selected: selected || active == Some(t.id),
                                icon: Some(super::muted(theme::type_glyph::tag(t.group))),
                                label: crate::app::tag_tree::leaf(&t.name),
                                note: Some(about),
                                trailing: mark,
                            },
                        );
                        cx.gestures(ui, t, about, clicked, out);
                    }
                }
            }
        });
        drop(dense);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_doc::Access;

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
    fn only_a_wide_row_says_this_scenario_only() {
        assert_eq!(scope_mark(true, false), Some("This scenario only"));
        assert_eq!(scope_mark(true, true), None);
        assert_eq!(scope_mark(false, false), None);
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
