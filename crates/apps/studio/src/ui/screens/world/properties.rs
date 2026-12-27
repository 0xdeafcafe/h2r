//! Properties: what is selected, or the level itself while nothing is
//! (docs/apps/studio/design/world.md, "Select"). A piece of the level
//! picked in the picture says what it is, what it is made of and what can
//! be done with it. So does a placement, or several, a volume, a ready-made
//! structure, and what a press picks that is not placed at all (`seen`).

mod area;
mod placed;
#[cfg(feature = "native")]
mod seen;
#[cfg(feature = "native")]
mod structure;
mod volume;

#[cfg(feature = "native")]
use agent_proto_render::{PickKind, PickRecord, short_tag_name};
use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::nav_view::NavPick;

use super::{land, parts};
#[cfg(feature = "native")]
use crate::app::bsp_areas::AreaAction;
use crate::app::bsp_areas::AreaMode;
#[cfg(feature = "native")]
use crate::app::environment::SkyPick;
#[cfg(feature = "native")]
use crate::app::own_tags::{OwnAction, shared_of};
#[cfg(feature = "native")]
use crate::app::world_pick::Picked;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, MapFacts, Selection};
#[cfg(feature = "native")]
use crate::play::select::selected_object;
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Shown, TagField, TagHit};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{DIM, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// What the pane is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    /// No level is open.
    Nothing,
    /// Nothing is selected: the level itself.
    Level,
    /// A piece of the level picked in the picture.
    Piece,
    /// The placements that are selected.
    Placed,
    /// A trigger volume.
    Volume(usize),
    /// A ready-made structure that stands in the map.
    Structure,
    /// Corners and faces of the level's own shape, open to be changed.
    Shape,
    #[cfg(feature = "native")]
    Sky(SkyPick),
    /// A surface that stops players and shots.
    Surface,
    /// Ground the AI or the bots walk on, and the ways between.
    Ground(NavPick),
    /// A thing the running game made, and its tag where the level has it.
    Loose(Option<TagId>),
    Tag(TagId),
}

pub(super) fn about(app: &App) -> About {
    if !app.session.is_open() {
        return About::Nothing;
    }
    if app.areas.mode == AreaMode::Geometry || app.modeling.session.active.is_some() {
        return About::Shape;
    }
    #[cfg(feature = "native")]
    if let Some(pick) = app.pairing.environment.picked {
        return About::Sky(pick);
    }
    let session = &app.session;
    if session.selected_surface().is_some() {
        return About::Surface;
    }
    if let Some(pick) = session.selected_nav() {
        return About::Ground(pick);
    }
    if let Some(index) = session.selected_volume() {
        return About::Volume(index);
    }
    if session.selected_stood().is_some() {
        return About::Structure;
    }
    #[cfg(feature = "native")]
    if app.world_picked().is_some() {
        return About::Piece;
    }
    let at = app.nav_location().selection();
    #[cfg(feature = "native")]
    let tag = match at {
        // Opening a level goes to its scenario's tag, which is the level.
        Some(Selection::Tag(tag)) if app.tags.tag(tag).is_none_or(|t| t.group.0 != *b"scnr") => Some(tag),
        _ => None,
    };
    match at {
        Some(Selection::Placement(..)) if !session.selection().is_empty() => About::Placed,
        #[cfg(feature = "native")]
        _ if selected_object(app).is_some() => About::Loose(tag),
        #[cfg(feature = "native")]
        _ => tag.map_or(About::Level, About::Tag),
        #[cfg(not(feature = "native"))]
        _ => About::Level,
    }
}

