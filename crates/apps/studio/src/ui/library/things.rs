//! By thing is another projection of the same filtered Library rows. One
//! copy of each tag, even for an effect shared by hundreds of things.
use super::*;
use crate::app::graph::things::{Book, Part, Thing};
use crate::ui::kit::feedback::{self, Level};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

pub(super) fn prepare(app: &mut App, scope: LibraryScope) -> Result<Option<Arc<Book>>, String> {
    let index = match scope {
        LibraryScope::Everything => {
            #[cfg(feature = "native")]
            let ix = crate::api::bench::library_index(app)?;
            #[cfg(not(feature = "native"))]
            let ix = app.index_now().ok_or("Read every level first")?;
            Some(ix)
        }
        LibraryScope::Changed => app.index_now(),
        _ => None,
    };
    app.library_things(index, false)
}

pub(super) fn reading(ui: &Ui) {
    feedback::message(ui, Level::Info, "Finding the parts of each thing", ui.content_region_avail()[0]);
}

#[cfg(not(feature = "native"))]
pub(super) fn browser_tools(ui: &Ui, app: &mut App, st: &mut LibraryUi, focus: bool) {
    use crate::ui::kit::{button::Tool, tokens::space};
    let width = ui.content_region_avail()[0];
    bar::pane_tools(ui, width, size::TOOL, |end| match end {
        bar::End::Left => tag_explorer::search(ui, &mut st.text, focus, width - size::TOOL - 2.0 * space::ICON),
        bar::End::Right => {
            let narrowed = st.ty > 0 || !app.frame.tags_home.maps.is_empty();
            if Tool::new("library-filter", Icon::Filter, "What the list shows", "Classes, levels and how the tags are arranged")
                .switch(narrowed)
                .show(ui)
            {
                menu::open_below(ui, FILTERS, false);
            }
            if std::mem::take(&mut st.levels_ask) {
                menu::open_below(ui, LEVELS, false);
            }
            if let Some(_menu) = menu::popup(ui, FILTERS) {
                let searching = !tokens(&st.text).text.is_empty();
                filters(ui, app, st, searching);
            }
            if let Some(_menu) = menu::popup(ui, LEVELS) {
                let mut levels: Vec<_> =
                    app.index_now().iter().flat_map(|ix| ix.maps.keys()).map(|m| (app.name_of_map(m), m.clone())).collect();
                levels.sort_by_cached_key(|(name, _)| name.to_lowercase());
                by_level(ui, &mut st.level_words, &mut app.frame.tags_home, &levels);
            }
        }
    });
}

struct Branch {
    name: String,
    path: String,
    count: usize,
    end: usize,
}

/// Entries in pre-order. A closed branch skips directly to its end.
/// A thing has both a branch and an address. Each appearance has its own
/// cursor and menu, even if several open branches share the same tag.
struct Entry {
    depth: usize,
    branch: Option<Box<Branch>>,
    tag: Option<usize>,
    part: Option<Part>,
}

#[derive(Default)]
pub(super) struct Outline {
    tags: Vec<Tag>,
    rows: Vec<Entry>,
    owners: Vec<usize>,
    link_names: HashMap<usize, String>,
    pub shown: usize,
    pub total: usize,
    incomplete: bool,
    search: bool,
}

impl Outline {
    fn branch(&mut self, depth: usize, name: &str, path: String, tag: Option<usize>) -> usize {
        let start = self.rows.len();
        let branch = Branch { name: name.into(), path, count: 0, end: start + 1 };
        self.rows.push(Entry { depth, branch: Some(Box::new(branch)), tag, part: None });
        start
    }

    fn end(&mut self, start: usize, count: usize) {
        let end = self.rows.len();
        if count == 0 {
            self.rows.truncate(start);
            return;
        }
        let branch = self.rows[start].branch.as_mut().unwrap();
        branch.count = count;
        branch.end = end;
    }

    fn leaf(&mut self, depth: usize, tag: usize, part: Option<Part>) {
        self.rows.push(Entry { depth, branch: None, tag: Some(tag), part });
    }

    fn thing(&mut self, book: &Book, thing: &Thing, visible: &[Option<usize>], depth: usize) {
        let path = format!("thing:{}", book.addresses[thing.root]);
        let own = visible[thing.root];
        let start = self.branch(depth, &thing.name, path.clone(), own);
        if let Some(id) = own {
            self.leaf(depth + 1, id, None);
        }
        let mut count = usize::from(own.is_some());
        for (&part, members) in &thing.parts {
            let group = self.branch(depth + 1, part.label(), format!("{path}|{}", part.label()), None);
            for &id in members {
                if let Some(tag) = visible[id] {
                    self.leaf(depth + 2, tag, Some(part));
                }
            }
            let n = self.rows.len() - group - 1;
            count += n;
            self.end(group, n);
        }
        self.end(start, count);
    }

