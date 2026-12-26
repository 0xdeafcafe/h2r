//! What each area of a game type draws "as in the game"
//! (docs/formats/game-markers/gametype-marker-forms.md, "Boundaries as in
//! the game"): Halo 2's upright strip ([`crate::hill_strip`]) round the
//! area's outline, a soft glow on the ground either side of it, and an edge
//! that reads from far away.
//!
//! Halo 2 draws a strip for two things only: a hill (`0x002be5d0`) and the
//! goal ring of the code Capture the Flag and Assault share (`0x00244470`),
//! which it draws in Assault. Both bind the shader the multiplayer globals
//! name ([`SHADER_FIELD`], [`SHADER`]). A territory, a race checkpoint and a
//! spawn zone have no boundary of their own in Halo 2, and a flag return's
//! ring is made and never drawn, so those take the same strip as a named
//! stand-in ([`Source::Nearest`], [`Boundary::note`]).
//!
//! This module gives the geometry and says whose it is. A drawer binds the
//! shader from the open map; one that has none draws [`Boundary::wall`].
use crate::LIFT;
use crate::area::{Area, RACE_CHECKPOINT_HEIGHT, Shape};
use crate::area_look::{self, AreaState};
use crate::hill_strip::{self, Ring, StripVertex};
use crate::kind::{Kind, PORTAL};
use crate::look;
use crate::mesh::{Mesh, Place};
use crate::shapes;

/// The shader of Halo 2's multiplayer maps that both strips bind.
pub const SHADER: &str = r"multiplayer\hill\hill";
/// Where the strips read it: the `hill_shader` tag reference of the
/// multiplayer constants, at this offset in their element
/// (`0x002be670`, `0x00244630`).
pub const SHADER_FIELD: u32 = 0xc0;
/// The plasma of Halo 2's teleporter objects, which some maps hold. It takes
/// several textures and the hill pass binds one, so a teleporter's boundary
/// stands in for it.
pub const TELEPORTER_SHADER: &str = r"objects\multi\2way_teleporter\shaders\teleporter_plasma";

/// How tall the goal ring's strip is: the float `0x3ecccccd` its geometry
/// callback pushes (`0x00244470`).
pub const GOAL_HEIGHT: f32 = 0.4;

/// How an editor draws the areas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    /// The strip in the map's shader, the ground glow and the far edge.
    #[default]
    InGame,
    /// The outline and band alone ([`area_look`]).
    Simple,
}

impl Style {
    pub const ALL: [Style; 2] = [Self::InGame, Self::Simple];

    /// The name the agent API uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::InGame => "in_game",
            Self::Simple => "simple",
        }
    }

    /// The style of an API name.
    pub fn of_name(name: &str) -> Option<Style> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// Whether Halo 2 draws a boundary for the kind itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Halo 2's own boundary for this kind.
    Game,
    /// Halo 2 draws none: the nearest it has, a hill's strip.
    Nearest,
}

impl Source {
    /// The name the agent API uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Nearest => "nearest",
        }
    }
}

/// The boundary a kind draws as in the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Boundary {
    /// The area it runs round. A ball's is the circle of its equator.
    pub area: Area,
    /// The strip's height above the marker's floor, in world units.
    pub height: f32,
    /// A second, fainter edge inside: a spawn zone's inner radius.
    pub inner: Option<f32>,
    pub source: Source,
    /// The colour Halo 2 draws this boundary in, where it draws one itself.
    /// Otherwise the strip takes the marker's.
    pub own: Option<[f32; 3]>,
    /// Whose boundary it is, in words an author reads.
    pub note: &'static str,
}

/// A state's place in the four-state tables of [`look`].
const fn at(state: AreaState) -> usize {
    match state {
        AreaState::Rest => 0,
        AreaState::Filtered => 1,
        AreaState::Edit => 2,
        AreaState::Active => 3,
    }
}

