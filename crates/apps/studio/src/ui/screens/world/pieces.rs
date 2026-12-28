//! The pieces Place can put down, as the Library pane lists them
//! (docs/apps/studio/level-palettes.md): the level's palettes off the
//! owner's disc, the favourites and the last placed, and the new entries
//! that need no tag. Each is shown by its picture. A press takes one in hand;
//! a drag carries it. The structures of the player's own pack are among them
//! ([`super::structures`]).

use std::collections::BTreeSet;

use dear_imgui_rs::TextureId;
use level_palettes::{Entry, Filter, Kind, Palette, Place as Spot, Source, Within};

use crate::app::world_tool::{self, WorldTool};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{Card, PICTURE_ROW, PLACE};
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::words;
use crate::ui::screens::parts::inset;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;
use crate::viewport::tools::PLACEABLE;

/// A palette shows this many until it is asked for the rest.
pub(super) const FEW: usize = 60;

/// What the list keeps between frames (`Studio::pieces`).
#[derive(Default)]
pub(in crate::ui) struct Pieces {
    /// Limit disc pieces, including favourites and recent entries, to the current source map.
    pub(in crate::ui) this_level: bool,
    palette: Option<&'static str>,
    list: bool,
    alphabetical: bool,
    pub(super) structures: super::structures::Shelf,
    pub(super) open: BTreeSet<&'static str>,
    pub(super) whole: BTreeSet<&'static str>,
    /// Why the disc was not read, until it is tried again.
    why: Option<String>,
    /// What the last search found: the text and map, how many entries there were,
    /// and which of them each palette has.
    found: Option<(Filter, usize, Vec<Vec<usize>>)>,
    /// What the last search found of Halo 1 or Halo 3.
    pub(super) other: Option<super::other_games::Found>,
    /// The turn of the pictures' store that was uploaded.
    pub(super) turn: u32,
}

/// Before the key of an uploaded picture.
const PICTURES: &str = "piece:";

/// What a press on a piece, or its menu, asks.
enum Did {
    Take(String),
    Star(String, bool),
}

/// Each palette's icon.
fn icon(palette: Palette) -> Icon {
    match palette {
        Palette::Rocks => Icon::Rock,
        Palette::Plants | Palette::Cover => Icon::Scenery,
        Palette::Animals => Icon::Creature,
        Palette::Vehicles => Icon::Vehicle,
        Palette::Weapons => Icon::Weapon,
        Palette::Lights => Icon::Light,
        Palette::Game => Icon::Flag,
        Palette::Decals => Icon::Decal,
        Palette::Human | Palette::Covenant | Palette::Forerunner | Palette::Flood | Palette::Wreckage => Icon::Crate,
    }
}

/// The icon of `entry`'s palette.
pub(super) fn icon_of(entry: &Entry) -> Icon {
    match entry.place {
        Spot::Palette(palette) => icon(palette),
        _ => Icon::Crate,
    }
}

/// The picture of piece `id`, once it is drawn.
pub(super) fn picture(cx: &mut Cx<'_, '_>, id: &str) -> Option<TextureId> {
    let picture = cx.app.object_picture(id);
    let turn = cx.app.object_thumbnails.turn();
    if std::mem::replace(&mut cx.studio.pieces.turn, turn) != turn {
        cx.studio.map_list.forget(cx.gpu, PICTURES);
    }
    if cx.app.object_thumbnails.waiting() {
        crate::perf::keep_drawing("piece pictures");
    }
    cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{id}"), &picture?)
}

/// What a tip says of `entry`: its tag, or what a level's own thing is, how
/// large it is and the maps it is in.
pub(super) fn does(entry: &Entry) -> String {
    let path = match &entry.source {
        Source::Tag { path, .. } => path.as_str(),
        Source::Level(_) => entry.why.as_str(),
    };
    let size = entry.extents.map_or_else(String::new, |[x, y, z]| format!(" {x:.1} \u{d7} {y:.1} \u{d7} {z:.1} units."));
    format!("{path}.{size} In {}", entry.maps.join(", "))
}

/// Why `entry` cannot be put down, if it cannot.
fn off(entry: &Entry) -> Option<&'static str> {
    match (&entry.source, entry.kind) {
        (_, Kind::Decorator) => Some("It is painted over the ground: use Paint"),
        (Source::Level(_), _) => Some("It is part of another level's ground, which Place cannot bring over"),
        _ => None,
    }
}

