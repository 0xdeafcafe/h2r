//! The World: a level open for editing, with one tool in hand
//! (docs/apps/studio/design/world.md). The picture is the document; the
//! strip, the bar over the picture and the pane at the right are those of
//! the tool in hand ([`hand::Hand`]). The browser has the tools of
//! [`hand::all`] that need nothing but the level, and a picture of its own
//! (docs/apps/studio-web/viewport-desk.md, "The shell").

pub(in crate::ui) mod arrange;
mod aside;
mod blockout;
mod building;
mod camera;
mod colours;
mod creatures;
pub(super) mod day;
mod events;
mod fog;
#[cfg(feature = "native")]
mod gauges;
mod geometry;
mod goto;
mod ground;
mod hand;
mod keyed;
mod entries;
mod items;
mod join;
mod joining;
pub(super) mod land;
#[cfg(feature = "native")]
mod lay;
mod light;
pub(super) mod level;
mod level_picture;
#[cfg(not(feature = "native"))]
mod page_game;
mod open_edges;
mod links;
mod marks;
mod materials;
#[cfg(feature = "native")]
mod said;
mod measure;
mod metres;
pub(super) mod mode;
mod paint;
pub(super) mod parts;
#[cfg(feature = "native")]
pub(in crate::ui) mod other_games;
mod path;
#[cfg(feature = "native")]
mod physics;
#[cfg(feature = "native")]
pub(in crate::ui) mod pieces;
#[cfg(not(feature = "native"))]
#[path = "browser_pieces.rs"]
pub(in crate::ui) mod pieces;
mod place;
#[cfg(feature = "native")]
mod playtest;
mod properties;
#[cfg(feature = "native")]
mod round;
pub(super) mod sky;
mod slice;
mod squads;
#[cfg(not(feature = "native"))]
mod structure_cuts;
mod structures;
#[cfg(feature = "native")]
pub(super) use squads::TEAMS;
pub(super) mod swatch;
mod takes;
pub(super) mod view;
pub(in crate::ui) use view::{request_camera, request_show};
mod water;
#[cfg(feature = "native")]
mod whole;

#[cfg(feature = "native")]
use game_values::limits::Near;

use crate::app::env_tab;
use crate::app::interact::{Payload, Target};
use crate::app::level_tab::LevelTab;
#[cfg(feature = "native")]
use crate::app::shell::LinkPage;
use crate::app::shell::Page;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
#[cfg(feature = "native")]
use crate::app::dock;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::{self, Tool, ToolHit};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{Area, Pad};
#[cfg(feature = "native")]
use crate::ui::kit::{card, report};
use crate::ui::kit::{bar, feedback, key_strip, keys};
use crate::ui::shell::{Bars, Cell, Cx, NOT_BESIDE, Pane, Place, Screen, Status, level_drag};
use crate::ui::{Studio, interact};
use crate::viewport::GizmoOp;
#[cfg(not(feature = "native"))]
use crate::viewport::action::queued;
#[cfg(not(feature = "native"))]
use crate::viewport::edit_picture::Land;
pub(in crate::ui) use hand::Hand;
use properties::Properties;

pub(super) use level::Level;

const PROPERTIES: &str = "properties";

/// The tools that are written, in the strip's order.
pub(super) fn tools() -> Vec<WorldTool> {
    let mut tools: Vec<_> = hand::all().iter().map(|h| h.tool()).collect();
    tools.sort();
    tools
}

/// Whether the World is this screen's: an open level of Halo 2, or none,
/// with the level or a thing of it in front. A raw reference level uses
/// its own read-only screen in the same World layout.
#[cfg(feature = "native")]
pub(in crate::ui) fn shows(app: &App) -> bool {
    app.front_page() == Page::World && app.loaded_halo1().is_none() && app.campaign_evolved_view().is_none() && Studio::world_has(app)
}

pub(in crate::ui) fn variant_looks(cx: &mut Cx<'_, '_>) {
    #[cfg(feature = "native")]
    {
        view::show(cx);
        bar::gap(cx.ui);
        view::light(cx);
    }
    #[cfg(not(feature = "native"))]
    view::draw(cx, false);
}

#[cfg(feature = "native")]
pub(in crate::ui) const VARIANT_LOOKS_WIDTH: f32 = view::SHOW_W + bar::DOCUMENT_GAP + view::LIGHT_W;
#[cfg(not(feature = "native"))]
pub(in crate::ui) const VARIANT_LOOKS_WIDTH: f32 = view::WIDTH;

/// The level with the open Forge variant shown on it, or the game's picture
/// while that plays. False when there is none.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn variant_level(cx: &mut Cx<'_, '_>) -> bool {
    cx.app.apply_camera_lens();
    let game = page_game::picture(cx);
    level_by(cx, game)
}

pub(in crate::ui) fn variant_snap(cx: &mut Cx<'_, '_>) {
    parts::snap(cx);
}

/// The browser opens Halo 2's levels alone.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn shows(app: &App) -> bool {
    app.front_page() == Page::World
}

/// A map variant uses the World's viewport and a separate dock layout.
/// Only a host that can open a variant supplies this document.
pub(in crate::ui) struct Variant {
    pub document: fn(&mut Cx<'_, '_>),
    pub tools: fn(&mut Cx<'_, '_>),
    pub strip: fn(&mut Cx<'_, '_>),
    pub pane: fn(&str, &mut Cx<'_, '_>),
    pub status: fn(&App) -> Status,
}

/// A Library selection supplies a Properties title and, for cuts with
/// openings, a table under the picture. Either pane can be put away.
struct Inspection {
    key: String,
    title: String,
    table: Option<Pane>,
    draw: fn(&mut Cx<'_, '_>),
}

