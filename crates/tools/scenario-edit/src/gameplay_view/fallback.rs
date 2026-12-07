//! Studio's glyph for a placement with no more specific visual representation.
use super::{Annotation, Batches, HOVER_LIFT, REST_LINE, REST_WIDTH, Shape, State, Target, Wire};
use super::{box_corners, box_edges, family_of_block, lift};
use crate::BlockKind;
use crate::geometry::{Bounds, Marker, marker_triangles};
use crate::marker_view::{
    self,
    game_markers::{self, Kind, Mesh, Palette, Place, Tint, Tri},
};

impl Annotation {
    /// An unread flag, unmodelled object or authoring point for a live-linked object.
    pub fn fallback(marker: Marker, team: Option<u8>) -> Self {
        let row = (marker.block, marker.index);
        Self {
            target: Target::Placement(row.0, row.1),
            members: vec![row],
            volume: None,
            family: family_of_block(marker.block),
            shape: Shape::Fallback { marker, team },
        }
    }
}

/// A missing object's location marker has a fixed size even if the missing model is scaled.
const HALF_BOX: f32 = 0.1;

pub(super) fn push(
    out: &mut Batches,
    marker: &Marker,
    team: Option<u8>,
    palette: &Palette,
    s: State,
) {
    let flag = marker.block == BlockKind::NetgameFlags;
    let colour = if flag {
        palette.colour(Tint::Team, team)
    } else {
        family_of_block(marker.block).colour()
    };
    if s == State::Rest && !flag {
        let z = game_markers::LIFT;
        let local = Bounds {
            min: [-HALF_BOX, -HALF_BOX, z],
            max: [HALF_BOX, HALF_BOX, z + 2.0 * HALF_BOX],
        };
        let corners = box_corners(
            &Marker {
                scale: 1.0,
                ..*marker
            },
            &local,
        );
        out.wires.extend(
            box_edges()
                .map(|(a, b)| Wire::new(corners[a], corners[b], colour, REST_LINE, REST_WIDTH)),
        );
        return;
    }
    let place = Place {
        at: marker.position,
        forward: marker.axes[0],
        left: marker.axes[1],
        up: marker.axes[2],
    };
    let mesh = if s == State::Rest {
        // An unknown flag type carries no inferred objective or area.
        Kind::FlagStand.rest_mesh(colour).placed(&place)
    } else {
        let c = if s == State::Selected {
            marker_view::SELECTED
        } else {
            lift(colour, HOVER_LIFT)
        };
        let mut mesh = Mesh::default();
        for tri in marker_triangles(marker) {
            mesh.tris.push(Tri::flat(tri, [c[0], c[1], c[2], 1.0]));
        }
        if flag {
            mesh.extend(
                game_markers::Marker::new(Kind::FlagStand, team)
                    .pips(c)
                    .placed(&place),
            );
        }
        mesh
    };
    out.glyphs.extend(marker_view::face_vertices(&mesh));
}