/// The palettes and the selected palette's pictures or list.
pub(in crate::ui) fn draw(cx: &mut Cx<'_, '_>, find: &str) {
    let find = find.trim();
    let mut state = std::mem::take(&mut cx.studio.pieces);
    // The rows' pictures keep it in the studio's.
    cx.studio.pieces.turn = state.turn;
    let mut did = Vec::new();
    if cx.app.world.browse_structures || cx.app.structure_shelf.picked.is_some() {
        super::structures::draw(cx, &mut state.structures, find, true);
    } else if cx.app.palettes.known().is_none() {
        plain(cx, &mut state, find, &mut did);
        super::structures::draw(cx, &mut state.structures, find, false);
        waiting(cx, &mut state);
    } else {
        palettes(cx, &mut state, find, &mut did);
    }
    state.turn = cx.studio.pieces.turn;
    cx.studio.pieces = state;
    for asked in did {
        match asked {
            Did::Take(piece) => match cx.app.take_world_tool(WorldTool::Place) {
                Ok(()) => {
                    cx.app.structure_shelf.picked = None;
                    cx.app.world.piece = Some(piece);
                }
                Err(why) => cx.app.info(why),
            },
            Did::Star(id, on) => {
                if let Err(why) = cx.app.palette_favour(&id, on) {
                    cx.app.info(why);
                }
            }
        }
    }
}

/// The disc is being read, or could not be.
fn waiting(cx: &mut Cx<'_, '_>, state: &mut Pieces) {
    let ui = cx.ui;
    let w = cx.room[0];
    if state.why.is_none() {
        match cx.app.palettes_stand() {
            Ok((_, reading)) => {
                let reading = reading.unwrap_or_default();
                let words = match reading.of {
                    0 => "Reading the pieces off the disc".to_owned(),
                    of => format!("Reading the pieces off the disc: {} of {of} maps", reading.done),
                };
                feedback::message(ui, feedback::Level::Info, &words, w);
                let done = (reading.of > 0).then(|| reading.done as f32 / reading.of as f32);
                feedback::progress(ui, w, done);
                crate::perf::keep_drawing("palettes");
                return;
            }
            Err(why) => state.why = Some(why),
        }
    }
    let why = state.why.as_deref().unwrap_or_default();
    let room = [w, 5.0 * size::ROW + size::BUTTON + space::WORD];
    if feedback::empty(ui, "pieces-broken", Icon::Warning, "The disc's pieces are not here", why, Some(("Try again", "Reads the disc again")), room) {
        state.why = None;
    }
}

/// A group's row. Whether its rows follow.
pub(super) fn group(cx: &Cx<'_, '_>, state: &mut Pieces, key: &'static str, words: &str, icon: Icon, count: usize, finding: bool) -> bool {
    if count == 0 && finding {
        return false;
    }
    let open = count > 0 && (finding || state.open.contains(key));
    let note = if count == 0 { "none".to_owned() } else { crate::ui::kit::words::thousands(count) };
    let hit = Row::new(key, words).icon(icon).note(&note).tree(0, (count > 0).then_some(open)).dim(count == 0).show(cx.ui);
    if count > 0 && !finding && (hit.clicked || hit.fold.is_some()) {
        if hit.fold.unwrap_or(!open) {
            state.open.insert(key);
        } else {
            state.open.remove(key);
        }
    }
    open
}

/// The new entries that need no tag of their own.
fn plain(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str, did: &mut Vec<Did>) {
    let fits = |words: &str| words.to_lowercase().contains(&find.to_lowercase());
    let kinds: Vec<_> = PLACEABLE.into_iter().filter(|(_, words)| fits(words)).collect();
    if !group(cx, state, "new-entries", "New entries", Icon::New, kinds.len(), !find.is_empty()) {
        return;
    }
    for (kind, words) in kinds {
        let piece = world_tool::block_piece(kind);
        let on = cx.app.world.piece.as_deref() == Some(piece.as_str());
        let refused = cx.app.session.add_refusal(kind);
        let hit =
            Row::new(&piece, words).icon(Icon::Add).tree(1, None).selected(on, cx.focused).off(refused).does("Each press in the picture puts a new one down").show(cx.ui);
        if hit.clicked {
            did.push(Did::Take(piece));
        }
    }
}

