//! The open documents (docs/apps/studio/frame.md, "Documents"): Home, the
//! level, its scripts and cinematics, the tool pages and every open
//! document, one tab each in `shell.tabs`' order. The one in front is the
//! page the body draws (`App::front_page`). Tabs that do not fit go into
//! the list at the strip's right end, which names every one.

use dear_imgui_rs::Ui;

use super::{Go, Shell, level_drag, row, tab_menu, tab_words as words};
use crate::app::shell::{LinkPage, Page};
use crate::app::split::Side;
use crate::app::{Action, App, Doc};
use crate::ui::kit::button::{self, Tool};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tabs::{self, DocTab, TabHit};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::tags::{class, preview};

/// The shared workspace tab beside any level HUD tabs (`app::menus`).
const MENUS: &str = "Menus and HUD";

/// One page of the strip.
struct Entry {
    page: Page,
    id: String,
    words: String,
    icon: Icon,
    /// How far the work the page shows is, 0 to 1.
    ring: Option<f32>,
    dirty: bool,
    /// The preview tab: the next tag opened takes it.
    preview: bool,
    tip: String,
}

/// The level's tip: the tab has its name, which is not its map file's.
fn level_tip(app: &App) -> String {
    let map = app.loaded_map();
    #[cfg(feature = "native")]
    let map = map.or_else(|| app.loaded_halo1());
    let file = map.map_or_else(String::new, |map| format!("Map file: {map}\n"));
    format!("The open level. {} closes it\n{file}", tab_menu::CLOSES_LEVEL).trim_end().to_owned()
}

/// Every page of the strip, in its order.
fn entries(app: &App) -> Vec<Entry> {
    let names = app.tab_names();
    app.menus_folded(app.strip_pages())
        .into_iter()
        .map(|page| {
            let (id, words, icon, tip) = match page {
                Page::Link(link) => (format!("page-{}", link.key()), app.page_title(page), link_icon(link), link_tip(link).to_owned()),
                Page::World => (format!("document-{:?}", Doc::Map), app.doc_title(Doc::Map), Icon::Level, level_tip(app)),
                Page::Scripts => ("document-scripts".to_owned(), "Level scripts".to_owned(), Icon::Script, "The level's HaloScript".to_owned()),
                Page::Cinematics => ("document-cinematics".to_owned(), "Cinematics".to_owned(), Icon::Film, "The level's shots, camera and timeline".to_owned()),
                Page::Sky => ("document-sky".to_owned(), app.page_title(Page::Sky), Icon::Sky, "What is in the level's sky, piece by piece".to_owned()),
                Page::Tag => ("page-tag".to_owned(), app.page_title(Page::Tag), Icon::Search, "From the Library. Open it in a tab to keep it".to_owned()),
                Page::Doc(doc) => {
                    let name = names.iter().find(|(d, _)| *d == doc).map_or_else(String::new, |(_, name)| name.clone());
                    let name = name.strip_prefix("* ").unwrap_or(&name).to_owned();
                    let preview = is_preview(app, doc);
                    let note = words::tab_note(app.tab_scope(doc).as_ref(), app.doc_dirty(doc), preview);
                    (format!("document-{doc:?}"), name, doc_icon(app, doc), note)
                }
            };
            let doc = document(page);
            if app.menus_tab(page) {
                // The menus and their words are one page, whichever
                // of them it is on.
                let dirty = app.menus_pages().into_iter().filter_map(document).any(|d| app.doc_dirty(d));
                return Entry { page, id, words: MENUS.to_owned(), icon: Icon::Picture, ring: None, dirty, preview: false, tip: format!("Every menu and HUD, and their words. It is on {words}") };
            }
            let words = app.hud_tab(page).unwrap_or(words);
            let dirty = doc.is_some_and(|d| app.doc_dirty(d)) || (page == Page::Link(LinkPage::Controls) && app.controls.dirty());
            Entry { page, id, words, icon, ring: ring(app, page), dirty, preview: app.frame.loose_page == Some(page) || doc.is_some_and(|d| is_preview(app, d)), tip }
        })
        .collect()
}

