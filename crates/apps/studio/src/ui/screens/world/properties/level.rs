//! Properties with nothing picked: the level itself. What players are told
//! of it, what it plays as, how near its limits it is, and what is read of
//! its file. A value that nothing here changes is plain words.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::super::lay::limits_band;
use super::super::level_picture;
use super::super::{land, parts};
use super::{Cx, fact, shown};
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::MapFacts;
use crate::ui::kit::button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Limit, TagField, TagHit};
#[cfg(feature = "native")]
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Pad};
use crate::ui::screens::parts::facts::band;
#[cfg(feature = "native")]
use crate::ui::screens::parts::thumbnail;

/// What was read of the open level, and what it was read of.
struct Read {
    of: (String, Option<String>, u64, Option<u64>, bool),
    facts: Option<MapFacts>,
    /// `Multiplayer level, on the disc`.
    kind: String,
    /// Placing a player start or changing structure invalidates the count.
    starts: Option<(u64, u16, usize)>,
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
    fn read(&mut self, cx: &Cx<'_, '_>) -> bool {
        // A map file opened by itself is no map of the source.
        let named = cx.app.loaded_map().or_else(|| cx.app.session.map_name().filter(|_| cx.app.session.source().is_some()));
        let Some(map) = named.map(str::to_owned) else {
            self.read = None;
            return false;
        };
        let session = &cx.app.session;
        let placements = (session.cache_type() == Some(map::CacheType::Multiplayer)).then(|| session.placement_rev());
        let of = (map, session.package_dir().map(str::to_owned), session.world_rev(), placements, session.collision().is_some());
        if self.read.as_ref().is_none_or(|r| r.of != of) {
            let facts = cx.app.map_facts();
            self.read = Some(Read { kind: cx.app.level_kind(facts.as_ref()), of, facts, starts: None });
        }
        true
    }

