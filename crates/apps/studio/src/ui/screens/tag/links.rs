//! The Used by and Uses panes (docs/apps/studio/design/tags.md, "Beside
//! the form"): the tags and the levels a tag is linked to, under what they
//! are. A double click opens one at the field the link goes through. The
//! fields come from the open level's own links (`ui::disc`); until those
//! are read, and for what they do not hold, the rows are the Index's. The
//! browser has an Index once every map is read (`app::every_map`).

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use map::{FourCC, TagId};
use serde_json::Value;
#[cfg(not(feature = "native"))]
use serde_json::json;
use ::tags::repo::TagKey;

use crate::app::disc::DiscAction;
#[cfg(not(feature = "native"))]
use crate::app::frame::columns::{Groups, index_groups};
use crate::app::frame::{TabOpen, short_name};
use crate::app::graph::Address;
use crate::app::shell::Dest;
use crate::app::tag_doc::TagDoc;
use crate::app::{Action, App, Doc, tag_api, tag_tree};
use crate::fields::row::kind_name;
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::library::{editor_lens, group_code, grouped};
use crate::ui::shell::Cx;
use crate::ui::tags::{TagsUi, class, disc, preview};

/// A group shows this many until it is asked for the rest.
const FEW: usize = 4;
/// The rows the Index is asked for of each kind of link.
const LISTED: usize = 200;

/// The two panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    UsedBy,
    Uses,
}

impl Side {
    pub(super) fn id(self) -> &'static str {
        match self {
            Side::UsedBy => "used-by",
            Side::Uses => "uses",
        }
    }

    /// The Index's kinds of link it holds beside the tags'.
    fn edges(self) -> (&'static str, &'static [(&'static str, &'static str)]) {
        match self {
            Side::UsedBy => ("used by", &[("in maps", "Levels"), ("placed as", "Placed"), ("held by", "Held by")]),
            Side::Uses => ("uses", &[("holds", "Holds")]),
        }
    }
}

/// Where a row goes.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A tag of a level whose links were read, and the field to go to.
    Disc { map: String, tag: u32, key: TagKey, field: Option<String> },
    /// What the Index knows: a tag, a level, a placement.
    Node(Address),
}

impl Target {
    fn key(&self) -> Option<&TagKey> {
        match self {
            Target::Disc { key, .. } | Target::Node(Address::Tag { key, .. }) => Some(key),
            Target::Node(_) => None,
        }
    }

    /// Two links to one thing are one row.
    fn same(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Disc { map, tag, .. }, Target::Disc { map: m, tag: t, .. }) => map == m && tag == t,
            _ => self == other,
        }
    }

    /// The path a person copies.
    fn path(&self) -> String {
        match self {
            Target::Disc { key, .. } | Target::Node(Address::Tag { key, .. }) => key.to_string(),
            Target::Node(Address::Map(map)) => map.clone(),
            Target::Node(a) => a.to_string(),
        }
    }
}

/// One thing a tag is linked to, and the fields that link them.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    name: String,
    fields: Vec<String>,
    target: Target,
}

#[derive(Clone, Debug, PartialEq)]
struct Group {
    id: String,
    words: String,
    icon: Icon,
    /// How many there are, which may be more than are listed.
    count: usize,
    items: Vec<Item>,
}

/// What the links were read from: the tag, the level, and how far its own
/// links were.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    address: Address,
    map: Option<String>,
    read: Option<(u64, usize)>,
    index: bool,
}

/// The links of the tag in front.
#[derive(Default)]
pub(super) struct Links {
    of: Option<Of>,
    index: Option<(Address, Option<String>, Option<Value>)>,
    used_by: Vec<Group>,
    uses: Vec<Group>,
    /// Why the fields are not here, or not all of them.
    waiting: Option<(Level, String)>,
    /// How far the reading of the level's links is.
    reading: Option<(usize, usize)>,
    shut: BTreeSet<String>,
    whole: BTreeSet<String>,
    picked: Option<Target>,
    /// The tag in the open level, which can outline its placements.
    here: Option<TagId>,
}

