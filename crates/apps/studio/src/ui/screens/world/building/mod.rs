//! The Building tool (docs/apps/studio/building-tool.md, "The tool"):
//! buildings to pick from under the picture ([`offer`]), and the one in hand
//! at the right ([`form`]). What each press does is `app::building`'s, the
//! same calls the socket has as `building.*`; the pointer on the picture is
//! `viewport::building_tool`'s.

/// The levels the browser cuts for a style.
#[cfg(not(feature = "native"))]
mod cuts;
mod form;
mod offer;
pub(crate) mod rooms;

use std::path::PathBuf;
use std::sync::Arc;

use building_chunks::{Judged, Puts};
use building_kit::Style;
use dear_imgui_rs::TextureId;

use super::hand::Hand;
use super::metres::size;
use super::parts;
use crate::app::App;
use crate::app::building::Move;
use crate::app::map_pack::Picture;
use crate::app::structure::StructureError;
use crate::app::world_tool::WorldTool;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size as sizes;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::building_tool::Asked;

const PANE: &str = "building";
const OUTLINE: &str = "building-outline";
const FITS: &str = "building-fits";
const OFFER: &str = "buildings";
/// Seconds between two looks at which buildings the map has.
const LOOK: f64 = 1.0;

#[derive(Default)]
pub(super) struct Building {
    offer: offer::Offer,
    form: form::Form,
    rooms: rooms::Rooms,
    /// The edge or room whose pieces are shown, to bring their pane up.
    picked: Option<crate::app::building::rooms::Picked>,
    fitting: Option<String>,
    has_hand: bool,
    /// The styles of the disc, and the sources they were read from.
    styles: Option<(Vec<PathBuf>, Result<Vec<Style>, String>)>,
    /// The buildings the open map has a file of, and when they were read.
    files: Vec<String>,
    looked: Option<f64>,
}

impl Building {
    /// The styles, read again only when another disc is at hand.
    fn styles(&mut self, app: &mut App) -> Result<Vec<Style>, String> {
        let sources = app.halo2_sources();
        match &self.styles {
            Some((of, styles)) if *of == sources => styles.clone(),
            _ => {
                let styles = app.building_styles().map_err(|e| e.to_string());
                self.styles = Some((sources, styles.clone()));
                styles
            }
        }
    }
}

impl Building {
    /// The building of single pieces, and the piece in hand as a ghost,
    /// textured, where they would stand.
    fn drawn_in_the_level(&self, cx: &mut Cx<'_, '_>) {
        let tool = &cx.app.building;
        let Some(at) = tool.ghost().filter(|_| tool.rooms().is_some() && cx.app.session.is_open()) else { return };
        // The level has it already, whole: only cut open is it drawn again.
        let is_there = tool.is_as_it_stands() && cx.app.world.building_view == crate::app::world_tool::BuildingView::Outside;
        let [whole, piece] = cx.app.rooms_drawn();
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|way| at.vector(way));
        let stand = crate::viewport::ghost::Stand { at: at.at, axes, scale: 1.0 };
        let ghost = &mut cx.studio.viewport.tools.ghost;
        ghost.built.extend(whole.filter(|_| !is_there).map(|whole| (whole, vec![stand])));
        ghost.standing.extend(piece.map(|piece| (piece, vec![stand])));
    }
}

/// Says why a call came to nothing, or gives what it answered.
fn told<T>(app: &mut App, done: Result<T, StructureError>) -> Option<T> {
    done.map_err(|why| app.info(why.to_string())).ok()
}

/// Does what a handle or a part was asked for, in the pane or on the picture.
fn run(app: &mut App, asked: &Asked) {
    let done = match asked {
        Asked::Pull(handle, times) => app.building_step(handle, Move::Pull(*times)),
        Asked::Fits(handle) => app.building_fits(handle),
        Asked::Height(part, high) => app.building_step(part, Move::Height(*high)),
        Asked::Close(part) => app.building_step(part, Move::Close),
        Asked::Adds(puts, at) => app.building_adds(*at, *puts),
        Asked::Pick(picked) => app.rooms_pick(Some(*picked)),
    };
    told(app, done);
}

/// A building's picture in `slot`, which takes the place of the last there.
fn picture(cx: &mut Cx<'_, '_>, slot: &str, picture: Option<&Arc<Picture>>) -> Option<TextureId> {
    cx.studio.map_list.picture(cx.gpu, &format!("building:{slot}"), picture?)
}

/// How large it is and what it costs.
fn facts(j: &Judged) -> String {
    format!("{}, {} triangles", size(j.size), crate::ui::kit::words::thousands(j.faces))
}

/// The pieces of one in hand, or a word for one of a kind.
fn counted(count: usize, one: &str, many: &str) -> String {
    let word = if count == 1 { one } else { many };
    format!("{} {word}", crate::ui::kit::words::thousands(count))
}

