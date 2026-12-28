//! What is in the sky before its backdrop: stars, moons, planets, a ring,
//! clouds, far hills and pieces, or the clouds a level has in a tag of its own.
//! The nearest is at the top, as in a picture's layers
//! (docs/apps/studio/design/skybox.md, "The list").

use dear_imgui_rs::Ui;
use sky_edit::{Clip, Clouds, Far, Kind, Layer, Op, Orb, Place, Ring, Sky, Stars};

use super::dials::Dials;
use super::volume::Volume;
use super::{art, number};
use crate::app::shortcuts::Command;
use crate::app::sky_list::{self, Arrange, Item, Picked, Press, SkyAction};
use crate::app::clouds;
use crate::app::{App, pools};
use crate::ui::kit::button::Button;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::land;
use crate::ui::screens::world::properties::shown;
use crate::ui::shell::Cx;

/// What can be added: what it is called, and the word its name begins with.
const ADDS: [(&str, &str); 6] = [("Clouds", "clouds"), ("Hills far off", "hills"), ("A moon", "moon"), ("A planet", "planet"), ("The ring", "ring"), ("Stars", "stars")];

fn new(word: &str) -> Kind {
    match word {
        "hills" => Kind::Far(Far::default()),
        "moon" => Kind::Moon(Orb::new(Place::AcrossSun { on: 0.0 }, 2.0)),
        "planet" => Kind::Planet(Orb::new(Place::At { azimuth: 40.0.into(), up: 30.0.into() }, 18.0)),
        "ring" => Kind::Ring(Ring::default()),
        "stars" => Kind::Stars(Stars::default()),
        _ => Kind::Clouds(Clouds::default()),
    }
}

/// How near a kind is: what is nearer goes before it.
fn near(kind: &Kind) -> u8 {
    match kind {
        Kind::Stars(_) => 0,
        Kind::Ring(_) | Kind::Moon(_) | Kind::Planet(_) => 1,
        Kind::Clouds(_) => 2,
        Kind::Far(_) | Kind::Piece(_) => 3,
    }
}

/// Where a new one goes: before all as far off as it, behind what is nearer.
fn place(layers: &[Layer], kind: &Kind) -> usize {
    layers.iter().position(|l| near(&l.kind) > near(kind)).unwrap_or(layers.len())
}

pub(in crate::ui::screens) fn icon(kind: &Kind) -> Icon {
    match kind {
        Kind::Stars(_) => Icon::Star,
        Kind::Moon(_) => Icon::Moon,
        Kind::Planet(_) => Icon::Material,
        Kind::Ring(_) => Icon::Loop,
        Kind::Clouds(_) => Icon::Fog,
        Kind::Far(_) => Icon::Ground,
        Kind::Piece(_) => Icon::Mesh,
    }
}

/// Which list a carried row belongs to.
const LIST: &str = "sky-list";

/// The changes that were asked for, and what became of what is done already.
pub(in crate::ui::screens) type Asked = (Vec<Op>, Result<(), String>);

/// What a row's menu asked for.
enum Do {
    Arrange(Arrange),
    Act(SkyAction),
}

/// The list, and the numbers of the row that was pressed last. What is picked
/// is the app's (`app::sky_list`): the picture picks in the same list.
#[derive(Default)]
pub(in crate::ui::screens) struct List {
    /// The name being typed, and whose it is.
    typed: Option<Draft<String>>,
    naming: Option<Draft<String>>,
}