/// A tag nobody named has its number for a name.
fn is_number(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn named(name: String) -> String {
    if is_number(&name) { format!("Unnamed {name}") } else { name }
}

/// The rows the Index has of `edge`, and how many it counts.
fn indexed(groups: &[Value], edge: &str) -> (usize, Vec<Item>) {
    let of = || groups.iter().filter(|g| g["edge"].as_str() == Some(edge));
    let count = of().map(|g| g["count"].as_u64().unwrap_or(0) as usize).sum();
    let items = of()
        .flat_map(|g| g["items"].as_array().into_iter().flatten())
        .filter_map(|item| Address::parse(item["address"].as_str()?).ok())
        .map(|a| Item { name: named(short_name(&a)), fields: Vec::new(), target: Target::Node(a) })
        .collect();
    (count, items)
}

/// The rows of the level's own links. One that comes in opens its tag at
/// the field.
fn read(links: &[disc::DiscLink], side: Side) -> Vec<Item> {
    let item = |l: &disc::DiscLink| Item {
        name: named(tag_tree::leaf(&l.name).to_owned()),
        fields: vec![l.field.clone()],
        target: Target::Disc {
            map: l.map.clone(),
            tag: l.tag,
            key: TagKey::new(group_code(&l.group), l.name.clone()),
            field: l.focus.clone().filter(|_| side == Side::UsedBy),
        },
    };
    links.iter().map(item).collect()
}

/// One row for each thing, with every field that links it.
fn merged(items: Vec<Item>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    for item in items {
        match out.iter_mut().find(|i| i.target.same(&item.target)) {
            Some(same) => {
                let new = item.fields.into_iter().filter(|f| !same.fields.contains(f)).collect::<Vec<_>>();
                same.fields.extend(new);
            }
            None => out.push(item),
        }
    }
    out
}

/// The level a row is of: its map, the scenario of its name, and with
/// `parts` a structure of that name.
fn level_of(item: &Item, parts: bool) -> bool {
    match item.target.key() {
        Some(key) => key.group.0 == *b"scnr" || (parts && key.group.0 == *b"sbsp"),
        None => matches!(item.target, Target::Node(Address::Map(_))),
    }
}

/// One row for each level. The scenario that names the tag is the level
/// itself, so its fields and the way to them are the level's row's. Answers
/// how many rows went into another.
fn one_per_level(items: &mut Vec<Item>, parts: bool) -> usize {
    let had = items.len();
    let mut out: Vec<Item> = Vec::with_capacity(had);
    for item in items.drain(..) {
        let same = |i: &&mut Item| level_of(i, parts) && i.name.eq_ignore_ascii_case(&item.name);
        match out.iter_mut().find(same).filter(|_| level_of(&item, parts)) {
            Some(level) => {
                if level.target.key().is_none() {
                    level.target = item.target;
                }
                level.fields.extend(item.fields);
            }
            None => out.push(item),
        }
    }
    *items = out;
    had - items.len()
}

/// The tags under their classes, by name. `more` is how many the Index
/// counts that it did not list.
fn by_class(doc: &TagDoc, items: Vec<Item>, more: usize) -> Vec<Group> {
    let mut classes: BTreeMap<[u8; 4], Vec<Item>> = BTreeMap::new();
    for item in merged(items) {
        let group = item.target.key().map_or(*b"????", |k| k.group.0);
        classes.entry(group).or_default().push(item);
    }
    let mut out: Vec<Group> = classes
        .into_iter()
        .map(|(group, mut items)| {
            let group = FourCC(group);
            items.sort_by_cached_key(|i| i.name.to_ascii_lowercase());
            Group { id: ::tags::defs::fourcc_text(group), words: kind_name(doc, group), icon: class::icon(group), count: items.len(), items }
        })
        .collect();
    out.sort_by_cached_key(|g| g.words.to_ascii_lowercase());
    if more > 0 {
        out.push(Group { id: "more".to_owned(), words: "Not listed here".to_owned(), icon: Icon::More, count: more, items: Vec::new() });
    }
    out
}

/// Every group of `side`: the levels first, then the Index's others, then
/// the tags.
fn groups(doc: &TagDoc, side: Side, index: &[Value], own: Option<Vec<Item>>) -> Vec<Group> {
    let (edge, others) = side.edges();
    let (of, tags) = indexed(index, edge);
    let (more, mut tags) = match own {
        Some(items) => (0, merged(items)),
        None => (of.saturating_sub(tags.len()), tags),
    };
    let mut out: Vec<Group> = others
        .iter()
        .map(|(edge, words)| {
            let (mut count, mut items) = indexed(index, edge);
            let levels = *edge == "in maps";
            if levels {
                let listed = |t: &Item| level_of(t, false) && items.iter().any(|i| i.name.eq_ignore_ascii_case(&t.name));
                let (scenarios, rest) = std::mem::take(&mut tags).into_iter().partition::<Vec<_>, _>(listed);
                tags = rest;
                let added = scenarios.len();
                items.extend(scenarios);
                count = count.saturating_sub(one_per_level(&mut items, false) - added);
            }
            let icon = if levels { Icon::Level } else { Icon::Reference };
            Group { id: (*edge).to_owned(), words: (*words).to_owned(), icon, count: count.max(items.len()), items }
        })
        .filter(|g| g.count > 0)
        .collect();
    out.extend(by_class(doc, tags, more));
    out
}

impl Links {
    /// Read the links of `tag` where they changed. Called every frame, for
    /// the counts on the panes' tabs.
    pub(super) fn sync(&mut self, app: &mut App, st: &mut TagsUi, key: &TagKey, tag: TagId) {
        self.here = (app.session.is_open() && app.browsing().is_none() && key.group.0 != *b"scnr").then_some(tag);
        let address = Address::tag(key);
        let map = app.shown_map_name().map(str::to_owned);
        if self.index.as_ref().is_none_or(|(a, m, data)| *a != address || *m != map || data.is_none()) {
            #[cfg(feature = "native")]
            let data = crate::api::bench::links_up_to(app, &address, LISTED);
            #[cfg(not(feature = "native"))]
            let data = app.index_now().map(|index| {
                let mut found = Groups { out: Vec::new(), ix: Some(&*index) };
                index_groups(&index, &address, LISTED, &mut found);
                json!({ "groups": found.out })
            });
            self.index = Some((address.clone(), map.clone(), data));
        }
        let data = self.index.as_ref().and_then(|(_, _, data)| data.as_ref());
        let index = data.is_some();
        let known: &[Value] = data.and_then(|d| d["groups"].as_array()).map_or(&[], Vec::as_slice);
        let own = st.browser.links(app, tag);
        (self.reading, self.waiting) = match &own {
            disc::DiscLinks::Scanning(done, total) => (Some((*done, *total)), None),
            disc::DiscLinks::Failed(why) => (None, Some((Level::Warning, format!("The fields could not be read: {why}")))),
            disc::DiscLinks::Ready { incomplete: true, .. } => (None, Some((Level::Info, "Some of this level's links could not be read".to_owned()))),
            _ => (None, None),
        };
        let ready = matches!(own, disc::DiscLinks::Ready { .. });
        let of = Of { address, map, read: st.browser.read_of().filter(|_| ready), index };
        if self.of.as_ref() == Some(&of) {
            return;
        }
        if self.of.as_ref().is_none_or(|old| old.address != of.address) {
            (self.shut, self.whole, self.picked) = Default::default();
        }
        let doc = app.shown_tags();
        let (uses, used_by) = match st.browser.links(app, tag) {
            disc::DiscLinks::Ready { uses, used_by, .. } => (Some(read(uses, Side::Uses)), Some(read(used_by, Side::UsedBy))),
            _ => (None, None),
        };
        self.uses = groups(doc, Side::Uses, known, uses);
        self.used_by = groups(doc, Side::UsedBy, known, used_by);
        self.of = Some(of);
    }

    fn groups(&self, side: Side) -> &[Group] {
        match side {
            Side::UsedBy => &self.used_by,
            Side::Uses => &self.uses,
        }
    }

    /// How many things `side` lists, for its tab.
    pub(super) fn count(&self, side: Side) -> Option<String> {
        let n: usize = self.groups(side).iter().map(|g| g.count).sum();
        (n > 0).then(|| grouped(n))
    }
}

/// One thing that uses the tag in front, for a list of them in another pane.
pub(in crate::ui) struct User {
    pub(in crate::ui) name: String,
    pub(in crate::ui) icon: Icon,
    /// The fields that name the tag.
    pub(in crate::ui) does: String,
    target: Target,
}

impl Links {
    /// The first `most` things that use the tag.
    pub(super) fn users(&self, most: usize) -> Vec<User> {
        // They stand in one list with no classes over them, so a level and
        // the structure of its name are one row here.
        let mut levels: Vec<Item> = self.used_by.iter().flat_map(|g| &g.items).filter(|i| level_of(i, true)).cloned().collect();
        one_per_level(&mut levels, true);
        let others = self.used_by.iter().flat_map(|g| g.items.iter().map(move |i| (g.icon, i))).filter(|(_, i)| !level_of(i, true));
        let all = levels.iter().map(|i| (Icon::Level, i)).chain(others);
        all.take(most).map(|(icon, i)| User { name: i.name.clone(), icon, does: through(i), target: i.target.clone() }).collect()
    }
}

/// Open `user` of the tag `key`, in a tab `beside` the front one or its own.
pub(super) fn open_user(app: &mut App, key: &TagKey, user: &User, beside: bool, actions: &mut Vec<Action>) {
    open(app, &Address::tag(key), &user.target, beside, actions);
}

/// A row of a pane.
enum Line<'a> {
    Group(&'a Group),
    Item(&'a Group, &'a Item),
    /// **Show all**, under a group with more.
    Rest(&'a Group),
}

fn tree<'a>(groups: &'a [Group], shut: &BTreeSet<String>, whole: &BTreeSet<String>) -> Vec<Line<'a>> {
    let mut out = Vec::new();
    for g in groups {
        out.push(Line::Group(g));
        if shut.contains(&g.id) {
            continue;
        }
        let shown = if whole.contains(&g.id) { g.items.len() } else { g.items.len().min(FEW) };
        out.extend(g.items[..shown].iter().map(|i| Line::Item(g, i)));
        if shown < g.items.len() {
            out.push(Line::Rest(g));
        }
    }
    out
}