pub(super) struct World {
    /// Every tool, in the strip's order.
    hands: Vec<Box<dyn Hand>>,
    /// The tool that was in hand last frame.
    held: WorldTool,
    /// The handles the picture had then. Others mean a menu of the picture
    /// changed them.
    op: GizmoOp,
    /// The pane to bring in front once the tool that has it is in hand.
    bring: Option<&'static str>,
    /// The work that is no tool's, and what of it was in front last frame.
    asides: aside::Asides,
    beside: Vec<aside::Aside>,
    /// The frame of the level's picture as the last frame left it.
    framing: Option<crate::viewport::framing::Framing>,
    /// The piece carried over the picture last frame: its model stands under
    /// the pointer.
    carried: Option<String>,
    /// The structure carried over it now, and the point under the pointer.
    structure: Option<(String, scenario_edit::geometry::Vec3)>,
    /// The play session supplies its drawer only during a round.
    game: Option<fn(&mut Cx<'_, '_>)>,
    #[cfg(feature = "native")]
    take_controls: bool,
    properties: Properties,
    inspection: Option<Inspection>,
    go: goto::Go,
    colours: colours::Together,
    /// What the browser's picture lacks of the level.
    #[cfg(not(feature = "native"))]
    gaps: usize,
    /// What the browser's viewport says of a move that is typed.
    #[cfg(not(feature = "native"))]
    moving: Option<String>,
}

impl Default for World {
    fn default() -> Self {
        let mut hands = hand::all();
        hands.sort_by_key(|h| h.tool());
        Self {
            hands,
            held: WorldTool::Select,
            op: GizmoOp::Translate,
            bring: None,
            inspection: None,
            asides: Default::default(),
            beside: Vec::new(),
            framing: None,
            carried: None,
            structure: None,
            game: None,
            #[cfg(feature = "native")]
            take_controls: false,
            properties: Properties::default(),
            go: Default::default(),
            colours: Default::default(),
            #[cfg(not(feature = "native"))]
            gaps: 0,
            #[cfg(not(feature = "native"))]
            moving: None,
        }
    }
}

/// Why the tools rest while the game has the keyboard and the mouse.
#[cfg(feature = "native")]
fn playing(app: &App) -> Option<&'static str> {
    app.pairing.input.captured().then_some(crate::ui::game_view::CAPTURED_REASON)
}

/// Why they rest while the game in the page has them.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn playing(app: &App) -> Option<&'static str> {
    app.pairing.game.focused().then_some(crate::play::game::CAPTURED)
}

fn strip_tool(ui: &dear_imgui_rs::Ui, app: &mut App, hand: &dyn Hand, now: WorldTool) -> Option<ToolHit> {
    let tool = hand.tool();
    let off = playing(app).map(str::to_owned).or_else(|| app.world_tool_off(tool));
    let part = Tool::new(tool.id(), hand.icon(), hand.name(), hand.does())
        .key(Bound::Shell(Command::Take(tool)))
        .on(tool == now)
        .off(off.as_deref());
    let hit = if hand.has_others() { part.more().answer(ui) } else { part.answer(ui) };
    if hit.is_some() && let Err(why) = app.take_world_tool(tool) {
        app.info(why);
    }
    hit
}

/// Whether the whole level is open in the Geometry tool.
fn whole(app: &App) -> bool {
    app.bsp.whole.is_some()
}

/// What a thing carried over the picture is, for `App::drop_check`: a tag
/// or a structure of the Library, or a row of the Level pane.
enum Load {
    Tag(Payload),
    Copy(scenario_edit::BlockKind, usize),
    /// A structure of the player's own pack, by its key.
    Structure(String),
}

fn load(cargo: &Cargo) -> Option<Load> {
    match cargo {
        Cargo::Tag { path, class } => Some(Load::Tag(Payload::Tag(format!("tag:{class}:{path}")))),
        Cargo::Thing(thing) => level::entry_of(thing).map(|(kind, i)| Load::Copy(kind, i)),
        Cargo::Structure(key) => Some(Load::Structure(key.clone())),
        _ => None,
    }
}

impl World {
    fn variant(app: &App) -> Option<Variant> {
        crate::ui::forge_variant::page(app)
    }

    fn caption(ui: &dear_imgui_rs::Ui, frame: Area, name: &str, facts: &str) {
        let inset = frame.pad(Pad::all(space::WORD));
        let (min, max) = inset.corners();
        let foot = key_strip::top(ui).filter(|top| (min[1]..max[1]).contains(top)).map_or(max[1], |top| top - space::WORD);
        bar::facts(ui, [min[0], foot], inset.width(), name, facts);
    }

    fn player_view(&self, _app: &App) -> bool {
        #[cfg(feature = "native")]
        if self.game.is_some() {
            return _app.pairing.view.mode() == crate::play::camera::Mode::Player;
        }
        #[cfg(feature = "native")]
        {
            false
        }
        #[cfg(not(feature = "native"))]
        {
            page_game::by_the_spartan(_app)
        }
    }

    fn at(&self, tool: WorldTool) -> usize {
        // A tool with no hand yet has Select's.
        self.hands.iter().position(|h| h.tool() == tool).unwrap_or(0)
    }

    fn hand(&self, app: &App) -> &dyn Hand {
        self.hands[self.at(app.world_tool())].as_ref()
    }