impl List {
    /// The rows and, under them, the numbers of the one that was pressed last.
    /// The changes that were asked for, and what became of those that are done
    /// already.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>, volume: &mut Volume) -> Asked {
        let ui = cx.ui;
        let sky = dials.sky;
        let mut asked = Vec::new();
        let done = rows(cx, dials.hour, "", &mut asked, &mut self.naming);
        if sky.layers.is_empty() {
            land::say(ui, Level::Info, "Nothing painted is in the sky but its colours");
        }
        let picked = cx.app.sky_picked().clone();
        let id = match picked.lead() {
            None => return (asked, done),
            Some(Item::Volume) => return (asked, done.and(volume.draw(cx))),
            Some(Item::Layer(id)) => id,
        };
        if sky.layer(id).is_none() {
            return (asked, done);
        }
        let done = done.and(self.name(cx, id));
        asked.extend(dials.show(cx, id, &[]));
        asked.extend(own_of(cx, dials, id));
        (asked, done.and(order(cx, sky, &picked)))
    }

    /// Only the rows, those with `find` in their name.
    pub(in crate::ui::screens) fn rows(&mut self, cx: &mut Cx<'_, '_>, hour: f32, find: &str) -> Asked {
        let mut asked = Vec::new();
        let done = rows(cx, hour, find, &mut asked, &mut self.naming);
        (asked, done)
    }

    /// What it is called, which Return keeps.
    pub(in crate::ui::screens) fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str) -> Result<(), String> {
        let ui = cx.ui;
        let count = cx.app.sky_picked().all().len();
        if count > 1 {
            land::say(ui, Level::Info, &format!("{count} are picked. The numbers are those of {}", pools::words(id)));
        }
        if self.typed.as_ref().is_none_or(|draft| draft.of != id) {
            self.typed = Some(Draft::new(id.to_owned(), &pools::words(id)).unfocused());
        }
        let tip = Tip::new("Name", "What it is called here and in the sky's file");
        let mut finished = None;
        land::property(ui, "sky-layer-name", tip, None, |w| {
            if let Some(draft) = &mut self.typed {
                let field = TextField::new("sky-layer-name", tip, "", w);
                finished = draft.show_checked(ui, field, |name| rename_layer(cx.app, &Item::Layer(id.to_owned()), name));
            }
        });
        if finished.is_some() {
            self.typed = None;
        }
        Ok(())
    }
}

/// What of the layer `id` does not change over the day, as rows.
pub(in crate::ui::screens) fn own_of(cx: &mut Cx<'_, '_>, dials: &Dials<'_>, id: &str) -> Option<Op> {
    let mut next = dials.sky.layer(id)?.clone();
    let tint = sky_edit::day::at(&next.tint, dials.hour);
    own_numbers(cx, &mut next.kind, tint).then(|| Op::PutLayer { layer: next, at: None })
}

/// What a row says at its right: how large it is, how many there are, what it
/// does.
fn says(kind: &Kind, hour: f32, sky: Option<&sky_edit::Sky>) -> String {
    let at = |n: &sky_edit::Number| sky_edit::day::at(n, hour);
    match kind {
        Kind::Stars(stars) => {
            let n = stars.count;
            if n >= 1_000 { format!("{},{:03}", n / 1_000, n % 1_000) } else { n.to_string() }
        }
        Kind::Moon(orb) | Kind::Planet(orb) => format!("{:.1}\u{b0}", at(&orb.size)),
        Kind::Ring(ring) => format!("{:.1}\u{b0} wide", ring.width),
        Kind::Clouds(clouds) => {
            if let Some(sky) = sky.filter(|_| at(&clouds.drift) > 0.0) {
                let direction = super::compass(at(&sky.wind.towards));
                let speed = at(&clouds.drift) * crate::ui::screens::world::metres::METRES;
                format!("{}, {speed:.1} m/s", super::titled(direction))
            } else {
                format!("{:.0}%", at(&clouds.cover) * 100.0)
            }
        }
        Kind::Far(far) => format!("{:.0}\u{b0} high", at(&far.high)),
        Kind::Piece(piece) if piece.at.iter().chain(&piece.turn).any(|v| v.is_keyed()) => "moving".to_owned(),
        Kind::Piece(piece) => {
            let away = piece.at.iter().map(|n| at(n).powi(2)).sum::<f32>().sqrt();
            format!("{away:.0} away")
        }
    }
}

fn rename_layer(app: &mut App, item: &Item, name: &str) -> Result<(), String> {
    let before = app.sky_picked().all().to_vec();
    app.sky_pick(vec![item.clone()]);
    let result = app.sky_arrange(&Arrange::Rename(name.to_owned()));
    if result.is_err() && app.sky_picked().all() != before.as_slice() {
        app.sky_pick(before);
    }
    result
}