/// What a row was asked for.
enum Did {
    Open { beside: bool },
    Path,
}

/// What a link's row says when it is pointed at.
fn through(item: &Item) -> String {
    match &item.fields[..] {
        [] => "A double click opens it".to_owned(),
        fields => format!("Through {}. A double click opens it", joined(fields)),
    }
}

/// Fields that differ in their last number, as one: `parts[1, 5, 9]`.
fn joined(fields: &[String]) -> String {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for f in fields {
        let (stem, index) = match f.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
            Some((stem, i)) if !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()) => (stem, Some(i)),
            _ => (f.as_str(), None),
        };
        match out.iter_mut().find(|(s, i)| *s == stem && i.is_empty() == index.is_none()) {
            Some((_, list)) => list.extend(index),
            None => out.push((stem, index.into_iter().collect())),
        }
    }
    let one = |(stem, list): (&str, Vec<&str>)| if list.is_empty() { stem.to_owned() } else { format!("{stem}[{}]", list.join(", ")) };
    out.into_iter().map(one).collect::<Vec<_>>().join(", ")
}

/// **Outline in the level**, over what uses the tag: frames every placement
/// it is in and shows the level. Pressed again, the frames go.
fn outline(cx: &mut Cx<'_, '_>, tag: TagId, width: f32) {
    let ui = cx.ui;
    let on = cx.app.outlined.is_some_and(|o| o.tag == tag);
    let (words, does) = if on {
        ("Stop outlining in the level", "Takes the frames off its placements")
    } else {
        ("Outline in the level", "Frames every placement of it in the level's picture, and shows the level")
    };
    let mut picked = false;
    bar::pane_tools(ui, width, 0.0, |end| {
        if end == bar::End::Left {
            picked = bar::centred(ui, size::BUTTON, || Button::new("tag-links-outline", words, does).icon(Icon::Level).tone(Tone::Link).show(ui));
        }
    });
    if picked {
        if on {
            cx.app.stop_outlines();
        } else if cx.app.outline_uses(tag) == 0 {
            cx.app.stop_outlines();
            cx.app.info("Nothing placed in the level uses it");
        } else if let Err(why) = cx.app.open_page("world") {
            cx.app.error(why);
        }
    }
}

