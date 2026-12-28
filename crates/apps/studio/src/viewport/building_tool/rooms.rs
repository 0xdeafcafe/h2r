//! A building of single pieces on the picture (docs/apps/studio/
//! building-tool.md, "From single pieces"): its open edges as gold lines with
//! a dot at each corner, a line round the piece in hand where it would go,
//! and what is said of both. A press on an edge or a piece picks it, and a
//! press that moves takes the building along.

use std::sync::Arc;

use building_chunks::hit_of;
use building_rooms::OpenEdge;
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Ray, Vec3};
use structure_pack::Stand;

use super::super::desk::Desk;
use super::super::picture_marks::tool_readout;
use super::super::stage::Stage;
use super::super::terrain_tool::off;
use super::super::tools::{Pointer, Press};
use super::super::ViewportView;
use super::{Asked, BuildingInput, Drag, FOOT, HOT, LINES, OVER, REACH, along, seen_from};
use crate::app::building::rooms::{InRooms, Picked};
use crate::app::building::BuildingTool;
use crate::app::world_tool::BuildingView;
use crate::theme;
use crate::ui::kit::{layout::Area, tokens::{self as t, size, space}, words};

const EDGE: [f32; 4] = theme::MARK_YELLOW;
const PIECE: [f32; 4] = LINES;
/// How thick an edge is, and the one that is picked, pixels.
const THICK: [f32; 2] = [2.5, 4.5];
const DOT: f32 = 3.5;
/// A press that goes further than this moves the building, pixels.
const SLIP: f32 = 6.0;

fn shown(tool: &BuildingTool) -> Option<(&Arc<InRooms>, Stand)> {
    tool.rooms().zip(tool.ghost())
}

/// The outline of a room's floor, where the building stands.
fn floor(hand: &InRooms, room: u32) -> Option<[Vec3; 4]> {
    let [low, high] = hand.building.room(room).ok()?.bounds(hand.building.floor_height);
    let corners = [[low[0], low[1]], [high[0], low[1]], [high[0], high[1]], [low[0], high[1]]];
    Some(corners.map(|[x, y]| hand.frame.point([x, y, low[2]])))
}

impl BuildingInput {
    /// The edges that show, with how the building is looked at.
    fn edges<'a>(&self, hand: &'a InRooms) -> impl Iterator<Item = &'a OpenEdge> {
        let (view, floor) = (self.view, self.floor);
        hand.open.iter().filter(move |e| hand.shows(e.key.piece, view, floor))
    }

    /// Its lines, each with its colour, in the level.
    pub(super) fn rooms_lines(&self, desk: &Desk<'_>) -> Vec<([Vec3; 2], [f32; 4])> {
        let Some((hand, at)) = shown(desk.building).filter(|_| self.on) else { return Vec::new() };
        let mut out = Vec::new();
        let picked = desk.building.rooms.picked();
        if let Some(Picked::Room(id)) = picked
            && let Some(ring) = floor(hand, id)
        {
            let on = |i: usize| along(at.point(ring[i % 4]), [0.0, 0.0, 1.0], OVER);
            out.extend((0..4).map(|i| ([on(i), on(i + 1)], HOT)));
        }
        for ring in hand.rims.iter().chain(&hand.pads) {
            let on = |p: Vec3| along(at.point(p), [0.0, 0.0, 1.0], OVER);
            out.extend((0..ring.len()).map(|i| ([on(ring[i]), on(ring[(i + 1) % ring.len()])], FOOT)));
        }
        out.extend(desk.building.rooms.piece_lines().iter().map(|ends| (ends.map(|p| at.point(p)), PIECE)));
        out
    }

    /// The gold edges and what is said of the building and the piece in
    /// hand, over the picture `camera` drew.
    pub(super) fn rooms_overlay(&self, ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], picture: [f32; 2]) {
        let Some((hand, at)) = shown(desk.building).filter(|_| self.on) else { return };
        let aspect = picture[0] / picture[1].max(1.0);
        let place = |p: Vec3| {
            let s = camera.project(at.point(hand.frame.point(p)), aspect)?;
            Some([origin[0] + s[0] * picture[0], origin[1] + s[1] * picture[1]])
        };
        let rooms = &desk.building.rooms;
        let list = ui.get_window_draw_list();
        let clip = list.push_clip_rect(origin, [origin[0] + picture[0], origin[1] + picture[1]], true);
        for edge in self.edges(hand) {
            let is_picked = rooms.picked() == Some(Picked::Edge(edge.key)) || self.hot_edge == Some(edge.key);
            for segment in &edge.segments {
                if let [Some(a), Some(b)] = segment.ends.map(place) {
                    list.add_line(a, b, EDGE).thickness(THICK[usize::from(is_picked)]).build();
                }
            }
            for corner in edge.corners().into_iter().filter_map(place) {
                list.add_circle(corner, DOT, EDGE).filled(true).build();
            }
            if let Some(p) = place(edge.middle) {
                crate::ui::kit::overlay::record_overlay_block(&format!("open edge {}", edge.key), [p[0] - 8.0, p[1] - 8.0], [16.0, 16.0]);
            }
        }
        drop(clip);
        let area = Area::new(origin, picture);
        if let Some((title, offer, way)) = in_hand(desk.building, hand) {
            let middle = hand.pieces.library.module(&way.module).map(|m| {
                let [low, high] = m.bounds;
                way.at.point([0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1]), high[2]])
            });
            if let Some(p) = middle.and_then(place) {
                let keys = if offer > 1 { "Tab next, Return keeps it" } else { "Return keeps it" };
                tool_readout(ui, area, [p[0] + size::ICON, p[1] - 2.0 * size::TOOL], &title, t::TEXT);
                tool_readout(ui, area, [p[0] + size::ICON, p[1] - size::TOOL + space::WORD], keys, t::TEXT_DIM);
            }
        }
        let foot = [origin[0] + space::ICON, origin[1] + picture[1] - size::TOOL - space::ICON];
        tool_readout(ui, area, foot, &counts(hand, rooms.picked()), t::TEXT);
    }
}

