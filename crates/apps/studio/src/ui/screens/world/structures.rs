//! The Library's structure pack, its Properties and matching openings
//! (docs/apps/studio/structure-pack.md, "In Studio's Library").

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use scenario_edit::geometry::Vec3;
use starter_map::placed::{Pack, Row as Structure, Summary};
use structure_pack::{Joint, JointKind, Kind};

pub(super) use super::metres::size;
use super::metres::METRES;
use super::{Inspection, PROPERTIES, land};
use crate::app::standing::StandAction;
use crate::app::structure_shelf::{SAME_SIZE, opening_name as join_name};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::card::{self, Shown};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, Vector};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, Row, Rows, TableRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size as density, space};
use crate::ui::kit::{form, touch, words};
use crate::ui::screens::parts::{inset, says};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};

const KEY: &str = "structures";
const NAME: &str = "Structures";
const MATCHES: &str = "matching-doorways";
const STYLES: [&str; 5] = ["All styles", "Human", "Covenant", "Forerunner", "Flood"];
const FIRST: [Kind; 3] = [Kind::Base, Kind::Wall, Kind::Bridge];
const CUT: [f32; 2] = [92.0, 48.0];
const SOURCE: [f32; 2] = [128.0, 68.0];
const STYLE_WIDTH: f32 = 204.0;
/// Between the level a structure is from and its openings.
const BESIDE: &str = "   /   ";
const MATCH_HEIGHT: f32 = 140.0;
/// Where the pack is, and how it is made: a browser cuts it a level at a time
/// ([`super::structure_cuts`]).
#[cfg(feature = "native")]
const KEPT: [&str; 2] = ["Stays on this computer", "Built from your disc. Kept on this computer."];
#[cfg(not(feature = "native"))]
const KEPT: [&str; 2] = ["Stays in this browser", "Built from your disc. Kept in this browser, and never sent or shared."];
#[cfg(feature = "native")]
const UNREAD: &str = "Cannot read this cut. Rebuild the pack from your disc.";
#[cfg(not(feature = "native"))]
const UNREAD: &str = "Cannot read this cut. Cut its level from your disc again.";

#[derive(Default)]
pub(super) struct Shelf {
    style: usize,
    expanded: bool,
    saw_pack: bool,
    search: String,
    filter: usize,
    kinds: BTreeSet<Kind>,
    reveal: Option<String>,
    closed: BTreeSet<&'static str>,
    sort: Option<(usize, bool)>,
    opening: usize,
    picture_frame: Option<usize>,
    /// The list of the levels they are cut from is folded.
    #[cfg(not(feature = "native"))]
    cuts_shut: bool,
}

fn style(s: &Summary) -> usize {
    STYLES.iter().position(|name| s.recipe.style.key().eq_ignore_ascii_case(name)).unwrap_or_default()
}

/// The API and a press in the Library arrive at the same inspection.
pub(super) fn follow(cx: &mut Cx<'_, '_>, active: &mut Option<Inspection>) -> bool {
    let Some(s) = cx.app.structure_shelf.picked_summary().filter(|_| cx.app.session.is_open()) else {
        *active = None;
        return false;
    };
    let key = &s.recipe.key;
    let fresh = active.as_ref().is_none_or(|old| old.key != *key);
    let ends = cx.app.structure_shelf.ends.get(key).and_then(Option::as_ref);
    let title = if ends.is_some_and(|j| !j.is_empty() && j.iter().all(|e| e.kind == JointKind::Doorway)) {
        "Matching doorways"
    } else {
        "Matching openings"
    };
    let table = (s.joints > 0).then(|| Pane::new(MATCHES, title, Icon::Door, Place::Foot).size_when_front(MATCH_HEIGHT));
    if fresh {
        *active = Some(Inspection { key: key.clone(), title: s.recipe.name.clone(), table, draw: matching });
        let shelf = &mut cx.studio.pieces.structures;
        shelf.expanded = true;
        shelf.opening = 0;
        shelf.kinds.insert(s.recipe.kind);
        shelf.reveal = Some(key.clone());
        if shelf.style != 0 && shelf.style != style(s) {
            shelf.style = 0;
        }
        if table.is_some() {
            cx.show_pane(MATCHES);
        }
        cx.show_pane(PROPERTIES);
        cx.show_pane("library");
    } else if let Some(active) = active {
        active.table = table;
    }
    // Keep reading when the Library is hidden or its group is closed.
    if table.is_some() && let Ok(Some(pack)) = cx.app.structure_shelf() {
        read_next(cx, &pack);
    }
    fresh
}

