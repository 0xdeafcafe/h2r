//! A body's bones where a pose has them, and the changes a film makes over
//! an animation: a hand on a thing, a head and eyes on another, a nod.
//!
//! ```text
//!  the animation's bones ─> turns ─> look (neck, head, eyes) ─> reach (arm)
//! ```
//!
//! A bone that is turned takes all that hangs from it along. The bones are
//! found by the names the game's models give them.

use crate::math::{Axes, Frame, Vec3, about, add, against, along, angle, cross, dot, far, mix, scale, sub, turn_to, unit};
use crate::moment::Hand;

/// How far a neck turns from the way the chest faces, radians.
const NECK_MOST: f32 = 1.31;
/// How much of a head's turn its neck makes.
const NECK_SHARE: f32 = 0.35;
/// How far eyes turn in a head.
const EYES_MOST: f32 = 0.52;
/// An arm is never quite straight: straight, its elbow has no side.
const STRETCH: f32 = 0.995;

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// On the stage.
    pub frame: Frame,
    /// Where the model has it at rest, in the model's own space.
    pub rest: Frame,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bones(pub Vec<Bone>, pub [Option<Tip>; 2]);

/// Where a hand holds things: a bone and a place on it, the left hand first.
/// A body with no bone for its hands, as the Grunt, reaches with this.
pub type Tip = (usize, Vec3);

/// `Bip01 L UpperArm` as `l_upperarm`.
pub fn plain_name(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    ["bip01_", "bip_01_", "b_"].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(&name).to_owned()
}

fn side(hand: Hand) -> [&'static str; 2] {
    match hand {
        Hand::Left => ["l_", "left_"],
        Hand::Right => ["r_", "right_"],
    }
}

impl Bones {
    pub fn named(&self, names: &[&str]) -> Option<usize> {
        names.iter().find_map(|name| self.0.iter().position(|b| plain_name(&b.name) == *name))
    }

    fn sided(&self, hand: Hand, names: &[&str]) -> Option<usize> {
        let all = side(hand).into_iter().flat_map(|s| names.iter().map(move |n| format!("{s}{n}")));
        all.into_iter().find_map(|name| self.named(&[&name]))
    }

    pub fn head(&self) -> Option<usize> {
        self.named(&["head", "head1", "head_1"])
    }

    pub fn neck(&self) -> Option<usize> {
        self.named(&["neck", "neck0", "neck_0", "neck1", "neck_1"])
    }

    pub fn chest(&self) -> Option<usize> {
        self.named(&["chest", "spine2", "spine_2", "spine1", "spine_1", "spine"])
    }

    pub fn hand(&self, hand: Hand) -> Option<usize> {
        self.sided(hand, &["hand", "wrist"])
    }

    fn tip(&self, hand: Hand) -> Option<Tip> {
        self.1[usize::from(hand == Hand::Right)].filter(|(bone, _)| *bone < self.0.len())
    }

    /// Where a hand holds things, on the stage.
    pub fn holds(&self, hand: Hand) -> Option<Frame> {
        if let Some((bone, at)) = self.tip(hand) {
            let frame = self.0[bone].frame;
            return Some(Frame { at: frame.point(at), ..frame });
        }
        self.hand(hand).map(|i| self.0[i].frame)
    }

    /// The shoulder, the elbow and the wrist of an arm. One with no wrist has
    /// its elbow twice.

    fn arm(&self, hand: Hand) -> Option<[usize; 3]> {
        let Some(wrist) = self.hand(hand) else {
            let (elbow, _) = self.tip(hand)?;
            return Some([self.0[elbow].parent?, elbow, elbow]);
        };
        let elbow = self.sided(hand, &["forearm", "lowerarm", "lower_arm", "elbow"]).or(self.0[wrist].parent)?;
        let shoulder = self.sided(hand, &["upperarm", "upper_arm", "shoulder"]).or(self.0[elbow].parent)?;
        (shoulder != elbow && elbow != wrist).then_some([shoulder, elbow, wrist])
    }

