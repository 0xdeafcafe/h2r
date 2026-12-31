//! Objects and their parts use the same tags as the Library tree. One
//! copy of each tag, even for an effect shared by hundreds of objects.
use super::*;
use crate::app::graph::objects::{Book, Kind, Object, Part};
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
    app.library_objects(index, false)
}

pub(super) fn reading(ui: &Ui) {
    feedback::message(ui, Level::Info, "Finding the parts of each object", ui.content_region_avail()[0]);
}

struct Branch {
    name: String,
    path: String,
    count: usize,
    end: usize,
}

/// Entries in pre-order. A closed branch skips directly to its end.
/// An object has both a branch and an address. Each appearance has its own
/// cursor and menu, even if several open branches share the same tag.
struct Entry {
    depth: usize,
    branch: Option<Box<Branch>>,
    tag: Option<usize>,
    part: Option<Part>,
    settings: Option<Kind>,
    icon: Option<Icon>,
}

/// The tags listed and what the book says of each, the same whatever is
/// typed.
#[derive(Default)]
pub(super) struct Known {
    tags: Arc<Vec<Tag>>,
    /// Where in `tags` each tag of the book is.
    visible: Vec<Option<usize>>,
    owners: Vec<usize>,
    link_names: HashMap<usize, String>,
    part_names: HashMap<usize, String>,
    /// The names of the objects and the parts in lower case, each with its
    /// tag.
    lower: Vec<(usize, String)>,
}

impl Known {
    pub(super) fn of(book: &Book, tags: Arc<Vec<Tag>>) -> Self {
        let ids: HashMap<_, _> = tags.iter().enumerate().map(|(i, t)| (t.address.as_str(), i)).collect();
        let visible: Vec<_> = book.addresses.iter().map(|a| ids.get(a.as_str()).copied()).collect();
        let mut owners = vec![0; tags.len()];
        for (i, &id) in visible.iter().enumerate() {
            if let Some(id) = id {
                owners[id] = book.owners[i];
            }
        }
        let part_names: HashMap<_, _> = visible.iter().zip(&book.part_names)
            .filter(|(_, name)| !name.is_empty())
            .filter_map(|(&tag, name)| Some((tag?, name.clone())))
            .collect();
        let link_names: HashMap<_, _> = book.objects.iter().filter_map(|t| Some((visible[t.root]?, t.name.clone()))).collect();
        let lower = link_names.iter().chain(&part_names).map(|(&id, name)| (id, name.to_lowercase())).collect();
        drop(ids);
        Self { tags, visible, owners, link_names, part_names, lower }
    }
}

#[derive(Default)]
pub(super) struct Outline {
    known: Arc<Known>,
    rows: Vec<Entry>,
    pub shown: usize,
    pub total: usize,
    incomplete: bool,
    search: bool,
    hits: HashSet<usize>,
    search_folds: tag_tree::Folds,
}

impl Outline {
    fn branch(&mut self, depth: usize, name: &str, path: String, tag: Option<usize>) -> usize {
        let start = self.rows.len();
        let branch = Branch { name: name.into(), path, count: 0, end: start + 1 };
        self.rows.push(Entry { depth, branch: Some(Box::new(branch)), tag, part: None, settings: None, icon: None });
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
        self.rows.push(Entry { depth, branch: None, tag: Some(tag), part, settings: None, icon: None });
    }

    fn object(&mut self, book: &Book, object: &Object, visible: &[Option<usize>], recent: bool) {
        let own = visible[object.root];
        let direct = !self.search || own.is_some_and(|id| self.hits.contains(&id));
        let prefix = if recent { "recent" } else { "object" };
        let path = format!("{prefix}:{}", book.addresses[object.root]);
        let start = self.branch(1, &object.name, path.clone(), own);
        self.rows[start].icon = Some(kind_icon(object.kind));
        if let Some(id) = own {
            self.leaf(2, id, None);
            self.rows[start + 1].settings = Some(object.kind);
        }
        let mut count = 0;
        for (&part, members) in &object.parts {
            let group = self.branch(2, part.label(), format!("{path}|{}", part.key()), None);
            self.rows[group].icon = Some(part_icon(part));
            for &id in members {
                if let Some(tag) = visible[id] && (direct || self.hits.contains(&tag)) {
                    self.leaf(3, tag, Some(part));
                }
            }
            let n = self.rows.len() - group - 1;
            count += n;
            if n > 0 && self.search && !direct {
                self.open_search(group);
            }
            self.end(group, n);
        }
        if direct {
            count += usize::from(own.is_some());
        }
        if count > 0 && self.search {
            self.open_search(start);
        }
        self.end(start, count);
    }