/// What a picked thing is, in one or two words, and what that means.
#[cfg(feature = "native")]
fn kind_words(r: &PickRecord) -> (&str, &'static str) {
    match r.pick_kind() {
        Some(PickKind::Cluster) => ("Structure", "One stretch of the level's ground, walls and roofs. The game calls it a cluster, and draws and lights it as one"),
        Some(PickKind::Instance) => ("Built-in piece", "A piece built into the structure, which can stand in many places. The game calls it instanced geometry"),
        Some(PickKind::Water) => ("Water", "Water the level came with"),
        Some(PickKind::Object) => ("Object", "A thing the game has put in the level"),
        Some(PickKind::Light) => ("Light", "A light that is lit now"),
        Some(PickKind::Flare) => ("Lens flare", "The glare of a light in the eye"),
        Some(PickKind::Decal) => ("Decal", "A picture laid on a surface: a scorch, a sign or a mark"),
        Some(PickKind::Sky) => ("Sky", "What is behind everything"),
        None => (r.kind.as_str(), "The game names it so"),
    }
}

#[cfg(feature = "native")]
fn icon_of(r: &PickRecord) -> Icon {
    match r.pick_kind() {
        Some(PickKind::Water) => Icon::Water,
        Some(PickKind::Light | PickKind::Flare) => Icon::Light,
        Some(PickKind::Sky) => Icon::Sky,
        Some(PickKind::Decal) => Icon::Material,
        _ => Icon::Mesh,
    }
}

/// `Structure 14`: what it is and its number, where it has one.
#[cfg(feature = "native")]
pub(super) fn piece_words(r: &PickRecord) -> String {
    let (kind, _) = kind_words(r);
    match r.cluster.or(r.instance) {
        Some(n) => format!("{kind} {n}"),
        None => match r.definition.as_deref() {
            Some(tag) => format!("{kind}: {}", short_tag_name(tag)),
            None => kind.to_owned(),
        },
    }
}

/// The tag behind a picked thing: what the row is called, what it is for,
/// its whole name and its class.
#[cfg(feature = "native")]
fn tag_of(r: &PickRecord) -> Option<(&'static str, &'static str, &str, &'static str)> {
    let own = |name, does, class| r.definition.as_deref().map(|d| (name, does, d, class));
    match r.pick_kind()? {
        PickKind::Cluster | PickKind::Instance | PickKind::Water => {
            r.shader.as_deref().map(|s| ("Material", "What the part of it that was pressed is drawn with", s, "shad"))
        }
        PickKind::Light => own("Light", "The light's own tag: its colour, reach and flicker", "ligh"),
        PickKind::Flare => own("Lens flare", "What the glare looks like", "lens"),
        PickKind::Decal => own("Picture", "What is laid on the surface", "bitm"),
        PickKind::Object => own("Tag", "What the object is made of", ""),
        PickKind::Sky => None,
    }
}

/// Who lit a light, for a person.
#[cfg(feature = "native")]
fn made_by(source: &str) -> &str {
    match source {
        "placed" => "Placed in the level",
        "object" => "The thing it is on",
        "effect" => "An effect",
        other => other,
    }
}

pub(super) fn shown(ui: &Ui, id: &str, tip: Tip<'_>, words: &str) {
    land::property(ui, id, tip, None, |w| {
        Shown::new(id, tip, words, w).show(ui);
    });
}

/// The step of Undo a value being dragged or typed is part of: it ends when
/// the value is let go.
#[derive(Default)]
struct Steps {
    under_way: bool,
}

impl Steps {
    fn settle(&mut self, cx: &mut Cx<'_, '_>, edited: bool) {
        if edited {
            self.under_way = true;
        } else if self.under_way && !cx.ui.is_any_item_active() {
            self.under_way = false;
            cx.actions.push(Action::SealEdit);
        }
    }
}

/// A value of the level that may not be read yet: it is dim, and says why.
fn fact(cx: &Cx<'_, '_>, id: &str, tip: Tip<'_>, value: Result<String, &str>) {
    match value {
        Ok(words) => shown(cx.ui, id, tip, &words),
        Err(why) => {
            land::property(cx.ui, id, tip, None, |w| {
                Shown { ink: DIM, ..Shown::new(id, tip.note(why), "Not read", w) }.show(cx.ui);
            });
        }
    }
}

