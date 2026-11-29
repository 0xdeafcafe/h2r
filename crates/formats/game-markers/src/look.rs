//! Colours, straight-alpha opacities and dimensions of the Forge and Studio markers.
//! Lengths are in world units unless expressed as a fraction of a marker.

/// Stand-ins of ours for the eight teams, apart enough to tell.
pub const TEAMS: [[f32; 3]; 8] = [
    [0.90, 0.22, 0.20],
    [0.22, 0.45, 0.95],
    [0.95, 0.85, 0.20],
    [0.25, 0.80, 0.30],
    [0.62, 0.35, 0.90],
    [0.98, 0.55, 0.12],
    [0.55, 0.36, 0.22],
    [0.98, 0.55, 0.75],
];
/// No team: a pale blue-white.
pub const NEUTRAL: [f32; 3] = [0.88, 0.92, 0.96];

/// A teleporter's sending end.
pub const SENDER: [f32; 3] = [1.0, 0.62, 0.15];
/// A teleporter's receiving end.
pub const RECEIVER: [f32; 3] = [0.25, 0.85, 1.0];
pub const WEAPON: [f32; 3] = [1.0, 0.6, 0.1];
pub const VEHICLE: [f32; 3] = [0.2, 0.5, 1.0];
pub const EQUIPMENT: [f32; 3] = [0.2, 0.9, 0.9];
pub const TRIGGER: [f32; 3] = [0.95, 0.85, 0.2];
pub const KILL: [f32; 3] = [1.0, 0.2, 0.2];
/// A soft boundary: a return-to-battlefield edge.
pub const SOFT: [f32; 3] = [1.0, 0.55, 0.15];
pub const BSP_SWITCH: [f32; 3] = [0.4, 0.6, 1.0];
/// Where a wave arrives.
pub const DROP: [f32; 3] = [0.24, 0.86, 0.35];
pub const COVER: [f32; 3] = [0.92, 0.8, 0.24];
/// The siege labels.
pub const SIEGE: [f32; 3] = [0.75, 0.47, 0.96];

pub const RING_SEGMENTS: usize = 32;
pub const PAD_RADIUS: f32 = 0.30;
pub const SPAWN_RADIUS: f32 = 0.35;
/// Lower end of the short sign stem above the player hologram.
pub const SPAWN_STEM_Z: f32 = 0.76;
pub const DROP_ARROW_TOP: f32 = 1.20;
pub const RIM_INNER_FRACTION: f32 = 0.84;
pub const RIM_EDGE_ALPHA: f32 = 0.72;
pub const RIM_INNER_ALPHA: f32 = 0.08;
pub const WALL_LOW: f32 = 0.30;
pub const WALL_HIGH: f32 = 0.04;
pub const WALL_POST_ALPHA: f32 = 0.22;
pub const GRID_ALPHA: f32 = 0.32;
pub const GRID_STEP: f32 = 0.5;
/// At most this many cells across the longer side of a zone.
pub const GRID_MAX_CELLS: usize = 24;
/// Fraction of the reticle length from the back corners to the tip.
pub const CHEVRON_DEPTH: f32 = 0.42;
pub const CHEVRON_HALF_WIDTH: f32 = 0.34;
pub const HELD_ALPHA: f32 = 0.45;

/// Keep square cells on both axes. Small zones have at least four cells on their longer
/// side, and a full-map trigger costs no more lines than a room-sized one.
pub(crate) fn grid_step(long_side: f32) -> f32 {
    GRID_STEP
        .min(long_side / 4.0)
        .max(long_side / GRID_MAX_CELLS as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_size_scales_at_both_ends_of_the_authored_range() {
        assert_eq!(grid_step(0.5), 0.125);
        assert_eq!(grid_step(8.0), GRID_STEP);
        assert_eq!(grid_step(120.0), 5.0);
    }

    #[test]
    fn held_opacity_preserves_rim_and_wall_contrast() {
        for (edge, inner) in [(RIM_EDGE_ALPHA, RIM_INNER_ALPHA), (WALL_LOW, WALL_HIGH)] {
            let held_edge = edge * HELD_ALPHA;
            assert!(inner * HELD_ALPHA > 0.0);
            assert!(held_edge > inner * HELD_ALPHA && held_edge < edge);
            assert!(edge <= 1.0);
        }
    }
}
