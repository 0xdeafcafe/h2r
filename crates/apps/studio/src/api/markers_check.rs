//! `check.run`'s markers area (docs/formats/game-markers/gametype-markers.md, "Agent
//! API"): the game type markers of the open map against their rules.
//!
//! - `markers.area.invalid` (error): a stored area `Area::validate`
//!   refuses.
//! - `markers.hill.corners_and_area` (error): a flag with an area that is
//!   a corner of a hill with corners; the host reads the area first, so
//!   the other corners would draw a second hill.
//! - `markers.area.no_floor` (warning): a hill, territory or site whose
//!   centre and interior samples all miss the floor inside the zone.
//! - `markers.area.overlap` (warning): two zones of one kind whose areas
//!   share ground and height, so a player stands in both.
//!
//! A spawn or marker under the floor or off the map is not checked yet.
use scenario_edit::geometry::Ray;
use scenario_edit::marker_view::Placed;
use scenario_edit::marker_view::game_markers::{Area, Kind, Place};

use super::checks::{Finding, Severity};
use crate::App;

fn finding(code: &str, severity: Severity, target: &str, message: String) -> Finding {
    Finding {
        area: "markers",
        code: code.into(),
        severity,
        message,
        target: target.into(),
        path: None,
    }
}

/// Whether two areas, at their markers, share a point: the heights
/// overlap, and an outline point (or an edge's middle, or the middle) of
/// one is inside the other. A cross whose arms meet with no point of
/// either inside the other is missed.
pub fn overlap(a: ([f32; 3], &Area), b: ([f32; 3], &Area)) -> bool {
    let (lo_a, hi_a) = (a.0[2] - a.1.below, a.0[2] + a.1.above);
    let (lo_b, hi_b) = (b.0[2] - b.1.below, b.0[2] + b.1.above);
    let (lo, hi) = (lo_a.max(lo_b), hi_a.min(hi_b));
    if lo > hi {
        return false;
    }
    let z = (lo + hi) / 2.0;
    let samples = |x: ([f32; 3], &Area)| {
        let outline = x.1.outline();
        let n = outline.len();
        let mut out: Vec<[f32; 3]> = outline
            .iter()
            .map(|o| [x.0[0] + o[0], x.0[1] + o[1], z])
            .collect();
        out.extend((0..n).map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            [
                x.0[0] + (p[0] + q[0]) / 2.0,
                x.0[1] + (p[1] + q[1]) / 2.0,
                z,
            ]
        }));
        out.push([x.0[0], x.0[1], z]);
        out
    };
    samples(a).iter().any(|p| b.1.contains(b.0, *p))
        || samples(b).iter().any(|p| a.1.contains(a.0, *p))
}

/// The zone markers of `placed` with their area and marker place.
fn zones(placed: &[Placed]) -> Vec<(&Placed, &Area)> {
    placed
        .iter()
        .filter_map(|p| match &p.marker.kind {
            Kind::Hill(a) | Kind::Territory(a) | Kind::Site(a) => Some((p, a)),
            _ => None,
        })
        .collect()
}

/// A hill's centre can be over a courtyard or a gap between platforms.
/// Try the common case first. Only on a miss, sample two rings inside
/// the outline. Reject samples in the cutout of a concave path.
fn has_floor(place: &Place, area: &Area, hit: impl Fn(&Ray) -> Option<[f32; 3]>) -> bool {
    let probe = |x, y| {
        let origin = place.point([x, y, area.above + 0.01]);
        let ray = Ray {
            origin,
            dir: [0.0, 0.0, -1.0],
        };
        hit(&ray).is_some_and(|p| area.contains([0.0; 3], [x, y, p[2] - place.at[2]]))
    };
    if probe(0.0, 0.0) {
        return true;
    }
    area.outline()
        .iter()
        .any(|&[x, y]| probe(x * 0.5, y * 0.5) || probe(x * 0.9, y * 0.9))
}

