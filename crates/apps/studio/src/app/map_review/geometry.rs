//! Map Review's offline geometry and spawn checks: broken level collision
//! and render triangles, and starting locations that overlap, have no
//! floor, lack headroom or press into a wall. Navigation and sight lines
//! are `app::playtest_static`'s.
//!
//! The geometry is the open map's as read (`Session::collision`,
//! `Session::world`): unsaved geometry and BSP edits are not in it. The
//! starting locations are the caller's, so placement edits are.

use std::collections::BTreeMap;

use scenario_edit::Session;
use scenario_edit::collision_view::CollisionSurface;
use scenario_edit::geometry::{Ray, Tri, Vec3, add, dot, scale, sub};

/// The standing biped's capsule radius, world units (`superbounce`).
const RADIUS: f32 = 0.175;
/// The standing biped's height (`play::stage`).
const HEIGHT: f32 = 0.7;
/// Headroom under this stops even a crouched player.
const CROUCH: f32 = 0.5;
/// How far over a start the floor probe begins, so a start sunk a little
/// into its floor still finds it.
const LIFT: f32 = 0.2;
/// The deepest floor looked for under a start.
const DROP: f32 = 10.0;
/// A start farther than this over its floor is reported.
const ABOVE: f32 = 1.0;
/// The least upward part of a normal a player stands on.
const WALKABLE: f32 = 0.6;
/// A wall nearer than this to a start's axis is reported. Under the
/// radius: retail starts hug walls.
const WALL: f32 = 0.1;
/// A ring point farther than this from its surface's plane is broken.
const OFF_PLANE: f32 = 0.05;
/// The least area of a surface that is not degenerate.
const MIN_AREA: f32 = 1e-6;
/// The most starting locations checked.
const MAX_STARTS: usize = 512;
/// The most findings of one kind that are listed one by one.
const PER_KIND: usize = 16;

/// One problem, before it becomes a [`super::Finding`].
#[derive(Clone, Debug, PartialEq)]
struct Issue {
    error: bool,
    kind: &'static str,
    message: String,
    at: Option<Vec3>,
}

/// Check the open map's geometry and `starts` (their index in the starting
/// locations block, and where each is).
pub(super) fn capture(
    session: &Session,
) -> Result<impl FnOnce(&[(usize, Vec3)]) -> Vec<super::Finding> + Send + 'static, String> {
    let collision = session.collision().ok_or("No level collision loaded")?;
    let surfaces = collision.surfaces.clone();
    let errors = collision.errors.clone();
    let (world, failed) = session.world();
    let world = world.to_vec();
    Ok(move |starts: &[(usize, Vec3)]| {
        check(&surfaces, &world, &errors, failed, starts)
            .into_iter()
            .map(|i| {
                if i.error {
                    super::Finding::error(i.kind, i.message, i.at)
                } else {
                    super::Finding::warning(i.kind, i.message, i.at)
                }
            })
            .collect()
    })
}

fn check(
    surfaces: &[CollisionSurface],
    world: &[Tri],
    errors: &[(usize, String)],
    failed: usize,
    starts: &[(usize, Vec3)],
) -> Vec<Issue> {
    let mut out = Vec::new();
    for (bsp, why) in errors {
        out.push(Issue {
            error: true,
            kind: "collision_unread",
            message: format!("BSP {bsp}: collision did not read: {why}"),
            at: None,
        });
    }
    if failed > 0 {
        out.push(Issue {
            error: false,
            kind: "geometry_unread",
            message: format!("{failed} render geometry sections did not load"),
            at: None,
        });
    }
    let sound = check_surfaces(surfaces, &mut out);
    check_world(world, &mut out);
    if surfaces.is_empty() && errors.is_empty() {
        out.push(Issue {
            error: true,
            kind: "no_collision",
            message: "the map has no level collision; spawn floors were not checked".into(),
            at: None,
        });
    }
    let mut spawns = Vec::new();
    check_starts(&sound, !errors.is_empty(), starts, &mut spawns);
    cap(spawns, &mut out);
    out
}

fn finite(p: Vec3) -> bool {
    p.iter().all(|x| x.is_finite())
}

fn name(s: &CollisionSurface) -> String {
    match s.instance {
        Some(i) => format!("BSP {} instance {i} surface {}", s.bsp, s.surface),
        None => format!("BSP {} surface {}", s.bsp, s.surface),
    }
}

