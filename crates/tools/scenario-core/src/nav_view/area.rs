//! Whether a player can walk into a box (docs/apps/studio/design/world.md,
//! "Volumes"): the bots' mesh, followed from the player starts along its
//! links, and the ground of it that lies in the box.
//!
//! The mesh is the level's own collision with the jumps, drops, lifts and
//! teleporters a player on foot has. It has no vehicle, no superbounce and
//! nothing that is placed, so ground it does not reach is ground no way *was
//! found* to, and a box with no ground in it is not judged.
use super::BotNav;
use crate::geometry::{Vec3, add, dot, scale, sub};
use crate::volumes::Frame;

/// How far above its feet a standing player's middle is. The game asks a
/// trigger about the middle of an object (`0x11c470` over the body's
/// `+0x30`), not its feet.
pub const PLAYER_MIDDLE: f32 = 0.35;
/// How far a player start may stand over the ground it is on.
const START_REACH: f32 = 0.75;
/// The game does not count the sides themselves as inside.
const INSIDE: f32 = 0.01;

/// What the mesh says of a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AreaReach {
    /// A player on foot gets in, standing here.
    Way(Vec3),
    /// There is ground in it, and none of it is reached.
    NoWay,
    /// No ground a player stands on lies in it.
    NoGround,
}

impl BotNav {
    /// The polygons a player who starts at one of `starts` gets to. None when
    /// no start stands on the mesh.
    pub fn reached(&self, starts: &[Vec3]) -> Option<Vec<bool>> {
        let mut seen = vec![false; self.polys.len()];
        let mut next = Vec::new();
        for start in starts {
            let under = self.polys.iter().enumerate().filter(|(_, p)| !p.out_of_map);
            let under = under.filter_map(|(i, p)| p.distance(*start).filter(|d| *d <= START_REACH).map(|d| (d, i)));
            if let Some((_, i)) = under.min_by(|a, b| a.0.total_cmp(&b.0))
                && !seen[i]
            {
                seen[i] = true;
                next.push(i);
            }
        }
        if next.is_empty() {
            return None;
        }
        let mut from = vec![Vec::new(); self.polys.len()];
        for l in self.links.iter().filter(|l| l.from < seen.len() && l.to < seen.len()) {
            from[l.from].push(l.to);
        }
        while let Some(i) = next.pop() {
            for &to in &from[i] {
                if !seen[to] && !self.polys[to].out_of_map {
                    seen[to] = true;
                    next.push(to);
                }
            }
        }
        Some(seen)
    }

    /// Whether the ground `reached` ([`Self::reached`]) gets a player into
    /// `frame`. None for a box with no usable shape.
    pub fn area_reach(&self, reached: &[bool], frame: &Frame) -> Option<AreaReach> {
        let axes = frame.axes()?;
        let mut ground = false;
        for (p, reached) in self.polys.iter().zip(reached) {
            let Some(at) = standing_in(&p.verts, frame, &axes) else { continue };
            if *reached {
                return Some(AreaReach::Way(at));
            }
            ground = true;
        }
        Some(if ground { AreaReach::NoWay } else { AreaReach::NoGround })
    }
}

/// A spot of `ring` where a player's middle is in the box, if there is one:
/// the ring at that height, cut by each side of the box.
fn standing_in(ring: &[Vec3], frame: &Frame, axes: &[Vec3; 3]) -> Option<Vec3> {
    let up = [0.0, 0.0, PLAYER_MIDDLE];
    let mut left: Vec<Vec3> = ring.iter().map(|&p| add(p, up)).collect();
    for (axis, size) in axes.iter().zip(frame.size) {
        let along = |p: Vec3| dot(*axis, sub(p, frame.origin));
        left = cut(&left, |p| along(p) - INSIDE);
        left = cut(&left, |p| size - INSIDE - along(p));
    }
    let n = left.len();
    let middle = scale(left.into_iter().reduce(add)?, 1.0 / n as f32);
    Some(sub(middle, up))
}

/// The part of `ring` where `keep` is not below nought.
fn cut(ring: &[Vec3], keep: impl Fn(Vec3) -> f32) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(ring.len() + 1);
    for (i, &b) in ring.iter().enumerate() {
        let a = ring[(i + ring.len() - 1) % ring.len()];
        let (ka, kb) = (keep(a), keep(b));
        if (ka < 0.0) != (kb < 0.0) {
            out.push(add(a, scale(sub(b, a), ka / (ka - kb))));
        }
        if kb >= 0.0 {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav_view::{BotLink, BotLinkKind, BotPoly};

    /// A square of ground two units across, its corner at `x`, `z` high.
    fn ground(x: f32, z: f32) -> BotPoly {
        let verts = vec![[x, 0.0, z], [x + 2.0, 0.0, z], [x + 2.0, 2.0, z], [x, 2.0, z]];
        BotPoly { bsp: 0, poly: 0, verts, normal: [0.0, 0.0, 1.0], out_of_map: false }
    }

    fn link(from: usize, to: usize) -> BotLink {
        BotLink { bsp: 0, link: 0, from, to, a: [0.0; 3], b: [0.0; 3], kind: BotLinkKind::Drop, one_way: true }
    }

    /// Three squares: a drop goes from the first to the second, and nothing
    /// to the third.
    fn nav() -> BotNav {
        BotNav { polys: vec![ground(0.0, 1.0), ground(2.0, 0.0), ground(10.0, 0.0)], links: vec![link(0, 1)], ..BotNav::default() }
    }

    fn area(x: f32, z: f32) -> Frame {
        Frame { origin: [x, 0.5, z], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [1.0; 3] }
    }

    #[test]
    fn a_way_goes_along_the_links_and_not_back_up_a_drop() {
        let nav = nav();
        let top = nav.reached(&[[1.0, 1.0, 1.1]]).unwrap();
        assert_eq!(top, [true, true, false]);
        assert_eq!(nav.reached(&[[3.0, 1.0, 0.1]]).unwrap(), [false, true, false]);
        assert_eq!(nav.reached(&[[50.0, 1.0, 0.1]]), None, "no start is on the ground");
        assert_eq!(nav.reached(&[]), None);
    }

    #[test]
    fn a_box_is_reached_not_reached_or_has_no_ground() {
        let nav = nav();
        let low = nav.reached(&[[3.0, 1.0, 0.1]]).unwrap();
        let Some(AreaReach::Way(at)) = nav.area_reach(&low, &area(2.5, 0.0)) else { panic!("a player walks into it") };
        assert!((at[0] - 3.0).abs() < 0.01 && at[2].abs() < 0.01, "{at:?}");
        assert_eq!(nav.area_reach(&low, &area(0.5, 1.0)), Some(AreaReach::NoWay), "the drop is not climbed");
        assert_eq!(nav.area_reach(&low, &area(10.5, 0.0)), Some(AreaReach::NoWay));
        assert_eq!(nav.area_reach(&low, &area(2.5, 0.5)), Some(AreaReach::NoGround), "over a player's middle");
        assert_eq!(nav.area_reach(&low, &area(2.5, -0.9)), Some(AreaReach::NoGround), "at the ankles");
        assert_eq!(nav.area_reach(&low, &Frame { size: [0.0; 3], ..area(2.5, 0.0) }), None);
    }

    #[test]
    fn ground_out_of_the_map_is_no_way_in() {
        let mut nav = nav();
        nav.polys[1].out_of_map = true;
        let top = nav.reached(&[[1.0, 1.0, 1.1]]).unwrap();
        assert_eq!(top, [true, false, false]);
        assert_eq!(nav.area_reach(&top, &area(2.5, 0.0)), Some(AreaReach::NoWay));
    }
}