    /// The eyes, each with its lids left out.
    fn eyes(&self) -> Vec<usize> {
        let is = |b: &Bone| {
            let name = plain_name(&b.name);
            name.contains("eye") && !["lid", "brow", "bulge"].iter().any(|n| name.contains(n))
        };
        (0..self.0.len()).filter(|&i| is(&self.0[i])).collect()
    }

    fn hangs_from(&self, bone: usize, top: usize) -> bool {
        let mut at = Some(bone);
        // No longer than the list: a ring of parents ends.
        for _ in 0..=self.0.len() {
            match at {
                Some(i) if i == top => return true,
                Some(i) => at = self.0.get(i).and_then(|b| b.parent),
                None => return false,
            }
        }
        false
    }

    /// Turns `bone` and what hangs from it by `by`, where the bone is.
    pub fn turn(&mut self, bone: usize, by: &Axes) {
        let pivot = self.0[bone].frame.at;
        let moved: Vec<usize> = (0..self.0.len()).filter(|&i| self.hangs_from(i, bone)).collect();
        for i in moved {
            let frame = &mut self.0[i].frame;
            frame.at = add(pivot, along(by, sub(frame.at, pivot)));
            frame.axes = frame.axes.map(|v| along(by, v));
        }
    }

    /// Turns `bone` by `by`, given in its parent.
    pub fn turn_in_parent(&mut self, bone: usize, by: &Axes) {
        let parent = self.0[bone].parent.map_or(crate::math::STRAIGHT, |p| self.0[p].frame.axes);
        // The parent's axes, turned, over what each was.
        let turned: Axes = by.map(|v| along(&parent, v));
        let there: Axes = crate::math::STRAIGHT.map(|v| along(&turned, against(&parent, v)));
        self.turn(bone, &there);
    }

    /// The way `bone` faces: the way the model faces at rest, +x, carried
    /// along with the bone.
    pub fn facing(&self, bone: usize) -> Vec3 {
        self.carried(bone, [1.0, 0.0, 0.0])
    }

    /// A direction of the model at rest as `bone` has it.
    pub(crate) fn carried(&self, bone: usize, way: Vec3) -> Vec3 {
        along(&self.0[bone].frame.axes, against(&self.0[bone].rest.axes, way))
    }

    /// Where the face is: before the head's bone, which is at the neck's top.
    pub fn face(&self) -> Option<Vec3> {
        let head = self.head()?;
        let eyes = self.eyes();
        if !eyes.is_empty() {
            let sum = eyes.iter().fold([0.0; 3], |sum, &i| add(sum, self.0[i].frame.at));
            return Some(scale(sum, 1.0 / eyes.len() as f32));
        }
        // 11 cm up from it and 7 before it, on a body of a man's size.
        let size = self.size();
        let up = scale(self.carried(head, [0.0, 0.0, 1.0]), 0.036 * size);
        Some(add(self.0[head].frame.at, add(up, scale(self.facing(head), 0.023 * size))))
    }