/// Why a surface is broken: its kind, words and whether it is an error.
fn fault(s: &CollisionSurface) -> Option<(&'static str, &'static str, bool)> {
    let normal = s.normal();
    if !s.plane.iter().all(|x| x.is_finite()) || !s.ring.iter().all(|&p| finite(p)) {
        Some(("nonfinite_collision", "not finite", true))
    } else if s.ring.len() < 3 {
        Some(("broken_collision", "missing ring points", true))
    } else if (dot(normal, normal).sqrt() - 1.0).abs() > 0.01 {
        Some(("broken_collision", "on a plane with no unit normal", true))
    } else if s.area() < MIN_AREA {
        Some(("degenerate_collision", "of no area", false))
    } else if s.ring.iter().any(|&p| (dot(normal, p) - s.plane[3]).abs() > OFF_PLANE) {
        Some(("warped_collision", "off their planes", false))
    } else {
        None
    }
}

/// Report broken surfaces, one finding a kind and BSP, and return those a
/// ray can be trusted against.
fn check_surfaces<'a>(surfaces: &'a [CollisionSurface], out: &mut Vec<Issue>) -> Vec<&'a CollisionSurface> {
    // (kind, words, BSP) to (count, the first, whether an error).
    let mut groups = BTreeMap::new();
    let mut sound = Vec::with_capacity(surfaces.len());
    for s in surfaces {
        let Some((kind, what, error)) = fault(s) else {
            sound.push(s);
            continue;
        };
        groups.entry((kind, what, s.bsp)).or_insert((0, s, error)).0 += 1;
        // A warped surface still blocks.
        if kind == "warped_collision" {
            sound.push(s);
        }
    }
    for ((kind, what, _), (count, first, error)) in groups {
        out.push(Issue {
            error,
            kind,
            message: format!("{count} collision surface(s) {what}; first is {}", name(first)),
            at: Some(first.center()).filter(|&p| finite(p) && !first.ring.is_empty()),
        });
    }
    sound
}

/// Render triangles of no area are common in retail strips, so only ones
/// that are not numbers are reported.
fn check_world(world: &[Tri], out: &mut Vec<Issue>) {
    let mut bad = world
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.p.iter().all(|&p| finite(p)));
    let Some((first, tri)) = bad.next() else {
        return;
    };
    let count = 1 + bad.count();
    out.push(Issue {
        error: true,
        kind: "nonfinite_geometry",
        message: format!("{count} render triangle(s) are not finite; first is triangle {first}"),
        at: tri.p.into_iter().find(|&p| finite(p)),
    });
}

/// The surfaces whose bounds meet the box from `lo` to `hi`.
fn near<'a>(boxes: &[(Vec3, Vec3, &'a CollisionSurface)], lo: Vec3, hi: Vec3) -> Vec<&'a CollisionSurface> {
    boxes
        .iter()
        .filter(|(min, max, _)| (0..3).all(|k| min[k] <= hi[k] && max[k] >= lo[k]))
        .map(|b| b.2)
        .collect()
}