pub(super) struct Properties {
    open: [bool; 4],
    /// The open map's header, for the level and the revision it was read at.
    facts: Option<(String, u64, Option<MapFacts>)>,
    placed: placed::Placed,
    volume: volume::Volume,
    #[cfg(feature = "native")]
    structure: structure::Structure,
    #[cfg(feature = "native")]
    seen: seen::Seen,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            open: [true, true, true, false],
            facts: None,
            placed: Default::default(),
            volume: Default::default(),
            #[cfg(feature = "native")]
            structure: Default::default(),
            #[cfg(feature = "native")]
            seen: Default::default(),
        }
    }
}

impl Properties {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        interact::panel(ui, interact::Panel::TagData);
        match about(cx.app) {
            About::Nothing => {
                feedback::empty(ui, "properties-none", Icon::Level, "No level is open", "Open one to work on it", None, room);
            }
            About::Level => scroll(ui, "##world-properties-level", room, || self.level(cx)),
            // Its tool is in hand whenever it is open.
            #[cfg(not(feature = "native"))]
            About::Shape => {
                let more = "The Geometry pane has what can be done with its corners and faces";
                feedback::empty(ui, "properties-shape", Icon::Mesh, "The level's shape is open", more, None, room);
            }
            #[cfg(not(feature = "native"))]
            About::Piece | About::Structure | About::Surface | About::Ground(_) | About::Loose(_) | About::Tag(_) => {
                feedback::empty(ui, "properties-left-out", Icon::Info, "Not in the browser", "What is selected is worked on with a tool the page has not got", None, room);
            }
            #[cfg(feature = "native")]
            About::Piece => scroll(ui, "##world-properties-piece", room, || {
                if let Some(picked) = cx.app.world_picked().cloned() {
                    self.piece(cx, &picked);
                }
            }),
            About::Placed => scroll(ui, "##world-properties-placed", room, || self.placed.draw(cx)),
            About::Volume(index) => scroll(ui, "##world-properties-volume", room, || self.volume.draw(cx, index)),
            #[cfg(feature = "native")]
            About::Structure => scroll(ui, "##world-properties-structure", room, || self.structure.draw(cx)),
            #[cfg(feature = "native")]
            seen => scroll(ui, "##world-properties-seen", room, || match seen {
                About::Shape => self.seen.shape(cx),
                About::Sky(pick) => self.seen.sky(cx, pick),
                About::Surface => self.seen.surface(cx),
                About::Ground(pick) => self.seen.ground(cx, pick),
                About::Loose(tag) => self.seen.loose(cx, tag),
                About::Tag(tag) => self.seen.tag(cx, tag),
                _ => {}
            }),
        }
    }

    #[cfg(feature = "native")]
    fn piece(&mut self, cx: &mut Cx<'_, '_>, picked: &Picked) {
        let ui = cx.ui;
        let r = &picked.record;
        let groups = cx.app.bsp_groups();
        let bsp = r.bsp.and_then(|n| groups.get(usize::from(n))).map(|g| short_tag_name(&g.name).to_owned()).unwrap_or_default();
        form::band(ui, "piece", &piece_words(r), &bsp, &mut self.open[0]);
        if self.open[0] {
            self.about_piece(cx, picked);
        }
        if picked.under.is_empty() {
            return;
        }
        form::band(ui, "piece-under", "Under the pointer too", &picked.under.len().to_string(), &mut self.open[1]);
        if !self.open[1] {
            return;
        }
        let mut chosen = None;
        for (n, under) in picked.under.iter().enumerate() {
            let note = under.shader.as_deref().or(under.definition.as_deref()).map(short_tag_name).unwrap_or_default();
            let does = if under.hidden { "Behind what is seen there. Press to select it" } else { "Press to select it" };
            let (id, words) = (format!("piece-under-{n}"), piece_words(under));
            let row = Row::new(&id, &words).icon(icon_of(under)).note(note).list().dim(under.hidden).does(does);
            if row.show(ui).clicked {
                chosen = Some(n);
            }
        }
        if let Some(n) = chosen {
            let mut rest = picked.under.clone();
            let record = std::mem::replace(&mut rest[n], r.clone());
            rest.sort_by(|a, b| a.distance.total_cmp(&b.distance));
            cx.app.select_world_pick(record, rest);
        }
    }

    #[cfg(feature = "native")]
    fn about_piece(&self, cx: &mut Cx<'_, '_>, picked: &Picked) {
        let ui = cx.ui;
        let (r, source) = (&picked.record, &picked.source);
        let (kind, means) = kind_words(r);
        shown(cx.ui, "piece-kind", Tip::new("What it is", means), kind);
        if let Some((name, does, path, class)) = tag_of(r) {
            let mut hit = None;
            let tip = Tip::new(name, does).note(path);
            let missing = source.tag.is_none();
            let off = match missing {
                true => "The level does not hold this tag itself: a shared map does",
                false => "It is changed in its own tab",
            };
            land::property(ui, "piece-tag", tip, None, |width| {
                let field = TagField { id: "piece-tag", tip, icon: Icon::Material, path, class, missing: false, takes: &[], width, change: Change::None, off: Some(off) };
                hit = field.show(ui);
            });
            if hit == Some(TagHit::Open) {
                let class = <[u8; 4]>::try_from(class.as_bytes()).ok();
                parts::open_tag(cx, path, class);
            }
        }
        if let Some((n, times)) = source.definition {
            let words = if times == 1 { "Once".to_owned() } else { format!("{times} times") };
            let note = format!("Shape {n} of this part of the level");
            shown(
                cx.ui,
                "piece-uses",
                Tip::new("Stands", "How often this piece stands in this part of the level. A change of its shape changes them all").note(&note),
                &words,
            );
        }
        if let Some(by) = &r.source {
            shown(cx.ui, "piece-made-by", Tip::new("Lit by", "What the light comes from"), made_by(by));
        }
        if let Some(on) = &r.owner {
            shown(cx.ui, "piece-owner", Tip::new("On", "The object it is on, as the running game counts them"), on);
        }
        if r.transparent {
            shown(cx.ui, "piece-drawn", Tip::new("Drawn", "It is drawn after what is solid, so what is behind it shows"), "See-through");
        }
        let [x, y, z] = r.point;
        shown(cx.ui, "piece-at", Tip::new("Pressed at", "Where on it the press landed, in world units"), &format!("{x:.2}, {y:.2}, {z:.2}"));
        self.piece_acts(cx, picked);
        if matches!(r.pick_kind(), Some(PickKind::Cluster | PickKind::Instance)) {
            Self::piece_own(cx, picked);
        }
    }

    /// **Only here**: a material of its own for this part of the level, or
    /// the shared one again (docs/apps/studio/click-to-edit.md).
    #[cfg(feature = "native")]
    fn piece_own(cx: &mut Cx<'_, '_>, picked: &Picked) {
        let Some(material) = picked.source.tag else { return };
        let refusal = cx.app.own_refusal();
        let own = shared_of(&cx.app.tags, material).is_some();
        let (id, words, icon, does) = if own {
            ("piece-share", "Back to shared", Icon::Undo, "Gives this part of the level the shared material again, and drops the copy and what was changed of it")
        } else {
            ("piece-own", "Only here", Icon::Pin, "Gives every face of this material in this part of the level a copy of it to change. The rest of the level keeps it")
        };
        let mut hit = false;
        land::acts(cx.ui, |w| hit = Button::new(id, words, does).icon(icon).width(w).off(refusal.as_deref()).show(cx.ui));
        if hit {
            // What is picked in the picture is what is meant.
            cx.actions.push(Action::Own(if own { OwnAction::Share(material) } else { OwnAction::Make { tag: material, here: None } }));
        }
    }

    #[cfg(feature = "native")]
    fn piece_acts(&self, cx: &mut Cx<'_, '_>, picked: &Picked) {
        let ui = cx.ui;
        let (r, area) = (&picked.record, picked.source.area);
        let water = (r.pick_kind() == Some(PickKind::Water))
            .then(|| cx.app.water.built_in.iter().find(|b| r.shader.as_deref() == Some(b.look.as_str())).map(|b| b.id.clone()))
            .flatten();
        let shared = area.is_some_and(|t| {
            let groups = cx.app.bsp_groups();
            groups.iter().flat_map(|g| g.clusters.iter().chain(&g.instances)).any(|row| row.target == t && !row.local)
        });
        let two = area.is_some() || water.is_some();
        land::acts(ui, |w| {
            let half = if two { ((w - space::WORD) * 0.5).floor() } else { w };
            if Button::new("piece-go", "Go to it", "Brings it to the middle of the picture").width(half).show(ui) {
                match area {
                    Some(t) => {
                        cx.app.frame_area(t);
                    }
                    None => parts::go_to(cx.app, r.point, 0.0),
                }
            }
            if two {
                ui.same_line_with_spacing(0.0, space::WORD);
            }
            if let Some(t) = area {
                let off = shared.then_some("A shared map holds this part of the level, so it cannot be saved here");
                let does = "Changes its corners and faces";
                if Button::new("piece-geometry", "Edit its shape", does).tone(Tone::Primary).width(half).off(off).show(ui) {
                    cx.actions.push(Action::Area(AreaAction::Edit(t)));
                }
            } else if let Some(id) = &water
                && Button::new("piece-water", "Style this water", "Takes the Water tool with this water picked").tone(Tone::Primary).width(half).show(ui)
                && let Err(why) = cx.app.take_world_tool(WorldTool::Water).and_then(|()| cx.app.water_select_builtin(id))
            {
                cx.app.info(why);
            }
        });
    }

    /// The level itself.
    fn level(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // A map file opened by itself is no map of the source.
        let named = cx.app.loaded_map().or_else(|| cx.app.session.map_name().filter(|_| cx.app.session.source().is_some()));
        let Some(map) = named.map(str::to_owned) else {
            land::say(ui, Level::Info, "This level has no map file yet");
            return;
        };
        let rev = cx.app.session.world_rev();
        if self.facts.as_ref().is_none_or(|(m, r, _)| *m != map || *r != rev) {
            self.facts = Some((map.clone(), rev, cx.app.map_facts()));
        }
        let name = land::level(cx.app);
        form::band(ui, "level-itself", &name, if name == map { "" } else { &map }, &mut self.open[2]);
        if self.open[2] {
            self.level_facts(cx);
        }
        form::band(ui, "level-file", "File", "", &mut self.open[3]);
        if self.open[3] {
            self.file(cx);
        }
    }

    fn level_facts(&self, cx: &mut Cx<'_, '_>) {
        const NO_SHAPE: &str = "The level's shape has not been read yet";
        const NO_SCRIPTS: &str = if cfg!(feature = "native") { "The level's scripts did not read" } else { "Not read. They need the game's own file, default.xbe, which a disc or a game folder has" };
        const NO_SCENES: &str = if cfg!(feature = "native") { "The level's cinematics did not read" } else { "Not read. They are in the level's scripts, which need the game's own file, default.xbe" };
        let counts = cx.app.level_counts();
        #[cfg(feature = "native")]
        if let Some(c) = cx.app.compare() {
            let words = c.origin.sandbox.map_or_else(|| format!("Halo 1's {}", c.origin.map), |s| format!("Halo 1's {}, {} sandbox", c.origin.map, s.short()));
            let why = c.view.as_ref().err().map(|why| format!("Its Halo 1 level cannot be laid over it: {why}"));
            let tip = Tip::new("Made from", "The level it was converted from. Halo 1 overlay, in View, draws that one over it");
            shown(cx.ui, "level-from", tip.note(why.as_deref().unwrap_or_default()), &words);
        }
        fact(cx, "level-size", Tip::new("Reaches", "How far it goes along X, Y and Z, in world units"), counts.size.map(|_| counts.size_words()).ok_or(NO_SHAPE));
        fact(cx, "level-bsps", Tip::new("Parts", "The BSPs the level is cut into. The game holds one at a time"), Ok(counts.bsps.to_string()));
        fact(cx, "level-faces", Tip::new("Faces", "The triangles of its ground, walls and built-in pieces"), Ok(theme::thousands(counts.faces)));
        let scripts = counts.scripts.map(|_| counts.scripts_words()).ok_or(NO_SCRIPTS);
        fact(cx, "level-scripts", Tip::new("Scripts", "What the level does by itself"), scripts);
        let scenes = counts.cinematics.map(|_| counts.cinematics_words()).ok_or(NO_SCENES);
        fact(cx, "level-cinematics", Tip::new("Cinematics", "The scenes its scripts play"), scenes);
        let types = self.facts.as_ref().and_then(|(_, _, f)| f.as_ref()).map(|f| match f.game_types.as_slice() {
            [] => "None".to_owned(),
            types => types.join(", "),
        });
        let tip = Tip::new("Game types", "Those whose starts, flags, hills or balls are placed in it");
        fact(cx, "level-game-types", tip, types.ok_or("The map file did not open"));
        #[cfg(feature = "native")]
        {
            Self::drawn(cx);
            let off = cx.app.picture_off();
            land::acts(cx.ui, |w| {
                let does = "The picture, the name and the description the game lists the level by";
                if Button::new("level-picture", "Set its picture\u{2026}", does).width(w).off(off).show(cx.ui) {
                    cx.actions.push(Action::LevelPicture);
                }
            });
        }
    }

    /// Which part of a level of several the game draws.
    #[cfg(feature = "native")]
    fn drawn(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let list = cx.app.scenario_bsps();
        if list.len() < 2 {
            return;
        }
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

    fn file(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(facts) = self.facts.as_ref().and_then(|(_, _, f)| f.as_ref()) else {
            land::say(ui, Level::Warning, "The map file did not open");
            return;
        };
        let (size, sum, path) = (format!("{} MB", facts.megabytes()), facts.checksum_hex(), facts.scenario_path.clone());
        shown(cx.ui, "level-file-size", Tip::new("Size", "How big the map file says it is"), &size);
        shown(cx.ui, "level-file-sum", Tip::new("Checksum", "The number the map file carries to say it is whole"), &sum);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: &str, more: serde_json::Value) -> PickRecord {
        let mut v = serde_json::json!({
            "id": [1, 2], "key": "1:2", "kind": kind, "label": "", "distance": 1.0, "point": [0.0, 0.0, 0.0], "tested": "triangles",
        });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_piece_is_called_by_what_it_is_and_its_number() {
        let ground = record("cluster", serde_json::json!({"cluster": 14, "shader": "levels\\a\\shaders\\rock"}));
        assert_eq!(piece_words(&ground), "Structure 14");
        assert_eq!(tag_of(&ground).map(|(name, _, path, class)| (name, path, class)), Some(("Material", "levels\\a\\shaders\\rock", "shad")));
        let hog = record("object", serde_json::json!({"definition": "objects\\vehicles\\warthog\\warthog"}));
        assert_eq!(piece_words(&hog), "Object: warthog");
        assert_eq!(tag_of(&hog).map(|t| t.0), Some("Tag"));
        assert!(tag_of(&record("decal", serde_json::json!({}))).is_none(), "nothing stands behind it");
        assert_eq!(made_by("effect"), "An effect");
    }

    #[test]
    fn with_no_level_there_is_nothing_to_say() {
        assert_eq!(about(&App::new()), About::Nothing);
    }
}