/// What the piece in hand is and how it fits, how many are offered beside
/// it, and where it goes.
fn in_hand<'a>(tool: &'a BuildingTool, hand: &InRooms) -> Option<(String, usize, &'a building_rooms::Way)> {
    let (way, piece) = (tool.rooms.way()?, tool.rooms.piece()?);
    let name = hand.pieces.names.of(piece.kind);
    let fits = match way.grade {
        Some(building_kit::Grade::Exact) => "fits exactly",
        Some(building_kit::Grade::Close) => "fits closely",
        Some(building_kit::Grade::NeedsTrim) => "needs trim",
        None => "begins the room",
    };
    Some((format!("{name}, {fits}"), tool.rooms.offers().len(), way))
}

/// `great_hall  61 pieces  3 open edges`: of the room that is picked, or of
/// the building.
fn counts(hand: &InRooms, picked: Option<Picked>) -> String {
    let b = &hand.building;
    let room = match picked {
        Some(Picked::Room(id)) => Some(Some(id)),
        Some(Picked::Edge(key)) => b.piece(key.piece).ok().map(|p| p.room),
        Some(Picked::Piece(id)) => b.piece(id).ok().map(|p| p.room),
        Some(Picked::Outside) => Some(None),
        None => None,
    };
    let (name, pieces, edges) = match room {
        Some(room) => (b.called(room), b.count(room), hand.open.iter().filter(|e| e.room == room).count()),
        None => ("Building", b.pieces.len(), hand.open.len()),
    };
    let many = |n: usize, one: &str, more: &str| format!("{} {}", words::thousands(n), if n == 1 { one } else { more });
    format!("{name}  {}  {}", many(pieces, "piece", "pieces"), many(edges, "open edge", "open edges"))
}

impl ViewportView {
    /// The piece `ray` meets first, of those that show.
    fn piece_under(&self, hand: &InRooms, at: &Stand, ray: &Ray) -> Option<u32> {
        let input = &self.tools.building;
        let [from, dir] = seen_from(at, ray);
        let keep = |i: usize| input.view == BuildingView::Outside || hand.shows(hand.body.piece[i], input.view, input.floor);
        let (face, ..) = hit_of(&hand.body.mass, hand.frame.own(from), hand.frame.own_vector(dir), keep)?;
        Some(hand.body.piece[face])
    }

    /// The open edge nearest the pointer, within reach.
    fn edge_under(&self, hand: &InRooms, at: &Stand, pointer: &Pointer, picture: [f32; 2]) -> Option<building_rooms::EdgeKey> {
        let here = [pointer.uv[0] * picture[0], pointer.uv[1] * picture[1]];
        let place = |p: Vec3| {
            let s = pointer.camera.project(at.point(hand.frame.point(p)), pointer.aspect)?;
            Some([s[0] * picture[0], s[1] * picture[1]])
        };
        let far = |edge: &OpenEdge| {
            let all = edge.segments.iter().filter_map(|s| Some(off(here, place(s.ends[0])?, place(s.ends[1])?)));
            all.min_by(f32::total_cmp)
        };
        let near = self.tools.building.edges(hand).filter_map(|e| Some((far(e).filter(|d| *d <= REACH)?, e.key)));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, key)| key)
    }

    /// Its frame with a building of single pieces in hand, put down. Answers
    /// whether the pointer was taken.
    pub(super) fn rooms_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, hand: &InRooms, at: Stand, picture: [f32; 2]) -> bool {
        let edge = self.edge_under(hand, &at, pointer, picture);
        let piece = self.piece_under(hand, &at, &pointer.ray);
        let input = &mut self.tools.building;
        input.hot_edge = edge;
        input.is_over = edge.is_some() || piece.is_some();
        if !press.pressed {
            return false;
        }
        if let Some(edge) = edge {
            self.tools.building.asked = Some(Asked::Pick(Picked::Edge(edge)));
            return true;
        }
        let Some(piece) = piece else { return false };
        let ground = self.building_ground(stage, pointer);
        let by = ground.map_or([0.0; 2], |p| [at.at[0] - p[0], at.at[1] - p[1]]);
        self.tools.building.drag = Some(Drag::Held { from: pointer.uv, by, piece });
        true
    }

    /// One frame of a press on a piece that is down: let go where it was it
    /// picks the piece, and past [`SLIP`] it moves the building.
    pub(super) fn rooms_held(&mut self, pointer: &Pointer, press: Press, picture: [f32; 2], was: Option<Stand>, held: ([f32; 2], [f32; 2], u32)) -> Option<Drag> {
        let (from, by, piece) = held;
        if press.released {
            self.tools.building.asked = Some(Asked::Pick(Picked::Piece(piece)));
            return None;
        }
        let far = ((pointer.uv[0] - from[0]) * picture[0]).hypot((pointer.uv[1] - from[1]) * picture[1]);
        Some(if far > SLIP { Drag::Whole { by, was } } else { Drag::Held { from, by, piece } })
    }
}

/// Whether the wheel turns the piece in hand: over the building, once it is
/// put down.
pub(crate) fn wheel_turns(input: &BuildingInput, tool: &BuildingTool) -> bool {
    input.on && input.is_over && !tool.is_carried() && !tool.is_busy() && tool.rooms().is_some() && tool.rooms.way().is_some()
}