/// How far the work `page` shows is, for the ring on its tab.
fn ring(app: &App, page: Page) -> Option<f32> {
    #[cfg(feature = "native")]
    if page == Page::Link(LinkPage::GettingReady) {
        return app.reading().map(|reading| reading.share().unwrap_or(0.0));
    }
    let _ = (app, page);
    None
}

/// The document a tab holds: the level's for World.
fn document(page: Page) -> Option<Doc> {
    match page {
        Page::Doc(doc) => Some(doc),
        Page::World => Some(Doc::Map),
        _ => None,
    }
}

fn is_preview(app: &App, doc: Doc) -> bool {
    app.tabs().iter().any(|tab| tab.doc == doc && tab.preview)
}

/// Home stays in the document list and in the saved order. Only the
/// starting pages show its tab. Offsets into the full list still drive
/// moves and the overflow menu, even when the first tab is out of sight.
fn strip_start(page: Page) -> usize {
    match page {
        Page::Link(LinkPage::Home | LinkPage::Guide | LinkPage::Games | LinkPage::GettingReady) => 0,
        _ => 1,
    }
}

/// The tabs that fit in `room`, in their order: the first ones, and always
/// the one in `front`.
fn visible(widths: &[f32], front: Option<usize>, room: f32) -> Vec<usize> {
    let mut left = room - front.map_or(0.0, |f| widths[f]);
    let mut shown: Vec<usize> = Vec::new();
    for (i, w) in widths.iter().enumerate() {
        if Some(i) == front {
            shown.push(i);
        } else if left >= *w {
            left -= w;
            shown.push(i);
        } else {
            // A later, narrower tab does not jump the line.
            left = f32::NEG_INFINITY;
        }
    }
    shown
}

/// How tall the strip is: a gap, the tabs and the line under them.
pub(super) const HEIGHT: f32 = size::TAB + size::TAB_LINE;

/// What was done to a page's tab.
#[derive(Clone, Copy, Debug)]
pub(super) struct Asked {
    page: Page,
    preview: bool,
    did: Did,
}

#[derive(Clone, Copy, Debug)]
enum Did {
    Hit(TabHit),
    /// Put in this gap of the strip.
    Move(usize),
    /// Stood at a side of the document, the page in front beside it.
    Beside(Side),
    /// Shown with no other beside it.
    Alone,
    Rename,
}

impl Asked {
    /// The tab of `page` is pressed, by another part of the page.
    pub(super) fn show(page: Page) -> Self {
        Self { page, preview: false, did: Did::Hit(TabHit::Show) }
    }

    pub(super) fn beside(page: Page, side: Side) -> Self {
        Self { page, preview: false, did: Did::Beside(side) }
    }

    pub(super) fn alone(page: Page) -> Self {
        Self { page, preview: false, did: Did::Alone }
    }
}

/// The page whose tab is carried as `key`.
pub(super) fn carried(app: &App, key: &str) -> Option<Page> {
    entries(app).into_iter().find(|e| e.id == key).map(|e| e.page)
}

/// Draw the strip over `r`, [`HEIGHT`] tall, for a document with the
/// keyboard or without. What was done to a tab: [`answer`] does it, once
/// the page the tab may change is drawn.
pub(super) fn draw(ui: &Ui, shell: &mut Shell, app: &mut App, r: Area, focused: bool, actions: &mut Vec<Action>) -> Option<Asked> {
    let mut done = None;
    row(ui, "##document-tabs", r, || {
        let area = r.paint(t::WINDOW);
        let mut dock = Dock::new(ui, area);
        done = dock.top(size::TAB, |strip| draw_strip(ui, shell, app, strip, focused, actions)).flatten();
        dock.fill(|line| tabs::doc_line(ui, line.width(), focused));
        let (min, max) = area.corners();
        if let Some(open) = level_drag::land(ui, min, max) {
            level_drag::open(app, actions, open);
        }
    });
    done
}

