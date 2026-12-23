//! The pellet fan of a projectile that carries a conical spread block
//! (docs/games/h3/weapon-sim.md, "The beam"; slice 9). The block is the
//! projectile extension's (`proj +0x1e0`: yaw count, pitch count,
//! distribution exponent, spread angle), present only on a tag the loaded
//! map records in the format whose root holds that area
//! ([`sim_tags::formats::of`], [`carries`]). A Halo 2 projectile and a
//! converted Halo 1 one end at the retail root (`proj +0x1a4`): the bytes
//! past it are the next tag's, and the barrel's own spread runs alone.
//!
//! The fan rides Halo 2's barrel spread (`barrel::spawn`): the barrel
//! fires its own projectiles per shot through the cone and pattern as
//! always, and each one becomes `yaw * pitch` rays, ray `k` turned off the
//! projectile's direction by one cell of the grid. Close enough, not the
//! retail ray placement (docs/games/h3/weapon-sim.md, Decisions).

use guest_layout::Off;

use crate::callout::Callout;
use crate::fields::Fields;

guest_layout::layout! {
    /// The fields the Halo 3 extension adds past the retail root of a
    /// `proj` definition ([`carries`]).
    pub struct ProjExtension: 0x1ec {
        /// `h3_blocks`: which blocks the converted tag carried.
        BLOCKS blocks @ 0x1a8: u32,
        /// The conical spread block: the yaw ray count.
        YAW yaw @ 0x1e0: i16,
        /// The pitch ray count.
        PITCH pitch @ 0x1e2: i16,
        /// The exponent that bends the grid.
        EXPONENT exponent @ 0x1e4: f32,
        /// The grid's half width in radians.
        ANGLE angle @ 0x1e8: f32,
    }
}

/// A vector in guest memory, three floats.
const VECTOR: Off<[f32; 3]> = Off::new(0);
/// `h3_blocks` bit 2: the source had a `conical_spread` block.
const HAS_CONE: u32 = 1 << 2;

/// A projectile's conical spread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fan {
    pub yaw: u16,
    pub pitch: u16,
    /// Bends the grid toward its centre (above 1) or its edge (below 1).
    pub exponent: f32,
    /// The grid's half width in radians.
    pub angle: f32,
}

/// Whether a `proj` root in `format` reaches the conical spread block.
/// Only the format that owns the area from `proj +0x1a4` does
/// (`tags::defs::StructDef::extension_area`); every other root stops
/// there.
pub fn carries(format: sim_tags::formats::TagFormat) -> bool {
    format == sim_tags::formats::TagFormat::Halo3
}

/// The fan of projectile tag `tag`, if it has one.
pub fn of<H: Callout>(h: &mut H, tag: u32) -> Option<Fan> {
    if !carries(sim_tags::formats::of(tag)) {
        return None;
    }
    let def = h.definition(tag);
    if h.field(def, ProjExtension::BLOCKS) & HAS_CONE == 0 {
        return None;
    }
    Fan::new(
        h.field(def, ProjExtension::YAW),
        h.field(def, ProjExtension::PITCH),
        h.field(def, ProjExtension::EXPONENT),
        h.field(def, ProjExtension::ANGLE),
    )
}

impl Fan {
    /// A fan from the block's fields; none when it makes fewer than two
    /// rays.
    pub fn new(yaw: i16, pitch: i16, exponent: f32, angle: f32) -> Option<Fan> {
        if yaw < 1 || pitch < 1 || (yaw == 1 && pitch == 1) {
            return None;
        }
        let exponent = if exponent.is_finite() && exponent > 0.0 { exponent } else { 1.0 };
        Some(Fan { yaw: yaw as u16, pitch: pitch as u16, exponent, angle })
    }

    /// The rays one projectile becomes.
    pub fn count(&self) -> u32 {
        u32::from(self.yaw) * u32::from(self.pitch)
    }

    fn axis(&self, i: u32, n: u16) -> f32 {
        if n <= 1 {
            return 0.0;
        }
        let u = 2.0 * i as f32 / f32::from(n - 1) - 1.0;
        u.signum() * u.abs().powf(self.exponent)
    }

    /// Ray `cell`'s yaw and pitch offsets in radians (`cell` is taken
    /// modulo the count): columns by yaw, rows by pitch, edge to edge
    /// across the spread.
    pub fn offsets(&self, cell: u32) -> (f32, f32) {
        let cell = cell % self.count();
        let (col, row) = (cell % u32::from(self.yaw), cell / u32::from(self.yaw));
        (self.axis(col, self.yaw) * self.angle, self.axis(row, self.pitch) * self.angle)
    }

