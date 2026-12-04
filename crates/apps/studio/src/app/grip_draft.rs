//! The VR grip tool's Draft overlay: the marks that go over the weapon's own
//! model, which the model renderer draws (`model.grip_draft`,
//! `api/models/grip.rs`; docs/apps/studio/benches.md, "One shape").
//!
//! The Draft is two renders of the weapon (first-person model and hands, or
//! on a biped's hand), a side view and a top view, with these marks on them:
//! the barrel axis through the weapon's root, the muzzle on the model, the
//! hand as a box at the contact with its thumb turned by the roll, the
//! contact, and one chip for each arm's setting. [`Draft::over`] builds the
//! marks from the document and a projection of the camera that drew each
//! view, so the window (ImGui's draw list, `ui/vr_grip.rs`) and the PNG
//! (`bench.stage`, [`Draft::paint`]) carry the same marks, and both redraw
//! from the document on every edit.
use agent_proto::VrGripDoc;
use agent_proto::vr_grip::VrGripArm;

use crate::play::grip::CM_PER_UNIT;

/// The barrel axis' length when the grip names no muzzle, world units.
const DEFAULT_BARREL: f32 = 0.3;
/// The hand box, centimetres along the barrel and across it.
const HAND_CM: [f32; 2] = [10.0, 6.0];
const THUMB_CM: f32 = 7.0;

pub const BACKGROUND: [u8; 3] = [24, 26, 30];
const AXIS: [u8; 3] = [150, 220, 240];
const HAND: [u8; 3] = [230, 180, 80];
const CONTACT: [u8; 3] = [56, 132, 230];
const MUZZLE: [u8; 3] = [220, 90, 80];

/// One mark, in picture pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Line { a: [f32; 2], b: [f32; 2], width: f32, colour: [u8; 3] },
    Disc { c: [f32; 2], r: f32, colour: [u8; 3] },
    Square { c: [f32; 2], half: f32, colour: [u8; 3] },
}

/// The marks over the views.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub prims: Vec<Prim>,
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let n = v.iter().map(|c| c * c).sum::<f32>().sqrt();
    if n < 1e-9 { [1.0, 0.0, 0.0] } else { v.map(|c| c / n) }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

/// What an arm's setting looks like: rigid green, hidden grey, hidden when
/// untracked amber.
fn arm_colour(arm: VrGripArm) -> [u8; 3] {
    match arm {
        VrGripArm::Rigid => [90, 190, 120],
        VrGripArm::Hide => [90, 94, 102],
        VrGripArm::HideUntracked => [230, 180, 80],
    }
}

/// The weapon-root points the marks and the cameras use: the contact, the
/// muzzle (or the default barrel end) and the hand box's corners.
pub struct Points {
    pub contact: [f32; 3],
    pub support: Option<agent_proto::vr_grip::VrGripSupport>,
    pub muzzle: Option<[f32; 3]>,
    pub end: [f32; 3],
    pub thumb: [f32; 3],
    pub corners: [[f32; 3]; 4],
}

impl Points {
    pub fn of(doc: &VrGripDoc) -> Points {
        let axis = norm(doc.barrel.axis);
        let end = doc.barrel.tip.unwrap_or_else(|| axis.map(|c| c * DEFAULT_BARREL));
        let contact = doc.grip.p;
        // The hand's frame: along the barrel, and a thumb turned by the roll.
        let up0 = if axis[2].abs() > 0.95 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let right = norm(cross(axis, up0));
        let up = cross(right, axis);
        let (s, c) = doc.barrel.roll_deg.to_radians().sin_cos();
        let thumb_dir = [0, 1, 2].map(|i| up[i] * c + right[i] * s);
        let cm = 1.0 / CM_PER_UNIT;
        let (hl, hw) = (HAND_CM[0] * cm * 0.5, HAND_CM[1] * cm * 0.5);
        let side = norm(cross(axis, thumb_dir));
        let corners = [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(a, b)| add(add(contact, axis, a * hl), side, b * hw));
        Points {
            contact,
            support: doc.grip.support,
            muzzle: doc.barrel.tip,
            end,
            thumb: add(contact, thumb_dir, THUMB_CM * cm),
            corners,
        }
    }

    /// Every point, for framing the cameras.
    pub fn all(&self) -> Vec<[f32; 3]> {
        let mut v = vec![[0.0; 3], self.contact, self.end, self.thumb];
        v.extend(self.corners);
        v.extend(self.muzzle);
        if let Some(support) = self.support {
            v.push(support.palm());
            v.extend(support.shoulder);
        }
        v
    }
}