fn read_next(cx: &mut Cx<'_, '_>, pack: &Pack) {
    let shelf = &cx.app.structure_shelf;
    let next = shelf.picked.as_ref().filter(|k| !shelf.ends.contains_key(*k) && shelf.picked_summary().is_some_and(|s| s.joints > 0))
        .or_else(|| pack.index.structures.iter().filter(|r| r.summary.joints > 0)
            .map(|r| &r.summary.recipe.key).find(|key| !shelf.ends.contains_key(*key))).cloned();
    if let Some(key) = next {
        cx.app.read_ends(pack, &key);
        crate::perf::keep_drawing("structure openings");
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, shelf: &mut Shelf, find: &str, alone: bool) {
    let ui = cx.ui;
    Rows::default().within(ui, || {
        match cx.app.structure_shelf() {
            Ok(Some(pack)) => groups(cx, &pack, shelf, find, alone),
            #[cfg(feature = "native")]
            Ok(None) => none(ui, find, alone, "no pack", "Bases, towers and bridges cut from your own disc. Run h2 structures pack to build them"),
            #[cfg(not(feature = "native"))]
            Ok(None) => {}
            Err(why) => none(ui, find, alone, "not read", &why),
        }
        #[cfg(not(feature = "native"))]
        super::structure_cuts::draw(cx, &mut shelf.cuts_shut, find, alone);
        if alone && Row::new("structures-back", "Back to pieces").list().link().pitch(density::MESSAGE_ROW)
            .does("Return to the other pieces in the Library").show(ui).clicked
        {
            close(cx);
        }
    });
}

fn none(ui: &Ui, find: &str, alone: bool, note: &str, why: &str) {
    if alone || find.is_empty() {
        Row::new(KEY, NAME).icon(Icon::Building).note(note).tree(0, None).dim(true).does(why).says(ui);
        if alone {
            says(ui, Level::Info, why);
        }
    }
}

fn groups(cx: &mut Cx<'_, '_>, pack: &Pack, shelf: &mut Shelf, find: &str, alone: bool) {
    let ui = cx.ui;
    let mut groups = pack.index.groups(find);
    // Whole levels are listed by themselves, with everything in them
    // (docs/apps/studio/whole-levels.md). A browser reads none yet.
    if cfg!(feature = "native") {
        groups.retain(|(kind, _)| *kind != Kind::Level);
    }
    if groups.is_empty() && !alone && !find.is_empty() {
        return;
    }
    let off = cx.app.structures_off();
    if !std::mem::replace(&mut shelf.saw_pack, true) {
        shelf.expanded = alone || off.is_none();
        shelf.kinds.extend(FIRST);
        if let [(kind, _)] = groups.as_slice() { shelf.kinds.insert(*kind); }
    }
    let changed = shelf.search != find;
    if changed {
        find.clone_into(&mut shelf.search);
        shelf.expanded = true;
    }
    form::band(ui, KEY, NAME, "From your disc", &mut shelf.expanded);
    if !shelf.expanded {
        return;
    }
    inset(ui, Pad::sides(space::EDGE, space::GROUP), |width| {
        let tip = Tip::new("Style", "Narrow the structures found by all the words in the search");
        let parts = [Len::Is(ui.calc_text_size(tip.name)[0].ceil()), Len::Is(STYLE_WIDTH)];
        layout::across(ui, [width, density::field()], &parts, space::ICON, |n, cell| {
            if n == 0 {
                cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |_| words::body(ui, tip.name));
            } else if let Some(index) = Combo::new("structure-style", tip, STYLES[shelf.style], cell.width()).choose(ui, &STYLES, shelf.style) {
                shelf.style = index;
            }
        });
    });
    if let Some(why) = off && !alone {
        says(ui, Level::Info, why);
    }
    for (_, rows) in &mut groups {
        rows.retain(|r| shelf.style == 0 || style(&r.summary) == shelf.style);
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    if changed || shelf.filter != shelf.style {
        shelf.filter = shelf.style;
        if !find.is_empty() || shelf.style != 0 {
            shelf.kinds.extend(groups.iter().map(|(kind, _)| *kind));
        }
    }
    if groups.is_empty() {
        says(ui, Level::Info, "No structures match this style and search.");
    }
    if cx.app.structure_shelf.picked_summary().is_none_or(|s| s.joints == 0) {
        read_next(cx, pack);
    }
    groups.sort_by_key(|(kind, _)| FIRST.iter().position(|k| k == kind).unwrap_or(FIRST.len()));
    for (kind, rows) in groups {
        let id = format!("structures-kind-{}", kind.key());
        let title = if kind == Kind::Bridge { "Bridges" } else { kind.title() };
        let mut open = shelf.kinds.contains(&kind);
        if form::band(ui, &id, title, "", &mut open) {
            if open { shelf.kinds.insert(kind); } else { shelf.kinds.remove(&kind); }
        }
        if open {
            for structure in rows {
                card(cx, pack, shelf, structure, off);
            }
        }
    }
}

/// The map has edits to save before it can be built
/// with its structures. Whether it asks.
pub(super) fn ask(cx: &mut Cx<'_, '_>, area: Area) -> bool {
    if !cx.app.structures_ask() {
        return false;
    }
    let words = "The structures are built in once the map's edits are saved";
    let does = "Saves the map, which is then built again with its structures";
    let hit = area.draw(cx.ui, |area| feedback::toast(cx.ui, "world-structures", feedback::Level::Info, words, "Save and build", does, area.width()));
    match hit.flatten() {
        Some(feedback::ToastHit::Act) => cx.actions.push(Action::Save),
        Some(feedback::ToastHit::Close) => cx.app.structures_put_away(),
        None => {}
    }
    true
}

/// A number held in the pane is one undo step until it is let go.
pub(super) fn settle(cx: &mut Cx<'_, '_>) {
    if cx.app.structure_dragged() && !cx.ui.is_any_item_active() {
        cx.actions.push(Action::Stand(StandAction::Release));
    }
}

fn count(n: usize, noun: &str) -> String {
    format!("{} {noun}{}", words::thousands(n), if n == 1 { "" } else { "s" })
}

fn joins(app: &App, s: &Summary) -> String {
    if s.joints == 0 { return "No joins".into(); }
    match app.structure_shelf.ends.get(&s.recipe.key) {
        None => count(s.joints, "opening"),
        Some(None) => "Cannot read openings".into(),
        Some(Some(ends)) => {
            let mut kinds = BTreeMap::new();
            for end in ends {
                *kinds.entry(end.kind).or_default() += 1;
            }
            kinds.into_iter().map(|(kind, n)| count(n, kind.key())).collect::<Vec<_>>().join(", ")
        }
    }
}

/// A whole row is a single press, drag and menu target. The two preview
/// sizes share the same crop and the same caption.
fn preview(ui: &Ui, area: Area, picture: Option<Shown>, [name, detail, note]: [&str; 3], source: bool, lit: bool) {
    let photo = if source { SOURCE } else { CUT };
    let cells = area.pad(Pad::sides(space::EDGE, 0.0)).columns(&[Len::Is(photo[0]), Len::REST], space::WORD);
    let (a, b) = cells[0].stick(Stick::Centre, photo).corners();
    let dl = theme::paint();
    if let Some(shown) = picture {
        card::cover(ui, shown, a, b, [0.5, 0.02]);
    } else {
        card::picture::preview(ui, &dl, a, b, None, Icon::Building);
    }
    touch::line(&dl, a, b, t::LINE);
    let line = density::BODY_LINE;
    let last = if source { line } else { density::CAPTION_LINE };
    let small = || (!source).then(|| words::push_caption(ui));
    // The level it is from and its openings each have a line where one has
    // no room for both.
    let whole = {
        let _small = small();
        ui.calc_text_size(note)[0] <= cells[1].width()
    };
    let notes: Vec<&str> = if whole { vec![note] } else { note.split(BESIDE).collect() };
    let mut heights = vec![Len::Is(line), Len::Is(line)];
    heights.extend(notes.iter().map(|_| Len::Is(last)));
    let column = cells[1].stick(Stick::Left, [cells[1].width(), 2.0 * line + notes.len() as f32 * last]);
    let rows = column.rows(&heights, 0.0);
    let text = |row: Area, words: &str, ink| {
        let [x, y] = row.corners().0;
        touch::text(ui, &dl, x, y, row.height(), row.width(), ink, words);
    };
    {
        let _bold = words::push_bold(ui);
        text(rows[0], name, theme::on_select(lit, t::TEXT));
    }
    text(rows[1], detail, if lit { t::ON_SELECTED } else if source { t::TEXT } else { t::LABEL });
    let _small = small();
    for (row, note) in rows[2..].iter().zip(notes) {
        text(*row, note, if lit { t::ON_SELECTED_NOTE } else { t::DIM });
    }
    if !source {
        area.stick(Stick::Bottom, [area.width(), density::DIALOG_BORDER]).paint(t::LINE);
    }
}

fn card(cx: &mut Cx<'_, '_>, pack: &Pack, shelf: &mut Shelf, structure: &Structure, off: Option<&str>) {
    let ui = cx.ui;
    let (s, r) = (&structure.summary, &structure.summary.recipe);
    let area = Area::here(ui, [ui.content_region_avail()[0], density::PLACE_PICTURE]);
    if shelf.reveal.as_ref() == Some(&r.key) {
        shelf.reveal = None;
        if !ui.is_rect_visible(area.size()) {
            layout::column(ui, |col| col.scroll_to_next());
        }
    }
    let picture = if ui.is_rect_visible(area.size()) { picture(cx, pack, &r.key, &mut shelf.picture_frame) } else { None };
    let note = format!("{}{BESIDE}{}", s.from, joins(cx.app, s));
    let dimensions = size(s.size);
    let does = format!("{dimensions}. {note}. {} triangles. Inspect before placing. {}", s.triangles,
        off.unwrap_or("Drag onto the level or place at the camera target in Properties"));
    let id = format!("{KEY}-{}", r.key);
    let selected = cx.app.structure_shelf.picked.as_ref() == Some(&r.key);
    let tip = Tip::new(&r.name, &does).picture(picture.map(|p| p.0)).key(Bound::Focused("Return"));
    let on = touch::tight(ui, || touch::touch(ui, &touch::label(&r.name, &id), area.size(), &tip));
    crate::ui::kit::focus::row(ui);
    crate::ui::interact::copy_row(ui, &[&r.name]);
    if ui.is_item_visible() {
        let lit = on.held || selected && cx.focused;
        area.paint(if lit { t::SELECTED } else if selected { t::SELECTED_IDLE } else { on.ease(t::PANE, t::ROW_HOVER, t::SELECTED) });
        preview(ui, area, picture, [&r.name, &dimensions, &note], false, lit);
        on.ring(ui, &theme::paint(), lit);
    }
    if off.is_none() {
        drag::carry(ui, &on, || Carried {
            what: Cargo::Structure(r.key.clone()), name: r.name.clone(), icon: Icon::Building,
            picture: picture.map(|p| p.0), count: 1,
        });
    }
    let mut inspect = on.clicked;
    if let Some(_menu) = menu::context(ui, &format!("source-{id}"), &on) {
        inspect |= MenuRow::new("source", "Show source and matching ends").does("Inspect this cut and its openings in Properties").show(ui);
        if MenuRow::new("place", "Place at view centre").off(off).does("Stand this structure at the camera target").show(ui) {
            place(cx, &r.key);
        }
    }
    if inspect {
        cx.app.structure_shelf.picked = Some(r.key.clone());
        cx.show_pane(PROPERTIES);
        if s.joints > 0 { cx.show_pane(MATCHES); }
    }
}

fn close(cx: &mut Cx<'_, '_>) {
    cx.app.structure_shelf.picked = None;
    cx.app.world.browse_structures = false;
}

fn place(cx: &mut Cx<'_, '_>, key: &str) {
    let at = cx.app.session.camera().target;
    if cx.app.stand_structure(key, at).is_err() {
        cx.app.info("Cannot place this structure. Check the pack and the open level.".to_owned());
    }
}

pub(super) fn inspecting(cx: &Cx<'_, '_>) -> bool {
    cx.app.structure_shelf.picked.is_some()
}

/// Place at view centre previews the same fields a placed cut can edit.
pub(super) fn transform(cx: &Cx<'_, '_>, mut at: Vec3, mut turn: f32, off: Option<&str>) -> Option<(Vec3, f32)> {
    let ui = cx.ui;
    let mut changed = false;
    let tip = Tip::new("Position", "Where its middle stands on the ground").note("World units");
    land::property(ui, "structure-at", tip, None, |width| {
        let field = Vector { id: "structure-at", tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off };
        changed |= field.show(ui, &mut at).changed;
    });
    let tip = Tip::new("Turn", "Which way its front faces, round from X towards Y").note("Degrees");
    land::property(ui, "structure-turn", tip, None, |w| {
        changed |= Number::new("structure-turn", tip, w).step(0.5, 1).unit("°").off(off).show_meter(ui, &mut turn, Some([0.0, 360.0]));
    });
    changed.then_some((at, turn))
}

/// At most one new thumbnail per frame across the Library and Properties.
fn picture(cx: &mut Cx<'_, '_>, pack: &Pack, key: &str, frame: &mut Option<usize>) -> Option<Shown> {
    if cx.app.structure_shelf.picture(key).is_none() {
        crate::perf::keep_drawing("structure pictures");
        if frame.replace(cx.ui.frame_count()) == Some(cx.ui.frame_count()) {
            return None;
        }
        cx.app.read_structure_picture(pack, key);
    }
    let image = cx.app.structure_shelf.picture(key).cloned().flatten()?;
    let texture = cx.studio.map_list.picture(cx.gpu, &format!("structure:{key}"), &image)?;
    Some((texture, [image.width, image.height]))
}

fn band(cx: &mut Cx<'_, '_>, id: &'static str, title: &str, note: &str) -> bool {
    let closed = &mut cx.studio.pieces.structures.closed;
    let mut open = !closed.contains(id);
    if form::band(cx.ui, id, title, note, &mut open) {
        if open { closed.remove(id); } else { closed.insert(id); }
    }
    open
}

fn fact(ui: &Ui, id: &str, icon: Icon, words: &str, note: &str, tip: &str) {
    Row::new(id, words).list().icon(icon).note(note).pitch(density::MESSAGE_ROW).does(tip).says(ui);
}

fn photo(cx: &mut Cx<'_, '_>, pack: &Pack, s: &Summary, source: bool, note: &str) {
    let ui = cx.ui;
    let mut frame = cx.studio.pieces.structures.picture_frame;
    let picture = picture(cx, pack, &s.recipe.key, &mut frame);
    cx.studio.pieces.structures.picture_frame = frame;
    let dimensions = size(s.size);
    let kind = format!("{} {}", STYLES[style(s)], s.recipe.kind.key());
    let lines: [&str; 3] = if source { [&s.from, &kind, &dimensions] } else { [&s.recipe.name, &dimensions, note] };
    let height = if source { SOURCE[1] + 2.0 * space::EDGE } else { density::PLACE_PICTURE };
    layout::column(ui, |col| col.band(height, |area| preview(ui, area, picture, lines, source, false)));
}

fn source(cx: &mut Cx<'_, '_>, pack: &Pack, s: &Summary) {
    let ui = cx.ui;
    photo(cx, pack, s, true, "");
    fact(ui, "source-triangles", Icon::Mesh, &count(s.triangles, "triangle"), "", "What it adds to the level’s shape");
    fact(ui, "source-solid", Icon::Collide, &count(s.solid_faces, "solid face"), "", "Faces that stop movement");
    let objects = match s.things.as_slice() {
        [(kind, n)] if *n == s.objects => count(*n, &format!("{} object", kind.name())),
        _ => count(s.objects, "object"),
    };
    fact(ui, "source-objects", Icon::Scenery, "Comes with", &objects, "Objects placed with the structure");
    if s.things.len() > 1 {
        for (kind, n) in &s.things {
            fact(ui, &format!("source-{}", kind.name()), Icon::Crate, kind.name(), &words::thousands(*n), "Objects of this kind");
        }
    }
    if s.holes_left > 0 {
        land::say(ui, Level::Warning, &format!("{} still open", count(s.holes_left, "hole")));
    }
    if s.parted > 0 { land::say(ui, Level::Warning, &count(s.parted, "broken pair")); }
    if !s.missing.is_empty() { land::say(ui, Level::Warning, &count(s.missing.len(), "missing picture")); }
}

pub(super) fn inspect(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Ok(Some(pack)) = cx.app.structure_shelf() else { return };
    let Some(key) = cx.app.structure_shelf.picked.clone() else { return };
    let Some(row) = pack.index.get(&key) else { return };
    let s = &row.summary;
    Rows::default().within(ui, || {
        if band(cx, "structure-source", "From your disc", "") {
            source(cx, &pack, s);
        }
        openings(cx, &pack, s);
        if band(cx, "structure-place", "Place", "") {
            let camera = cx.app.session.camera();
            let turn = crate::app::structure_shelf::facing(camera.target, camera.eye());
            let _ = transform(cx, camera.target, turn, Some("Preview at view centre. Place the structure to edit these values"));
            if let Some(why) = cx.app.structures_off() { land::say(ui, Level::Info, why); }
            land::action_row(ui, |w, buttons| {
                let stand = Button::new("stand-source", "Place at view centre", "Stand it at the camera target, facing you")
                    .tone(Tone::Primary).off(cx.app.structures_off());
                if buttons.show(stand.width(w)) { place(cx, &key); }
                let back = Button::new("close-source", "Back to selection", "Return to the level selection without placing a structure");
                if buttons.show(back.width(w)) { close(cx); }
            });
        }
        if band(cx, "source-map", "In the map", "") {
            let when = if cx.app.structures_unsaved() { "When saved" } else { "Automatic" };
            fact(ui, "source-build", Icon::Clock, "Build after drop", when, "Builds once edits are saved and the structure is at rest");
            fact(ui, "source-light", Icon::Light, "Light", "Flat until baked", "Bake the lighting to light the cut");
            fact(ui, "source-local", Icon::Lock, KEPT[0], "", KEPT[1]);
        }
    });
}

struct Match<'a> {
    cut: &'a Summary,
    id: String,
    join: String,
    opening: String,
    here: bool,
}