    pub(super) fn snapshot(&mut self, cx: &mut Cx<'_, '_>) -> super::Snapshot {
        self.read(cx);
        let mut out = super::Snapshot::default();
        out.add("Name", land::level(cx.app));
        if let Some(read) = &self.read {
            out.add("Kind", &read.kind);
            if let Some(f) = &read.facts {
                out.add("Map", &f.name);
                out.add("Size", format!("{} MB", f.megabytes()));
                out.add("Checksum", f.checksum_hex());
                out.add("Level tag", &f.scenario_path);
                if f.multiplayer() {
                    out.add("Plays as", f.game_types.join(", "));
                }
                if let Some([now, most]) = cx.app.level_limits(f).faces {
                    out.add("Faces", format!("{now} of {most}"));
                }
            }
        }
        #[cfg(feature = "native")]
        if let Some(card) = cx.app.level_card() {
            out.add("Says", &card.description);
        }
        out
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !self.read(cx) {
            land::say(ui, Level::Info, "Save the level to give it a name and a picture");
            return;
        }
        self.told(cx);
        let Self { shut, read, .. } = self;
        let Some(Read { facts, starts, .. }) = read else { return };
        let facts = facts.as_ref();
        if let Some(facts) = facts.filter(|f| f.multiplayer())
            && band(ui, shut, "level-plays", "Plays as", "")
        {
            plays(ui, facts);
        }
        if let Some(facts) = facts.filter(|f| f.kind == map::CacheType::Campaign)
            && band(ui, shut, "level-mission", "Mission", "")
        {
            mission(cx, facts, starts);
        }
        let structure = if cx.app.scenario_bsps().len() > 1 { cx.app.areas.rendered.label() } else { String::new() };
        if let Some(facts) = facts {
            let mut open = !shut.contains("level-limits");
            if limits_band(cx, "level-limits", &structure, &mut open) {
                shut.remove("level-limits");
                limits(cx, facts);
            } else {
                shut.insert("level-limits");
            }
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
    let shape = picture.map_or([1, 1], |p| [p.width.max(1), p.height.max(1)]);
    let off = cx.app.picture_off();
    let tip = Tip::new("Set its picture", "The picture the game lists the level by. A press frames another in the world").picture(texture);
    let mut pressed = false;
    let row = Property { id: "level-picture-row", tip: Tip::new("Picture", tip.does), fixed: true, ..Property::default() };
    row.show(ui, |w, _| {
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        pressed = thumbnail(ui, "level-picture", &tip, texture, shape, [w, size::LEVEL_PICTURE]);
    });
    if pressed {
        cx.actions.push(Action::LevelPicture);
    }
}

/// The launch choice takes precedence over the same map in a campaign draft.
fn mission(cx: &Cx<'_, '_>, facts: &MapFacts, cached: &mut Option<(u64, u16, usize)>) {
    use scenario_edit::BlockKind::StartingLocations;
    let app = &*cx.app;
    let draft = app.game_setup.campaign.missions.iter().find(|m| app.campaign_mission_open(&m.map));
    #[cfg(feature = "native")]
    let draft = app.pairing.mission.as_deref().filter(|m| app.campaign_mission_open(&m.map)).or(draft);
    let difficulty = draft.and_then(|m| m.difficulty.as_deref()).map_or_else(|| "Player's choice".to_owned(), |d| {
        let mut name = d.to_owned();
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        name
    });
    let ui = cx.ui;
    shown(ui, "level-difficulty", Tip::new("Difficulty", "The mission's starting difficulty, set in Campaigns"), &difficulty);
    let total = app.session.scenario().map_or(0, |s| s.block(StartingLocations).len());
    let starts = if let Some(bsp) = app.bsp_now().filter(|_| app.session.collision().is_some() && app.areas.rendered.cached().is_some_and(|b| b.len() > 1)) {
        let rev = app.session.placement_rev();
        let here = match *cached {
            Some((r, b, count)) if (r, b) == (rev, bsp) => count,
            _ => {
                let count = app.session.markers().iter().filter(|m| m.block == StartingLocations && app.bsp_at(m.position) == Some(bsp)).count();
                *cached = Some((rev, bsp, count));
                count
            }
        };
        format!("{here} here of {total}")
    } else {
        total.to_string()
    };
    shown(ui, "level-starts", Tip::new("Player starts", "Open Player starts in Level to select a starting location"), &starts);
    if let Some(index) = draft.and_then(|m| m.start) {
        shown(ui, "level-first-start", Tip::new("Starts at", "The starting location chosen for this mission"), &format!("#{index}"));
    }
    let tip = Tip::new("Objectives", "The mission's objective text in the level file");
    match facts.objectives.as_deref() {
        Some([]) => shown(ui, "level-objectives", tip, "None in this level"),
        None => fact(cx, "level-objectives", tip, Err("The mission's objective list could not be read")),
        Some(lines) => {
            for (i, line) in lines.iter().enumerate() {
                let name = format!("Objective {}", i + 1);
                shown(ui, &format!("level-objective-{i}"), Tip { name: &name, ..tip }, line);
            }
        }
    }
}

/// The game types, two across: a tick for each that what is placed in the
/// level makes playable.
fn plays(ui: &Ui, facts: &MapFacts) {
    let games = facts.plays().collect::<Vec<_>>();
    crate::ui::screens::parts::inset(ui, Pad::sides(space::EDGE, 0.0), |width| {
        layout::tiles(ui, width, [size::FORM_INLINE_MIN, size::ROW], 0.0, games.len(), |n, tile| {
            let (name, has, needs) = &games[n];
            let does = if *has { format!("The level has {needs}") } else { format!("It needs {needs}, and the level has none") };
            button::has(ui, &format!("level-plays-{n}"), &Tip::new(name, &does), *has, tile.width());
        });
    });
}

/// How near the level is to what a game can hold.
fn limits(cx: &mut Cx<'_, '_>, facts: &MapFacts) {
    let ui = cx.ui;
    let l = cx.app.level_limits(facts);
    let several = "Each structure has its own limit";
    let row = |id: &str, tip: Tip<'_>, now: usize, most: usize| {
        Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| Limit { id: &format!("{id}-of"), tip, now, most, width: w }.show(ui));
    };
    let faces = Tip::new("Faces", "Solid faces of the ground and walls that players and shots hit").note(several);
    if let Some([now, most]) = l.faces {
        row("level-faces", faces, now, most);
    } else {
        fact(cx, "level-faces", faces, Err("Collision data is unavailable for this structure"));
    }
    if let Some([now, most]) = l.rooms {
        row("level-rooms", Tip::new("Rooms", "What the level is cut into, so that only what can be seen is drawn").note(several), now, most);
    }
    if !facts.multiplayer() {
        return;
    }
    let [now, most, xbox] = l.items;
    row("level-items", Tip::new("Weapons, vehicles", "Those that come back once they are taken, and the powerups with them"), now, most);
    row("level-xbox", Tip::new("On an Xbox", "The same weapons and vehicles, as many as the original game holds. A level with more does not run there"), now, xbox);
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
        (counts.bsps > 0).then(|| crate::ui::kit::words::thousands(counts.faces)).ok_or(NO_SHAPE),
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
    let tip = Tip::new("Level tag", "Holds everything placed in the level").note(&path);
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
            off: Some("This tag belongs to the level"),
        };
        open = field.show(ui) == Some(TagHit::Open);
    });
    if open {
        parts::open_tag(cx, &path, Some(*b"scnr"));
    }
}
