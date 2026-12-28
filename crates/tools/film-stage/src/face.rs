//! A face's bones moved for a mouth's shapes, an expression and a blink.
//!
//! The game's human faces have two bones in each brow, one in each cheek,
//! lid, lip half and mouth corner, and a jaw. Nothing on the disc says where
//! they go, so how far each moves is a share of a length on the same face:
//! a brow's for the brows, the mouth's width for the mouth. The game's own
//! overlay for speech opens a mouth when its animations have one
//! (`film-view`); the jaw here is for a model without.

use crate::body::{Bones, plain_name};
use crate::math::{Vec3, about, add, far, scale, sub, unit};
use crate::moment::{Expression, Mouth};

/// How far down a jaw turns when a mouth is all the way open, radians.
const JAW: f32 = 0.28;

/// A face's own directions on the stage: out of it, to its left and up.
struct Way {
    out: Vec3,
    left: Vec3,
    up: Vec3,
}

impl Bones {
    fn way(&self) -> Option<Way> {
        let head = self.head()?;
        Some(Way {
            out: self.carried(head, [1.0, 0.0, 0.0]),
            left: self.carried(head, [0.0, 1.0, 0.0]),
            up: self.carried(head, [0.0, 0.0, 1.0]),
        })
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.0.iter().position(|b| plain_name(&b.name) == name)
    }

    /// Moves a bone of the face, named without its side, by `by` of its left
    /// one: the right one moves to the other side.
    fn both(&mut self, name: &str, way: &Way, [out, left, up]: Vec3) {
        for (side, to) in [("l", 1.0), ("r", -1.0)] {
            if let Some(i) = self.at(&format!("f_{side}_{name}")) {
                let by = add(scale(way.out, out), add(scale(way.left, left * to), scale(way.up, up)));
                self.0[i].frame.at = add(self.0[i].frame.at, by);
            }
        }
    }

    fn apart(&self, a: &str, b: &str) -> Option<f32> {
        Some(far(self.0[self.at(a)?].frame.at, self.0[self.at(b)?].frame.at))
    }

    pub fn has_jaw(&self) -> bool {
        self.at("jaw").is_some()
    }

    /// Opens the jaw, `open` of the way. False when there is none.
    pub fn open_jaw(&mut self, open: f32) -> bool {
        let (Some(jaw), Some(way)) = (self.at("jaw"), self.way()) else { return false };
        self.turn(jaw, &about(way.left, open.clamp(0.0, 1.0) * JAW));
        true
    }

    /// The lips' part of a mouth: everything but how far it is open.
    pub fn lips(&mut self, mouth: Mouth) {
        let (Some(way), Some(wide)) = (self.way(), self.apart("f_l_mouth", "f_r_mouth")) else { return };
        let some = |v: f32| v.clamp(0.0, 1.0) * wide;
        let (shut, round, teeth, stretched) = (some(mouth.closed), some(mouth.round), some(mouth.teeth), some(mouth.wide));
        self.both("mouth", &way, [round * 0.10 - stretched * 0.05, stretched * 0.12 - round * 0.16, 0.0]);
        self.both("lip_upper", &way, [round * 0.14, -round * 0.05, -shut * 0.04 + round * 0.03]);
        self.both("lip_lower", &way, [round * 0.14 - teeth * 0.08, -round * 0.05, shut * 0.05 + teeth * 0.10]);
    }

    /// `amount` of an expression. False for a face with no brows.
    pub fn express(&mut self, expression: Expression, amount: f32) -> bool {
        let (Some(way), Some(brow)) = (self.way(), self.apart("f_l_brow_inner", "f_l_brow_outer")) else { return false };
        let much = amount.clamp(0.0, 1.0) * brow;
        let mouth = self.apart("f_l_mouth", "f_r_mouth").unwrap_or(brow) * amount.clamp(0.0, 1.0);
        match expression {
            Expression::Calm => {}
            Expression::Cross => {
                self.both("brow_inner", &way, [0.0, -much * 0.10, -much * 0.34]);
                self.both("brow_outer", &way, [0.0, 0.0, much * 0.10]);
                self.both("eyelid_upper", &way, [0.0, 0.0, -much * 0.06]);
                self.both("mouth", &way, [0.0, -mouth * 0.03, -mouth * 0.07]);
            }
            Expression::Shocked => {
                self.both("brow_inner", &way, [0.0, 0.0, much * 0.36]);
                self.both("brow_outer", &way, [0.0, 0.0, much * 0.30]);
                self.both("eyelid_upper", &way, [0.0, 0.0, much * 0.07]);
                self.open_jaw(amount * 0.45);
            }
            Expression::Smug => {
                // One brow up and one corner of the mouth: the left ones.
                self.one("f_l_brow_outer", scale(way.up, much * 0.30));
                self.one("f_l_brow_inner", scale(way.up, much * 0.16));
                self.one("f_r_brow_inner", scale(way.up, -much * 0.10));
                self.one("f_l_mouth", add(scale(way.up, mouth * 0.14), scale(way.left, mouth * 0.07)));
                self.one("f_l_cheek", scale(way.up, mouth * 0.06));
                self.both("eyelid_upper", &way, [0.0, 0.0, -much * 0.08]);
            }
        }
        true
    }

