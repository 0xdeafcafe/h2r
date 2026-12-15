//! Type 0, tread (a tank): the friction points (`vehi +0x2f0`) from the
//! vehicle's own ground points, written as the wheeled writer writes them
//! ([`super::wheeled::points`]) with none turning: a tank steers by the
//! difference of its treads (the donor's `control`, copied in the drive
//! span), not by turning points.

use tags::defs::Record;
use tags::facets::OwnDrive;

use super::{Points, wheeled};

/// The friction points and their markers (module docs).
pub(super) fn points(donor: &Record, own: &OwnDrive, t0: &[f32; 3], q0: &[f32; 4]) -> Result<Points, String> {
    let mut own = wheeled::ground(own);
    for p in &mut own.points {
        p.steers = false;
    }
    wheeled::write(donor, &own, t0, q0)
}