impl Match<'_> {
    fn cells(&self) -> [&str; 5] {
        [&self.cut.recipe.name, &self.join, &self.opening, "Match", if self.here { "In the level" } else { "Show in Library" }]
    }
}

/// Keep the same tolerance and opposing-floor test as the pack. A size match
/// says nothing of the outlines, which are looked at when it is let go.
fn matches<'a>(app: &App, pack: &'a Pack, key: &str, i: usize, end: &Joint) -> Vec<Match<'a>> {
    let mut found = Vec::new();
    for row in &pack.index.structures {
        let other = &row.summary.recipe.key;
        if other == key { continue; }
        let Some(Some(ends)) = app.structure_shelf.ends.get(other) else { continue };
        for (n, joint) in ends.iter().enumerate().filter(|(_, j)| end.fits(j, SAME_SIZE)) {
            let here = app.session.stood().iter().any(|s| app.standing.get(s.id).is_some_and(|p| &p.key == other));
            let [w, h] = joint.size.map(|v| v * METRES);
            found.push(Match {
                cut: &row.summary, id: format!("match-{i}-{other}-{n}"), join: join_name(joint),
                opening: format!("{w:.1} × {h:.1} m"), here,
            });
        }
    }
    found.sort_by_key(|m| !m.here);
    found
}