    fn one(&mut self, name: &str, by: Vec3) {
        if let Some(i) = self.at(name) {
            self.0[i].frame.at = add(self.0[i].frame.at, by);
        }
    }

    /// Shuts the eyes, `shut` of the way: the upper lids go down to the lower.
    pub fn blink(&mut self, shut: f32) {
        for side in ["l", "r"] {
            let lids = [format!("f_{side}_eyelid_upper"), format!("f_{side}_eyelid_lower")].map(|n| self.at(&n));
            let [Some(upper), Some(lower)] = lids else { continue };
            let gap = sub(self.0[lower].frame.at, self.0[upper].frame.at);
            // The lid goes over the ball of the eye, not through it.
            let out = self.way().map_or([0.0; 3], |w| w.out);
            let shut = shut.clamp(0.0, 1.0);
            let over = unit(gap).map_or(0.0, |_| crate::math::len(gap) * 0.18 * (std::f32::consts::PI * shut * 0.5).sin());
            self.0[upper].frame.at = add(self.0[upper].frame.at, add(scale(gap, shut * 0.88), scale(out, over)));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::body::{Bone, Bones};
    use crate::math::{Frame, Vec3, about, far, near, scale, sub, unit};
    use crate::moment::{Expression, Mouth};

    fn face() -> Bones {
        let odd = about(unit([0.2, 1.0, 0.4]).unwrap(), 0.8);
        let bone = |name: &str, parent: Option<usize>, at: Vec3| {
            let frame = Frame { axes: odd, at, scale: 1.0 };
            Bone { name: name.to_owned(), parent, frame, rest: frame }
        };
        let mut all = vec![bone("neck", None, [0.0, 0.0, 0.5]), bone("head", Some(0), [0.0, 0.0, 0.54]), bone("jaw", Some(1), [0.01, 0.0, 0.56])];
        for (side, y) in [("l", 1.0), ("r", -1.0)] {
            let mut put = |name: &str, parent, [x, l, z]: Vec3| all.push(bone(&format!("f_{side}_{name}"), Some(parent), [x, l * y, z]));
            put("brow_inner", 1, [0.03, 0.005, 0.592]);
            put("brow_outer", 1, [0.028, 0.016, 0.592]);
            put("eyelid_upper", 1, [0.03, 0.01, 0.586]);
            put("eyelid_lower", 1, [0.03, 0.01, 0.582]);
            put("mouth", 1, [0.03, 0.009, 0.562]);
            put("lip_upper", 1, [0.033, 0.004, 0.563]);
            put("lip_lower", 2, [0.033, 0.004, 0.560]);
        }
        Bones(all, [None; 2])
    }

    fn at(bones: &Bones, name: &str) -> Vec3 {
        bones.0[bones.at(name).unwrap()].frame.at
    }

    #[test]
    fn a_mouth_opens_down_and_rounds_in() {
        let (rest, mut open) = (face(), face());
        assert!(open.open_jaw(1.0));
        assert!(at(&open, "f_l_lip_lower")[2] < at(&rest, "f_l_lip_lower")[2] - 0.003);
        assert_eq!(at(&open, "f_l_lip_upper"), at(&rest, "f_l_lip_upper"));
        let mut round = face();
        round.lips(Mouth { round: 1.0, ..Mouth::default() });
        let wide = |b: &Bones| far(at(b, "f_l_mouth"), at(b, "f_r_mouth"));
        assert!(wide(&round) < wide(&rest) * 0.8);
        let mut still = face();
        still.lips(Mouth::default());
        assert!(near(at(&still, "f_l_mouth"), at(&rest, "f_l_mouth")));
    }

    #[test]
    fn a_cross_brow_goes_down_and_a_shocked_one_up() {
        let rest = at(&face(), "f_l_brow_inner")[2];
        let brow = |e| {
            let mut bones = face();
            assert!(bones.express(e, 1.0));
            at(&bones, "f_l_brow_inner")[2]
        };
        assert!(brow(Expression::Cross) < rest && brow(Expression::Shocked) > rest);
        assert_eq!(brow(Expression::Calm), rest);
        assert!(!Bones::default().express(Expression::Cross, 1.0), "no face, no expression");
    }

    #[test]
    fn a_blink_brings_the_lids_together_the_way_the_head_is_turned() {
        let mut bones = face();
        let turned = about([0.0, 0.0, 1.0], 1.4);
        bones.turn(1, &turned);
        let gap = |b: &Bones| sub(at(b, "f_r_eyelid_upper"), at(b, "f_r_eyelid_lower"));
        let before = far(gap(&bones), [0.0; 3]);
        bones.blink(1.0);
        assert!(far(gap(&bones), [0.0; 3]) < before * 0.3);
        assert!(near(scale(bones.way().unwrap().out, 1.0), crate::math::along(&turned, [1.0, 0.0, 0.0])));
    }
}