    pub(super) fn build(book: &Book, tags: Vec<Tag>, query: &str, here: &HashMap<String, map::TagId>) -> Self {
        let ids: HashMap<_, _> = tags.iter().enumerate().map(|(i, t)| (t.address.as_str(), i)).collect();
        let visible: Vec<_> = book.addresses.iter().map(|a| ids.get(a.as_str()).copied()).collect();
        let mut owners = vec![0; tags.len()];
        for (i, &id) in visible.iter().enumerate() {
            if let Some(id) = id {
                owners[id] = book.owners[i];
            }
        }
        let mut out = Self {
            total: tags.len(),
            shown: tags.len(),
            owners,
            link_names: book.things.iter().filter_map(|t| Some((visible[t.root]?, t.name.clone()))).collect(),
            incomplete: book.incomplete,
            search: !query.is_empty(),
            ..Default::default()
        };
        if out.search {
            let hits = ranked(tags.clone(), query, |a| here.contains_key(a));
            let ranked: HashMap<_, _> = hits.iter().enumerate().map(|(i, t)| (t.address.as_str(), i)).collect();
            let words = query.to_lowercase();
            let mut things: Vec<_> = book
                .things
                .iter()
                .filter_map(|t| {
                    let id = visible[t.root]?;
                    let name = t.name.to_lowercase();
                    let rank = ranked.get(tags[id].address.as_str()).copied();
                    if rank.is_none() && !words.split_whitespace().all(|word| name.contains(word)) {
                        return None;
                    }
                    Some(((name != words, !name.starts_with(&words), rank), t))
                })
                .collect();
            things.sort_by_key(|(rank, _)| *rank);
            let mut shown = HashSet::new();
            for (_, t) in things {
                out.thing(book, t, &visible, 0);
                shown.insert(visible[t.root].unwrap());
            }
            for hit in &hits {
                let id = ids[hit.address.as_str()];
                shown.insert(id);
                out.leaf(0, id, None);
            }
            out.shown = shown.len();
        } else {
            let mut things = book.things.as_slice();
            while let Some(first) = things.first() {
                let label = first.kind.label();
                let start = out.branch(0, label, format!("things:{label}"), None);
                let mut count = 0;
                while let Some(t) = things.first().filter(|t| t.kind == first.kind) {
                    let before = out.rows.len();
                    out.thing(book, t, &visible, 1);
                    count += usize::from(out.rows.len() != before);
                    things = &things[1..];
                }
                out.end(start, count);
            }
            let mut used = vec![false; tags.len()];
            for id in out.rows.iter().filter_map(|row| row.tag) {
                used[id] = true;
            }
            let mut classes = BTreeMap::<_, Vec<usize>>::new();
            for (i, t) in tags.iter().enumerate().filter(|(i, _)| !used[*i]) {
                let code = group_code(&t.group);
                classes.entry((kinds::group_label(code), t.group.as_str())).or_default().push(i);
            }
            let rest = out.branch(0, "Everything else", "things:rest".into(), None);
            let mut count = 0;
            for ((label, code), mut members) in classes {
                members.sort_unstable_by_key(|&id| leaf(&tags[id]));
                let start = out.branch(1, &label, format!("things:rest|{code}"), None);
                count += members.len();
                for &id in &members {
                    out.leaf(2, id, None);
                }
                out.end(start, members.len());
            }
            out.end(rest, count);
        }
        out.tags = tags;
        out
    }

    pub(super) fn addresses(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.rows
            .iter()
            .filter(|r| !self.search || r.depth == 0)
            .filter_map(|r| r.tag)
            .filter(|id| seen.insert(*id))
            .map(|id| self.tags[id].address.clone())
            .collect()
    }

    pub(super) fn under(&self, path: &str) -> Vec<(String, String, String)> {
        let Some((i, branch)) =
            self.rows.iter().enumerate().find_map(|(i, r)| Some((i, r.branch.as_ref().filter(|b| b.path == path)?)))
        else {
            return vec![];
        };
        let mut seen = HashSet::new();
        self.rows[i + 1..branch.end]
            .iter()
            .filter_map(|r| r.tag)
            .filter(|id| seen.insert(*id))
            .map(|id| {
                let t = &self.tags[id];
                (leaf(t).into(), t.group.clone(), t.address.clone())
            })
            .collect()
    }

    fn label(&self, at: usize) -> &str {
        let row = &self.rows[at];
        if row.part == Some(Part::Links)
            && let Some(name) = self.link_names.get(&row.tag.unwrap())
        {
            return name;
        }
        row.branch.as_ref().map_or_else(|| leaf(&self.tags[row.tag.unwrap()]), |b| &b.name)
    }