/// The pane of `side`, of the tag at `key`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, links: &mut Links, side: Side, key: &TagKey) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    if let Some((done, total)) = links.reading {
        dock.top(size::MESSAGE_ROW, |line| {
            feedback::message(ui, Level::Info, &format!("Reading what links to what, {done} of {total}"), line.width());
        });
        dock.top(space::GROUP, |line| feedback::progress(ui, line.width(), (total > 0).then(|| done as f32 / total as f32)));
        crate::perf::keep_drawing("tag links");
    }
    if let Some((level, words)) = &links.waiting {
        dock.top(size::MESSAGE_ROW, |line| feedback::message(ui, *level, words, line.width()));
    }
    if let Some(tag) = links.here.filter(|_| side == Side::UsedBy) {
        dock.top(size::PANE_TOOLS, |bar| outline(cx, tag, bar.width()));
    }
    dock.fill(|body| tree_view(cx, links, side, key, body.size()));
}

fn tree_view(cx: &mut Cx<'_, '_>, links: &mut Links, side: Side, key: &TagKey, room: [f32; 2]) {
    let ui = cx.ui;
    let all = links.groups(side).to_vec();
    if all.is_empty() {
        let ready = links.of.as_ref().is_some_and(|of| of.index || of.read.is_some());
        let (words, hint) = match (ready, side) {
            (false, _) => ("Not read yet", "They are listed once the tags of every level are"),
            (true, Side::UsedBy) => ("Nothing uses it", "No tag names this one, and no level holds it"),
            (true, Side::Uses) => ("It uses nothing", "None of its fields names another tag"),
        };
        feedback::empty(ui, "tag-links-none", Icon::Link, words, hint, None, room);
        return;
    }
    let lines = tree(&all, &links.shut, &links.whole);
    let (mut fold, mut rest, mut did) = (None, None, None);
    crate::ui::kit::row::Rows::default().scroll(ui, &format!("##tag-{}-rows", side.id()), room, || {
        let picked = links.picked.clone();
        let shut = &links.shut;
        crate::ui::kit::row::tree::clipped(ui, 0..lines.len(), None, |i| match &lines[i] {
            Line::Group(g) => (0, (!g.items.is_empty()).then(|| !shut.contains(&g.id)), false),
            Line::Item(_, item) => (1, None, picked.as_ref() == Some(&item.target)),
            Line::Rest(_) => (1, None, false),
        }, |i| {
            match &lines[i] {
                Line::Group(g) => {
                    let open = !g.items.is_empty() && !links.shut.contains(&g.id);
                    let _bold = crate::ui::kit::words::push_bold(ui);
                    let hit = Row::new(&format!("tag-links-{}", g.id), &g.words)
                        .icon(g.icon)
                        .note(&grouped(g.count))
                        .tree(0, (!g.items.is_empty()).then_some(open))
                        .does("What the tag is linked to of this kind")
                        .show(ui);
                    if hit.clicked || hit.opened || hit.fold.is_some() {
                        fold = Some((g.id.clone(), hit.fold.unwrap_or(!open)));
                    }
                }
                Line::Item(g, item) => {
                    let picked = links.picked.as_ref() == Some(&item.target);
                    let id = format!("tag-link-{}-{}", g.id, item.target.path());
                    let does = through(item);
                    let row = Row::new(&id, &item.name);
                    let row = item.target.key().map_or(row.icon(g.icon), |key| row.tag(key.group, &key.path));
                    let hit = row.tree(1, None).does(&does).selected(picked, cx.focused).show(ui);
                    if let Some(asked) = row_menu(ui, &id, &hit.at, item) {
                        did = Some((item.target.clone(), asked));
                    }
                    if let Some(key) = item.target.key() {
                        preview::offer(ui, key, &does);
                    }
                    if hit.opened {
                        did = Some((item.target.clone(), Did::Open { beside: ui.io().key_ctrl() || ui.io().key_super() }));
                    } else if hit.clicked {
                        links.picked = Some(item.target.clone());
                    }
                }
                Line::Rest(g) => {
                    let id = format!("tag-links-all-{}", g.id);
                    let words = format!("Show all {}", grouped(g.items.len()));
                    if Row::new(&id, &words).tree(1, None).does("Lists the rest of them too").show(ui).clicked {
                        rest = Some(g.id.clone());
                    }
                }
            }
        });
    });
    if let Some((id, open)) = fold {
        if open {
            links.shut.remove(&id);
        } else {
            links.shut.insert(id);
        }
    }
    links.whole.extend(rest);
    match did {
        Some((target, Did::Open { beside })) => open(cx.app, &Address::tag(key), &target, beside, cx.actions),
        Some((target, Did::Path)) => interact::set_system_text(ui, &target.path()),
        None => {}
    }
}