fn draw_strip(ui: &Ui, shell: &mut Shell, app: &mut App, strip: Area, focused: bool, actions: &mut Vec<Action>) -> Option<Asked> {
    let mut dock = Dock::new(ui, strip);
    let overflow = dock.cut(Edge::Right, Len::Is(size::TOOL));
    let room = dock.rest();
    let mut entries = entries(app);
    let page = app.front_page();
    let start = strip_start(page);
    let front = entries.iter().position(|e| e.page == page || (page == Page::Doc(Doc::Map) && e.page == Page::World));
    let mut widths: Vec<f32> = entries[start..].iter().enumerate().map(|(i, e)| doc_tab(e, Some(start + i) == front, focused).width(ui)).collect();
    if widths.iter().sum::<f32>() > room.width() {
        widths.iter_mut().for_each(|w| *w = w.min(size::TAB_LIMIT));
    }
    let active = front.map(|i| i - start);
    if let Some(f) = active {
        widths[f] = widths[f].min(room.width());
    }
    let mut asked = None;
    if let Some(loose) = app.frame.loose_page.filter(|loose| *loose != page) {
        app.frame.loose_page = None;
        if let Some(i) = entries.iter().position(|e| e.page == loose) {
            asked = Some((i, Did::Hit(TabHit::Close)));
        }
    }
    let shown: Vec<_> = visible(&widths, active, room.width()).into_iter().map(|i| start + i).collect();
    shell.tab_name.take_if(|draft| !shown.iter().any(|&i| {
        let page = entries[i].page;
        page == draft.of.page && app.page_key(page) == draft.of.key
    }));
    let (min, max) = room.corners();
    let mut stops = vec![min[0]];
    let cells: Vec<_> = shown.iter().map(|&i| Len::Is(widths[i - start])).collect();
    for (&i, cell) in shown.iter().zip(room.columns(&cells, 0.0)) {
        let e = &entries[i];
        let (min, max) = cell.corners();
        stops.push(max[0]);
        cell.draw(ui, |cell| {
            if shell.tab_name.as_ref().is_some_and(|draft| draft.of.page == e.page) {
                name_field(ui, shell, app, e, cell);
                return;
            }
            let hit = doc_tab(e, Some(i) == front, focused)
                .show_in(ui, cell.width(), i - start, widths.len())
                .map(|(to, hit)| (to + start, hit));
            if hit == Some((i, TabHit::Rename)) {
                if let Some((target, name)) = tab_name(app, e.page) {
                    shell.tab_name = Some(Draft::new(target, &name));
                    crate::perf::keep_drawing("tab rename");
                }
            } else {
                asked = hit.map(|(to, hit)| (to, Did::Hit(hit))).or(asked);
            }
            if drag::linking() {
                let world = matches!(e.page, Page::World | Page::Doc(Doc::Map));
                let at = crate::ui::kit::touch::Touch { min, max, id: ui.get_id(&e.id).raw(), ..Default::default() };
                if world && Some(i) != front && drag::sprung(ui, &at) {
                    asked = Some((i, Did::Hit(TabHit::Show)));
                }
                let address = document(e.page).and_then(|doc| app.doc_asset(doc))
                    .filter(|address| address.starts_with("tag:"));
                if let Some(address) = address {
                    let target = crate::app::interact::Target::Tag(address);
                    actions.extend(crate::ui::interact::link_target(ui, app, min, max, target));
                } else {
                    let why = if world { "Hold here to open the level" } else { "This tab does not hold a tag" };
                    drag::link_target(ui, min, max, |_| Err(why.into()));
                }
            }
            if let Some(Doc::Tag(id)) = document(e.page)
                && let Some(tag) = app.tags.tag(id)
            {
                // A tag's own card, which takes the plain tip's place, goes
                // on the whole tab.
                cell.draw(ui, |cell| {
                    ui.dummy(cell.size());
                    preview::offer(ui, &::tags::repo::TagKey::new(tag.group, &tag.name), &e.tip);
                });
            }
            let list = format!("##{}-menu", e.id);
            if hit == Some((i, TabHit::Menu)) {
                popup_anchor::open_popup_from(ui, &list, popup_anchor::Rect { min, max });
            }
            if let Some(_menu) = menu::popup(ui, &list)
                && let Some(did) = menu_rows(ui, shell, app, &entries, i, actions)
            {
                asked = Some((i, did));
            }
        });
    }
    // The gap after the nth tab in sight, among them all.
    let gap = |n: usize| n.checked_sub(1).map_or(start, |n| shown[n] + 1);
    let first = entries.iter().filter(|e| e.page.stays_first()).count();
    let landed = drag::land_along(ui, min, max, &stops, |c, n| {
        matches!(&c.what, Cargo::Entry { of, .. } if of == tabs::TAB).then(|| {
            if gap(n) < first { Err("Home and the level stay first".to_owned()) } else { Ok("Put it here".to_owned()) }
        })
    });
    if let Some((n, carried)) = landed
        && let Cargo::Entry { key, .. } = carried.what
        && let Some(i) = entries.iter().position(|e| e.id == key)
    {
        asked = Some((i, Did::Move(gap(n))));
    }
    let side = size::TAB.min(overflow.width()).min(overflow.height());
    overflow.stick(Stick::TopRight, [side; 2]).draw(ui, |_| {
        let open = Tool::new("document-overflow", Icon::Down, "Open documents", "Lists every tab").side(side).show(ui);
        button::fly_out(ui, "document-list", open, || {
            for (i, e) in entries.iter().enumerate() {
                let words = if e.dirty { format!("{}*", e.words) } else { e.words.clone() };
                if MenuRow::new(&e.id, &words).does(&e.tip).icon(e.icon).mark(Some(i) == front).show(ui) {
                    asked = Some((i, Did::Hit(TabHit::Show)));
                }
            }
        });
    });
    asked.map(|(i, did)| Asked { page: entries[i].page, preview: entries[i].preview, did })
}