/// The nearest of `surfaces` the ray meets, with its distance.
fn hit<'a>(surfaces: &[&'a CollisionSurface], origin: Vec3, dir: Vec3) -> Option<(f32, &'a CollisionSurface)> {
    let ray = Ray { origin, dir };
    surfaces
        .iter()
        .filter_map(|&s| s.hit(&ray).map(|t| (t, s)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn check_starts(surfaces: &[&CollisionSurface], partial: bool, starts: &[(usize, Vec3)], out: &mut Vec<Issue>) {
    if starts.len() > MAX_STARTS {
        out.push(Issue {
            error: false,
            kind: "spawns_unchecked",
            message: format!(
                "only the first {MAX_STARTS} of {} starting locations were checked",
                starts.len()
            ),
            at: None,
        });
    }
    let starts = &starts[..starts.len().min(MAX_STARTS)];
    let boxes: Vec<_> = surfaces
        .iter()
        .map(|&s| {
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for p in &s.ring {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            (lo, hi, s)
        })
        .collect();
    for (n, &(i, at)) in starts.iter().enumerate() {
        if !finite(at) {
            out.push(Issue {
                error: true,
                kind: "nonfinite_spawn",
                message: format!("starting location {i}: its position is not finite"),
                at: None,
            });
            continue;
        }
        for &(j, other) in &starts[n + 1..] {
            let d = sub(other, at);
            let flat = d[0].hypot(d[1]);
            if finite(other) && flat < 2.0 * RADIUS && d[2].abs() < HEIGHT {
                let same = flat < 0.01 && d[2].abs() < 0.01;
                out.push(Issue {
                    error: same,
                    kind: "overlapping_spawns",
                    message: format!("starting locations {i} and {j} overlap ({flat:.2} apart, {RADIUS} radius each)"),
                    at: Some(at),
                });
            }
        }
        if !surfaces.is_empty() {
            check_floor(&boxes, partial, i, at, out);
        }
    }
}

fn check_floor(boxes: &[(Vec3, Vec3, &CollisionSurface)], partial: bool, i: usize, at: Vec3, out: &mut Vec<Issue>) {
    let column = near(
        boxes,
        [at[0] - RADIUS, at[1] - RADIUS, at[2] - DROP],
        [at[0] + RADIUS, at[1] + RADIUS, at[2] + LIFT + HEIGHT],
    );
    let mut push = |error, kind, message: String, at| {
        out.push(Issue {
            error,
            kind,
            message: format!("starting location {i}: {message}"),
            at: Some(at),
        });
    };
    let from = add(at, [0.0, 0.0, LIFT]);
    let Some((t, floor)) = hit(&column, from, [0.0, 0.0, -1.0]).filter(|h| h.0 <= DROP) else {
        let why = if partial { " (some collision did not read)" } else { "" };
        push(
            !partial,
            "no_floor",
            format!("no floor within {DROP} world units below{why}"),
            at,
        );
        return;
    };
    let ground = [at[0], at[1], from[2] - t];
    if at[2] - ground[2] > ABOVE {
        push(
            false,
            "spawn_above_floor",
            format!("{:.2} world units over the floor ({})", at[2] - ground[2], name(floor)),
            at,
        );
        return;
    }
    if floor.normal()[2].abs() < WALKABLE {
        push(
            false,
            "steep_floor",
            format!("stands on a slope too steep to walk ({})", name(floor)),
            ground,
        );
    }
    // The middle probe starts at the floor; the side ones a radius over it,
    // clear of a slope.
    let r = RADIUS * 0.7;
    let ceiling = [
        ([0.0, 0.0], 0.02),
        ([r, 0.0], 0.25),
        ([-r, 0.0], 0.25),
        ([0.0, r], 0.25),
        ([0.0, -r], 0.25),
    ]
    .into_iter()
    .filter_map(|([x, y], rise)| {
        let origin = add(ground, [x, y, rise]);
        hit(&column, origin, [0.0, 0.0, 1.0]).map(|(t, s)| (rise + t, s))
    })
    .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((clear, s)) = ceiling.filter(|c| c.0 < HEIGHT) {
        push(
            clear < CROUCH,
            "low_headroom",
            format!("{clear:.2} world units of headroom, a player is {HEIGHT} ({})", name(s)),
            ground,
        );
    }
    let waist = add(ground, [0.0, 0.0, HEIGHT * 0.5]);
    let walls: Vec<_> = column
        .iter()
        .copied()
        .filter(|s| s.normal()[2].abs() < WALKABLE)
        .collect();
    let wall = (0..8)
        .filter_map(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let dir = [a.cos(), a.sin(), 0.0];
            // A ray from the wall's own plane misses it: start a hair back.
            let back = sub(waist, scale(dir, 0.001));
            hit(&walls, back, dir).map(|(d, s)| ((d - 0.001).max(0.0), s))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((d, s)) = wall.filter(|w| w.0 < WALL) {
        push(
            false,
            "spawn_in_wall",
            format!("{d:.2} world units from a wall ({})", name(s)),
            waist,
        );
    }
}

/// Keep the first [`PER_KIND`] of each kind, errors first, and count the
/// rest.
fn cap(mut found: Vec<Issue>, out: &mut Vec<Issue>) {
    found.sort_by_key(|i| !i.error);
    let mut seen: BTreeMap<&'static str, (usize, bool)> = BTreeMap::new();
    for i in found {
        let n = seen.entry(i.kind).or_default();
        n.0 += 1;
        if n.0 <= PER_KIND {
            out.push(i);
        } else {
            n.1 |= i.error;
        }
    }
    for (kind, (count, error)) in seen {
        if count > PER_KIND {
            out.push(Issue {
                error,
                kind,
                message: format!("{} more {kind} findings not listed", count - PER_KIND),
                at: None,
            });
        }
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod tests;