impl Draft {
    /// The marks of `doc` for two views. `project(view, p)` is the picture
    /// pixel of the weapon-root point `p` in view 0 (side) or 1 (top), by
    /// the camera that drew that view's model. A document that does not pass
    /// its checks has no marks: the last good ones stay on screen.
    pub fn over(doc: &VrGripDoc, project: &dyn Fn(usize, [f32; 3]) -> [f32; 2]) -> Option<Draft> {
        doc.check().ok()?;
        let pt = Points::of(doc);
        let mut prims = Vec::new();
        for view in 0..2 {
            let at = |p: [f32; 3]| project(view, p);
            let line = |a: [f32; 3], b: [f32; 3], width: f32, colour: [u8; 3]| Prim::Line {
                a: at(a),
                b: at(b),
                width,
                colour,
            };
            // The barrel axis, from the root through the muzzle.
            prims.push(line([0.0; 3], pt.end, 1.5, AXIS));
            if let Some(m) = pt.muzzle {
                prims.push(Prim::Disc { c: at(m), r: 4.0, colour: MUZZLE });
            }
            if let Some(support) = pt.support {
                prims.push(Prim::Disc { c: at(support.palm()), r: 5.0, colour: [75, 200, 125] });
                if let Some(stock) = support.shoulder {
                    prims.push(Prim::Square { c: at(stock), half: 4.0, colour: [185, 125, 225] });
                }
            }
            // The hand: its box, its thumb, then the contact on top.
            for i in 0..4 {
                prims.push(line(pt.corners[i], pt.corners[(i + 1) % 4], 2.0, HAND));
            }
            prims.push(line(pt.contact, pt.thumb, 2.0, HAND));
            prims.push(Prim::Disc { c: at(pt.contact), r: 5.0, colour: CONTACT });
        }
        // One chip for each arm, at the top left: right, then left.
        for (i, arm) in [doc.arms.right, doc.arms.left].into_iter().enumerate() {
            prims.push(Prim::Square {
                c: [14.0 + i as f32 * 18.0, 14.0],
                half: 6.0,
                colour: arm_colour(arm),
            });
        }
        Some(Draft { prims })
    }

    /// Paints the marks over `px`, tightly packed RGBA8 rows of `size`.
    pub fn paint(&self, px: &mut [u8], [w, h]: [u32; 2]) {
        let mut put = |x: i32, y: i32, c: [u8; 3]| {
            if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                if i + 3 < px.len() {
                    px[i..i + 3].copy_from_slice(&c);
                }
            }
        };
        fn disc(c: [f32; 2], r: f32, colour: [u8; 3], put: &mut dyn FnMut(i32, i32, [u8; 3])) {
            if !(c[0].is_finite() && c[1].is_finite()) {
                return;
            }
            let reach = r.ceil() as i32;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    if (dx * dx + dy * dy) as f32 <= r * r {
                        put(c[0].round() as i32 + dx, c[1].round() as i32 + dy, colour);
                    }
                }
            }
        }
        for prim in &self.prims {
            match *prim {
                Prim::Line { a, b, width, colour } => {
                    if !a.iter().chain(&b).all(|v| v.is_finite()) {
                        continue;
                    }
                    let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as usize).clamp(1, 8192);
                    for s in 0..=steps {
                        let t = s as f32 / steps as f32;
                        let at = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                        disc(at, (width * 0.5).max(0.5), colour, &mut put);
                    }
                }
                Prim::Disc { c, r, colour } => disc(c, r, colour, &mut put),
                Prim::Square { c, half, colour } => {
                    let reach = half as i32;
                    for y in -reach..=reach {
                        for x in -reach..=reach {
                            put(c[0].round() as i32 + x, c[1].round() as i32 + y, colour);
                        }
                    }
                }
            }
        }
    }
}

/// The colour as ImGui takes it.
pub fn imgui_colour(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [640, 320];

    fn doc() -> VrGripDoc {
        ::workspace::vr_grip::parse(
            "format: 1\nweapon: weapons\\pistol\\pistol\ncharacter: all\ngrip:\n  from: root\n  p: [0.02, 0.0, -0.01]\nbarrel:\n  from: root\n  axis: [1.0, 0.0, 0.0]\n  roll_deg: 0.0\n  tip: [0.25, 0.0, 0.0]\narms:\n  right: rigid\n  left: hide\nanimation: locked\n",
        )
        .expect("a valid grip")
    }

    /// A stand-in for the cameras: side is (x, z), top is (x, y).
    fn project(view: usize, p: [f32; 3]) -> [f32; 2] {
        let v = if view == 0 { 2 } else { 1 };
        [view as f32 * 320.0 + 80.0 + p[0] * 600.0, 160.0 - p[v] * 600.0]
    }

    fn picture(d: &VrGripDoc) -> Vec<u8> {
        let mut px: Vec<u8> =
            [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255].repeat((SIZE[0] * SIZE[1]) as usize);
        Draft::over(d, &project).expect("drawable").paint(&mut px, SIZE);
        px
    }

    #[test]
    fn the_marks_show_the_axis_the_hand_the_contact_and_the_muzzle() {
        let px = picture(&doc());
        for colour in [CONTACT, HAND, MUZZLE, AXIS] {
            assert!(px.chunks_exact(4).any(|p| p[..3] == colour), "{colour:?}");
        }
    }

    #[test]
    fn an_edit_changes_the_marks() {
        let base = doc();
        let before = picture(&base);
        let mut moved = base.clone();
        moved.grip.p = [0.06, 0.0, -0.03];
        let mut rolled = base.clone();
        rolled.barrel.roll_deg = 90.0;
        let mut muzzle = base.clone();
        muzzle.barrel.tip = Some([0.4, 0.0, 0.01]);
        let mut aimed = base.clone();
        aimed.barrel.axis = [1.0, 0.0, 0.3];
        let mut arm = base.clone();
        arm.arms.left = VrGripArm::Rigid;
        for (what, edited) in [
            ("contact", moved),
            ("roll", rolled),
            ("muzzle", muzzle),
            ("axis", aimed),
            ("arm", arm),
        ] {
            assert_ne!(picture(&edited), before, "{what}");
        }
        assert_eq!(picture(&base), before);
    }

    #[test]
    fn a_grip_that_fails_its_checks_has_no_marks() {
        let mut bad = doc();
        bad.barrel.axis = [0.0; 3];
        assert!(Draft::over(&bad, &project).is_none());
    }
}