    /// Follow the tool in hand. The keys, the socket and the picture's own
    /// menus change it too: what they armed or turned to is the tool that
    /// is taken.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        let view = &cx.studio.viewport;
        if cx.app.world_tool() == self.held && view.modal.is_none() {
            let own = self.hands[self.at(self.held)].arms();
            let tag = view.placing_tag.as_deref().filter(|tag| Some(*tag) != own);
            let placing = view.placing.is_some() || view.placing_label.is_some() || tag.is_some();
            let asked = if view.drawing_volume {
                Some(WorldTool::Volume)
            } else if placing {
                Some(WorldTool::Place)
            } else if view.op != self.op && self.held.arranges() && !whole(cx.app) {
                Some(arrange::tool_of(view.op))
            } else {
                None
            };
            if let Some(tool) = asked.filter(|tool| *tool != self.held)
                && let Err(why) = cx.app.take_world_tool(tool)
            {
                cx.app.info(why);
                cx.studio.viewport.disarm();
            }
        }
        let tool = cx.app.world_tool();
        if tool != self.held {
            let armed = self.armed(cx);
            let was = std::mem::replace(&mut self.held, tool);
            let before = self.at(was);
            self.hands[before].put_away(cx);
            armed.put_back(cx);
            let now = self.at(tool);
            self.hands[now].taken(cx);
            // The Sky's, the Light's and the Squad's tabs go with their tool.
            // Work that is no tool's stays in front.
            #[cfg(feature = "native")]
            {
                let (left, tab) = (LevelTab::of_tool(was), LevelTab::of_tool(tool));
                if tab != left && (tab != LevelTab::Outliner || cx.app.level_tab() == Some(left)) {
                    cx.app.choose_level_tab(tab);
                }
            }
            let first = self.hands[now].panes(cx.app).iter().find(|p| p.place == Place::Right).map(|p| p.id);
            self.bring = Some(first.unwrap_or(PROPERTIES));
            crate::perf::keep_drawing("world tool");
        }
        self.op = cx.studio.viewport.op;
        #[cfg(feature = "native")]
        place::coming(cx, self.carried.take());
        let now = self.at(tool);
        self.hands[now].frame(cx);
        cx.app.update_bsp();
        cx.studio.viewport.tools.measure.show();
    }

    /// The picture is drawn: the tool in hand has the view as it was left.
    fn drawn(&mut self, cx: &mut Cx<'_, '_>) {
        let now = self.at(self.held);
        // Whether X, Y and Z begin a run, for the strip along the picture.
        cx.studio.viewport.axis_runs = arrange::run_of(cx.app.world_tool()).is_some();
        self.hands[now].drawn(cx);
    }

    /// What the picture was armed with by whoever took this tool, which the
    /// one put away would disarm.
    fn armed(&self, cx: &Cx<'_, '_>) -> Armed {
        let view = &cx.studio.viewport;
        match cx.app.world_tool() {
            WorldTool::Place => Armed { placing: view.placing, label: view.placing_label, tag: view.placing_tag.clone() },
            _ => Armed::default(),
        }
    }

    /// The panel's tab says a tool of the old panel is in front, or the
    /// Sky's, the Light's or the Squad's: bring the pane that has it. The
    /// Outliner's puts those tools away, so what is picked has the pane.
    #[cfg(feature = "native")]
    fn follow_tab(&mut self, cx: &mut Cx<'_, '_>) {
        Studio::world_lens(cx.app);
        let tool = match cx.app.level_tab() {
            Some(LevelTab::Environment) => Some(WorldTool::Sky),
            Some(LevelTab::Lighting) => Some(WorldTool::Light),
            Some(LevelTab::Encounters) => Some(WorldTool::Squad),
            Some(LevelTab::Geometry) => Some(WorldTool::Geometry),
            // It has no tool of its own, and none of another tab's.
            Some(LevelTab::Outliner) => {
                let others = |tool| LevelTab::of_tool(tool) != LevelTab::Outliner;
                (others(self.held) && others(cx.app.world_tool())).then_some(WorldTool::Select)
            }
            _ => None,
        };
        if let Some(tool) = tool.filter(|tool| *tool != self.held && *tool != cx.app.world_tool())
            && let Err(why) = cx.app.take_world_tool(tool)
        {
            cx.app.info(why);
            // Said once: the tab does not ask for it again.
            cx.app.choose_level_tab(LevelTab::Outliner);
        }
    }

    /// Work that is no tool's came in front or was put away: bring its pane,
    /// or what is there after it.
    fn follow_asides(&mut self, cx: &mut Cx<'_, '_>) {
        let beside = aside::here(cx.app);
        if let Some(new) = beside.iter().find(|a| !self.beside.contains(a)) {
            self.bring = Some(new.id());
        } else if let Some(gone) = self.beside.iter().find(|a| a.tab().is_none() && !beside.contains(a) && cx.app.frame.panes.rect(a.id()).is_some()) {
            // The one in front was put away: another that is still there has
            // its place, before what is picked does. One that went with its
            // tab leaves the place to the tool that was taken.
            let place = gone.pane().place;
            self.bring = beside.iter().rfind(|a| a.pane().place == place).map(|a| a.id());
        }
        self.beside = beside;
    }

    /// Something of the window is carried over the picture.
    fn landing(&mut self, cx: &mut Cx<'_, '_>, a: [f32; 2], b: [f32; 2]) {
        if playing(cx.app).is_some() || !drag::carrying() {
            return;
        }
        if let Some(open) = level_drag::land(cx.ui, a, b) {
            level_drag::open(cx.app, cx.actions, open);
            return;
        }
        let app = &*cx.app;
        if drag::linking() {
            if let Some((kind, index)) = cx.studio.viewport.link_pick(&app.session, &app.layers) {
                cx.actions.extend(crate::ui::interact::link_target(cx.ui, app, a, b, Target::Placement(kind, index)));
            } else {
                drag::link_target(cx.ui, a, b, |_| Err("There is no placed tag under the pointer".into()));
            }
            return;
        }
        let at = cx.studio.viewport.under.as_ref().and_then(|ray| app.session.surface_hit_visible(ray, &app.layers));
        let over = &mut self.carried;
        let structure = &mut self.structure;
        let dropped = drag::land(cx.ui, a, b, |carried| {
            let load = load(&carried.what)?;
            let Some(at) = at else { return Some(Err("Drop it on the ground or a wall".to_owned())) };
            Some(match load {
                Load::Tag(payload) => {
                    let said = app.drop_check(&payload, &Target::Viewport { at });
                    if let (Ok(_), Payload::Tag(asset)) = (&said, payload) {
                        *over = Some(asset);
                    }
                    said
                }
                Load::Copy(kind, _) => match app.session.add_refusal(kind) {
                    Some(why) => Err(why.to_owned()),
                    None => Ok("Puts a copy here".to_owned()),
                },
                Load::Structure(key) => match app.structures_off() {
                    Some(why) => Err(why.to_owned()),
                    None => {
                        *structure = Some((key, at));
                        Ok(joining::size(app).unwrap_or_else(|| if app.structures_unsaved() {
                            "Stands it here. The map is built with it once it is saved"
                        } else {
                            "Stands it here and builds the map again"
                        }.to_owned()))
                    }
                },
            })
        });
        let (Some(carried), Some(at)) = (dropped, at) else { return };
        cx.actions.extend(match load(&carried.what) {
            Some(Load::Tag(payload)) => Some(Action::Drop { payload, target: Target::Viewport { at } }),
            Some(Load::Copy(kind, i)) => Some(Action::PlaceAt(kind, Some(i), at)),
            Some(Load::Structure(key)) => {
                self.structure = None;
                if let Err(why) = cx.app.stand_structure(&key, at) {
                    cx.app.info(why);
                }
                None
            }
            None => None,
        });
    }
}

