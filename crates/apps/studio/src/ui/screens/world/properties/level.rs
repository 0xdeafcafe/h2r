//! Properties with nothing picked: the level itself. What players are told
//! of it, what it plays as, how near its limits it is, and what is read of
//! its file. A value that nothing here changes is plain words.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::super::level_picture;
use super::super::{land, parts};
use super::{Cx, fact, shown};
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::MapFacts;
#[cfg(feature = "native")]
use crate::app::bsp_areas::AreaAction;
use crate::theme;
use crate::ui::kit::button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Limit, TagField, TagHit};
#[cfg(feature = "native")]
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::screens::parts::facts::band;
#[cfg(feature = "native")]
use crate::ui::screens::parts::thumbnail;

/// The tallest its picture is drawn.
#[cfg(feature = "native")]
const PICTURE_H: f32 = 180.0;

/// What was read of the open level, and what it was read of.
struct Read {
    of: (String, Option<String>, u64),
    facts: Option<MapFacts>,
    /// `Multiplayer level, on the disc`.
    kind: String,
}

pub(super) struct LevelSide {
    shut: BTreeSet<&'static str>,
    read: Option<Read>,
    name: Option<Draft<u64>>,
}

impl Default for LevelSide {
    fn default() -> Self {
        Self {
            shut: BTreeSet::from(["level-more", "level-file"]),
            read: None,
            name: None,
        }
    }
}

impl LevelSide {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // A map file opened by itself is no map of the source.
        let named = cx.app.loaded_map().or_else(|| cx.app.session.map_name().filter(|_| cx.app.session.source().is_some()));
        let Some(map) = named.map(str::to_owned) else {
            land::say(ui, Level::Info, "This level has no map file yet");
            return;
        };
        let of = (map, cx.app.session.package_dir().map(str::to_owned), cx.app.session.world_rev());
        if self.read.as_ref().is_none_or(|r| r.of != of) {
            let facts = cx.app.map_facts();
            self.read = Some(Read { kind: cx.app.level_kind(facts.as_ref()), of, facts });
        }
        self.told(cx);
        let Self { shut, read, .. } = self;
        let facts = read.as_ref().and_then(|r| r.facts.as_ref());
        if let Some(facts) = facts.filter(|f| f.multiplayer() || !f.game_types.is_empty())
            && band(ui, shut, "level-plays", "Plays as", "")
        {
            plays(ui, facts);
        }
        if let Some(facts) = facts
            && band(ui, shut, "level-limits", "Limits", "")
        {
            limits(cx, facts);
        }
        #[cfg(feature = "native")]
        if cx.app.scenario_bsps().len() > 1 && band(ui, shut, "level-parts", "Parts", "") {
            drawn(cx);
        }
        if band(ui, shut, "level-more", "What is in it", "") {
            holds(cx);
        }
        if band(ui, shut, "level-file", "File", "") {
            file(cx, facts);
        }
    }

    /// Its name and what it is, then what players are told of it.
    #[cfg(feature = "native")]
    fn told(&mut self, cx: &mut Cx<'_, '_>) {
        let Self { shut, read, name } = self;
        let kind = read.as_ref().map(|r| r.kind.as_str()).unwrap_or_default();
        let mut open = true;
        match cx.app.picture_facts_held() {
            Ok(facts) => {
                level_picture::typing(cx, &facts, false, |ui, app, typed| {
                    let naming = level_picture::name_field(ui, app, &facts, "level-name", "level-name-field", true, name, &mut typed[0]);
                    kind_row(ui, kind);
                    open = band(ui, shut, "level-shown", "Shown to players", "");
                    let described = open && {
                        let whole = typed[1].clone();
                        let tip = Tip::new("Says", "What stands under its picture in the game's lists, in 127 characters or fewer").note(&whole);
                        line(ui, "level-says", tip, facts.was[1].as_deref(), &mut typed[1])
                    };
                    (described, naming)
                });
            }
            Err(why) => {
                *name = None;
                let ui = cx.ui;
                let name = land::level(cx.app);
                shown(ui, "level-name", Tip::new("Name", "What the level is called").note(&why), &name);
                kind_row(ui, kind);
                open = band(ui, shut, "level-shown", "Shown to players", "");
                if open {
                    let says = cx.app.level_card().map(|c| c.description.clone()).filter(|d| !d.is_empty()).ok_or(why.as_str());
                    fact(cx, "level-says", Tip::new("Says", "What stands under its picture in the game's lists"), says);
                }
            }
        }
        if open {
            picture(cx);
        }
    }

    #[cfg(not(feature = "native"))]
    fn told(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.picture_facts_held() {
            Ok(facts) => level_picture::typing(cx, &facts, false, |ui, app, typed| {
                let naming = level_picture::name_field(ui, app, &facts, "level-name", "level-name-field", true, &mut self.name, &mut typed[0]);
                (false, naming)
            }),
            Err(why) => {
                self.name = None;
                let name = land::level(cx.app);
                shown(cx.ui, "level-name", Tip::new("Name", "What the level is called").note(&why), &name);
            }
        }
        kind_row(cx.ui, self.read.as_ref().map(|r| r.kind.as_str()).unwrap_or_default());
    }
}