fn hint(app: &App) -> &'static str {
    let tool = &app.building;
    if tool.rooms().is_some() {
        return if tool.placing_now() {
            "The level is being built with the building in it."
        } else if tool.is_carried() {
            "Press on the ground to put it down. The wheel turns the building."
        } else if tool.rooms.way().is_some() {
            "Tab shows the next piece, the wheel turns it and Return keeps it."
        } else {
            "Click a gold edge to see what fits it. The wheel turns the piece."
        };
    }
    if tool.hand().is_none() {
        return "";
    }
    if tool.progress().is_none() && tool.is_busy() {
        "The level is being built with the building in it."
    } else if let Some(puts) = tool.adding() {
        match puts {
            Puts::Stairs => "Press on the wall the stairs lead up to, over its foot. Escape leaves it.",
            _ => "Press on the wall where the opening goes. Escape leaves it.",
        }
    } else if tool.is_carried() {
        "Press on the ground to put it down. The wheel turns the building."
    } else if tool.fitting().is_some_and(|fit| !fit.list.is_empty()) {
        "Choose a piece below to fit it here."
    } else if tool.is_as_it_stands() {
        "Drag an arrow to change the shape, or click it to see what fits."
    } else {
        "Drag the building to move it, or drag an arrow to change its shape."
    }
}

impl Hand for Building {
    fn tool(&self) -> WorldTool {
        WorldTool::Building
    }

    fn icon(&self) -> Icon {
        Icon::Building
    }