    fn open_search(&mut self, at: usize) {
        let path = self.rows[at].branch.as_ref().unwrap().path.clone();
        self.search_folds.reveal([path]);
    }

    pub(super) fn build(book: &Book, known: Arc<Known>, query: &str, here: impl Fn(&str) -> bool, recent: &[String]) -> Self {
        let (tags, visible) = (&known.tags, &known.visible);
        let mut out = Self {
            total: tags.len(),
            shown: tags.len(),
            known: known.clone(),
            incomplete: book.incomplete,
            search: !query.is_empty(),
            ..Default::default()
        };
        if out.search {
            out.hits.extend(ranked_at(tags, query, here));
            let words = query.to_lowercase();
            for (id, name) in &known.lower {
                if words.split_whitespace().all(|word| name.contains(word)) {
                    out.hits.insert(*id);
                }
            }
            out.shown = out.hits.len();
        } else {
            let start = out.branch(0, "Recent", "objects:recent".into(), None);
            out.rows[start].icon = Some(Icon::Clock);
            let mut count = 0;
            for address in recent.iter().take(5) {
                if let Some(object) = book.objects.iter().find(|o| visible[o.root].is_some() && book.addresses[o.root] == *address) {
                    out.object(book, object, visible, true);
                    count += 1;
                }
            }
            // Recent keeps its place even in a fresh Library.
            if count > 0 {
                out.end(start, count);
            }
        }
        // The graph orders by use, then by the name of the object.
        let mut objects = book.objects.as_slice();
        while let Some(first) = objects.first() {
            let label = first.kind.label();
            let start = out.branch(0, label, format!("objects:{label}"), None);
            out.rows[start].icon = Some(kind_icon(first.kind));
            let mut count = 0;
            while let Some(t) = objects.first().filter(|t| t.kind == first.kind) {
                let before = out.rows.len();
                out.object(book, t, visible, false);
                count += usize::from(out.rows.len() != before);
                objects = &objects[1..];
            }
            if out.search && count > 0 { out.open_search(start); }
            out.end(start, count);
        }
        let mut used = vec![false; tags.len()];
        for id in out.rows.iter().filter_map(|row| row.tag) {
            used[id] = true;
        }
        let mut classes = BTreeMap::<_, Vec<usize>>::new();
        for (i, t) in tags.iter().enumerate().filter(|(i, _)| !used[*i] && (!out.search || out.hits.contains(i))) {
            let code = group_code(&t.group);
            classes.entry((kinds::group_label(code), t.group.as_str())).or_default().push(i);
        }
        let rest = out.branch(0, "Everything else", "objects:rest".into(), None);
        let mut count = 0;
        for ((label, code), mut members) in classes {
            members.sort_unstable_by_key(|&id| leaf(&tags[id]));
            let start = out.branch(1, &label, format!("objects:rest|{code}"), None);
            out.rows[start].icon = Some(class::icon(group_code(code)));
            count += members.len();
            for &id in &members {
                out.leaf(2, id, None);
            }
            if out.search { out.open_search(start); }
            out.end(start, members.len());
        }
        if out.search && count > 0 { out.open_search(rest); }
        out.end(rest, count);
        out
    }

    pub(super) fn is_object(&self, address: &str) -> bool {
        self.known.link_names.keys().any(|&i| self.known.tags[i].address == address)
    }

    /// The names of the first `n` objects listed.
    #[cfg(feature = "native")]
    pub(super) fn first(&self, n: usize) -> Vec<String> {
        self.rows.iter().filter(|r| r.depth == 1 && r.tag.is_some()).filter_map(|r| r.branch.as_ref()).take(n).map(|b| b.name.clone()).collect()
    }