/// How bright a borrowed strip draws in `state`: its vertices' alpha, which
/// the retail shader scales its colour by. Halo 2's own strips draw at 1 in
/// every state, as the game does ([`Boundary::brightness`]).
pub const fn intensity(state: AreaState) -> f32 {
    look::BOUNDARY_STRIP[at(state)]
}

impl Kind {
    /// The boundary the kind draws as in the game; `None` for a kind that
    /// covers no ground.
    pub fn boundary(&self) -> Option<Boundary> {
        use Source::{Game, Nearest};
        let (area, height, inner, source, note) = match self {
            Kind::Hill(area) => (
                area.clone(),
                hill_strip::HEIGHT,
                None,
                Game,
                "Halo 2's own hill boundary, in the grey of a hill nobody holds.",
            ),
            Kind::BombGoal(area) => (
                area.clone(),
                GOAL_HEIGHT,
                None,
                Game,
                "Halo 2's own goal ring, white as the game draws it. The line on the ground is the team's.",
            ),
            Kind::FlagReturn(area) => (
                area.clone(),
                GOAL_HEIGHT,
                None,
                Nearest,
                "Halo 2 draws no ring at a flag return: this is Assault's goal ring.",
            ),
            Kind::Territory(area) => (
                area.clone(),
                hill_strip::HEIGHT,
                None,
                Nearest,
                "Halo 2 marks a territory with its flag alone: this is a hill's boundary.",
            ),
            Kind::Site(area) => (
                area.clone(),
                hill_strip::HEIGHT,
                None,
                Nearest,
                "Halo 2 has no siege site: this is a hill's boundary.",
            ),
            Kind::Goal(area) => (
                area.clone(),
                GOAL_HEIGHT,
                None,
                Nearest,
                "Halo 2 has no siege goal: this is Assault's goal ring.",
            ),
            Kind::Checkpoint(area) => (
                area.clone(),
                RACE_CHECKPOINT_HEIGHT,
                None,
                Nearest,
                "Halo 2 ships no Race game: this is a hill's boundary round the checkpoint's reach.",
            ),
            Kind::SpawnZone(_, area, inner) => (
                area.clone(),
                hill_strip::HEIGHT,
                (*inner > 0.0).then_some(*inner),
                Nearest,
                "Halo 2 never shows a spawn zone: this is a hill's boundary at its outer radius.",
            ),
            Kind::TeleporterSender | Kind::TeleporterReceiver => (
                Area::radius(PORTAL),
                hill_strip::HEIGHT,
                None,
                Nearest,
                "A teleporter's plasma belongs to its object: this is a hill's boundary at the portal.",
            ),
            _ => return None,
        };
        // A strip stands on a floor: a ball's stands on its equator's circle.
        let area = match area.shape {
            Shape::Sphere(r) => Area { below: 0.0, above: height, shape: Shape::Radius(r) },
            _ => area,
        };
        let own = match self {
            Kind::Hill(_) => Some(look::HILL_UNHELD),
            Kind::BombGoal(_) => Some(look::GOAL_RING),
            _ => None,
        };
        Some(Boundary { area, height, inner, source, own, note })
    }
}

impl Boundary {
    /// How far the outline reaches from its marker, across the floor.
    pub fn radius(&self) -> f32 {
        self.area.outline().iter().map(|p| p[0].hypot(p[1])).fold(0.0, f32::max)
    }

    /// The colour of the strip and the light it throws, for a marker drawn
    /// in `colour`: Halo 2's own where it has one, else `colour`. The edge
    /// on the ground is an editor's line and always takes `colour`.
    pub fn paint(&self, colour: [f32; 3]) -> [f32; 3] {
        self.own.unwrap_or(colour)
    }

    /// The strip's vertex alpha in `state`.
    pub fn brightness(&self, state: AreaState) -> f32 {
        if self.own.is_some() { 1.0 } else { intensity(state) }
    }