fn openings(cx: &mut Cx<'_, '_>, pack: &Pack, s: &Summary) {
    let ui = cx.ui;
    let key = &s.recipe.key;
    let note = match cx.app.structure_shelf.ends.get(key) {
        _ if s.joints == 0 => "No openings".to_owned(),
        Some(Some(ends)) if ends.len() == 1 => join_name(&ends[0]),
        _ => count(s.joints, "opening"),
    };
    if !band(cx, "structure-joins", "Joins to", &note) || s.joints == 0 { return; }
    let ends = match cx.app.structure_shelf.ends.get(key) {
        None => return land::say(ui, Level::Info, "Reading openings…"),
        Some(None) => return land::say(ui, Level::Warning, UNREAD),
        Some(Some(ends)) => ends,
    };
    let index = &mut cx.studio.pieces.structures.opening;
    let mut reveal = false;
    if ends.len() > 1 {
        let names = ends.iter().map(join_name).collect::<Vec<_>>();
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        let tip = Tip::new("Join", "Choose which opening to compare with the other structures");
        if let Some(n) = land::one_of(ui, "source-join", tip, &names, *index) {
            *index = n;
            reveal = true;
        }
    }
    let i = cx.studio.pieces.structures.opening;
    let Some(end) = ends.get(i) else { return };
    let [w, h] = end.size.map(|v| v * METRES);
    let axis = if end.kind == JointKind::Storey { "deep" } else { "high" };
    fact(ui, "source-opening", Icon::Door, &format!("{w:.1} m wide"), &format!("{h:.1} m {axis}"), "Size of this opening");
    let door = end.kind == JointKind::Doorway;
    let found = matches(cx.app, pack, key, i, end);
    if reveal { cx.show_pane(MATCHES); }
    if let Some(other) = found.first() {
        let place = if other.here { "In level" } else { "In Library" };
        photo(cx, pack, other.cut, false, &format!("{}   /   {place}", other.cut.from));
        fact(ui, "source-match", Icon::Done, &other.join, "Same size", "Kind and size agree within 0.001 world units");
    } else {
        land::say(ui, Level::Info, "No match in the cuts read so far");
    }
    let mut snap = !cx.app.structure_shelf.loose;
    let when = if snap { "On drop" } else { "Off" };
    fact(ui, "source-outline", Icon::Info, "Outline check", when, "Whether the open edges of both lie on each other. It is said once it joins one in the level");
    inset(ui, Pad::sides(space::EDGE, space::GROUP), |_| {
        let does = "Let go by a free opening of the same size, it turns and stands against it";
        let tip = Tip::new(if door { "Snap matching doorways" } else { "Snap to opening" }, does);
        if button::check(ui, "snap-source", &tip, &mut snap, false, None) {
            cx.app.structure_shelf.loose = !snap;
        }
    });
}