fn row_menu(ui: &Ui, id: &str, at: &crate::ui::kit::touch::Touch, item: &Item) -> Option<Did> {
    let _menu = menu::context(ui, id, at)?;
    let mut asked = None;
    if MenuRow::new("tag-link-open", "Open").does("Opens it at the field that links it").icon(Icon::Open).show(ui) {
        asked = Some(Did::Open { beside: false });
    }
    let level = item.target.key().is_none().then_some("Only a tag opens beside this one");
    if MenuRow::new("tag-link-beside", "Open in a new tab").does("Keeps the tag in front too").icon(Icon::New).off(level).show(ui) {
        asked = Some(Did::Open { beside: true });
    }
    menu::rule(ui);
    if MenuRow::new("tag-link-path", "Copy path").does("Copies its class and its path").icon(Icon::Copy).show(ui) {
        asked = Some(Did::Path);
    }
    asked
}

/// Open what a row of the tag at `from` goes to, in a tab `beside` the
/// front one or a tab of its own. A level opens with the tag in front, but
/// from the scenario it is the level itself.
fn open(app: &mut App, from: &Address, target: &Target, beside: bool, actions: &mut Vec<Action>) {
    #[cfg(feature = "native")]
    if let (Target::Node(Address::Map(map)), Address::Tag { key, .. }) = (target, from)
        && key.group.0 != *b"scnr"
    {
        app.leave_home();
        app.frame.tab_open = TabOpen::Keep;
        actions.push(Action::OpenAsset { asset: from.to_string(), map: Some(map.clone()) });
        return;
    }
    #[cfg(not(feature = "native"))]
    if let Target::Node(Address::Map(map)) = target {
        let tag = Some(from).filter(|from| !matches!(from, Address::Tag { key, .. } if key.group.0 == *b"scnr"));
        if let Err(why) = app.open_in(map, tag) {
            app.error(why);
        }
        return;
    }
    // The open level's own tag, when it is one.
    let here = match target {
        _ if app.browsing().is_some() => None,
        Target::Disc { map, tag, .. } => app.loaded_map().is_some_and(|m| m.eq_ignore_ascii_case(map)).then_some(TagId(*tag)),
        Target::Node(Address::Tag { key, .. }) => tag_api::find_key(&app.tags, key),
        Target::Node(_) => None,
    };
    if let Some(id) = here {
        if beside {
            app.open_tag_beside(id);
            return;
        }
        app.pin_doc(Doc::Tag(id));
    }
    app.frame.tab_open = TabOpen::Keep;
    match target {
        Target::Disc { map, tag, field, .. } => {
            actions.push(Action::Disc(DiscAction::Open { map: map.clone(), tag: TagId(*tag), field: field.clone() }));
        }
        #[cfg(feature = "native")]
        Target::Node(Address::Map(map)) => actions.push(Action::SelectMap(map.clone())),
        // Through the one resolver of links (`App::go`), as every other is.
        Target::Node(a) => {
            let lens = if matches!(a, Address::Tag { .. }) { editor_lens(a) } else { "primary" };
            actions.push(Action::Go(Dest::Hop { address: a.clone(), lens: lens.to_owned() }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str, field: &str) -> Item {
        let key = TagKey::new(FourCC(*b"weap"), format!("objects\\{name}"));
        Item { name: name.to_owned(), fields: vec![field.to_owned()], target: Target::Disc { map: "a".into(), tag: name.len() as u32, key, field: None } }
    }

    fn group(id: &str, items: usize) -> Group {
        let items: Vec<Item> = (0..items).map(|n| tag(&"x".repeat(n + 1), "model")).collect();
        Group { id: id.to_owned(), words: id.to_owned(), icon: Icon::Weapon, count: items.len(), items }
    }

    #[test]
    fn a_tag_linked_through_several_fields_is_one_row() {
        let rows = merged(vec![tag("rifle", "parts[1]"), tag("rifle", "parts[5]"), tag("rifle", "parts[5]"), tag("cannon", "model")]);
        assert_eq!(rows.len(), 2);
        assert_eq!(joined(&rows[0].fields), "parts[1, 5]");
        assert_eq!(joined(&["model".into(), "attachments[0].type".into()]), "model, attachments[0].type");
    }

    /// A level is in the Index as its map and in the open level's links as its
    /// scenario, and its structure is often of the same name.
    #[test]
    fn a_level_is_one_row_however_it_uses_the_tag() {
        let data = serde_json::json!([{"edge": "in maps", "count": 5, "items": [
            {"address": "map:zanzibar"}, {"address": "map:Zanzibar"}, {"address": "map:lockout"}
        ]}]);
        let of = |group: &[u8; 4], tag: u32, field: &str| Item {
            name: "zanzibar".to_owned(),
            fields: vec![field.to_owned()],
            target: Target::Disc { map: "zanzibar".into(), tag, key: TagKey::new(FourCC(*group), "scenarios\\zanzibar"), field: None },
        };
        let own = vec![of(b"scnr", 1, "sounds[2]"), of(b"sbsp", 2, "background_sounds[0]"), tag("rifle", "model")];
        let used_by = groups(&TagDoc::default(), Side::UsedBy, data.as_array().unwrap(), Some(own));
        let levels = &used_by[0];
        assert_eq!((levels.id.as_str(), levels.count), ("in maps", 4), "two of its names are one level");
        assert_eq!(levels.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["zanzibar", "lockout"]);
        assert_eq!(levels.items[0].fields, ["sounds[2]"]);
        assert!(used_by[1..].iter().all(|g| g.id != "scnr"));

        let users = Links { used_by, ..Links::default() }.users(9);
        assert_eq!(users.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["zanzibar", "lockout", "rifle"]);
        assert!(users[0].does.contains("sounds[2]") && users[0].does.contains("background_sounds[0]"), "{}", users[0].does);
    }

    #[test]
    fn a_long_group_shows_a_few_until_it_is_asked_for_all() {
        let all = [group("weap", 11), group("vehi", 2)];
        let (none, whole) = (BTreeSet::new(), BTreeSet::from(["weap".to_owned()]));
        assert_eq!(tree(&all, &none, &none).len(), 1 + FEW + 1 + 1 + 2);
        assert!(matches!(tree(&all, &none, &none)[1 + FEW], Line::Rest(g) if g.id == "weap"));
        assert_eq!(tree(&all, &none, &whole).len(), 1 + 11 + 1 + 2);
        assert_eq!(tree(&all, &whole, &none).len(), 1 + 1 + 2);
    }

    #[test]
    fn the_index_gives_its_count_where_it_lists_fewer() {
        let data = serde_json::json!([
            {"edge": "in maps", "count": 3, "items": [{"address": "map:zanzibar"}]},
            {"edge": "uses", "count": 60, "items": []},
        ]);
        let (count, items) = indexed(data.as_array().unwrap(), "in maps");
        assert_eq!((count, items.len()), (3, 1));
        assert_eq!(items[0].name, "zanzibar");
        assert_eq!(indexed(data.as_array().unwrap(), "holds").0, 0);
    }
}