fn rows(cx: &mut Cx<'_, '_>, hour: f32, find: &str, asked: &mut Vec<Op>, naming: &mut Option<Draft<String>>) -> Result<(), String> {
    let ui = cx.ui;
    let find = find.trim().to_lowercase();
    let rows = cx.app.sky_rows();
    let shown: Vec<_> = rows.iter().filter_map(|row| {
        let name = row.name();
        name.to_lowercase().contains(&find).then_some((row, name))
    }).collect();
    let mut over = None;
    let picked = cx.app.sky_picked().clone();
    let height = size::row();
    let list = Area::here(ui, [ui.content_region_avail()[0], shown.len() as f32 * height]);
    let mut act = None;
    for (row, name) in shown {
        let on = picked.has(&row.item);
        if let Some(draft) = naming.as_mut().filter(|draft| row.item.layer() == Some(draft.of.as_str())) {
            if draft.row_checked(ui, "sky-layer-rename", height, |name| rename_layer(cx.app, &row.item, name)).is_some() {
                *naming = None;
            }
            continue;
        }
        let face = row.item.layer().and_then(|id| cx.app.sky_small_picture(id)).and_then(|(key, face)| cx.studio.map_list.picture(cx.gpu, &key, &face));
        let said = row.kind.as_ref().map_or_else(String::new, |kind| says(kind, hour, cx.app.level_sky()));
        let (id, icon) = match (&row.item, &row.kind) {
            (Item::Layer(id), Some(kind)) => (format!("sky-layer-{id}"), icon(kind)),
            _ => ("sky-depth".to_owned(), Icon::Volume),
        };
        let (note, does) = match (&row.trouble, row.hidden) {
            (Some(why), _) => ("left out", why.as_str()),
            (None, true) => ("hidden", "It is kept here and is not in the sky"),
            (None, false) if row.reading => ("being read", "It is in the picture once the level it is from is read from your disc"),
            (None, false) => (said.as_str(), "What is higher in the list is nearer. Drag it to change that. What is pressed has its numbers beside it"),
        };
        let icon = if row.trouble.is_some() { Icon::Warning } else { icon };
        let mut line = Row::new(&id, &name).icon(icon).list().selected(on, cx.focused).dim(row.hidden).note(note).does(does);
        if row.trouble.is_none() {
            line = line.picture(face);
        }
        let (eye, does) = match (&row.item, row.hidden) {
            (_, true) => ("Show", "Puts it back in the sky"),
            (Item::Volume, false) => ("Hide", "Takes them out of the pictures here until ick closes. The level keeps them"),
            _ => ("Hide", "Takes it out of the sky and keeps it here. With Option all the others are hidden, and again all are shown"),
        };
        let hit = line.eye(!row.hidden, eye, does).show_width(ui, list.width());
        let mut rename = hit.rename;
        if hit.at.hovered {
            over = Some(row.item.clone());
        }
        if hit.trail && row.item == Item::Volume {
            clouds::set_hidden(cx.app, !row.hidden);
        } else if hit.trail && ui.io().key_alt() {
            cx.app.sky_pick(vec![row.item.clone()]);
            act = Some(Do::Arrange(Arrange::Only));
        } else if hit.trail {
            if let Some(layer) = row.item.layer().and_then(|id| cx.app.level_sky()?.layer(id)) {
                asked.push(Op::PutLayer { layer: Layer { hidden: !layer.hidden, ..layer.clone() }, at: None });
            }
        } else if hit.clicked {
            cx.app.sky_press(&row.item, press(ui));
        }
        if let Some(id) = row.item.layer() {
            drag::carry(ui, &hit.at, || Carried {
                what: Cargo::Entry { of: LIST.into(), key: id.to_owned() },
                name: name.clone(),
                icon,
                picture: None,
                count: if on { picked.all().len() } else { 1 },
            });
        }
        // The menu is of what is picked, and a right click picks.
        if hit.at.asks_menu(ui) && !on {
            cx.app.sky_press(&row.item, Press::One);
        }
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            act = act.or(row_menu(ui, &rows, &picked));
            if row.item.layer().is_some() {
                menu::rule(ui);
                rename |= MenuRow::new("sky-rename", "Rename").does("Changes the layer name").key(Bound::Own("F2")).show(ui);
            }
        }
        if rename && let Some(layer) = row.item.layer() {
            *naming = Some(Draft::new(layer.to_owned(), &name));
            crate::perf::keep_drawing("sky layer rename");
        }
    }
    let (top, foot) = list.corners();
    let dropped = drag::land_between(ui, top, foot, height, |c| match &c.what {
        Cargo::Entry { of, .. } if of == LIST => Some(Ok("Put it here: higher is nearer".into())),
        _ => None,
    });
    if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped {
        let item = Item::Layer(key);
        if !cx.app.sky_picked().has(&item) {
            cx.app.sky_pick(vec![item]);
        }
        act = Some(Do::Arrange(Arrange::To(slot)));
    }
    drag::scroll_near_edge(ui);
    cx.app.sky_over_row(over);
    done(cx.app, act)
}