fn kind_row(ui: &Ui, kind: &str) {
    shown(ui, "level-kind", Tip::new("Kind", "What the game plays it as, and where it is kept"), kind);
}

/// A line of text with the disc's own to go back to in `was`. Whether it
/// changed.
#[cfg(feature = "native")]
fn line(ui: &Ui, id: &str, tip: Tip<'_>, was: Option<&str>, text: &mut String) -> bool {
    let change = if was.is_some() { Change::Everywhere } else { Change::None };
    let mut changed = false;
    let hit = Property { id, tip, change, was: was.unwrap_or_default(), fixed: was.is_none(), ..Property::default() }.show(ui, |w, _| {
        changed = TextField::new(&format!("{id}-field"), tip, "", w).show(ui, text);
    });
    if let Some(was) = was.filter(|_| hit.reset) {
        was.clone_into(text);
        changed = true;
    }
    changed
}

/// The picture the game lists it by. A press sets it.
#[cfg(feature = "native")]
fn picture(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let picture = cx.app.level_card().and_then(|c| c.picture.clone());
    let texture = picture.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, "level-properties", p));
    let shape = picture.map_or([220, 207], |p| [p.width.max(1), p.height.max(1)]);
    let [x, y] = ui.cursor_screen_pos();
    let left = size::LABEL_W + space::TAB;
    let room = (ui.content_region_avail()[0] - left - size::MARKER - 2.0 * space::FIELD).max(1.0);
    let tall = (room * shape[1] as f32 / shape[0] as f32).min(PICTURE_H).round();
    let wide = (tall * shape[0] as f32 / shape[1] as f32).round();
    ui.set_cursor_screen_pos([x + left, y + space::ICON]);
    let off = cx.app.picture_off();
    let tip = Tip::new("Set its picture", "The picture the game lists the level by. A press frames another in the world").picture(texture);
    let pressed = {
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        thumbnail(ui, "level-picture", &tip, texture, shape, [wide, tall])
    };
    end_at(ui, [x, y + tall + 2.0 * space::ICON]);
    if pressed {
        cx.actions.push(Action::LevelPicture);
    }
}

/// The game types, two across: a tick for each that what is placed in the
/// level makes playable.
fn plays(ui: &Ui, facts: &MapFacts) {
    let [x, y] = ui.cursor_screen_pos();
    let half = ((ui.content_region_avail()[0] - 2.0 * space::EDGE) * 0.5).floor().max(1.0);
    let mut rows = 0;
    for (n, (name, has, needs)) in facts.plays().enumerate() {
        let does = if has { format!("The level has {needs}") } else { format!("It needs {needs}, and the level has none") };
        rows = n / 2 + 1;
        ui.set_cursor_screen_pos([x + space::EDGE + (n % 2) as f32 * half, y + space::ICON + (n / 2) as f32 * size::ROW]);
        button::has(ui, &format!("level-plays-{n}"), &Tip::new(name, &does), has, half);
    }
    end_at(ui, [x, y + rows as f32 * size::ROW + 2.0 * space::ICON]);
}

/// How near the level is to what a game can hold.
fn limits(cx: &mut Cx<'_, '_>, facts: &MapFacts) {
    let ui = cx.ui;
    let l = cx.app.level_limits(facts);
    let several = if l.parts > 1 { "The part of the level that has the most is counted: each has this much room" } else { "" };
    let row = |id: &str, tip: Tip<'_>, now: usize, most: usize| {
        Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| Limit { id: &format!("{id}-of"), tip, now, most, width: w }.show(ui));
    };
    let [now, most] = l.faces;
    row("level-faces", Tip::new("Faces", "The solid faces of its ground and walls: what is stood on, driven on and shot at").note(several), now, most);
    if let Some([now, most]) = l.rooms {
        row("level-rooms", Tip::new("Rooms", "What the level is cut into, so that only what can be seen is drawn").note(several), now, most);
    }
    let [now, most, xbox] = l.items;
    row("level-items", Tip::new("Weapons, vehicles", "Those that come back once they are taken, and the powerups with them"), now, most);
    row("level-xbox", Tip::new("On an Xbox", "The same weapons and vehicles, as many as the original game holds. A level with more does not run there"), now, xbox);
}