    /// `dir` (a unit vector) turned by ray `cell`'s offsets: yaw across the
    /// world's up, pitch along it; a vertical direction uses the x axis
    /// for the side.
    pub fn turn(&self, dir: [f32; 3], cell: u32) -> [f32; 3] {
        let (yaw, pitch) = self.offsets(cell);
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let unit = |v: [f32; 3]| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if l > 1e-6 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
        };
        let mut side = cross(dir, [0.0, 0.0, 1.0]);
        if side[0] * side[0] + side[1] * side[1] + side[2] * side[2] < 1e-8 {
            side = cross(dir, [1.0, 0.0, 0.0]);
        }
        let side = unit(side);
        let up = unit(cross(side, dir));
        let (ty, tp) = (yaw.tan(), pitch.tan());
        unit([dir[0] + ty * side[0] + tp * up[0], dir[1] + ty * side[1] + tp * up[1], dir[2] + ty * side[2] + tp * up[2]])
    }
}

/// Turns the direction at `at` (three floats) by ray `cell`.
pub fn turn_at<H: Callout>(h: &mut H, at: u32, fan: &Fan, cell: u32) {
    let dir = h.field(at, VECTOR);
    h.set_field(at, VECTOR, fan.turn(dir, cell));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shotgun() -> Fan {
        Fan::new(3, 5, 1.0, 0.1309).unwrap()
    }

    #[test]
    fn only_the_format_with_the_area_is_read_for_a_block() {
        use sim_tags::formats::TagFormat;
        assert!(carries(TagFormat::Halo3));
        assert!(!carries(TagFormat::Halo2), "ends at the retail root");
        assert!(!carries(TagFormat::Halo1), "a converted needle ends at the retail root too");
    }

    #[test]
    fn the_shotgun_s_block_is_fifteen_rays() {
        assert_eq!(shotgun().count(), 15);
    }

    #[test]
    fn one_ray_or_a_bad_count_is_no_fan() {
        assert_eq!(Fan::new(1, 1, 1.0, 0.1), None);
        assert_eq!(Fan::new(0, 5, 1.0, 0.1), None);
        assert_eq!(Fan::new(3, -1, 1.0, 0.1), None);
        assert!(Fan::new(1, 3, 1.0, 0.1).is_some());
    }

    #[test]
    fn the_grid_runs_edge_to_edge_across_the_spread() {
        let f = shotgun();
        assert_eq!(f.offsets(0), (-0.1309, -0.1309));
        assert_eq!(f.offsets(2), (0.1309, -0.1309));
        assert_eq!(f.offsets(14), (0.1309, 0.1309));
        // The middle column of the middle row is on the axis.
        assert_eq!(f.offsets(7), (0.0, 0.0));
    }

    #[test]
    fn a_cell_past_the_count_wraps() {
        let f = shotgun();
        assert_eq!(f.offsets(15), f.offsets(0));
    }

    #[test]
    fn the_centre_ray_keeps_the_direction() {
        let d = shotgun().turn([1.0, 0.0, 0.0], 7);
        assert!((d[0] - 1.0).abs() < 1e-6 && d[1].abs() < 1e-6 && d[2].abs() < 1e-6, "{d:?}");
    }

    #[test]
    fn the_corner_rays_are_unit_and_leave_the_direction() {
        let f = shotgun();
        for cell in [0, 2, 12, 14] {
            let d = f.turn([1.0, 0.0, 0.0], cell);
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-5, "unit: {d:?}");
            assert!(d[1].abs() > 0.1 && d[2].abs() > 0.1, "{d:?}");
        }
    }

    #[test]
    fn the_columns_lie_either_side_of_the_direction() {
        let f = shotgun();
        let (left, mid, right) = (f.turn([1.0, 0.0, 0.0], 6), f.turn([1.0, 0.0, 0.0], 7), f.turn([1.0, 0.0, 0.0], 8));
        assert!(left[1] * right[1] < 0.0, "{left:?} {right:?}");
        assert!(mid[1].abs() < 1e-6);
        assert!(left[2].abs() < 1e-6 && right[2].abs() < 1e-6, "the middle row keeps its pitch");
    }

    #[test]
    fn a_vertical_direction_still_turns() {
        let d = shotgun().turn([0.0, 0.0, 1.0], 0);
        assert!(d[2] < 1.0 && d[2] > 0.9, "{d:?}");
    }

    #[test]
    fn an_exponent_above_one_pulls_the_inner_rays_in() {
        let flat = Fan::new(5, 1, 1.0, 0.2).unwrap();
        let bent = Fan::new(5, 1, 2.0, 0.2).unwrap();
        assert!(bent.offsets(1).0.abs() < flat.offsets(1).0.abs());
        assert_eq!(bent.offsets(0), flat.offsets(0));
    }

    #[test]
    fn a_bad_exponent_reads_as_one() {
        assert_eq!(Fan::new(3, 1, 0.0, 0.1).unwrap().exponent, 1.0);
        assert_eq!(Fan::new(3, 1, f32::NAN, 0.1).unwrap().exponent, 1.0);
    }
}