fn palettes(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str, did: &mut Vec<Did>) {
    let Some(catalogue) = cx.app.palettes.held() else { return };
    let entries = &catalogue.entries;
    let map = if state.this_level { cx.app.session.map_name() } else { None };
    let fresh = state.found.as_ref().is_none_or(|(filter, count, _)| {
        filter.text != find || filter.map.as_deref() != map || *count != entries.len()
    });
    if fresh {
        let filter = Filter { within: Within::Palettes, map: map.map(str::to_owned), text: find.to_owned(), ..Filter::default() };
        let mut found = vec![Vec::new(); Palette::ALL.len()];
        for (n, entry) in entries.iter().enumerate().filter(|(_, e)| filter.takes(e)) {
            if let Spot::Palette(palette) = entry.place
                && let Some(at) = Palette::ALL.iter().position(|p| *p == palette)
            {
                found[at].push(n);
            }
        }
        state.found = Some((filter, entries.len(), found));
    }
    let Some((query, count, found)) = state.found.take() else { return };
    let finding = !find.is_empty();
    let mut groups = Vec::new();
    if !finding {
        let shelf = cx.app.palettes.shelf();
        for (key, title, icon, ids) in [
            ("pieces-favourites", "Favourites", Icon::Star, &shelf.favourites),
            ("pieces-recent", "Placed last", Icon::Clock, &shelf.recent),
        ] {
            let entries = ids.iter().filter_map(|id| catalogue.get(id))
                .filter(|entry| map.is_none_or(|map| entry.maps.iter().any(|name| name.eq_ignore_ascii_case(map))))
                .collect();
            groups.push(PaletteRow { key, title, icon, entries });
        }
    }
    for (palette, hits) in Palette::ALL.into_iter().zip(&found).filter(|(_, hits)| !hits.is_empty()) {
        groups.push(PaletteRow {
            key: palette.key(),
            title: palette.title(),
            icon: icon(palette),
            entries: hits.iter().map(|n| &entries[*n]).collect(),
        });
    }
    state.found = Some((query, count, found));
    let active = state.palette.and_then(|key| groups.iter().position(|g| g.key == key && !g.entries.is_empty()))
        .or_else(|| groups.iter().position(|g| g.key == Palette::Rocks.key()))
        .or_else(|| groups.iter().position(|g| !g.entries.is_empty()));
    let ui = cx.ui;
    let mut picked = active;
    inset(ui, Pad::sides(0.0, space::GROUP), |_| {
        for (i, group) in groups.iter().enumerate() {
            let count = words::thousands(group.entries.len());
            let hit = Row::new(group.key, group.title).icon(group.icon).note(&count).tree(0, None)
                .selected(active == Some(i), cx.focused).dim(group.entries.is_empty()).does("Show these pieces below").show(ui);
            if (hit.clicked || hit.opened) && !group.entries.is_empty() {
                state.palette = Some(group.key);
                picked = Some(i);
            }
        }
        // Keep the entries without a tag and the owner's packs available alongside the disc.
        plain(cx, state, find, did);
        super::structures::draw(cx, &mut state.structures, find, false);
    });
    if let Some(i) = picked {
        let group = &mut groups[i];
        palette_bar(cx, state, group.title);
        if state.alphabetical {
            group.entries.sort_by(|a, b| a.own_name().cmp(b.own_name()));
        }
        let whole = group.entries.len() <= FEW || state.whole.contains(group.key);
        let visible = if whole { &group.entries[..] } else { &group.entries[..FEW] };
        if state.list {
            for entry in visible {
                row(cx, entry, &catalogue.from(entry), group.key, did, None);
            }
        } else {
            // The scroll child reserves its own trailing edge. Keep room for
            // both photographs when its scrollbar appears at the default width.
            inset(ui, Pad { right: 0.0, ..Pad::all(space::EDGE) }, |width| {
                layout::flow(ui, width, [space::EDGE; 2], &vec![PLACE; visible.len()], |n, cell| {
                    let entry = visible[n];
                    row(cx, entry, &catalogue.from(entry), group.key, did, Some(cell.size()));
                });
            });
        }
        let all = format!("Show all {}", words::thousands(group.entries.len()));
        if !whole && Row::new(&format!("{}-all", group.key), &all).tree(1, None).dim(true).does("Shows the rest of them here").show(ui).clicked {
            state.whole.insert(group.key);
        }
    } else if finding {
        feedback::empty(ui, "pieces-none", Icon::Search, "No piece by that name", "Try what it is made of, or its tag", None, [ui.content_region_avail()[0], 5.0 * size::ROW]);
    }
}