fn matching(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Ok(Some(pack)) = cx.app.structure_shelf() else { return };
    let Some(s) = cx.app.structure_shelf.picked_summary() else { return };
    let key = &s.recipe.key;
    let shelf = &mut cx.studio.pieces.structures;
    let ends = match cx.app.structure_shelf.ends.get(key) {
        None => return says(ui, Level::Info, "Reading openings…"),
        Some(None) => return says(ui, Level::Warning, UNREAD),
        Some(Some(ends)) => ends,
    };
    let Some(end) = ends.get(shelf.opening) else { return };
    let mut found = matches(cx.app, &pack, key, shelf.opening, end);
    if found.is_empty() {
        return says(ui, Level::Info, "No match in the cuts read so far");
    }

    let mut picked = None;
    Area::here(ui, cx.room).scroll(ui, "structure-matches", |table| table.put(|width| {
        // Keep the link visible when a side pane takes space from the table.
        let widths = [210.0, 132.0, 148.0, 124.0, 0.0];
        let scale = (width / (widths.iter().sum::<f32>() + density::COMBO_MIN)).min(1.0);
        let titles = ["Structure", "Join", "Opening", "Size check", "Where"];
        let columns = [0, 1, 2, 3, 4].map(|i| Column { title: titles[i], width: (widths[i] * scale).floor(), right: false });
        if let Some(n) = row::table_head(ui, "structure-match-head", &columns, shelf.sort) {
            row::sort_by(&mut shelf.sort, n);
        }
        let first = found[0].id.clone();
        if let Some((n, forward)) = shelf.sort {
            found.sort_by(|a, b| {
                let order = a.cells()[n].cmp(b.cells()[n]);
                if forward { order } else { order.reverse() }
            });
        }
        for other in &found {
            let cells = other.cells();
            let note = cells[1..].join(" · ");
            let tip = Tip::new(cells[0], "Inspect this matching structure and its openings").note(&note);
            let row = TableRow::Dense;
            let on = row.drawn(ui, &other.id, &tip, &columns, other.id == first, false, |n, at, w, ink| {
                let colour = if n == 4 && !other.here && ink == t::TEXT { t::LINK } else { ink };
                let cell = Area::new(at, [w, row.height()]).pad(Pad::sides(space::EDGE, 0.0));
                let icon = match n { 0 => Some(Icon::Building), 3 => Some(Icon::Done), _ => None };
                let words = if let Some(icon) = icon.filter(|_| cell.width() >= density::ICON) {
                    let cells = cell.columns(&[Len::Is(density::ICON), Len::REST], space::ICON);
                    icon::draw(ui, icon, cells[0].stick(Stick::Centre, [density::ICON; 2]).corners().0);
                    cells[1]
                } else { cell };
                let [x, y] = words.corners().0;
                touch::text(ui, &theme::paint(), x, y, words.height(), words.width(), colour, cells[n]);
            });
            crate::ui::interact::copy_row(ui, &cells);
            if on.clicked { picked = Some(other.cut.recipe.key.clone()); }
        }
    }));
    if let Some(key) = picked {
        cx.app.structure_shelf.picked = Some(key);
        cx.app.world.pieces_asked = true;
        cx.show_pane("library");
    }
}