fn done(app: &mut App, act: Option<Do>) -> Result<(), String> {
    match act {
        None => Ok(()),
        Some(Do::Arrange(what)) => app.sky_arrange(&what),
        Some(Do::Act(what)) => app.sky_act(&what),
    }
}

/// The rows of the menu of what is picked, in a menu that is open.
pub(in crate::ui::screens) fn picked_menu(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let rows = cx.app.sky_rows();
    let picked = cx.app.sky_picked().clone();
    let act = row_menu(cx.ui, &rows, &picked);
    done(cx.app, act)
}

/// How a row was pressed, by the keys that are down.
fn press(ui: &Ui) -> Press {
    let io = ui.io();
    match (io.key_shift(), io.key_super() || io.key_ctrl()) {
        (true, _) => Press::Run,
        (_, true) => Press::More,
        _ => Press::One,
    }
}

fn row_menu(ui: &Ui, rows: &[sky_list::Row], picked: &Picked) -> Option<Do> {
    let volume = picked.has(&Item::Volume);
    let moves = volume.then_some(sky_list::VOLUME_FIRST);
    let alone = volume.then_some(sky_list::VOLUME_ALONE);
    let shown = rows.iter().any(|r| picked.has(&r.item) && !r.hidden);
    let all = (!rows.iter().any(|r| r.hidden)).then_some("Nothing is hidden");
    let mut act = None;
    let mut line = |row: MenuRow<'_>, what: Do| {
        if row.show(ui) {
            act = Some(what);
        }
    };
    line(MenuRow::new("sky-nearer", "Nearer").does("Before the next one").icon(Icon::Raise).off(moves), Do::Arrange(Arrange::Nearer));
    line(MenuRow::new("sky-further", "Further").does("Behind the next one").icon(Icon::Down).off(moves), Do::Arrange(Arrange::Further));
    line(MenuRow::new("sky-round", "To the other side").does("Half way round the sky").icon(Icon::Rotate).off(alone), Do::Arrange(Arrange::OtherSide));
    menu::rule(ui);
    let (name, does) = if shown { ("Hide", "Takes it out of the sky and keeps it here") } else { ("Show", "Puts it back in the sky") };
    line(MenuRow::new("sky-hide", name).does(does).icon(Icon::Show), Do::Arrange(Arrange::Hide(shown)));
    let does = "Hides all the others. Again, all are shown";
    line(MenuRow::new("sky-only", "Show nothing else").does(does).off(alone), Do::Arrange(Arrange::Only));
    line(MenuRow::new("sky-all", "Show all").does("Puts back all that is hidden").off(all), Do::Arrange(Arrange::ShowAll));
    menu::rule(ui);
    let key = Bound::Shell;
    line(MenuRow::new("sky-copy", "Copy").does("To paste in this sky or in another level's").icon(Icon::Copy).key(key(Command::Copy)).off(alone), Do::Act(SkyAction::Copy));
    let text = crate::ui::interact::system_text(ui).filter(|text| Clip::read(text).is_some());
    let none = text.is_none().then_some("Nothing of a sky is copied");
    let paste = Do::Act(SkyAction::Paste(text.unwrap_or_default()));
    line(MenuRow::new("sky-paste", "Paste").does("Puts what was copied before this").icon(Icon::Paste).key(key(Command::Paste)).off(none), paste);
    let twice = MenuRow::new("sky-duplicate", "Duplicate").does("Another one like it, before it");
    line(twice.icon(Icon::Duplicate).key(key(Command::Duplicate)).off(alone), Do::Act(SkyAction::Duplicate));
    menu::rule(ui);
    let mixed = alone.filter(|_| picked.all().len() > 1);
    let out = MenuRow::new("sky-remove", "Remove").does("Takes it out of the sky").icon(Icon::Delete);
    line(out.key(key(Command::Delete)).danger().off(mixed), Do::Act(SkyAction::Remove));
    act
}

/// The one list of all that can be put in.
pub(in crate::ui::screens) fn add(cx: &mut Cx<'_, '_>, sky: &Sky, asked: &mut Vec<Op>) {
    let ui = cx.ui;
    let mut picked = None;
    land::acts(ui, |w| {
        let tip = Tip::new("Add", "Puts something more in the sky");
        let words: Vec<&str> = ADDS.iter().map(|(words, _)| *words).collect();
        let full = (sky.layers.len() >= sky_edit::doc::MAX_LAYERS).then_some("A sky holds no more than this");
        picked = Combo::new("sky-add", tip, "Add to the sky", w).icon(Icon::Add).off(full).choose(ui, &words, usize::MAX);
    });
    if let Some(op) = picked.and_then(|n| add_layer(cx.app, sky, n)) {
        asked.push(op);
    }
}