    /// Halo 2's strip round the boundary at `place`, as a triangle list in
    /// the [`Boundary::paint`] of `colour` at the state's
    /// [`Boundary::brightness`], every column whole. Empty for an outline that
    /// makes no ring.
    pub fn strip(&self, place: &Place, colour: [f32; 3], state: AreaState) -> Vec<StripVertex> {
        Ring::of(&self.area, place).map_or_else(Vec::new, |ring| {
            hill_strip::triangles(&hill_strip::strip_of(
                &ring,
                None,
                self.paint(colour),
                self.brightness(state),
                self.height,
            ))
        })
    }

    /// The light the boundary throws on the ground: a band inside the
    /// outline and a narrower one outside, both brightest at the outline and
    /// gone at their far edge. For an outline of k points, 4k faces.
    pub fn glow(&self, colour: [f32; 3], state: AreaState) -> Mesh {
        let colour = self.paint(colour);
        let mut mesh = Mesh::default();
        let outline = self.area.outline();
        let [width, alpha] = look::BOUNDARY_GLOW[at(state)];
        area_look::band(&mut mesh, &self.area, &outline, LIFT, [width, alpha], colour);
        if outline.len() >= 3 {
            let reach = self.area.equal_floor_radius().unwrap_or(0.0) * look::AREA_BAND_MAX;
            let spill = width.min(reach) * look::BOUNDARY_SPILL;
            shapes::ribbon(
                &mut mesh,
                &shapes::level(&outline, LIFT),
                &shapes::level(&area_look::inset(&outline, -spill), LIFT),
                colour,
                alpha,
                0.0,
            );
        }
        mesh
    }

    /// The outline on the ground at the state's alpha, and the inner edge at
    /// [`look::BOUNDARY_INNER`] of it: one line a point each.
    pub fn edge(&self, colour: [f32; 3], state: AreaState) -> Mesh {
        let mut mesh = Mesh::default();
        let alpha = look::BOUNDARY_EDGE[at(state)];
        area_look::edge(&mut mesh, &self.area.outline(), LIFT, colour, alpha);
        if let Some(inner) = self.inner {
            let ring = shapes::circle(inner, crate::area::SEGMENTS);
            area_look::edge(&mut mesh, &ring, LIFT, colour, alpha * look::BOUNDARY_INNER);
        }
        mesh
    }

    /// The thin outline of a pointed-at or selected boundary: its foot on
    /// the ground, full, then the strip's top at [`look::BOUNDARY_TOP`] and
    /// the inner edge at [`look::BOUNDARY_INNER`]. For an outline of k points
    /// the first k lines are the foot's. It has no face, so the material
    /// stays clear.
    pub fn outline(&self, colour: [f32; 3]) -> Mesh {
        let mut mesh = self.edge(colour, AreaState::Edit);
        area_look::edge(&mut mesh, &self.area.outline(), self.height, colour, look::BOUNDARY_TOP);
        mesh
    }

    /// The heights the area reaches, where the strip does not show them: a
    /// closed hairline at its highest over the strip's top and one at its
    /// lowest under the floor.
    pub fn reach(&self, colour: [f32; 3]) -> Mesh {
        let mut mesh = Mesh::default();
        let outline = self.area.outline();
        if self.area.above > self.height + LIFT {
            area_look::edge(&mut mesh, &outline, self.area.above, colour, look::BOUNDARY_REACH);
        }
        if self.area.below > LIFT {
            area_look::edge(&mut mesh, &outline, -self.area.below, colour, look::BOUNDARY_REACH);
        }
        mesh
    }

    /// The upright glow drawn in the strip's place when no shader is loaded:
    /// the strip's height, brightest at the ground. For an outline of k
    /// points, 2k faces.
    pub fn wall(&self, colour: [f32; 3], state: AreaState) -> Mesh {
        let colour = self.paint(colour);
        let mut mesh = Mesh::default();
        let outline = self.area.outline();
        if outline.len() >= 3 {
            shapes::ribbon(
                &mut mesh,
                &shapes::level(&outline, 0.0),
                &shapes::level(&outline, self.height),
                colour,
                look::BOUNDARY_WALL[at(state)],
                0.0,
            );
        }
        mesh
    }
}

#[cfg(test)]
#[path = "boundary_tests.rs"]
mod tests;