/// The mark on the place a saved check was gone to
/// (docs/apps/studio/level-checks.md, "Pages").
#[cfg(feature = "native")]
fn checked_place(cx: &mut Cx<'_, '_>, area: Area) {
    if playing(cx.app).is_some() {
        return;
    }
    let Some((at, words)) = cx.app.play_check_place() else { return };
    let Some(at) = cx.app.session.camera().project(at, area.width() / area.height().max(1.0)) else { return };
    report::points(cx.ui, area, &[report::Point { id: None, at, label: "!", caption: &words, status: feedback::Level::Error, selected: true }], false);
}

/// What the picture was armed with, over a change of tools.
#[derive(Default)]
struct Armed {
    placing: Option<(scenario_edit::BlockKind, Option<usize>)>,
    label: Option<scenario_edit::LabelKind>,
    tag: Option<String>,
}

impl Armed {
    fn put_back(self, cx: &mut Cx<'_, '_>) {
        let view = &mut cx.studio.viewport;
        if self.placing.is_some() || self.label.is_some() || self.tag.is_some() {
            (view.placing, view.placing_label, view.placing_tag) = (self.placing, self.label, self.tag);
        }
    }
}

impl Screen for World {
    fn id(&self) -> &'static str {
        "world"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::World && shows(app) || page == app.front_page() && Self::variant(app).is_some()
    }

    fn kept_as(&self, app: &App) -> &'static str {
        if Self::variant(app).is_some() { "forge" } else { self.id() }
    }

    /// Its picture as it was last drawn: the World's camera, its keys and
    /// the tool in hand are one, and are the page's in front.
    #[cfg(feature = "native")]
    fn beside(&self, app: &App, page: Page) -> Result<(), String> {
        if page != Page::World {
            return Err(NOT_BESIDE.to_owned());
        }
        let front = app.front_page() == Page::World;
        if app.loaded_halo1().is_some() || app.campaign_evolved_view().is_some() || front && !Studio::world_has(app) {
            return Err("Only a Halo 2 level can stand beside another page yet".to_owned());
        }
        Ok(())
    }

    #[cfg(not(feature = "native"))]
    fn beside(&self, _app: &App, page: Page) -> Result<(), String> {
        Err(if page == Page::World { "The level cannot stand beside another page in the browser yet" } else { NOT_BESIDE }.to_owned())
    }

    #[cfg(feature = "native")]
    fn rest(&mut self, cx: &mut Cx<'_, '_>) {
        let area = Area::here(cx.ui, cx.room);
        let Some(picture) = cx.studio.play.resting_picture(cx.ui, cx.app, cx.gpu, area.size()) else {
            if let Some(why) = cx.app.pairing.level_view.failure() {
                feedback::empty(cx.ui, "world-rests", Icon::Level, "Nothing draws this level", why, None, cx.room);
            } else {
                feedback::empty(cx.ui, "world-rests", Icon::Level, "Drawing the level\u{2026}", "Press here to go to it", None, cx.room);
            }
            return;
        };
        area.draw(cx.ui, |frame| {
            let (min, max) = frame.corners();
            card::cover(cx.ui, picture, min, max, [0.5; 2]);
            Self::caption(cx.ui, frame, "As it was last drawn", "");
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(variant) = Self::variant(cx.app) {
            (variant.document)(cx);
            return;
        }
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        if let Some(id) = self.bring.take() {
            cx.show_pane(id);
        }
        cx.app.follow_outlines();
        // A part of the sky or of the light is asked for: its pane comes in
        // front, opens it and has done with it.
        let showing_environment = cx.app.env_tab.want.is_some_and(|id| env_tab::tab_of(id) == LevelTab::of_tool(self.held));
        if showing_environment {
            cx.show_pane(if self.held == WorldTool::Light { "light" } else { "sky" });
        }
        self.colours.follow(cx, showing_environment);
        // Cmd+L is the search of the tags, and Place asks for the pieces. The
        // pane clears both.
        if cx.app.frame.library.focus || cx.app.world.pieces_asked {
            cx.show_pane("library");
        }
        if interact::find_requested(interact::Panel::Outliner) {
            cx.show_pane("level");
        }
        #[cfg(feature = "native")]
        if std::mem::take(&mut cx.studio.more_asked.find) {
            interact::find(interact::Panel::Outliner);
        }
        // The structure picker belongs to the Geometry hand.
        #[cfg(feature = "native")]
        if std::mem::take(&mut cx.studio.more_asked.bsps) {
            if let Err(why) = cx.app.take_world_tool(WorldTool::Geometry) {
                cx.app.info(why);
            } else {
                cx.show_pane("geometry-structure");
            }
        }
        #[cfg(feature = "native")]
        {
            cx.studio.play.prepare_world(cx.app);
            let running = view::in_play(cx.app) || cx.app.pairing.play_state == crate::play::warm::PlayState::Playing;
            if running && self.game.is_none() {
                self.bring = Some("game");
            }
            self.game = running.then_some(crate::ui::play::game_pane);
            if std::mem::take(&mut self.take_controls) && view::in_play(cx.app) {
                // dear-imgui-rs calls the no-argument SetWindowFocus overload
                // here. It focuses this document on either side of a split.
                ui.set_window_focus(None);
                if ui.is_window_focused() {
                    cx.app.pairing.input.request_capture();
                }
            }
            self.follow_tab(cx);
        }
        #[cfg(feature = "native")]
        self.follow_asides(cx);
        self.settle(cx);
        #[cfg(not(feature = "native"))]
        self.follow_asides(cx);
        // Tab takes the Geometry tool here, and puts it away.
        if playing(cx.app).is_none() && cx.focused && WorldTool::Geometry.key().is_some() {
            keys::hold_tab();
        }
        #[cfg(feature = "native")]
        {
            if structures::follow(cx, &mut self.inspection) {
                self.bring = None;
            }
            let ([x, y], [w, h]) = (area.corners().0, area.size());
            cx.app.frame.dock_seen.push((dock::Panel::World, dock::Area::new(x, y, w, h)));
            let shown = cx.studio.take_world_picture(cx.app);
            level_picture::lend(cx, self.framing.take());
            without_shots(cx, |cx| cx.studio.draw_world_picture(ui, cx.app, cx.gpu, shown, cx.actions));
            level_picture::take_back(cx, &mut self.framing);
            if self.framing.is_some()
                && let Some(drawn) = cx.app.frame.world.drawn
                && let Some((texture, frame)) = cx.studio.play.last_picture(cx.app)
                && frame == drawn.frame
            {
                cx.studio.viewport.crop_source = Some((texture, frame, drawn.shown));
            }
            self.drawn(cx);
            // The status bar says what the tool in hand does. The picture's own
            // line stands while the game has the keys or a move is typed.
            if playing(cx.app).is_none() && cx.studio.viewport.modal.is_none() {
                cx.studio.hint = None;
            }
        }
        #[cfg(not(feature = "native"))]
        {
            if page_game::draw(cx) {
                return;
            }
            if structures::follow(cx, &mut self.inspection) {
                self.bring = None;
            }
            let shown = self.picture(cx);
            self.drawn(cx);
            if !shown {
                return;
            }
        }
        #[cfg(feature = "native")]
        let foot = self.colours.over(cx, area.corners().0, area.size());
        #[cfg(not(feature = "native"))]
        let foot = false;
        let (min, max) = area.corners();
        self.landing(cx, min, max);
        #[cfg(feature = "native")]
        checked_place(cx, area);
        joining::follow(cx, area, self.structure.take());
        let facts = if foot || self.player_view(cx.app) { None } else { self.hand(cx.app).facts(cx.app) };
        if let Some((name, facts)) = &facts {
            Self::caption(ui, area, name, facts);
        }
        // The colours of the whole level have the picture's foot.
        #[cfg(feature = "native")]
        if !foot {
            said::draw(cx, area, facts.is_some());
        }
        #[cfg(feature = "native")]
        {
            // Under the word at the top of a level as it was, and the name of
            // the part that is edited.
            let word = if cx.app.level_colours_open() { size::TOOL + space::WORD } else { 0.0 };
            let under = word.max(cx.studio.viewport.mesh_label_foot());
            let corner = area.pad(Pad { top: space::WORD + under, ..Pad::all(space::WORD) });
            if !structures::ask(cx, corner) {
                self.bake_ask(cx, corner);
            }
        }
        #[cfg(not(feature = "native"))]
        structures::ask(cx, area.pad(Pad::all(space::WORD)));
        structures::settle(cx);
        open_edges::follow(cx);
        self.go.show(cx);
        crate::ui::kit::touch::settle_cursor(ui);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if Self::variant(app).is_some() {
            return vec![
                Pane::new("forge-palette", "Palette", Icon::Crate, Place::Left).size(size::LEFT.0),
                Pane::new("forge-variant", "Forge variant", Icon::Settings, Place::Right).size(size::RIGHT.0),
            ];
        }
        let mut panes = self.hand(app).panes(app);
        let (title, icon) = if app.world_tool() == WorldTool::Volume && app.session.selected_volume().is_some() {
            ("Volume", Icon::Volume)
        } else {
            ("Properties", Icon::Settings)
        };
        panes.push(Pane::new(PROPERTIES, title, icon, Place::Right).size(size::RIGHT.0));
        panes.extend(self.inspection.as_ref().and_then(|cut| cut.table));
        if self.game.is_some() {
            panes.push(Pane::new("game", "Game", Icon::Play, Place::Right).size(size::RIGHT.0));
        }
        panes.extend(aside::here(app).into_iter().map(aside::Aside::pane));
        panes.extend(colours::panes(app));
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some("level")
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id == PROPERTIES && let Some(cut) = &self.inspection {
            return Some(cut.title.clone());
        }
        if id == "forge-palette" {
            Some("Forge palette".to_owned())
        } else {
            colours::pane_title(app, id)
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let count = parts::count(app);
        (id == PROPERTIES && self.inspection.is_none() && count > 1).then(|| count.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if let Some(variant) = Self::variant(cx.app) {
            return (variant.pane)(id, cx);
        }
        if let Some(cut) = &self.inspection && cut.table.is_some_and(|table| table.id == id) {
            return (cut.draw)(cx);
        }
        match id {
            PROPERTIES => self.properties.draw(cx),
            "game" => {
                if let Some(draw) = self.game {
                    draw(cx);
                }
            }
            _ if self.asides.draw(id, cx) => {}
            _ if self.colours.draw(id, cx) => {}
            _ => {
                let n = self.at(cx.app.world_tool());
                self.hands[n].pane(id, cx);
            }
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: true }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(variant) = Self::variant(cx.app) {
            return (variant.tools)(cx);
        }
        let (ui, w) = (cx.ui, cx.room[0]);
        let n = self.at(cx.app.world_tool());
        let round = self.game.is_some() && (self.player_view(cx.app) || cx.app.world_tool() == WorldTool::Select);
        let width = view::width(cx, round);
        let right_width = width + if cx.app.scenario_bsps().len() > 1 { crate::ui::areas::BSP_WIDTH + bar::DOCUMENT_NEXT } else { 0.0 };
        let rests = playing(cx.app);
        let _rests = crate::ui::kit::touch::disabled::off(ui, rests);
        #[cfg(feature = "native")]
        let shows_first = !round && colours::in_front(cx.app);
        #[cfg(feature = "native")]
        let colours = if round || shows_first { 0.0 } else { colours::width(ui, cx.app) };
        #[cfg(feature = "native")]
        let right = right_width + colours;
        #[cfg(not(feature = "native"))]
        let right = right_width;
        bar::tools(ui, "world-more", w, right, |end, room| match end {
            bar::End::Left => {
                #[cfg(feature = "native")]
                if shows_first {
                    colours::tools(ui, cx.app);
                    return;
                }
                let whole = std::mem::replace(&mut cx.room[0], room);
                #[cfg(feature = "native")]
                if round {
                    self.take_controls |= view::play_options(cx);
                }
                if !round {
                    self.hands[n].options(cx);
                }
                cx.room[0] = whole;
            }
            bar::End::Right => {
                #[cfg(feature = "native")]
                if !round && !shows_first {
                    colours::tools(ui, cx.app);
                }
                view::draw(cx, round);
            }
        });
        // The World's keys go on after a press here.
        if rests.is_none() {
            interact::viewport(ui);
        }
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(variant) = Self::variant(cx.app) {
            return (variant.strip)(cx);
        }
        let ui = cx.ui;
        let now = cx.app.world_tool();
        let rests = playing(cx.app);
        let mut group = None;
        for hand in &mut self.hands {
            let tool = hand.tool();
            if group.is_some_and(|g| g != tool.group()) {
                bar::strip_gap(ui);
            }
            group = Some(tool.group());
            let hit = strip_tool(ui, cx.app, hand.as_ref(), now);
            if hand.has_others() {
                button::fly_out(ui, tool.id(), hit == Some(ToolHit::More), || {
                    if rests.is_some() {
                        ui.close_current_popup();
                    } else {
                        hand.others(cx);
                    }
                });
            }
        }
        if rests.is_none() {
            interact::viewport(ui);
        }
    }

    fn status(&self, app: &App) -> Status {
        if let Some(variant) = Self::variant(app) {
            return (variant.status)(app);
        }
        if self.player_view(app) {
            let hint = Self::player_hint(app).to_owned();
            #[cfg(feature = "native")]
            let hint = said::hint(app).unwrap_or(hint);
            #[cfg(feature = "native")]
            let cells = Vec::new();
            #[cfg(not(feature = "native"))]
            let cells = page_game::cells(app);
            return Status { hint, cells };
        }
        let hand = self.hand(app).status(app);
        let hint = if app.session.is_open() { hand.hint } else { "Open a level to work on it.".to_owned() };
        let hint = open_edges::hint(app).unwrap_or(hint);
        let hint = level_picture::hint(app).unwrap_or(hint);
        // A picture that went away under a drag has nothing to say of it.
        let hint = drag::carrying().then(|| joining::hint(app)).flatten().unwrap_or(hint);
        #[cfg(feature = "native")]
        let hint = said::hint(app).unwrap_or(hint);
        #[cfg(not(feature = "native"))]
        let hint = self.moving.clone().unwrap_or(hint);
        let mut cells = hand.cells;
        let hint = colours::status(app).map_or(hint, |(says, cell)| {
            cells.push(cell);
            says
        });
        if app.world.structure {
            let does = "A press on the ground or a wall picks that part of it. Press to stop";
            cells.push(Cell { id: "world-structure", words: "Working on the structure".to_owned(), does, acts: true });
        }
        if let Some(words) = app.outlined_words() {
            cells.push(Cell { id: "world-uses", words, does: "Each has a frame in the picture. Press to stop, or Escape with nothing picked", acts: true });
        }
        cells.extend(goto::cell(app));
        #[cfg(feature = "native")]
        if let Some(words) = app.limit_warning(app.world.piece.as_deref().and_then(|id| lay::block_of(app, id))) {
            cells.push(Cell { id: "world-limit", words, does: "How many an original Xbox keeps. Opens Limits", acts: true });
        }
        #[cfg(feature = "native")]
        if let Some(fps) = app.picture_fps() {
            cells.push(Cell { id: "world-fps", words: format!("{fps:.0} fps"), does: "How many pictures of the level come in a second. Opens the Profiler, which says what they wait for", acts: true });
        }
        #[cfg(not(feature = "native"))]
        cells.extend(page_game::cells(app));
        #[cfg(not(feature = "native"))]
        if self.gaps > 0 && !app.pairing.game.shows() {
            cells.push(Cell { id: "world-gaps", words: format!("{} not drawn", self.gaps), does: "Parts of the level its picture in the browser lacks", acts: false });
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == goto::ID {
            self.go.ask(cx.app);
            return;
        }
        if id == "world-uses" {
            cx.app.stop_outlines();
            return;
        }
        #[cfg(feature = "native")]
        if id == "world-limit" {
            cx.app.show_limits(None);
            return;
        }
        #[cfg(feature = "native")]
        if id == "world-fps" {
            cx.app.open_tool_page(LinkPage::Profiler);
            return;
        }
        #[cfg(feature = "native")]
        if id == "world-structure" {
            if let Err(why) = cx.app.work_on_structure(false) {
                cx.app.info(why);
            }
            return;
        }
        let n = self.at(cx.app.world_tool());
        self.hands[n].pressed(id, cx);
    }
}

/// The level as the page draws it, seen by its own camera, as an item of
/// `room`. The Skybox and the Cinematic have the same one.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn page_picture(cx: &mut Cx<'_, '_>, room: [f32; 2]) -> Result<(), &'static str> {
    let ui = cx.ui;
    let camera = *cx.app.session.camera();
    let scale = ui.io().display_framebuffer_scale();
    let size = [room[0] * scale[0], room[1] * scale[1]].map(|v| v.max(1.0) as u32);
    let level = cx.app.level;
    let dug = std::mem::take(&mut cx.app.terrain.undrawn);
    let now = timeline::host_clock::Instant::now();
    let day = crate::app::environment::picture_light(cx.app, now);
    cx.app.show_an_hour(day.is_some());
    // What is shown for a moment, or hidden, is in no document.
    crate::app::clouds::sync(cx.app);
    let clouds = sky_clouds::loaded().filter(|_| !crate::app::environment::level_clouds::in_the_painting(cx.app));
    let clouds = clouds.map(|layer| crate::app::clouds_render::over_level(cx.app, &layer, now, camera.eye()[2]));
    let given = crate::app::environment::picture_clouds_light(cx.app, now).map(|(_, light)| light);
    let land = Land {
        framed: cx.studio.viewport.framing.is_some(),
        art: cx.app.read_level_art(cx.gpu.ctx),
        objects: cx.app.read_level_objects(cx.gpu.ctx),
        scenery: cx.app.read_level_scenery(cx.gpu.ctx),
        lit: cx.app.lit(),
        evolve: cx.app.pairing.engine.lighting_shown() == crate::play::engine::Lighting::Dynamic,
        dug: &dug,
        worn: cx.app.pairing.environment.own.dressing(),
        air: cx.app.level_haze(),
        clouds,
        sky_lights_mist: given.is_some() && given == native_render::own_light::now(),
        day,
    };
    let drawn = cx.studio.picture.draw(cx.gpu, &cx.app.desk(), level, &land, &camera, size);
    let texture = drawn.ok_or("The browser would not make its picture")?;
    if land.framed {
        cx.studio.viewport.crop_source = Some((texture, size, size));
    }
    ui.image(texture, room);
    Ok(())
}

#[cfg(not(feature = "native"))]
impl World {
    fn player_hint(app: &App) -> &'static str {
        page_game::hint(app)
    }

    fn placement_facts(app: &App) -> Option<(String, String)> {
        let piece = app.world.piece.as_deref()?;
        let what = piece.strip_prefix("tag:").map_or("New entry", |_| "Piece in hand");
        Some((place::piece_words(piece), what.to_owned()))
    }

    /// The level drawn by the page, and the viewport over it. False when
    /// there is none.
    fn picture(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        // A framing keeps the lens.
        cx.app.apply_camera_lens();
        level_picture::lend(cx, self.framing.take());
        let game = page_game::picture(cx);
        let drawn = without_shots(cx, |cx| level_by(cx, game));
        level_picture::take_back(cx, &mut self.framing);
        cx.app.capture_level_picture(cx.gpu, &cx.studio.picture, drawn && game.is_none());
        if !drawn {
            return false;
        }
        self.gaps = cx.studio.picture.gaps.len();
        let view = &cx.studio.viewport;
        self.moving = view.modal.is_some().then(|| view.tool_hint()).flatten();
        true
    }
}

/// `draw` the World's picture without what Cinematics puts in it: every shot
/// as a square and a direction line, and the actors by name. World has its
/// own camera handles. The director's choice is left as it was.
fn without_shots<'a, 'b, R>(cx: &mut Cx<'a, 'b>, draw: impl FnOnce(&mut Cx<'a, 'b>) -> R) -> R {
    let hidden = cx.app.cinematics.hide_points;
    if cx.app.cinematics.shown_authored().is_none() {
        cx.app.cinematics.hide_points = true;
    }
    let drawn = draw(cx);
    cx.app.cinematics.hide_points = hidden;
    drawn
}

/// The level drawn by the page from its camera, and the viewport over it, in
/// all the room there is. False when there is no picture, which it says.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn page_level(cx: &mut Cx<'_, '_>) -> bool {
    level_by(cx, None)
}

/// The same, with the `game`'s picture from that camera in place of the page's.
#[cfg(not(feature = "native"))]
fn level_by(cx: &mut Cx<'_, '_>, game: Option<dear_imgui_rs::TextureId>) -> bool {
    let ui = cx.ui;
    let camera = *cx.app.session.camera();
    let room = cx.room;
    if let Some(texture) = game {
        ui.image(texture, room);
    } else if let Err(why) = page_picture(cx, room) {
        feedback::empty(ui, "no-picture", Icon::Warning, "The level could not be drawn", why, None, room);
        return false;
    }
    let world = crate::viewport::World::of_item(ui, camera);
    cx.studio.viewport.unseen = cx.app.marked_objects();
    let mut asked = Vec::new();
    cx.studio.viewport.draw(ui, cx.app, cx.gpu, &world, &mut asked);
    cx.actions.extend(queued(asked));
    true
}

#[cfg(feature = "native")]
impl World {
    fn player_hint(app: &App) -> &'static str {
        crate::ui::game_view::picture_tip(app, true).does
    }

    fn placement_facts(app: &App) -> Option<(String, String)> {
        let (rev, id, count) = app.world.last_piece.as_ref()?;
        (*rev == app.session.world_rev()).then(|| {
            let mut said = format!("{count} this session");
            // From nine in ten: how many of its kind the original keeps.
            if let Some(c) = lay::block_of(app, id).and_then(|kind| app.placed_count(kind))
                && let Some(now) = c.now.filter(|_| c.near() != Near::Room)
            {
                said += &format!("  {} {} on an original Xbox", c.limit.unit.number(now), c.limit.unit.most(c.limit.xbox));
            }
            (format!("{} placed", place::piece_words(id)), said)
        })
    }

    /// The question a change of the level's shape asks: its baked light is
    /// out of date.
    fn bake_ask(&self, cx: &mut Cx<'_, '_>, area: Area) {
        use crate::app::light_bake_auto as auto;
        if !cx.app.light_bake.auto.ask_up(auto::now_ms()) {
            return;
        }
        let ui = cx.ui;
        area.draw(ui, |area| match feedback::toast(ui, "world-bake", feedback::Level::Info, auto::ASK_WORDS, "Bake", "Bakes the lighting now", area.width()) {
            Some(feedback::ToastHit::Act) => cx.app.light_bake_ask_accept(),
            Some(feedback::ToastHit::Close) => cx.app.light_bake_ask_dismiss(),
            None => {}
        });
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "native"))]
#[test]
fn capture_blocks_the_rail_and_free_camera_until_released() {
    use std::time::Instant;

    use dear_imgui_rs::Condition;
    use serde_json::Value;

    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::camera::{Mode, Pose};
    use crate::play::stage::Link;
    use crate::play::testing::{Temp, editor};
    use crate::ui::game_view;

    struct Game;
    impl Link for Game {
        fn call(&mut self, method: &str, _: Value) -> Result<Value, String> {
            assert!(matches!(method, "input.pad" | "render.view"), "{method}");
            Ok(Value::Null)
        }
    }

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([400.0, 240.0], 1.0).unwrap();
    let dir = Temp::new("world-captured-rail");
    let mut app = editor(&dir);
    app.take_world_tool(WorldTool::Move).unwrap();
    let hand = hand::all().into_iter().find(|hand| hand.tool() == WorldTool::Rotate).unwrap();
    let draw = |h: &mut Headless, app: &mut App| {
        h.draw(|ui| {
            ui.window("strip-world")
                .position([0.0, 0.0], Condition::Always)
                .size([320.0, 160.0], Condition::Always)
                .build(|| {
                    let now = app.world_tool();
                    strip_tool(ui, app, hand.as_ref(), now);
                });
        }).unwrap();
    };
    let mut game = Game;
    let now = Instant::now();
    assert!(game_view::choose_play_camera(&mut app, Mode::Player));
    let pair = &mut app.pairing;
    pair.input.request_capture();
    pair.input.drive(Some(&mut game), &mut pair.view, now).unwrap();
    assert!(app.pairing.input.captured());
    assert!(!game_view::choose_play_camera(&mut app, Mode::Editor));
    assert_eq!(app.pairing.view.mode(), Mode::Player);

    draw(&mut h, &mut app);
    let (_, at) = h.scene.find("strip-world>##rotate").unwrap();
    let click = |h: &mut Headless, app: &mut App| {
        for down in [false, true, false] {
            h.mouse(at, down);
            draw(h, app);
        }
    };
    click(&mut h, &mut app);
    assert_eq!(app.world_tool(), WorldTool::Move);

    let pair = &mut app.pairing;
    pair.input.request_release();
    pair.input.drive(Some(&mut game), &mut pair.view, now).unwrap();
    assert!(!app.pairing.input.captured());
    assert!(game_view::choose_play_camera(&mut app, Mode::Editor));
    assert!(!game_view::editable(false, app.pairing.view.drawn().is_some()));
    let pose = Pose::of(app.session.camera(), 16.0 / 9.0).unwrap();
    app.pairing.view.step(&mut game, Some(pose)).unwrap();
    assert!(game_view::editable(false, app.pairing.view.drawn().is_some()));
    click(&mut h, &mut app);
    assert_eq!(app.world_tool(), WorldTool::Rotate);
}