fn doc_tab(e: &Entry, on: bool, focused: bool) -> DocTab<'_> {
    let pinned = close_from_strip(e.page).is_some().then_some(!e.preview);
    DocTab { id: &e.id, words: &e.words, icon: Some(e.icon), ring: e.ring, on, focused, dirty: e.dirty, pinned, closes: close_from_strip(e.page).is_some(), moves: !e.page.stays_first(), tip: &e.tip }
}

/// The page and the document identity a name draft belongs to. A package
/// may replace another package in the same tab.
#[derive(Clone, Debug)]
pub(super) struct NameTarget {
    page: Page,
    key: String,
}

pub(super) type Name = Draft<NameTarget>;

fn tab_name(app: &App, page: Page) -> Option<(NameTarget, String)> {
    let name = match page {
        Page::Doc(Doc::Package) => {
            let package = &app.package_document;
            let read = package.read.as_ref()?;
            if read["editable"] != true || package.id()? == crate::app::patch_store::SCRATCH {
                return None;
            }
            package.name()?.to_owned()
        }
        Page::Doc(Doc::Material(id)) => app.shader_graphs.get(id).ok()?.title(),
        Page::Doc(doc @ Doc::SourceAsset(_)) => {
            let own = app.own_picture(doc)?;
            own.tag.split_once(':')?.1.rsplit('\\').next()?.to_owned()
        }
        _ => return None,
    };
    Some((NameTarget { page, key: app.page_key(page) }, name))
}

fn name_field(ui: &Ui, shell: &mut Shell, app: &mut App, e: &Entry, area: Area) {
    let Some(draft) = shell.tab_name.as_mut() else { return };
    let id = format!("{}-name", e.id);
    let tip = Tip::new("Document name", "Return keeps it. Escape puts it back").key(Bound::Own("Return"));
    let field = area.stick(Stick::Centre, [area.width(), size::field()]);
    let finished = field.draw(ui, |field| {
        draft.show_checked(ui, TextField::new(&id, tip, "A name", field.width()), |name| rename_tab(app, e.page, name))
    }).flatten();
    if finished.is_some() {
        shell.tab_name = None;
    }
}