    fn visible(&self, folds: &tag_tree::Folds) -> Vec<usize> {
        let mut result = Vec::new();
        let mut at = 0;
        while let Some(row) = self.rows.get(at) {
            result.push(at);
            at = row.branch.as_ref().filter(|b| !folds.is_open(&b.path)).map_or(at + 1, |b| b.end);
        }
        result
    }

    fn reveal(&self, address: &str, folds: &mut tag_tree::Folds) -> Option<usize> {
        let matches = |r: &Entry| r.tag.is_some_and(|id| self.tags[id].address == address);
        let at = self.rows.iter().position(|r| r.branch.is_some() && matches(r)).or_else(|| self.rows.iter().position(matches))?;
        folds.reveal(self.rows[..=at].iter().filter_map(|r| r.branch.as_ref()).filter(|b| b.end > at).map(|b| b.path.clone()));
        Some(at)
    }
}

fn leaf(t: &Tag) -> &str {
    t.path.rsplit(['\\', '/']).next().unwrap_or(&t.path)
}

pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut LibraryUi, height: f32) -> Asked {
    use crate::ui::interact::{
        self,
        navigation::{Step, tree_step},
    };
    let Some((_, Ok(View::Things(out)))) = &st.read else { return Asked::default() };
    let mut asked = Asked::default();
    let mut height = height;
    if out.incomplete {
        feedback::message(ui, Level::Warning, "Some references could not be read", ui.content_region_avail()[0]);
        height = (height - size::ROW).max(size::ROW);
    }
    let mut target = st.reveal.take().and_then(|a| {
        // A click on a shared part should stay under the current owner.
        // A link to another thing, on the other hand, goes to its own row.
        st.thing_cursor
            .filter(|&i| {
                let row = &out.rows[i];
                row.part == Some(Part::Shared) && row.tag.is_some_and(|n| out.tags[n].address == a)
            })
            .or_else(|| out.reveal(&a, &mut st.folds))
    });
    if target.is_some() {
        st.thing_cursor = target;
    }
    let visible = out.visible(&st.folds);
    let at = st.thing_cursor.and_then(|id| visible.binary_search(&id).ok());
    let open = |i: usize| out.rows[i].branch.as_ref().map(|b| st.folds.is_open(&b.path));
    let inside = app.frame.library.inside;
    let searching =
        out.search && ui.io().want_text_input() && ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS);
    let keyed = (searching || inside && !keys::steering() && !ui.is_any_item_active() && !interact::text_active(ui))
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    let mut fold = None;
    let mut cursor = st.thing_cursor;
    let mut activate = None;
    if keyed {
        let page = (height / size::ROW) as usize;
        let movement = if searching {
            interact::result_step(ui, at, visible.len(), page).map(Step::Move)
        } else {
            tree_step(ui, at, visible.len(), page, || visible.iter().map(|&i| (out.rows[i].depth, open(i))).collect())
                .or_else(|| keys::jump(ui, visible.iter().map(|&i| out.label(i)), at).map(Step::Move))
        };
        match movement {
            Some(Step::Move(pos)) => {
                cursor = Some(visible[pos]);
                target = cursor;
                st.keyboard = true;
            }
            Some(Step::Open(pos) | Step::Close(pos)) => fold = Some(visible[pos]),
            None if ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false) => {
                activate = at.or(searching.then_some(0)).and_then(|pos| visible.get(pos)).copied();
            }
            None => {}
        }
    }
    if ui.io().mouse_delta() != [0.0, 0.0] {
        st.keyboard = false;
    }
    scroll(ui, "##library-things", [0.0, height], || {
        if let Some(pos) = target.and_then(|i| visible.binary_search(&i).ok()) {
            tag_explorer::scroll_to(ui, pos);
        }
        if visible.is_empty() {
            row::group(ui, if out.search { "No tags match" } else { "No tags" });
        }
        for pos in ListClipper::new(visible.len()).items_height(size::ROW).begin(ui).iter() {
            let i = visible[pos];
            let entry = &out.rows[i];
            let id = format!("library-thing-{i}");
            let on = cursor == Some(i);
            let branch = entry.branch.as_deref();
            let count = branch.map(|b| grouped(b.count));
            let hit = if let Some(n) = entry.tag {
                let tag = &out.tags[n];
                let address = &tag.address;
                let local = st.level_tags.get(address).copied();
                let (dim, mark) = edit_mark(app, local, st.package_mark(address));
                let shipped = st.shipped_by(address).filter(|_| mark.is_none());
                let code = group_code(&tag.group);
                let name = if branch.is_some() || entry.part == Some(Part::Links) {
                    out.label(i).to_owned()
                } else {
                    kinds::file_name(leaf(tag), code)
                };
                let note = match entry.part {
                    Some(Part::Shared) => format!("{} things", grouped(out.owners[n])),
                    Some(Part::Links) => "Link".to_owned(),
                    _ if count.is_some() => count.unwrap(),
                    _ => shipped.map_or_else(|| kinds::group_code_text(code), str::to_owned),
                };
                let hit = Row::new(&id, &name)
                    .icon(class::icon(code))
                    .note(&note)
                    .tree(entry.depth, open(i))
                    .selected(on, inside)
                    .changed(mark.is_some())
                    .dim(dim)
                    .show(ui);
                // The same tag can have two menus on screen.
                let _scope = ui.push_id(id.as_str());
                if let Some(ask) = row_menu::show(ui, app, &hit.at, address, local) {
                    asked.menu = Some((address.clone(), ask));
                }
                carried(ui, &hit.at, &name, &tag.group, address);
                row_peek(ui, app, address, mark, shipped);
                if on && st.keyboard {
                    keyboard_peek(ui, address);
                }
                if hit.opened {
                    activate = Some(i);
                } else if hit.clicked {
                    asked.picked = Some(address.clone());
                    if open(i) == Some(false) {
                        fold = Some(i);
                    }
                }
                hit
            } else {
                let icon = if open(i) == Some(true) { Icon::FolderOpen } else { Icon::Folder };
                let hit = Row::new(&id, out.label(i))
                    .icon(icon)
                    .note(count.as_deref().unwrap_or(""))
                    .tree(entry.depth, open(i))
                    .selected(on, inside)
                    .does("Shows or hides the tags inside")
                    .show(ui);
                if hit.clicked || hit.opened {
                    fold = Some(i);
                }
                hit
            };
            if hit.fold.is_some() {
                fold = Some(i);
            }
            if hit.at.focused || hit.at.asks_menu(ui) || hit.clicked || hit.fold.is_some() {
                cursor = Some(i);
            }
        }
    });
    if let Some(i) = activate {
        cursor = Some(i);
        if let Some(n) = out.rows[i].tag {
            asked.opened = Some(out.tags[n].address.clone());
            if open(i) == Some(false) {
                fold = Some(i);
            }
        } else {
            fold = Some(i);
        }
    }
    if let Some(i) = fold
        && let Some(b) = &out.rows[i].branch
    {
        st.folds.toggle(&b.path);
        if st.folds.is_open(&b.path)
            && let Some(n) = out.rows[i].tag
        {
            asked.picked = Some(out.tags[n].address.clone());
        }
        cursor = Some(i);
    }
    if let Some(i) = cursor {
        let row = &out.rows[i];
        if let Some(n) = row.tag {
            let address = &out.tags[n].address;
            if cursor != st.thing_cursor || target.is_some() {
                app.frame.side.clear_folder();
                st.selected = Some(address.clone());
            }
            st.copy_from = Some(address.clone());
        } else if let Some(b) = &row.branch {
            st.copy_from = None;
            if cursor != st.thing_cursor {
                let front = app.side_front();
                app.frame.side.pick_folder(&b.path, front.as_deref());
            }
        }
    }
    st.thing_cursor = cursor;
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_filters_and_reveal_including_shared_and_linked_rows() {
        let book = crate::app::graph::things::fixture();
        let tags: Vec<_> = book.addresses.iter().cloned().filter_map(tag_at).collect();
        let build = |tags, q: &str| Outline::build(&book, tags, q, &HashMap::new());
        let out = build(tags.clone(), "");
        let mut shown = out.addresses();
        shown.sort();
        let mut every = book.addresses.clone();
        every.sort();
        assert_eq!(shown, every);
        let mut rest = out.under("things:rest").into_iter().map(|(n, ..)| n).collect::<Vec<_>>();
        rest.sort();
        assert_eq!(rest, ["globals", "other_hands", "sniper"]);
        let mut folds = tag_tree::Folds::default();
        for address in &every {
            let at = out.reveal(address, &mut folds).unwrap();
            assert!(out.visible(&folds).contains(&at));
            assert_ne!(out.rows[at].part, Some(Part::Links));
        }
        let spark = tags.iter().find(|t| t.path == "spark").unwrap().clone();
        let single = build(vec![spark.clone()], "");
        assert_eq!(single.addresses(), [spark.address]);
        assert_eq!(single.rows.iter().filter(|r| r.part == Some(Part::Shared)).count(), 2);
        let search = build(tags, "sniper");
        let starts = search.visible(&tag_tree::Folds::default());
        assert_eq!(search.label(starts[0]), "Sniper rifle");
        assert!(search.rows[starts[0]].branch.is_some());
        assert_eq!(search.label(starts[1]), "sniper");
        assert_eq!(search.shown, 2);
    }
}
