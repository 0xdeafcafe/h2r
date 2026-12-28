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
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;
use crate::viewport::tools::PLACEABLE;

/// A palette shows this many until it is asked for the rest.
pub(super) const FEW: usize = 60;

/// What the list keeps between frames (`Studio::pieces`).
#[derive(Default)]
pub(in crate::ui) struct Pieces {
    pub(super) style: usize,
    pub(super) saw_pack: bool,
    pub(super) open: BTreeSet<&'static str>,
    pub(super) whole: BTreeSet<&'static str>,
    /// Why the disc was not read, until it is tried again.
    why: Option<String>,
    /// What the last search found: the words, how many entries there were,
    /// and which of them each palette has.
    found: Option<(String, usize, Vec<Vec<usize>>)>,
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

/// Draw the pieces that fit `find`, one row under another.
pub(in crate::ui) fn draw(cx: &mut Cx<'_, '_>, find: &str) {
    let find = find.trim();
    let mut state = std::mem::take(&mut cx.studio.pieces);
    // The rows' pictures keep it in the studio's.
    cx.studio.pieces.turn = state.turn;
    let mut did = Vec::new();
    plain(cx, &mut state, find, &mut did);
    super::structures::draw(cx, &mut state, find);
    if cx.app.palettes.known().is_none() {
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
    let fresh = state.found.as_ref().is_none_or(|(words, count, _)| words != find || *count != entries.len());
    if fresh {
        let filter = Filter { within: Within::Palettes, text: find.to_owned(), ..Filter::default() };
        let mut found = vec![Vec::new(); Palette::ALL.len()];
        for (n, entry) in entries.iter().enumerate().filter(|(_, e)| filter.takes(e)) {
            if let Spot::Palette(palette) = entry.place
                && let Some(at) = Palette::ALL.iter().position(|p| *p == palette)
            {
                found[at].push(n);
            }
        }
        state.found = Some((find.to_owned(), entries.len(), found));
    }
    let finding = !find.is_empty();
    if !finding {
        let shelf = cx.app.palettes.shelf();
        let (favourites, recent) = (shelf.favourites.clone(), shelf.recent.clone());
        for (key, words, icon, ids) in [("pieces-favourites", "Favourites", Icon::Star, favourites), ("pieces-recent", "Last placed", Icon::Clock, recent)] {
            let kept: Vec<&Entry> = ids.iter().filter_map(|id| catalogue.get(id)).collect();
            if group(cx, state, key, words, icon, kept.len(), false) {
                for entry in kept {
                    row(cx, entry, &catalogue.from(entry), key, did);
                }
            }
        }
    }
    // Taken out while the rows draw: a group's row changes the rest.
    let Some((words, count, found)) = state.found.take() else { return };
    let mut any = false;
    for (palette, found) in Palette::ALL.into_iter().zip(&found) {
        any |= !found.is_empty();
        if !group(cx, state, palette.key(), palette.title(), icon(palette), found.len(), finding) {
            continue;
        }
        let whole = found.len() <= FEW || state.whole.contains(palette.key());
        for n in found.iter().take(if whole { found.len() } else { FEW }) {
            row(cx, &entries[*n], &catalogue.from(&entries[*n]), palette.key(), did);
        }
        let all = format!("Show all {}", crate::ui::kit::words::thousands(found.len()));
        if !whole && Row::new(&format!("{}-all", palette.key()), &all).tree(1, None).dim(true).does("Shows the rest of them here").show(cx.ui).clicked {
            state.whole.insert(palette.key());
        }
    }
    state.found = Some((words, count, found));
    if finding && !any {
        feedback::empty(cx.ui, "pieces-none", Icon::Search, "No piece by that name", "Try what it is made of, or its tag", None, [cx.room[0], 5.0 * size::ROW]);
    }
}

/// One piece, in the group `of`, from the level `from`.
fn row(cx: &mut Cx<'_, '_>, entry: &Entry, from: &str, of: &str, did: &mut Vec<Did>) {
    let ui = cx.ui;
    let id = entry.id();
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let shown = ui.is_rect_visible([w, PICTURE_ROW]);
    let picture = if shown { picture(cx, &id) } else { None };
    let kept = cx.app.palettes.shelf().is_favourite(&id);
    let does = format!("{}. Right click to keep it as a favourite", does(entry));
    let (line, icon, off) = (format!("{of}-{id}"), icon_of(entry), off(entry));
    let selected = cx.app.world.piece.as_deref() == Some(id.as_str());
    let hit = Card { id: &line, tip: Tip::new(entry.own_name(), &does), note: from, picture, icon, selected, off }.child(ui, w, 1);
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
    end_at(ui, [x, y + PICTURE_ROW]);
    if hit.clicked && takes {
        did.push(Did::Take(id));
    }
}