fn rename_tab(app: &mut App, page: Page, name: &str) -> Result<(), String> {
    match page {
        Page::Doc(Doc::Package) => app.rename_package_document(name),
        Page::Doc(Doc::Material(graph)) => app.shader_graphs.edit(graph, &[shader_edit::graph::Op::Rename { name: name.into() }], None).map(drop),
        Page::Doc(doc @ Doc::SourceAsset(_)) => {
            let said = app.own_picture_rename(doc, name)?;
            if !said.is_empty() {
                app.info(said);
            }
            Ok(())
        }
        _ => Err("This document keeps its name".into()),
    }
}

/// The right-click menu of the `i`th tab: what it asks of the strip.
fn menu_rows(ui: &Ui, shell: &Shell, app: &mut App, entries: &[Entry], i: usize, actions: &mut Vec<Action>) -> Option<Did> {
    let e = &entries[i];
    let closes = close_from_strip(e.page).is_some();
    let close = match document(e.page) {
        Some(doc) => tab_menu::draw(ui, app, doc, closes, e.preview, actions),
        None => {
            let why = (!closes).then_some("It stays open");
            MenuRow::new("close", "Close").does("Closes the tab").icon(Icon::Close).off(why).show(ui)
        }
    };
    menu::rule(ui);
    let stays = e.page.stays_first().then_some("Home and the level stay first");
    let first = i == 0 || entries[i - 1].page.stays_first();
    let last = i + 1 == entries.len();
    let left = MenuRow::new("move-left", "Move left").does("Puts it before the tab at its left").off(stays.or(first.then_some("It is the first"))).show(ui);
    let right = MenuRow::new("move-right", "Move right").does("Puts it after the tab at its right").off(stays.or(last.then_some("It is the last"))).show(ui);
    let mut did = match (close, left, right) {
        (true, ..) => Some(Did::Hit(TabHit::Close)),
        (_, true, _) => Some(Did::Move(i - 1)),
        (.., true) => Some(Did::Move(i + 2)),
        _ => None,
    };
    if tab_name(app, e.page).is_some()
        && MenuRow::new("rename", "Rename").icon(Icon::Label).does("Changes the document name").key(Bound::Own("F2")).show(ui)
    {
        did = Some(Did::Rename);
    }
    menu::rule(ui);
    for (side, id, words, does) in [
        (Side::Left, "beside-left", "Show at the left", "Stands it at the left of the document, the page in front beside it"),
        (Side::Right, "beside-right", "Show at the right", "Stands it at the right of the document, the page in front beside it"),
        (Side::Top, "beside-top", "Show at the top", "Stands it over the document, the page in front under it"),
        (Side::Foot, "beside-foot", "Show at the bottom", "Stands it under the document, the page in front over it"),
    ] {
        let off = shell.split_off(app, e.page, side).err();
        if MenuRow::new(id, words).does(does).off(off.as_deref()).show(ui) {
            did = Some(Did::Beside(side));
        }
    }
    let alone = app.split().is_none().then_some("No two documents are shown");
    if MenuRow::new("beside-none", "Show alone").does("Gives it all the room. The other stays open in its tab").off(alone).show(ui) {
        did = Some(Did::Alone);
    }
    did
}