    /// How large the body is beside a man of 1.8 m, from its bones at rest.
    fn size(&self) -> f32 {
        let high = self.0.iter().map(|b| b.rest.at[2]);
        let (lo, hi) = high.fold((f32::MAX, f32::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        let grown = self.0.first().map_or(1.0, |b| b.frame.scale / b.rest.scale.max(1e-6));
        // His head's bone is 1.65 m up and his ankles' 0.1.
        if hi > lo { ((hi - lo) * grown / 0.508).clamp(0.05, 20.0) } else { 1.0 }
    }

    /// Turns the head, `head` of the way, and then the eyes, `eyes` of what is
    /// left, to `at`. A head goes no farther than a neck lets it.
    pub fn look(&mut self, at: Vec3, head: f32, eyes: f32) {
        let Some(bone) = self.head() else { return };
        let head = head.clamp(0.0, 1.0);
        let chest = self.chest().map_or_else(|| self.facing(bone), |c| self.facing(c));
        let eye = self.face().unwrap_or(self.0[bone].frame.at);
        if let Some(way) = unit(sub(at, eye)) {
            // What is behind him he looks towards, past his shoulder.
            let level = |v: Vec3| unit([v[0], v[1], 0.0]);
            let kept = match (level(chest), level(way)) {
                (Some(front), Some(flat)) => {
                    let side = cross(front, flat)[2].atan2(dot(front, flat)).clamp(-NECK_MOST, NECK_MOST);
                    let up = way[2].clamp(-0.98, 0.98).asin().clamp(-0.9, 0.9);
                    let turned = along(&about([0.0, 0.0, 1.0], side), front);
                    [turned[0] * up.cos(), turned[1] * up.cos(), up.sin()]
                }
                _ => way,
            };
            if let Some(neck) = self.neck().filter(|&n| n != bone && self.hangs_from(bone, n)) {
                self.turn(neck, &turn_to(self.facing(bone), kept, head * NECK_SHARE, NECK_MOST));
            }
            // From where the neck left it, all of the way that `head` says.
            let left = if head > 0.0 { head * (1.0 - NECK_SHARE) / (1.0 - head * NECK_SHARE) } else { 0.0 };
            self.turn(bone, &turn_to(self.facing(bone), kept, left, 2.0 * NECK_MOST));
        }
        for i in self.eyes() {
            if let Some(way) = unit(sub(at, self.0[i].frame.at)) {
                self.turn(i, &turn_to(self.facing(i), way, eyes.clamp(0.0, 1.0), EYES_MOST));
            }
        }
    }

    /// How far the fingers' ends are from the wrist, and the way they point.
    fn palm(&self, wrist: usize) -> Option<(Vec3, f32)> {
        let from = self.0[wrist].frame.at;
        let ends = (0..self.0.len()).filter(|&i| i != wrist && self.hangs_from(i, wrist)).map(|i| self.0[i].frame.at);
        let farthest = ends.max_by(|a, b| far(*a, from).total_cmp(&far(*b, from)))?;
        Some((unit(sub(farthest, from))?, far(farthest, from)))
    }

    /// Whether there is such an arm at all, long enough or not.
    pub fn has_arm(&self, hand: Hand) -> bool {
        self.arm(hand).is_some()
    }

    /// Puts `hand` at `to`, `weight` of the way from where it is. False when
    /// the body has no such arm, or it is too short: the arm then points
    /// there.
    pub fn reach(&mut self, hand: Hand, to: Vec3, weight: f32) -> bool {
        let Some([shoulder, elbow, wrist]) = self.arm(hand) else { return false };
        let weight = weight.clamp(0.0, 1.0);
        if weight <= 0.0 {
            return true;
        }
        let wristless = elbow == wrist;
        let end = |s: &Self| if wristless { s.holds(hand).unwrap_or_default().at } else { s.0[wrist].frame.at };
        let [a, b] = [shoulder, elbow].map(|i| self.0[i].frame.at);
        let c = end(self);
        let palm = if wristless { None } else { self.palm(wrist) };
        // The fingers touch it, not the wrist.
        let ahead = unit(sub(to, a)).unwrap_or([1.0, 0.0, 0.0]);
        let wrist_to = sub(to, scale(ahead, palm.map_or(0.0, |(_, long)| long)));
        let goal = mix(c, wrist_to, weight);
        let (upper, lower) = (far(a, b), far(b, c));
        let Some(way) = unit(sub(goal, a)) else { return false };
        let asked = far(goal, a);
        let long = asked.clamp((upper - lower).abs() + 1e-4, (upper + lower) * STRETCH);
        // Which side the elbow is on, square to the way the arm goes.
        let straight = unit(sub(c, a)).unwrap_or(way);
        let bend = sub(b, a);
        let bend = along(&turn_to(straight, way, 1.0, 9.0), sub(bend, scale(straight, dot(bend, straight))));
        let bend = sub(bend, scale(way, dot(bend, way)));
        let down = sub([0.0, 0.0, -1.0], scale(way, -way[2]));
        let side = unit(bend).or_else(|| unit(down)).unwrap_or_else(|| crate::math::square_to(way));
        let before = ((upper * upper + long * long - lower * lower) / (2.0 * long)).clamp(-upper, upper);
        let out = (upper * upper - before * before).max(0.0).sqrt();
        let elbow_to = add(a, add(scale(way, before), scale(side, out)));
        self.turn(shoulder, &turn_to(sub(b, a), sub(elbow_to, a), 1.0, 9.0));
        let (b, c) = (self.0[elbow].frame.at, end(self));
        self.turn(elbow, &turn_to(sub(c, b), sub(add(a, scale(way, long)), b), 1.0, 9.0));
        if let Some((points, _)) = self.palm(wrist).filter(|_| !wristless) {
            let c = self.0[wrist].frame.at;
            self.turn(wrist, &turn_to(points, sub(to, c), weight, 1.2));
        }
        asked <= (upper + lower) * 1.001
    }

    /// Nods with `open` of a mouth, for a body whose face can't say it.
    pub fn nod(&mut self, open: f32) {
        if let Some(head) = self.head() {
            let left = self.carried(head, [0.0, 1.0, 0.0]);
            self.turn(head, &about(left, open.clamp(0.0, 1.0) * 0.16));
        }
    }

    /// The feet's middle, for a mark on the floor.
    pub fn feet(&self) -> Option<Vec3> {
        let feet: Vec<Vec3> = [Hand::Left, Hand::Right]
            .into_iter()
            .filter_map(|s| self.sided(s, &["foot", "ankle"]))
            .map(|i| self.0[i].frame.at)
            .collect();
        (!feet.is_empty()).then(|| scale(feet.iter().fold([0.0; 3], |s, f| add(s, *f)), 1.0 / feet.len() as f32))
    }

    /// How much a bone's facing is off from the way to `at`, radians.
    pub fn off(&self, bone: usize, at: Vec3) -> f32 {
        angle(self.facing(bone), sub(at, self.0[bone].frame.at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{STRAIGHT, near};

    /// A man of sticks, his arms down, each bone's axes other than the
    /// model's as the game's are.
    pub(crate) fn sticks() -> Bones {
        let odd = about(unit([1.0, 2.0, 0.5]).unwrap(), 1.1);
        let bone = |name: &str, parent: Option<usize>, at: Vec3| {
            let frame = Frame { axes: odd, at, scale: 1.0 };
            Bone { name: name.to_owned(), parent, frame, rest: frame }
        };
        Bones(vec![
            bone("pelvis", None, [0.0, 0.0, 0.32]),
            bone("spine1", Some(0), [0.0, 0.0, 0.42]),
            bone("neck", Some(1), [0.0, 0.0, 0.50]),
            bone("head", Some(2), [0.0, 0.0, 0.54]),
            bone("l_eye", Some(3), [0.025, 0.01, 0.57]),
            bone("l_upperarm", Some(1), [0.0, 0.06, 0.48]),
            bone("l_forearm", Some(5), [-0.01, 0.07, 0.39]),
            bone("l_hand", Some(6), [0.0, 0.07, 0.31]),
            bone("l_finger", Some(7), [0.0, 0.07, 0.28]),
            bone("l_foot", Some(0), [0.0, 0.03, 0.03]),
        ], [None; 2])
    }

    fn lengths(bones: &Bones) -> Vec<f32> {
        bones.0.iter().filter_map(|b| b.parent.map(|p| far(b.frame.at, bones.0[p].frame.at))).collect()
    }

    #[test]
    fn a_hand_reaches_and_no_bone_stretches() {
        for to in [[0.14, 0.05, 0.45], [0.02, 0.16, 0.42], [0.06, 0.03, 0.56]] {
            let (rest, mut bones) = (sticks(), sticks());
            assert!(bones.reach(Hand::Left, to, 1.0), "{to:?}");
            let finger = bones.0[8].frame.at;
            assert!(far(finger, to) < 0.02, "{finger:?} for {to:?}");
            for (a, b) in lengths(&rest).iter().zip(lengths(&bones)) {
                assert!((a - b).abs() < 1e-4);
            }
            assert_eq!(rest.0[3], bones.0[3], "the head is left alone");
        }
    }

    #[test]
    fn a_body_with_no_hands_reaches_with_the_end_of_its_arm() {
        let mut bones = sticks();
        bones.0.truncate(7);
        assert!(!bones.reach(Hand::Left, [0.1, 0.05, 0.45], 1.0), "nothing says where it ends");
        let end = bones.0[6].frame.within([0.0, 0.07, 0.29]);
        bones.1[0] = Some((6, end));
        let to = [0.1, 0.09, 0.42];
        assert!(bones.reach(Hand::Left, to, 1.0));
        assert!(near(bones.holds(Hand::Left).unwrap().at, to));
    }

    #[test]
    fn an_arm_that_is_too_short_points_there() {
        let mut bones = sticks();
        assert!(!bones.reach(Hand::Left, [3.0, 0.06, 0.48], 1.0));
        assert!(bones.has_arm(Hand::Left) && !bones.has_arm(Hand::Right), "too short is not none");
        let way = unit(sub(bones.0[7].frame.at, bones.0[5].frame.at)).unwrap();
        assert!(way[0] > 0.98, "{way:?}");
        assert!(!bones.reach(Hand::Right, [0.1; 3], 1.0), "he has none");
        let mut left = sticks();
        assert!(left.reach(Hand::Left, [3.0, 0.0, 0.0], 0.0));
        assert_eq!(left, sticks());
    }

    #[test]
    fn a_head_turns_to_a_thing_and_no_farther_than_a_neck_does() {
        let mut bones = sticks();
        assert!(near(bones.facing(3), [1.0, 0.0, 0.0]));
        let at = [1.0, 0.7, 0.6];
        bones.look(at, 1.0, 1.0);
        assert!(bones.off(3, at).to_degrees() < 4.0, "{}", bones.off(3, at).to_degrees());
        assert!(bones.off(4, at).to_degrees() < 1.0, "the eye is on it");
        let mut behind = sticks();
        behind.look([-2.0, 0.4, 0.5], 1.0, 1.0);
        let round = angle(behind.facing(3), [1.0, 0.0, 0.0]);
        assert!((1.2..1.4).contains(&round), "{round}");
        let mut half = sticks();
        half.look(at, 0.5, 0.0);
        let (some, all) = (angle(half.facing(3), [1.0, 0.0, 0.0]), angle(bones.facing(3), [1.0, 0.0, 0.0]));
        assert!((some / all - 0.5).abs() < 0.05, "{some} of {all}");
    }

    #[test]
    fn a_turn_in_the_parent_is_the_same_wherever_the_body_stands() {
        let by = about([0.0, 0.0, 1.0], 0.6);
        let (mut here, mut there) = (sticks(), sticks());
        let stood = Frame::standing([3.0, 1.0, 0.0], 70.0, [0.0; 2], 1.0);
        for b in &mut there.0 {
            b.frame = stood.with(&b.frame);
        }
        here.turn_in_parent(6, &by);
        there.turn_in_parent(6, &by);
        for (a, b) in here.0.iter().zip(&there.0) {
            assert!(near(stood.point(a.frame.at), b.frame.at));
        }
        let mut still = sticks();
        still.turn_in_parent(6, &STRAIGHT);
        assert!(near(still.0[8].frame.at, sticks().0[8].frame.at));
    }

    #[test]
    fn a_nod_brings_the_face_down() {
        let mut bones = sticks();
        bones.nod(1.0);
        assert!(bones.facing(3)[2] < -0.1);
        assert_eq!(plain_name("Bip01 L UpperArm"), "l_upperarm");
        assert_eq!(sticks().feet(), Some([0.0, 0.03, 0.03]));
    }
}