    fn name(&self) -> &'static str {
        "Building"
    }

    fn does(&self) -> &'static str {
        "Makes whole buildings, pulls them into shape and stands them in the level"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        parts::snap(cx);
        bar::gap(ui);
        if let Some(hand) = cx.app.building.rooms().cloned() {
            self.rooms.options(cx, &hand);
        } else {
            let Some(hand) = cx.app.building.hand() else { return };
            self.form.options(ui, hand, &mut cx.app.world);
        }
        let tool = &mut cx.app.building;
        let off = tool.is_busy().then_some("Wait for the work that runs");
        let does = "The building goes with the pointer until you press on the ground";
        if Tool::new("building-carry", Icon::Move, "Carry", does).on(tool.is_carried()).off(off).show(ui) {
            tool.carry(!tool.is_carried());
        }
        bar::next(ui);
        let ghost = tool.ghost();
        let off = off.or(ghost.is_none().then_some("Put it over the ground first"));
        let turned = Tool::new("building-quarter", Icon::Rotate, "Turn a quarter", "Turns the building a quarter to the left").off(off).show(ui);
        bar::next(ui);
        bar::word(ui, "Angle");
        let mut turn = ghost.map_or(0.0, |g| g.turn);
        let tip = Tip::new("Angle", "The way its front faces, in degrees from the level's X").note("0 to 360 degrees");
        let field = Number::new("building-turn", tip, sizes::VALUE_ROW_NUMBER).step(0.5, 0).unit("\u{b0}").off(off);
        let typed = bar::centred(ui, sizes::FIELD, || field.show(ui, &mut turn));
        if turned {
            turn += 90.0;
        }
        if let Some(at) = ghost.filter(|_| turned || typed) {
            tool.set_ghost(Some(structure_pack::Stand { turn: turn.rem_euclid(360.0), ..at }));
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![
            Pane::new(PANE, "Building", Icon::Building, Place::Right).size(sizes::RIGHT.0),
            Pane::new(OFFER, "Buildings", Icon::Building, Place::Foot),
        ];
        if app.building.fitting().is_some() || app.building.rooms().is_some() {
            panes.push(Pane::new(FITS, "Pieces that fit", Icon::Building, Place::Foot).size(sizes::BUILDING_FOOT));
        }
        if app.building.held().is_some() {
            panes.push(Pane::new(OUTLINE, "Building outline", Icon::Building, Place::Left));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let in_rooms = cx.app.building.rooms().cloned().filter(|_| id != OFFER);
        if let Some(hand) = in_rooms {
            if id == OUTLINE {
                self.rooms.tree(cx, &hand);
            } else if id == FITS {
                self.rooms.drawer(cx, &hand);
            } else {
                let styles = self.styles(cx.app);
                let (form, files) = (&mut self.form, &self.files);
                self.rooms.pane(cx, &hand, &styles, |cx| form.name(cx, files));
            }
        } else if id == OUTLINE {
            self.form.outline(cx);
        } else if id == FITS {
            self.form.fits(cx);
        } else if id == OFFER {
            let styles = self.styles(cx.app);
            self.offer.show(cx, &styles);
        } else {
            self.form.show(cx, &self.files);
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let name = app.building.name().to_owned();
        if let Some(hand) = app.building.rooms() {
            let [low, high] = hand.body.bounds();
            let own = if hand.building.pieces.is_empty() { [0.0; 3] } else { [0, 1, 2].map(|k| high[k] - low[k]) };
            return Some((name, size(own)));
        }
        let hand = app.building.hand()?;
        Some((name, size(hand.held.judged.size)))
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        if let Some(at) = app.building.progress() {
            let words = if at.of > 0 { format!("{}, {} of {}", at.doing, at.done, at.of) } else { at.doing };
            cells.push(Cell { id: "building-work", words, does: "Press to stop it", acts: true });
        }
        if let Some(at) = app.building.rooms.progress() {
            cells.push(Cell { id: "building-filling", words: format!("{}, {} of {}", at.doing, at.done, at.of), does: "Press to stop it", acts: true });
        }
        let [ready, all] = app.building.rooms.levels();
        if app.building.rooms.is_reading() {
            let words = format!("{ready} of {all} levels read");
            cells.push(Cell { id: "building-levels", words, does: "The levels of the style whose pieces are there. The others come as they are read", acts: false });
        }
        if let Some(hand) = app.building.rooms() {
            let count = crate::ui::kit::words::thousands;
            cells.push(Cell { id: "building-pieces", words: counted(hand.building.pieces.len(), "piece", "pieces"), does: "Pieces the building has", acts: false });
            let words = format!("{} of {} faces", count(hand.stood.faces()), count(building_rooms::FACES));
            cells.push(Cell { id: "building-faces", words, does: "Building triangles against the level limit", acts: false });
        }
        let wrong = app.building.hand().map_or(0, |hand| hand.checks.iter().filter(|c| !c.ok).count());
        if wrong > 0 {
            let words = if wrong == 1 { "1 check fails".into() } else { format!("{wrong} checks fail") };
            cells.push(Cell { id: "building-wrong", words, does: "Shows what is wrong with the building", acts: true });
        }
        if let Some(hand) = app.building.hand() {
            let edges = hand.handles.iter().filter(|h| h.pulls == building_chunks::Pulls::Joint).count();
            if edges > 0 {
                let words = if edges == 1 { "1 open edge".to_owned() } else { format!("{edges} open edges") };
                cells.push(Cell { id: "building-edges", words, does: "Shows the open edges in the building outline", acts: true });
            }
            let count = crate::ui::kit::words::thousands;
            let words = format!("{} of {} faces", count(hand.held.judged.faces), count(building_chunks::grow::FACES));
            cells.push(Cell { id: "building-faces", words, does: "Building triangles against the level limit", acts: false });
        }
        Status { hint: hint(app).to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "building-work" => {
                cx.app.building_stop();
            }
            "building-filling" => {
                cx.app.rooms_stop();
            }
            "building-edges" => {
                self.form.show_edges();
                cx.show_pane(OUTLINE);
            }
            "building-wrong" => {
                self.form.to_checks();
                cx.show_pane(PANE);
            }
            _ => {}
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.show_pane(PANE);
        self.has_hand = cx.app.building.held().is_some();
        if self.has_hand {
            cx.show_pane(OUTLINE);
            cx.app.frame.panes.edit("world").shut.insert(OFFER.into());
        }
        if cx.app.building.fitting().is_some() || cx.app.building.rooms().is_some() {
            cx.show_pane(FITS);
        } else if !self.has_hand {
            cx.show_pane(OFFER);
        }
        self.looked = None;
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.building.put_away();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let has_hand = cx.app.building.held().is_some();
        if self.has_hand != has_hand {
            self.has_hand = has_hand;
            if has_hand {
                cx.show_pane(OUTLINE);
                cx.app.frame.panes.edit("world").shut.insert(OFFER.into());
            } else {
                cx.show_pane(OFFER);
            }
        }
        let fitting = cx.app.building.fitting().map(|f| f.handle.clone());
        if self.fitting != fitting {
            self.fitting = fitting;
            self.form.clear_find();
            if self.fitting.is_some() {
                cx.show_pane(FITS);
            }
        }
        let picked = cx.app.building.rooms.picked().filter(|_| cx.app.building.rooms().is_some());
        if self.picked != picked {
            self.picked = picked;
            if picked.is_some() {
                cx.show_pane(FITS);
            }
        }
        rooms::keys(cx);
        self.drawn_in_the_level(cx);
        let input = &mut cx.studio.viewport.tools.building;
        input.on = cx.app.session.is_open();
        (input.view, input.floor) = (cx.app.world.building_view, cx.app.world.building_floor);
        if let Some(asked) = input.asked.take() {
            run(cx.app, &asked);
        }
        if cx.app.building.is_busy() {
            crate::perf::keep_drawing("buildings");
        }
        let now = cx.ui.time();
        if self.looked.is_none_or(|at| now - at > LOOK) {
            (self.files, self.looked) = (cx.app.building_files(), Some(now));
        }
    }
}

#[cfg(test)]
mod tests;