/// Do what was done to a tab while the frame drew.
pub(in crate::ui) fn answer(shell: &mut Shell, app: &mut App, actions: &mut Vec<Action>) {
    let Some(asked) = shell.tab.take() else { return };
    let hit = match asked.did {
        Did::Hit(hit) => hit,
        Did::Move(slot) => {
            // A tab may stand for more than one page.
            let all = app.strip_pages();
            let next = app.menus_folded(all.clone()).get(slot).and_then(|page| all.iter().position(|p| p == page));
            return app.move_tab(asked.page, next.unwrap_or(all.len()));
        }
        Did::Beside(side) => {
            if let Err(why) = app.split_beside(asked.page, side) {
                app.error(why);
            }
            return;
        }
        Did::Rename => {
            if let Some((target, name)) = tab_name(app, asked.page) {
                shell.tab_name = Some(Draft::new(target, &name));
                crate::perf::keep_drawing("tab rename");
            }
            return;
        }
        Did::Alone => {
            app.split_end();
            if asked.page == app.front_page() {
                return;
            }
            TabHit::Show
        }
    };
    match (hit, asked.page) {
        (TabHit::Show, Page::Doc(doc)) => actions.push(Action::FocusDoc(doc)),
        // The rest open by key, through the one resolver (`App::open_page`)
        // `shell.open` and the keys use.
        (TabHit::Show, Page::Tag) => {}
        (TabHit::Show, page) => {
            let key = app.page_key(page);
            if let Err(why) = app.open_page(&key) {
                app.error(why);
            }
        }
        (TabHit::Close, page) => {
            let all = if app.menus_tab(page) { app.menus_pages() } else { vec![page] };
            for page in all {
                match close_from_strip(page) {
                    // Its editor asks about unsaved edits first.
                    Some(StripClose::Doc(doc)) => actions.push(Action::CloseDoc(doc)),
                    Some(StripClose::Link(link)) => app.close_link_page(link),
                    Some(StripClose::Level(page)) => app.close_level_page(page),
                    None => {}
                }
            }
        }
        (TabHit::Pin, Page::World | Page::Doc(Doc::Map)) => app.info("The level stays open until you close it"),
        (TabHit::Pin, Page::Doc(doc)) => actions.push(Action::PinDoc(doc, asked.preview)),
        // Unpinned, a page goes when another takes the front (`draw`).
        (TabHit::Pin, page) => app.frame.loose_page = (!asked.preview).then_some(page),
        (TabHit::Fill, _) => shell.go(Go::Fold),
        (TabHit::Menu | TabHit::Rename, _) => {}
    }
}

/// What closing a page from the strip does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripClose {
    Doc(Doc),
    Link(LinkPage),
    /// The level's scripts or its cinematics.
    Level(Page),
}

/// The close the strip offers on `page`, if any: Home stays. The level's
/// closes the level as File > Close level does, asking about its edits.
fn close_from_strip(page: Page) -> Option<StripClose> {
    match page {
        Page::World | Page::Doc(Doc::Map) => Some(StripClose::Doc(Doc::Map)),
        Page::Doc(doc) => Some(StripClose::Doc(doc)),
        Page::Link(link) => link.close_off().is_none().then_some(StripClose::Link(link)),
        Page::Scripts | Page::Cinematics | Page::Sky => Some(StripClose::Level(page)),
        Page::Tag => None,
    }
}

fn doc_icon(app: &App, doc: Doc) -> Icon {
    match doc {
        Doc::Map => Icon::Level,
        Doc::Playlists | Doc::Campaigns => Icon::Flag,
        Doc::Skulls => Icon::Skull,
        Doc::Ui | Doc::Hud => Icon::Picture,
        Doc::Rules | Doc::GameContent => Icon::Script,
        Doc::Voice => Icon::Mic,
        Doc::Sound(_) => Icon::Sound,
        Doc::Asset(_) => Icon::Crate,
        Doc::SourceAsset(_) if app.own_picture(doc).is_some() => Icon::Picture,
        Doc::SourceAsset(_) if app.camera_track_tab(doc).is_some() => Icon::Camera,
        Doc::Forge | Doc::SourceAsset(_) => Icon::Crate,
        Doc::Material(_) => Icon::Paint,
        Doc::Package => Icon::Package,
        Doc::Tag(id) => app.tags.tag(id).map_or(Icon::Warning, |t| class::icon(t.group)),
    }
}

pub(in crate::ui) fn link_icon(link: LinkPage) -> Icon {
    match link {
        LinkPage::Home => Icon::Home,
        LinkPage::GettingReady => Icon::Disc,
        LinkPage::Vr => Icon::Steer,
        LinkPage::Session | LinkPage::Rendering | LinkPage::Objects => Icon::Controller,
        LinkPage::NewPicture => Icon::Picture,
        LinkPage::Profiler => Icon::Profile,
        LinkPage::Devices => Icon::Device,
        LinkPage::Guide => Icon::Help,
        LinkPage::Games => Icon::Disc,
        LinkPage::Pose => Icon::Players,
        LinkPage::Mocap => Icon::Record,
        LinkPage::ShortFilm => Icon::Film,
        LinkPage::Extract => Icon::FolderOpen,
        LinkPage::Films => Icon::Film,
        LinkPage::Strings | LinkPage::Fonts => Icon::Text,
        LinkPage::Controls => Icon::Controller,
        LinkPage::Make => Icon::Star,
        LinkPage::History => Icon::Clock,
        LinkPage::Shortcuts => Icon::Key,
        LinkPage::Training => Icon::Bot,
        LinkPage::Settings => Icon::Settings,
        LinkPage::Kit => Icon::Building,
        LinkPage::GenerateLightmaps => Icon::Light,
    }
}