struct PaletteRow<'a> {
    key: &'static str,
    title: &'static str,
    icon: Icon,
    entries: Vec<&'a Entry>,
}

fn palette_bar(cx: &Cx<'_, '_>, state: &mut Pieces, title: &str) {
    let ui = cx.ui;
    let tools = 3.0 * size::TOOL;
    bar::pane_bar(ui, "pieces-display", ui.content_region_avail()[0], tools, |end, w| match end {
        bar::End::Left => layout::column_wide(ui, w, |col| {
            col.inset(Pad { left: space::EDGE - bar::PANE_INSET, ..Pad::default() }, |label| {
                label.put(|w| bar::centred(ui, ui.text_line_height(), || words::body(ui, words::fit(ui, title, w))));
            });
        }),
        bar::End::Right => {
            if Tool::new("pieces-sort", Icon::Sort, "Sort by name", "Switch between alphabetical and palette order")
                .switch(state.alphabetical).show(ui)
            {
                state.alphabetical = !state.alphabetical;
            }
            bar::next(ui);
            if Tool::new("pieces-grid", Icon::Grid, "Pictures", "Show the pieces as picture cards").switch(!state.list).show(ui) {
                state.list = false;
            }
            bar::next(ui);
            if Tool::new("pieces-list", Icon::List, "List", "Show one piece on each row").switch(state.list).show(ui) {
                state.list = true;
            }
        }
    });
}

/// One piece, in the group `of`, from the level `from`.
fn row(cx: &mut Cx<'_, '_>, entry: &Entry, from: &str, of: &str, did: &mut Vec<Did>, tile: Option<[f32; 2]>) {
    let ui = cx.ui;
    let id = entry.id();
    let room = tile.unwrap_or([ui.content_region_avail()[0], PICTURE_ROW]);
    let shown = ui.is_rect_visible(room);
    let picture = if shown { picture(cx, &id) } else { None };
    let kept = cx.app.palettes.shelf().is_favourite(&id);
    let does = format!("{}. Right click to keep it as a favourite", does(entry));
    let (line, icon, off) = (format!("{of}-{id}"), icon_of(entry), off(entry));
    let selected = cx.app.world.piece.as_deref() == Some(id.as_str());
    let card = Card { id: &line, tip: Tip::new(entry.own_name(), &does), note: from, picture, icon, selected, off };
    let hit = if tile.is_some() { card.place(ui, room[0]) } else { card.child(ui, room[0], 1) };
    let tag = match &entry.source {
        Source::Tag { group, path } => Some((group, path)),
        Source::Level(_) => None,
    };
    let takes = off.is_none() && tag.is_some();
    if let Some((group, path)) = tag.filter(|_| takes) {
        drag::carry(ui, &hit, || Carried {
            what: Cargo::Tag { path: path.clone(), class: group.clone() },
            name: entry.name.clone(),
            icon,
            picture,
            count: 1,
        });
    }
    if let Some(_menu) = menu::context(ui, &format!("piece-{line}"), &hit) {
        if MenuRow::new("piece-take", "Place this").does("Each press in the picture puts one down").icon(Icon::Crate).off(off).show(ui) {
            did.push(Did::Take(id.clone()));
        }
        let does = if kept { "Takes it off your favourites" } else { "Keeps it at the top of the pieces" };
        if MenuRow::new("piece-favourite", "Favourite").does(does).check(kept).show(ui) {
            did.push(Did::Star(id.clone(), !kept));
        }
        if let Some((_, path)) = tag
            && MenuRow::new("piece-path", "Copy path").does("Copies the tag's path").icon(Icon::Copy).show(ui)
        {
            interact::set_system_text(ui, path);
        }
    }
    if (hit.clicked || hit.return_pressed(ui)) && takes {
        did.push(Did::Take(id));
    }
}