/// `check.run`'s markers row ([`super::checks::CHECKS`]).
pub fn check(app: &mut App, target: Option<&str>) -> Result<Vec<Finding>, String> {
    // No map, no markers: nothing to find.
    let Some(scenario) = app.session.scenario() else {
        return Ok(Vec::new());
    };
    let placed = crate::app::placed_now(&app.session, scenario);
    let wanted = |id: &str| target.is_none_or(|t| t == id);
    let mut out = Vec::new();
    let flags = scenario_edit::BlockKind::NetgameFlags;
    for (i, area) in scenario.flag_areas() {
        let id = format!("netgame_flags[{i}]");
        if !wanted(&id) {
            continue;
        }
        if let Err(e) = area.validate() {
            out.push(finding(
                "markers.area.invalid",
                Severity::Error,
                &id,
                e.to_string(),
            ));
        }
        if scenario.is_hill_corner(i) && i < scenario.block(flags).len() {
            out.push(finding(
                "markers.hill.corners_and_area",
                Severity::Error,
                &id,
                "a hill with corners takes no area: convert its corners to one flag, or clear this area"
                    .into(),
            ));
        }
    }
    let zones = zones(&placed);
    for (p, area) in &zones {
        if !wanted(&p.id) {
            continue;
        }
        if !has_floor(&p.place, area, |ray| app.session.surface_hit(ray)) {
            out.push(finding(
                "markers.area.no_floor",
                Severity::Warning,
                &p.id,
                format!(
                    "No floor found inside the {} between heights {:.2} and {:.2}.",
                    p.marker.kind.name(),
                    p.place.at[2] - area.below,
                    p.place.at[2] + area.above,
                ),
            ));
        }
    }
    for (i, (a, area_a)) in zones.iter().enumerate() {
        for (b, area_b) in &zones[i + 1..] {
            if a.marker.kind.name() != b.marker.kind.name()
                || !(wanted(&a.id) || wanted(&b.id))
                || a.id == b.id
            {
                continue;
            }
            if overlap((a.place.at, area_a), (b.place.at, area_b)) {
                out.push(finding(
                    "markers.area.overlap",
                    Severity::Warning,
                    &format!("{} and {}", a.id, b.id),
                    format!(
                        "The areas of the {} at {} and at {} share ground, so a player stands in both.",
                        a.marker.kind.name(),
                        a.id,
                        b.id
                    ),
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hill_can_span_a_gap_but_still_needs_ground_inside_its_volume() {
        let place = Place::facing([1.0, 2.0, 5.0], 0.0);
        let area = Area::radius(3.0);
        let floor = |height| {
            has_floor(&place, &area, |ray| {
                let [x, y, _] = ray.origin;
                ((x - 1.0).abs() > 2.0).then_some([x, y, height])
            })
        };
        assert!(floor(5.0));
        assert!(!floor(5.0 - area.below - 0.1));
        assert!(!floor(5.0 + area.above + 0.1));
        assert!(!has_floor(&place, &area, |_| None));
    }

    #[test]
    fn two_circles_overlap_when_they_share_ground_and_height() {
        let (a, b) = (Area::radius(3.0), Area::radius(3.0));
        assert!(overlap(([0.0; 3], &a), ([4.0, 0.0, 0.0], &b)));
        assert!(!overlap(([0.0; 3], &a), ([7.0, 0.0, 0.0], &b)));
        // Another floor: the heights do not meet.
        assert!(!overlap(([0.0; 3], &a), ([2.0, 0.0, 5.0], &b)));
        // One inside the other, with no outline point of the small one
        // outside.
        let big = Area::radius(10.0);
        assert!(overlap(([0.0; 3], &big), ([1.0, 0.0, 0.0], &a)));
    }

    #[test]
    fn an_l_does_not_overlap_a_circle_in_its_notch() {
        let l = Area::path(vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 0.0],
            [0.0, 0.0],
            [0.0, 6.0],
            [-6.0, 6.0],
        ]);
        let small = Area::radius(1.0);
        assert!(!overlap(([0.0; 3], &l), ([3.5, 3.5, 0.0], &small)));
        assert!(overlap(([0.0; 3], &l), ([-3.0, 3.0, 0.0], &small)));
    }
}