/// What a link page is for.
fn link_tip(link: LinkPage) -> &'static str {
    match link {
        LinkPage::Home => "Where you were, the ways in and what needs you",
        LinkPage::GettingReady => "How much of the disc is read. Closing this does not stop it",
        LinkPage::Guide => "The first steps, what can be made, and how each editor works",
        LinkPage::Vr => "Poses and the headset view of the running game",
        LinkPage::Session | LinkPage::Rendering | LinkPage::Objects => "The running game's level, objects, passes, timing and memory",
        LinkPage::Profiler => "The running game's frame times, what took them, and recordings",
        LinkPage::Devices => "Plays the game on your phone, Apple TV, Quest or Xbox, and follows it there",
        LinkPage::Games => "Your discs and folders of maps, and what opens from them",
        LinkPage::Pose => "Poses a character's bones and face",
        LinkPage::Mocap => "Films you, and a character does what you did",
        LinkPage::ShortFilm => "People, props, what they say, the cameras, and a video of it",
        LinkPage::Extract => "Writes tags out as glb, wav, png and json files",
        LinkPage::Films => "This machine's films and screenshots",
        LinkPage::Strings => "The string tables",
        LinkPage::Fonts => "The fonts the menus and the HUD draw with",
        LinkPage::Controls => "Edit menu cursors, headset pointers and controller prompts",
        LinkPage::Make => "Pictures like one of the game's, and pictures and sounds from code",
        LinkPage::History => "Everything that was done, before and after, and the way back to it",
        LinkPage::Shortcuts => "Every key, from the one shortcut table",
        LinkPage::Training => "Trains bots, plays test matches, and searches for superbounces",
        LinkPage::Settings => "Theme, notifications and assistant settings",
        LinkPage::Kit => "Every part of the window in every state",
        LinkPage::NewPicture => "Begins a picture: painted, brought in or made, and kept in a package",
        LinkPage::GenerateLightmaps => "Bakes levels' light and follows the queue",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tab but Home's closes, the level's as File > Close level does
    /// (docs/apps/studio/frame.md, "Documents").
    #[test]
    fn the_strip_closes_every_tab_but_home() {
        for level in [Page::World, Page::Doc(Doc::Map)] {
            assert_eq!(close_from_strip(level), Some(StripClose::Doc(Doc::Map)));
        }
        assert_eq!(close_from_strip(Page::Tag), None);
        for own in [Page::Scripts, Page::Cinematics, Page::Sky] {
            assert_eq!(close_from_strip(own), Some(StripClose::Level(own)));
        }
        assert_eq!(close_from_strip(Page::Doc(Doc::Playlists)), Some(StripClose::Doc(Doc::Playlists)));
        for link in LinkPage::ALL {
            let expected = (link != LinkPage::Home).then_some(StripClose::Link(link));
            assert_eq!(close_from_strip(Page::Link(link)), expected);
            assert!(!link_tip(link).is_empty() && link_tip(link) != link.title());
        }
    }

    #[test]
    fn the_tab_in_front_is_always_in_view_and_the_order_holds() {
        let widths = [100.0, 100.0, 100.0, 40.0, 100.0];
        assert_eq!(visible(&widths, Some(0), 500.0), [0, 1, 2, 3, 4]);
        assert_eq!(visible(&widths, Some(4), 250.0), [0, 4], "the narrow fourth does not jump the line");
        assert_eq!(visible(&widths, Some(4), 90.0), [4], "in front even with no room");
        assert_eq!(visible(&widths, None, 210.0), [0, 1]);
        for room in 0..600 {
            let shown = visible(&widths, Some(2), room as f32);
            assert!(shown.contains(&2) && shown.windows(2).all(|p| p[0] < p[1]));
            if room >= 100 {
                assert!(shown.iter().map(|&i| widths[i]).sum::<f32>() <= room as f32);
            }
        }
    }

    #[test]
    fn a_tab_is_put_where_it_is_dropped_and_a_new_one_goes_last() {
        use crate::app::shell::page::{arranged, moved};
        let link = Page::Link;
        let strip = vec![link(LinkPage::Home), Page::World, link(LinkPage::Fonts), Page::Doc(Doc::Skulls), Page::Doc(Doc::Rules)];
        let order = moved(strip.clone(), Page::Doc(Doc::Rules), 2);
        assert_eq!(order[1..], [Page::World, Page::Doc(Doc::Rules), link(LinkPage::Fonts), Page::Doc(Doc::Skulls)]);
        assert_eq!(moved(strip.clone(), link(LinkPage::Fonts), 4)[2..], [Page::Doc(Doc::Skulls), link(LinkPage::Fonts), Page::Doc(Doc::Rules)]);
        assert_eq!(moved(strip.clone(), link(LinkPage::Fonts), 0), strip, "nothing goes before the level");
        assert_eq!(moved(strip.clone(), Page::World, 5), strip, "and it stays");
        let mut opened = strip.clone();
        opened.insert(3, link(LinkPage::Films));
        assert_eq!(arranged(opened, &order)[2..], [Page::Doc(Doc::Rules), link(LinkPage::Fonts), Page::Doc(Doc::Skulls), link(LinkPage::Films)]);
        assert_eq!(arranged(strip.clone(), &[]), strip);
    }

    #[test]
    fn a_drag_along_the_strip_moves_a_tab() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("skulls").unwrap();
        app.open_page("campaigns").unwrap();
        let mut step = |app: &mut App, step: Step| h.step(app, &step).unwrap();
        step(&mut app, Step::Wait(4));
        let home = Page::Link(LinkPage::Home);
        let docs = [Page::Doc(Doc::Skulls), Page::Doc(Doc::Campaigns)];
        assert_eq!(app.strip_pages(), [home, docs[0], docs[1]]);
        let (skulls, campaigns) = ("##document-tabs>###document-Skulls", "##document-tabs>###document-Campaigns");
        for s in [Step::Hover(skulls.into()), Step::Down, Step::Move(campaigns.into()), Step::Up, Step::Wait(3)] {
            step(&mut app, s);
        }
        // Dropped over the middle of the other: one gap or the other of it.
        step(&mut app, Step::Click(skulls.into(), Button::Right));
        step(&mut app, Step::Wait(3));
        let to = if app.strip_pages()[1] == docs[0] { "###menu-move-right" } else { "###menu-move-left" };
        let before = app.strip_pages();
        step(&mut app, Step::Click(to.into(), Button::Left));
        step(&mut app, Step::Wait(3));
        assert_eq!(app.strip_pages(), [before[0], before[2], before[1]], "the menu does it without the mouse");
    }

    #[test]
    fn only_the_starting_pages_keep_home_in_the_drawn_strip() {
        for page in [LinkPage::Home, LinkPage::Guide, LinkPage::Games, LinkPage::GettingReady] {
            assert_eq!(strip_start(Page::Link(page)), 0);
        }
        for page in [Page::World, Page::Tag, Page::Doc(Doc::Rules), Page::Link(LinkPage::Settings), Page::Link(LinkPage::Shortcuts)] {
            assert_eq!(strip_start(page), 1);
        }
    }

    #[test]
    fn home_is_first_and_in_front_with_nothing_open() {
        let app = App::new();
        let entries = entries(&app);
        assert_eq!(entries[0].page, Page::Link(LinkPage::Home));
        assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
        assert!(entries.iter().all(|e| !e.words.is_empty() && !e.tip.is_empty()));
    }
}