/// Which part of a level of several the game draws.
#[cfg(feature = "native")]
fn drawn(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let list = cx.app.scenario_bsps();
    let tip = Tip::new("Parts", "What the level is cut into. The game holds one at a time");
    shown(ui, "level-bsps", tip, &list.len().to_string());
    let r = &cx.app.areas.rendered;
    let says = r.status_line();
    let off = r.refusal().map(|why| format!("The game cannot change it: {why}"));
    let on = r.shown().and_then(|i| list.iter().position(|b| b.index == i));
    let words: Vec<&str> = list.iter().map(|b| b.name.as_str()).collect();
    let is = match (r.switch.is_some(), on) {
        (true, _) => "Loading",
        (false, Some(n)) => words[n],
        (false, None) => "Every part",
    };
    let mut follow = r.follow;
    let mut picked = None;
    let tip = Tip::new("The game draws", "Which part of the level the running game holds and draws").note(&says);
    land::property(ui, "level-drawn", tip, None, |w| {
        picked = Combo::new("level-drawn", tip, is, w).off(off.as_deref()).choose(ui, &words, on.unwrap_or(usize::MAX));
    });
    if let Some(n) = picked {
        cx.actions.push(Action::Area(AreaAction::Render(list[n].index)));
    }
    let tip = Tip::new("Follow the camera", "While the game is held, it draws the part the camera goes into");
    land::property(ui, "level-follow", tip, None, |_| {
        if button::toggle(ui, "level-follow", &tip, &mut follow, false, None) {
            cx.actions.push(Action::Area(AreaAction::Follow(follow)));
        }
    });
}

/// What is counted in it.
fn holds(cx: &mut Cx<'_, '_>) {
    const NO_SHAPE: &str = "The level's shape has not been read yet";
    const NO_SCRIPTS: &str = if cfg!(feature = "native") {
        "The level's scripts did not read"
    } else {
        "Not read. They need the game's own file, default.xbe, which a disc or a game folder has"
    };
    const NO_SCENES: &str = if cfg!(feature = "native") {
        "The level's cinematics did not read"
    } else {
        "Not read. They are in the level's scripts, which need the game's own file, default.xbe"
    };
    let counts = cx.app.level_counts();
    #[cfg(feature = "native")]
    if let Some(c) = cx.app.compare() {
        let words = c.origin.sandbox.map_or_else(|| format!("Halo 1's {}", c.origin.map), |s| format!("Halo 1's {}, {} sandbox", c.origin.map, s.short()));
        let why = c.view.as_ref().err().map(|why| format!("Its Halo 1 level cannot be laid over it: {why}"));
        let tip = Tip::new("Made from", "The level it was converted from. Halo 1 overlay, in View, draws that one over it");
        shown(cx.ui, "level-from", tip.note(why.as_deref().unwrap_or_default()), &words);
    }
    fact(cx, "level-size", Tip::new("Reaches", "How far it goes along X, Y and Z, in world units"), counts.size.map(|_| counts.size_words()).ok_or(NO_SHAPE));
    fact(
        cx,
        "level-drawn-faces",
        Tip::new("Drawn faces", "The triangles of its ground, walls and built-in pieces as they are drawn"),
        Ok(crate::ui::kit::words::thousands(counts.faces)),
    );
    fact(cx, "level-scripts", Tip::new("Scripts", "What the level does by itself"), counts.scripts.map(crate::ui::kit::words::thousands).ok_or(NO_SCRIPTS));
    fact(cx, "level-cinematics", Tip::new("Cinematics", "The scenes its scripts play"), counts.cinematics.map(crate::ui::kit::words::thousands).ok_or(NO_SCENES));
}

fn file(cx: &mut Cx<'_, '_>, facts: Option<&MapFacts>) {
    let ui = cx.ui;
    let Some(facts) = facts else {
        land::say(ui, Level::Warning, "The map file did not open");
        return;
    };
    let (size, sum, path) = (format!("{} MB", facts.megabytes()), facts.checksum_hex(), facts.scenario_path.clone());
    shown(ui, "level-file-name", Tip::new("Map", "What the game's own files call the level"), &facts.name);
    shown(ui, "level-file-size", Tip::new("Size", "How big the map file says it is"), &size);
    shown(ui, "level-file-sum", Tip::new("Checksum", "The number the map file carries to say it is whole"), &sum);
    let tip = Tip::new("Scenario", "The tag that everything placed in the level is in").note(&path);
    let mut open = false;
    land::property(ui, "level-scenario", tip, None, |width| {
        let field = TagField {
            id: "level-scenario",
            tip,
            icon: Icon::Level,
            path: &path,
            class: "scnr",
            missing: false,
            takes: &[],
            width,
            change: Change::None,
            off: Some("A level has one scenario, its own"),
        };
        open = field.show(ui) == Some(TagHit::Open);
    });
    if open {
        parts::open_tag(cx, &path, Some(*b"scnr"));
    }
}