pub(in crate::ui::screens) fn add_rows(ui: &Ui, app: &mut App, sky: &Sky) -> Option<Op> {
    let full = (sky.layers.len() >= sky_edit::doc::MAX_LAYERS).then_some("A sky holds no more than this");
    ADDS.iter().enumerate().find_map(|(n, &(name, word))| {
        if MenuRow::new(word, name).off(full).show(ui) { add_layer(app, sky, n) } else { None }
    })
}

fn add_layer(app: &mut App, sky: &Sky, n: usize) -> Option<Op> {
    let (_, word) = ADDS.get(n)?;
    let kind = new(word);
    let at = Some(place(&sky.layers, &kind));
    let id = sky.new_id(word);
    app.sky_pick(vec![Item::Layer(id.clone())]);
    Some(Op::PutLayer { layer: Layer::new(id, kind), at })
}

/// Under the numbers: nearer, further and out.
pub(in crate::ui::screens) fn order(cx: &mut Cx<'_, '_>, sky: &Sky, picked: &Picked) -> Result<(), String> {
    let ui = cx.ui;
    let ids = picked.layers();
    let volume = picked.has(&Item::Volume);
    let end = |nearer: bool, why: &'static str| match volume {
        true => Some(sky_list::VOLUME_FIRST),
        false => sky.stepped(&ids, nearer).is_ok_and(|ops| ops.is_empty()).then_some(why),
    };
    let mut what = None;
    let actions = [
        (Button::new("sky-nearer", "Nearer", "Puts it before the next one").off(end(true, "Nothing is nearer")), Arrange::Nearer),
        (Button::new("sky-further", "Further", "Puts it behind the next one").off(end(false, "Nothing is further off")), Arrange::Further),
        (Button::new("sky-layer-remove", "Remove", "Takes it out of the sky").off(volume.then_some(sky_list::VOLUME_ALONE)), Arrange::Remove),
    ];
    land::acts(ui, |w| {
        layout::across(ui, [w, size::button()], &[Len::REST; 3], space::icon(), |n, cell| {
            let (button, action) = &actions[n];
            if button.width(cell.width()).show(ui) {
                what = Some(action.clone());
            }
        });
    });
    what.map_or(Ok(()), |what| cx.app.sky_arrange(&what))
}

/// What a kind has that does not change over the day. `tint` is the colour a
/// body has now, which the light round it starts from.
fn own_numbers(cx: &mut Cx<'_, '_>, kind: &mut Kind, tint: [f32; 3]) -> bool {
    let ui = cx.ui;
    match kind {
        Kind::Stars(stars) => {
            let mut count = stars.count as f32;
            let changed = number(ui, "sky-count", Tip::new("How many", "All round, over the horizon and under it"), 3_000.0, &mut count, [0.0, 20_000.0], 20.0, "");
            stars.count = count.round() as u32;
            shuffle(cx, &mut stars.seed) || changed
        }
        Kind::Moon(orb) => body(cx, orb, true, tint),
        Kind::Planet(orb) => body(cx, orb, false, tint),
        Kind::Ring(ring) => {
            let usual = Ring::default();
            let mut changed = number(
                ui,
                "sky-ring-azimuth",
                Tip::new("Rises", "Which way its near end is: 0 is north, 90 west"),
                usual.azimuth,
                &mut ring.azimuth,
                [-180.0, 180.0],
                0.5,
                "\u{b0}",
            );
            changed |=
                number(ui, "sky-ring-tilt", Tip::new("Leans", "How far it leans from straight overhead"), usual.tilt, &mut ring.tilt, [-80.0, 80.0], 0.25, "\u{b0}");
            changed |= number(
                ui,
                "sky-ring-width",
                Tip::new("Width", "How wide it is at its highest, where it is furthest"),
                usual.width,
                &mut ring.width,
                [0.05, 60.0],
                0.05,
                "\u{b0}",
            );
            art(cx, "sky-art", Tip::new("Picture", "What is on it, once round"), &mut ring.art) || changed
        }
        Kind::Clouds(clouds) => {
            let usual = Clouds::default();
            let mut changed = number(ui, "sky-cloud-size", Tip::new("Size", "How far across a large one is"), usual.size, &mut clouds.size, [1.0, 4_000.0], 2.0, "units");
            changed |= number(ui, "sky-ragged", Tip::new("Ragged", "How torn their edges are"), usual.ragged, &mut clouds.ragged, [0.0, 1.0], 0.005, "");
            changed |= number(ui, "sky-wisps", Tip::new("Wisps", "How far they are curled and pulled thin"), usual.wisps, &mut clouds.wisps, [0.0, 1.0], 0.005, "");
            changed |= number(ui, "sky-stretch", Tip::new("Streaks", "How many times longer than wide they are: 1 is heaps"), usual.stretch, &mut clouds.stretch, [1.0, 20.0], 0.02, "\u{d7}");
            if clouds.stretch > 1.0 {
                let tip = Tip::new("Lie towards", "Which way the streaks lie, whichever way the wind is: 0 is north, 90 west");
                changed |= number(ui, "sky-along", tip, usual.along, &mut clouds.along, [-180.0, 180.0], 0.5, "\u{b0}");
            }
            shuffle(cx, &mut clouds.seed) || changed
        }
        Kind::Far(far) => {
            let changed = number(ui, "sky-hill-width", Tip::new("Width", "How far across a hill is"), Far::default().wide, &mut far.wide, [1.0, 180.0], 0.25, "\u{b0}");
            shuffle(cx, &mut far.seed) || changed
        }
        Kind::Piece(piece) => {
            shown(ui, "sky-piece", Tip::new("Shape", "The sky it was cut from, or the mesh it is"), &piece.from.to_string());
            art(cx, "sky-art", Tip::new("Picture", "One of the map's own in place of its picture"), &mut piece.art)
        }
    }
}