    pub(super) fn filtered(&self, path: &str) -> Option<bool> {
        self.search.then(|| self.search_folds.is_open(path))
    }

    pub(super) fn addresses(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.rows
            .iter()
            .filter(|r| !self.search || r.tag.is_some_and(|id| self.hits.contains(&id)))
            .filter_map(|r| r.tag)
            .filter(|id| seen.insert(*id))
            .map(|id| self.known.tags[id].address.clone())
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
                let t = &self.known.tags[id];
                (leaf(t).into(), t.group.clone(), t.address.clone())
            })
            .collect()
    }

    fn label(&self, at: usize) -> &str {
        let row = &self.rows[at];
        if let Some(kind) = row.settings { return kind.singular() }
        if row.part == Some(Part::Links)
            && let Some(name) = self.known.link_names.get(&row.tag.unwrap())
        {
            return name;
        }
        if row.part.is_some() && let Some(name) = self.known.part_names.get(&row.tag.unwrap()) {
            return name;
        }
        row.branch.as_ref().map_or_else(|| leaf(&self.known.tags[row.tag.unwrap()]), |b| &b.name)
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
        let matches = |r: &Entry| r.tag.is_some_and(|id| self.known.tags[id].address == address);
        let at = self.rows.iter().position(|r| r.branch.as_ref().is_some_and(|b| b.path.starts_with("object:")) && matches(r)).or_else(|| self.rows.iter().position(matches))?;
        folds.reveal(self.rows[..=at].iter().filter_map(|r| r.branch.as_ref()).filter(|b| b.end > at).map(|b| b.path.clone()));
        Some(at)
    }
}

fn leaf(t: &Tag) -> &str {
    t.path.rsplit(['\\', '/']).next().unwrap_or(&t.path)
}

fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Weapons => Icon::Weapon,
        Kind::Vehicles => Icon::Vehicle,
        Kind::Characters => Icon::Players,
        Kind::Equipment => Icon::Crate,
        Kind::Scenery => Icon::Scenery,
        Kind::Lights => Icon::Light,
        Kind::Sounds => Icon::Sound,
        Kind::Devices => class::icon(map::FourCC(*b"mach")),
        Kind::Levels => Icon::Level,
        Kind::Menus => Icon::Label,
    }
}

fn part_icon(part: Part) -> Icon {
    match part {
        Part::Model | Part::Hands | Part::Structure => Icon::Mesh,
        Part::Animation => Icon::Clip,
        Part::Pictures => Icon::Picture,
        Part::Shots | Part::Effects => Icon::Effect,
        Part::Sounds => Icon::Sound,
        Part::Character => Icon::Players,
        Part::Hud => Icon::Label,
        Part::Other => Icon::Folder,
        Part::Links | Part::Shared => Icon::Link,
    }
}

fn maps(app: &App, address: &Address, here: bool) -> Vec<String> {
    let mut names = app.index_now().and_then(|ix| ix.reach(address)).unwrap_or_default();
    if let Some(level) = app.loaded_map().filter(|_| here) {
        names.retain(|name| !name.eq_ignore_ascii_case(level));
        names.insert(0, level.to_owned());
    }
    names
}

fn used_in(app: &App, levels: &[String]) -> String {
    match levels {
        [] => String::new(),
        [name] => app.name_of_map(name),
        [name, other] => format!("{} · {}", app.name_of_map(name), app.name_of_map(other)),
        [name, rest @ ..] => format!("{} · {} other levels", app.name_of_map(name), rest.len()),
    }
}

type Cutout = (dear_imgui_rs::TextureId, [f32; 2]);

fn picture(
    app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, address: &Address, here: bool, large: bool,
) -> Option<Cutout> {
    let Address::Tag { key, .. } = address else { return None };
    let levels = |app: &App| maps(app, address, here);
    let pic = if large { app.object_cutout(key, levels) } else { app.object_icon(key, levels) }?;
    // Only the current hover card needs a full-size texture.
    let key = if large { "library:objects:preview".to_owned() } else { format!("library:objects:{address}") };
    let texture = pictures.picture(gpu, &key, &pic)?;
    Some((texture, [pic.width as f32, pic.height as f32]))
}

pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut LibraryUi, height: f32, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Asked {
    use crate::ui::interact::{
        self,
        navigation::{Step, tree_step},
    };
    let Some((_, Ok(View::Objects(out)))) = &mut st.read else { return Asked::default() };
    let mut dock = Dock::new(ui, Area::here(ui, [ui.content_region_avail()[0], height]));
    if out.incomplete {
        dock.top(size::MESSAGE_ROW, |row| feedback::message(ui, Level::Warning, "Some references could not be read", row.width()));
    }
    let height = dock.rest().height();
    if height < 1.0 {
        return Asked::default();
    }
    // Filtering has its own expansion state, including any branches the
    // reader folds while searching. Clearing the search restores the tree.
    let mut folds = if out.search { std::mem::take(&mut out.search_folds) } else { std::mem::take(&mut st.folds) };
    let Some((_, Ok(View::Objects(out)))) = &st.read else { unreachable!() };
    app.begin_object_cutouts();
    if st.cutout_rev != st.level_rev {
        pictures.forget(gpu, "library:objects:");
        st.cutout_rev = st.level_rev;
    }
    let revealing = app.frame.tags_home.show_object.as_deref().is_some_and(|address| out.is_object(address));
    if revealing && let Some(address) = app.frame.tags_home.show_object.take()
    {
        folds.reveal([format!("object:{address}|{}", Part::Pictures.key())]);
        st.reveal = Some(address);
    }
    let mut asked = Asked::default();
    let mut target = st.reveal.take().and_then(|a| {
        // A click on a shared part should stay under the current owner.
        // A link to another object, on the other hand, goes to its own row.
        st.object_cursor
            .filter(|&i| {
                let row = &out.rows[i];
                row.part == Some(Part::Shared) && row.tag.is_some_and(|n| out.known.tags[n].address == a)
            })
            .or_else(|| out.reveal(&a, &mut folds))
    });
    if target.is_some() {
        st.object_cursor = target;
    }
    let visible = out.visible(&folds);
    let at = st.object_cursor.and_then(|id| visible.binary_search(&id).ok());
    let open = |i: usize| out.rows[i].branch.as_ref().filter(|b| b.count > 0).map(|b| folds.is_open(&b.path));
    let inside = app.frame.library.inside;
    let searching =
        out.search && ui.io().want_text_input() && ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS);
    let keyed = (searching || inside && !keys::steering() && !ui.is_any_item_active() && !interact::text_active(ui))
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    let mut fold = None;
    let mut cursor = st.object_cursor;
    let mut activate = None;
    if keyed {
        let page = (height / size::TREE_ROW) as usize;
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
                activate = at.and_then(|pos| visible.get(pos)).copied().or_else(|| {
                    // The object called what was typed comes before the
                    // others that only have a part by that name.
                    let words = st.text.trim().to_lowercase();
                    let found = |i: usize| searching && out.rows[i].tag.is_some_and(|id| out.hits.contains(&id));
                    let named = |i: usize| out.rows[i].branch.is_some() && out.label(i).to_lowercase().starts_with(&words);
                    let mut hits = visible.iter().copied().filter(|&i| found(i));
                    visible.iter().copied().find(|&i| searching && !words.is_empty() && named(i)).or_else(|| hits.next())
                });
            }
            None => {}
        }
    }
    if ui.io().mouse_delta() != [0.0, 0.0] {
        st.keyboard = false;
    }
    row::Rows::default().scroll(ui, "##library-objects", [0.0, height], || {
        if let Some(pos) = target.and_then(|i| visible.binary_search(&i).ok()) {
            // Keep Recent and the category in view when the requested owner
            // already fits on the first page. Keyboard jumps still centre it.
            if revealing && (pos + 1) as f32 * size::TREE_ROW <= height {
                ui.set_scroll_y(0.0);
            } else {
                row::tree::scroll_to(ui, pos);
            }
        }
        if visible.is_empty() {
            row::group(ui, if out.search { "No tags match" } else { "No tags" });
        }
        let picked = cursor;
        row::tree::clipped(ui, 0..visible.len(), None, |pos| {
            let i = visible[pos];
            (out.rows[i].depth, open(i), picked == Some(i))
        }, |pos| {
            let i = visible[pos];
            let entry = &out.rows[i];
            let id = format!("library-object-{i}");
            let on = cursor == Some(i);
            let branch = entry.branch.as_deref();
            let count = branch.map(|b| grouped(b.count));
            let hit = if let Some(n) = entry.tag {
                let tag = &out.known.tags[n];
                let address = &tag.address;
                let local = st.level_tags.get(address).copied();
                let object = branch.is_some();
                let parsed = object.then(|| Address::parse(address).ok()).flatten();
                let icon = parsed.as_ref().and_then(|a| picture(app, gpu, pictures, a, local.is_some(), false));
                // The game's own glyph is clearer at a row's size than its model.
                let glyph = parsed.as_ref().and_then(|_| crate::ui::kit::weapon_mark::at(address));
                let (_, mark) = edit_mark(app, local, st.package_mark(address));
                let shipped = st.shipped_by(address).filter(|_| mark.is_none());
                let code = group_code(&tag.group);
                let name = if object || entry.settings.is_some() || entry.part.is_some() {
                    out.label(i).to_owned()
                } else {
                    leaf(tag).replace('_', " ")
                };
                let note = match entry.part {
                    Some(Part::Shared) => format!("{} objects", grouped(out.known.owners[n])),
                    Some(Part::Links) => "Link".to_owned(),
                    _ => String::new(),
                };
                let details = if entry.settings.is_some() { kinds::file_name(leaf(tag), code) } else { String::new() };
                let hit = Row::new(&id, &name)
                    .icon(entry.icon.or_else(|| entry.settings.map(kind_icon)).unwrap_or_else(|| class::icon(code)))
                    .cutout(icon.filter(|_| glyph.is_none()))
                    .mark_in(glyph, crate::ui::kit::weapon_mark::NARROW)
                    .note(&note)
                    .does(&details)
                    .tree(entry.depth, open(i))
                    .selected(on, inside)
                    .changed(mark.is_some())
                    .show(ui);
                if let Some(a) = parsed.as_ref() {
                    if (on && st.keyboard || hit.at.hovered && !st.keyboard) && !drag::carrying()
                        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
                    {
                        let used = used_in(app, &maps(app, a, local.is_some()));
                        let big = picture(app, gpu, pictures, a, local.is_some(), true);
                        crate::ui::kit::tips::cutout(&hit.at, &name, &used, big);
                        app.frame.hovered = Some(a.clone());
                    }
                } else if entry.settings.is_none() {
                    row_peek(ui, app, address, mark, shipped);
                }
                if on && st.keyboard && !object {
                    keyboard_peek(ui, address);
                }
                let _scope = ui.push_id(id.as_str());
                let menu = if object {
                    row_menu::object(ui, app, &hit.at, address, local)
                } else {
                    row_menu::show(ui, app, &hit.at, address, local)
                };
                if let Some(ask) = menu {
                    asked.menu = Some((address.clone(), ask));
                }
                if object {
                    drag::carry(ui, &hit.at, || Carried {
                        what: Cargo::Tag { path: tag.path.clone(), class: tags::defs::fourcc_text(code) },
                        name: name.clone(),
                        icon: class::icon(code),
                        picture: icon.map(|(texture, _)| texture),
                        count: 1,
                    });
                } else {
                    carried(ui, &hit.at, &name, &tag.group, address);
                }
                if let Some(link) = super::link_target(ui, app, &hit.at, address) {
                    asked.link = Some(link);
                }
                if hit.opened {
                    activate = Some(i);
                } else if hit.clicked {
                    // Inspecting a branch must leave the level ready for a drop.
                    if object {
                        fold = Some(i);
                    } else {
                        asked.picked = Some(address.clone());
                    }
                }
                hit
            } else {
                let icon = entry.icon.unwrap_or(if open(i) == Some(true) { Icon::FolderOpen } else { Icon::Folder });
                let hit = Row::new(&id, out.label(i))
                    .icon(icon)
                    .note(count.as_deref().unwrap_or(""))
                    .tree(entry.depth, open(i))
                    .selected(on, inside)
                    .does(if branch.is_some_and(|b| b.count == 0) { "Open an object to find it here again" } else { "Shows or hides the tags inside" })
                    .show(ui);
                if (hit.clicked || hit.opened) && open(i).is_some() {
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
        });
    });
    if let Some(i) = activate {
        cursor = Some(i);
        if let Some(n) = out.rows[i].tag {
            asked.opened = Some(out.known.tags[n].address.clone());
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
        folds.toggle(&b.path);
        cursor = Some(i);
    }
    if let Some(i) = cursor {
        let row = &out.rows[i];
        if let Some(n) = row.tag {
            let address = &out.known.tags[n].address;
            if cursor != st.object_cursor || target.is_some() {
                app.frame.side.clear_folder();
                st.selected = Some(address.clone());
            }
            st.copy_from = Some(address.clone());
        } else if let Some(b) = &row.branch {
            st.copy_from = None;
            if cursor != st.object_cursor {
                let front = app.side_front();
                app.frame.side.pick_folder(&b.path, front.as_deref());
            }
        }
    }
    st.object_cursor = cursor;
    if let Some((_, Ok(View::Objects(out)))) = &mut st.read && out.search {
        out.search_folds = folds;
    } else {
        st.folds = folds;
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_filters_and_reveal_including_shared_and_linked_rows() {
        let book = crate::app::graph::objects::fixture();
        let tags: Vec<_> = book.addresses.iter().cloned().filter_map(tag_at).collect();
        let build = |tags, q: &str| Outline::build(&book, Arc::new(Known::of(&book, Arc::new(tags))), q, |_| false, &[]);
        let out = build(tags.clone(), "");
        let mut shown = out.addresses();
        shown.sort();
        let mut every = book.addresses.clone();
        every.sort();
        assert_eq!(shown, every);
        let mut rest = out.under("objects:rest").into_iter().map(|(n, ..)| n).collect::<Vec<_>>();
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
        let search = build(tags.clone(), "sniper");
        let starts = search.visible(&search.search_folds);
        assert_eq!(search.label(starts[0]), "Weapons");
        assert_eq!(search.label(starts[1]), "Sniper rifle");
        assert!(search.rows[starts[1]].branch.is_some());
        assert_eq!(search.label(starts[2]), "Weapon");
        assert_eq!(search.shown, 2);
        assert_eq!(search.addresses().len(), 2);
        let part = build(tags, "spark");
        let names = part.visible(&part.search_folds).into_iter().map(|at| part.label(at)).collect::<Vec<_>>();
        assert_eq!(names.iter().filter(|&&name| name == "Spark").count(), 2);
        assert_eq!(part.addresses().len(), 1);
    }

    #[test]
    fn recent_has_independent_folds_and_reveal_uses_the_canonical_branch() {
        let book = crate::app::graph::objects::fixture();
        let tags = || book.addresses.iter().cloned().filter_map(tag_at).collect();
        let build = |recent: &[String]| Outline::build(&book, Arc::new(Known::of(&book, Arc::new(tags()))), "", |_| false, recent);
        let mut folds = tag_tree::Folds::default();
        let out = build(&[]);
        let names: Vec<_> = out.visible(&folds).iter().map(|&at| out.label(at)).collect();
        assert_eq!(names, ["Recent", "Weapons", "Vehicles", "Characters", "Everything else"]);
        let address = &book.addresses[book.objects[0].root];
        let recent = build(std::slice::from_ref(address));
        assert_eq!(recent.label(0), "Recent");
        assert_eq!(recent.visible(&folds).len(), names.len());
        folds.toggle("objects:recent");
        let selected = recent.reveal(address, &mut folds).unwrap();
        assert_eq!(recent.label(1), recent.label(selected));
        assert_ne!(selected, 1);
        assert!(!folds.is_open(&format!("recent:{address}")));
        assert!(folds.is_open(&format!("object:{address}")));
        assert_eq!(recent.label(selected + 1), "Weapon");
        assert_eq!(recent.addresses().len(), out.addresses().len());
        let shared = format!("object:{address}|Shared with others");
        assert!(!folds.is_open(&shared));
        assert!(!recent.under(&shared).is_empty());
    }
}
