//! Game type markers (docs/formats/game-markers/gametype-markers.md): the shapes Forge
//! and Studio draw for the parts of a game type, and the area a hill, a
//! territory or a site covers.
//!
//! A marker is a [`Kind`] and a team. [`Marker::mesh`] gives its lines
//! and translucent triangles in the marker's own space: x forward (the
//! way it faces), y left, z up, in world units, the origin where the
//! placement is. [`Mesh::placed`] puts it in the world. Studio uses
//! [`Kind::rest_mesh`] for the compact level overview and the detailed
//! edit mesh on hover or selection.
//!
//! A marker has two forms (docs/formats/game-markers/gametype-marker-forms.md): the edit
//! form an author sees ([`Form::Edit`]) and the play form a match draws
//! ([`Form::Play`]), a part of the edit form at the same place.
//! [`Marker::mesh_in`] gives either; [`Marker::icon`] gives the plate with
//! its icon, which a drawer turns to the eye.
//!
//! Every shape is generated here from numbers of ours.
pub mod area;
pub mod area_look;
mod area_text;
pub mod boundary;
pub mod digits;
pub mod form;
pub mod hill_strip;
pub mod icon;
pub mod kind;
pub mod look;
pub mod mesh;
pub mod palette;
pub mod record;
pub mod shapes;
pub mod volume_look;

#[cfg(test)]
mod tests;

pub use area::{Area, AreaError, Shape};
pub use area_look::AreaState;
pub use boundary::{Boundary, Source, Style};
pub use form::{Form, Part, Parts};
pub use icon::Icon;
pub use kind::{Item, Kind, Solid, SpawnUse, Volume};
pub use mesh::{Line, Mesh, Place, Tri, Vec3};
pub use palette::{Palette, Tint};
pub use volume_look::{Zone, ZoneState};

/// How far a part that lies on the floor is lifted off it, in world
/// units, so it does not fight the floor it lies on.
pub const LIFT: f32 = 0.02;
/// The alpha of a marker's lines.
pub const LINE_ALPHA: f32 = 1.0;
/// The alpha of a marker's filled faces: a hologram's skin, faint enough
/// that a face never reads as a solid block.
pub const FILL_ALPHA: f32 = 0.1;

/// One marker: what it is and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub kind: Kind,
    /// The placement's team, 0 to 7; `None` for neutral or no team.
    pub team: Option<u8>,
}

impl Marker {
    pub fn new(kind: Kind, team: Option<u8>) -> Self {
        Self { kind, team }
    }

    /// The marker's colour: its team's, or its kind's own.
    pub fn colour(&self, palette: &Palette) -> [f32; 3] {
        palette.colour(self.kind.tint(), self.team)
    }

    /// The marker's lines and faces in its own space, in its colour:
    /// the edit form with its plate facing the marker's front, and its
    /// team pips.
    pub fn mesh(&self, palette: &Palette) -> Mesh {
        let c = self.colour(palette);
        let mut m = self.kind.mesh(c);
        m.extend(self.pips(c));
        m
    }

    /// The marker's lines and faces in `form`, without the plate; the
    /// edit form with its team pips.
    pub fn mesh_in(&self, form: Form, palette: &Palette) -> Mesh {
        let c = self.colour(palette);
        let mut m = self.kind.mesh_in(form, c);
        if form == Form::Edit {
            m.extend(self.pips(c));
        }
        m
    }

    /// The team pips in `c`, in the edit form only
    /// (docs/apps/studio/view-gameplay-objects.md, "Colour"): team n draws
    /// n + 1 opaque diamonds in a row on the floor behind the body
    /// ([`Kind::pip_x`]), so a team reads without its hue. None for a
    /// neutral marker, a team past 7 or a kind of one fixed colour.
    pub fn pips(&self, c: [f32; 3]) -> Mesh {
        let mut m = Mesh::default();
        if let (Some(team), Some(x)) = (self.team.filter(|t| *t < 8), self.kind.pip_x()) {
            shapes::pips(&mut m, x, usize::from(team) + 1, c);
        }
        m
    }

    /// The marker's plate and icon in the plate's own space, with
    /// `number` where the kind shows one; `None` for a volume.
    pub fn icon(&self, palette: &Palette, number: Option<u32>) -> Option<Mesh> {
        self.kind.plate(number, self.colour(palette))
    }
}