/// A moon, which goes with the sun unless it is put somewhere, or a planet,
/// which stands where it was put.
fn body(cx: &mut Cx<'_, '_>, orb: &mut Orb, moon: bool, tint: [f32; 3]) -> bool {
    let ui = cx.ui;
    let mut changed = false;
    let ways = ["Goes with the sun", "Stays in one place"];
    let does = if moon { "Across the sky from the sun, as a moon is, or always in one place" } else { "Always in one place, or across the sky from the sun" };
    let on = usize::from(matches!(orb.place, Place::At { .. }));
    if let Some(n) = land::choice(ui, "sky-place", Tip::new("Goes", does), &ways, on) {
        orb.place = if n == 0 { Place::AcrossSun { on: 0.0 } } else { Place::At { azimuth: 0.0.into(), up: 35.0.into() } };
        changed = true;
    }
    if let Place::AcrossSun { on } = &mut orb.place {
        let tip = Tip::new("Behind it by", "0 is a full moon, straight across from the sun, and 90 a half one");
        changed |= number(ui, "sky-phase", tip, 0.0, on, [-180.0, 180.0], 0.5, "\u{b0}");
    }
    changed |= land::tick(ui, "sky-lit", "Light", "The sun lights one side", "Only the side to the sun is bright. Off, it all is", &mut orb.lit);
    let tip = Tip::new("Its glow is", "The colour of the light round it");
    let own = usize::from(orb.halo.colour.is_some());
    if let Some(n) = land::choice(ui, "sky-glow-own", tip, &["Its own colour", "Another colour"], own) {
        orb.halo.colour = (n == 1).then(|| tint.into());
        changed = true;
    }
    art(cx, "sky-art", Tip::new("Picture", "What is on its face"), &mut orb.art) || changed
}

/// The same thing with its parts in other places.
fn shuffle(cx: &Cx<'_, '_>, seed: &mut u32) -> bool {
    let mut hit = false;
    land::acts(cx.ui, |w| hit = Button::new("sky-shuffle", "Shuffle", "The same numbers, with everything in another place").width(w).show(cx.ui));
    if hit {
        *seed = seed.wrapping_add(1);
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_added_goes_behind_what_is_nearer() {
        let mut sky = Sky { layers: Vec::new(), ..Sky::default() };
        for (_, word) in ADDS {
            let kind = new(word);
            let at = place(&sky.layers, &kind);
            sky.apply(&Op::PutLayer { layer: Layer::new(sky.new_id(word), kind), at: Some(at) }).unwrap();
        }
        let names: Vec<&str> = sky.layers.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(names, ["stars-1", "moon-1", "planet-1", "ring-1", "clouds-1", "hills-1"]);
    }
}