/// Show joins controls the actual comparison pane.
pub(super) fn show_joins(cx: &mut Cx<'_, '_>) {
    let mut shown = cx.app.frame.panes.rect(MATCHES).is_some();
    let off = cx.app.structure_shelf.picked_summary().is_none_or(|s| s.joints == 0).then_some("Choose a structure with openings");
    let tip = Tip::new("Show joins", "Compare matching openings under the picture");
    if button::check(cx.ui, "structure-show-joins", &tip, &mut shown, false, off) {
        if shown {
            cx.show_pane(MATCHES);
        } else {
            cx.app.frame.panes.edit("world").shut.insert(MATCHES.into());
        }
    }
}

pub(super) fn status(app: &App) -> Option<Status> {
    let s = app.structure_shelf.picked_summary()?;
    let hint = if let Some(why) = app.structures_off() {
        why.to_owned()
    } else {
        format!("Drag {} onto the level. Matching sizes still need an outline check.", s.recipe.name)
    };
    let cells = vec![
        Cell { id: "structure-join-count", words: joins(app, s), does: "Openings for another structure", acts: false },
        Cell { id: "structure-hole-count", words: count(s.holes_left, "open hole"), does: "Holes left after the cut", acts: false },
    ];
    Some(Status { hint, cells })
}
