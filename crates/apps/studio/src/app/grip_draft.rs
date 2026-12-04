//! The VR grip tool's Draft: the weapon, the right hand and the contact
//! point drawn from the document alone, with no game and no GPU
//! (docs/apps/studio/benches.md, "One shape").
//!
//! The picture is two views of the weapon's root frame, side (forward on
//! the right, up above) and top (forward on the right, left above). It
//! holds the barrel as a bar from the root to the muzzle (or to a default
//! length when the grip names no muzzle), the hand as a box at the contact
//! with its thumb pointing where the roll puts it, and one chip for each
//! arm's setting. [`Draft::of`] builds the primitives from the document, so
//! the editor's window (`ui/vr_grip.rs`, through ImGui's draw list) and
//! `bench.stage {view: "draft", tool: "vr_grip"}` (a PNG, through
//! [`Draft::rasterize`]) draw the same picture, and each redraws from the
//! document on every edit.
use agent_proto::VrGripDoc;
use agent_proto::vr_grip::VrGripArm;

use crate::play::grip::CM_PER_UNIT;

/// The picture's size in pixels.
pub const SIZE: [u32; 2] = [640, 320];
const PANE: f32 = 320.0;
/// The barrel's length when the grip names no muzzle, world units.
const DEFAULT_BARREL: f32 = 0.3;
/// The hand box, centimetres along the barrel and across it.
const HAND_CM: [f32; 2] = [10.0, 6.0];
const THUMB_CM: f32 = 7.0;

pub const BACKGROUND: [u8; 3] = [24, 26, 30];
const GRID: [u8; 3] = [58, 62, 70];
const WEAPON: [u8; 3] = [186, 190, 198];
const HAND: [u8; 3] = [230, 180, 80];
const CONTACT: [u8; 3] = [56, 132, 230];
const MUZZLE: [u8; 3] = [220, 90, 80];

/// One thing drawn, in picture pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Line { a: [f32; 2], b: [f32; 2], width: f32, colour: [u8; 3] },
    Disc { c: [f32; 2], r: f32, colour: [u8; 3] },
    Square { c: [f32; 2], half: f32, colour: [u8; 3] },
}

/// The picture, as primitives.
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

impl Draft {
    /// The picture of `doc`. A document that does not pass its checks has
    /// no picture of its own: the last good one stays on screen.
    pub fn of(doc: &VrGripDoc) -> Option<Draft> {
        doc.check().ok()?;
        let axis = norm(doc.barrel.axis);
        let end = doc.barrel.tip.unwrap_or_else(|| axis.map(|c| c * DEFAULT_BARREL));
        let contact = doc.grip.p;
        // The hand's frame: along the barrel, and a thumb turned by the roll.
        let up0 = if axis[2].abs() > 0.95 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let right = norm(cross(axis, up0));
        let up = cross(right, axis);
        let (s, c) = doc.barrel.roll_deg.to_radians().sin_cos();
        let thumb = [0, 1, 2].map(|i| up[i] * c + right[i] * s);
        let cm = 1.0 / CM_PER_UNIT;
        let (hl, hw) = (HAND_CM[0] * cm * 0.5, HAND_CM[1] * cm * 0.5);
        let side = norm(cross(axis, thumb));
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(a, b)| add(add(contact, axis, a * hl), side, b * hw));
        let thumb_tip = add(contact, thumb, THUMB_CM * cm);

        // Both panes share one scale, so a length reads the same in each.
        let points = [[0.0; 3], contact, end, thumb_tip, corners[0], corners[2]];
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in points {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.05_f32, f32::max);
        let scale = PANE * 0.78 / extent;
        let mid: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);

        let mut prims = Vec::new();
        for pane in 0..2 {
            // Side: (x, z). Top: (x, y).
            let v = if pane == 0 { 2 } else { 1 };
            let at = |p: [f32; 3]| -> [f32; 2] {
                [
                    pane as f32 * PANE + PANE * 0.5 + (p[0] - mid[0]) * scale,
                    PANE * 0.5 - (p[v] - mid[v]) * scale,
                ]
            };
            let line = |a, b, width, colour| Prim::Line { a: at(a), b: at(b), width, colour };
            // The root's axes.
            prims.push(line([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0, GRID));
            let mut vertical = [0.0; 3];
            vertical[v] = 1.0;
            prims.push(line(vertical.map(|c| -c), vertical, 1.0, GRID));
            // The weapon: its barrel, from the root to the muzzle.
            prims.push(line([0.0; 3], end, 4.0, WEAPON));
            prims.push(Prim::Disc { c: at([0.0; 3]), r: 4.0, colour: WEAPON });
            prims.push(Prim::Disc { c: at(end), r: 3.5, colour: MUZZLE });
            // The hand: its box, its thumb, then the contact on top.
            for i in 0..4 {
                prims.push(line(corners[i], corners[(i + 1) % 4], 2.0, HAND));
            }
            prims.push(line(contact, thumb_tip, 2.0, HAND));
            prims.push(Prim::Disc { c: at(contact), r: 5.0, colour: CONTACT });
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

    /// The picture as RGBA8 rows of [`SIZE`].
    pub fn rasterize(&self) -> Vec<u8> {
        let [w, h] = SIZE;
        let mut px = vec![0u8; (w * h * 4) as usize];
        for p in px.chunks_exact_mut(4) {
            p.copy_from_slice(&[BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255]);
        }
        let mut put = |x: i32, y: i32, c: [u8; 3]| {
            if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                px[i..i + 3].copy_from_slice(&c);
            }
        };
        fn disc(c: [f32; 2], r: f32, colour: [u8; 3], put: &mut dyn FnMut(i32, i32, [u8; 3])) {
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
                    let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as usize).max(1);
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
        px
    }

    /// Pixels that differ from the background: what the picture shows.
    pub fn covered(rgba: &[u8]) -> usize {
        rgba.chunks_exact(4).filter(|p| p[..3] != BACKGROUND).count()
    }
}

/// The colour as ImGui takes it.
pub fn imgui_colour(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> VrGripDoc {
        ::workspace::vr_grip::parse(
            "format: 1\nweapon: weapons\\pistol\\pistol\ncharacter: all\ngrip:\n  from: root\n  p: [0.02, 0.0, -0.01]\nbarrel:\n  from: root\n  axis: [1.0, 0.0, 0.0]\n  roll_deg: 0.0\narms:\n  right: rigid\n  left: hide\nanimation: locked\n",
        )
        .expect("a valid grip")
    }

    fn picture(d: &VrGripDoc) -> Vec<u8> {
        Draft::of(d).expect("a drawable grip").rasterize()
    }

    #[test]
    fn the_picture_shows_the_weapon_the_hand_and_the_contact() {
        let px = picture(&doc());
        assert!(Draft::covered(&px) > 500);
        for colour in [CONTACT, HAND, MUZZLE, WEAPON] {
            assert!(px.chunks_exact(4).any(|p| p[..3] == colour), "{colour:?}");
        }
    }

    #[test]
    fn an_edit_changes_the_picture() {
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
    fn a_grip_that_fails_its_checks_has_no_picture() {
        let mut bad = doc();
        bad.barrel.axis = [0.0; 3];
        assert!(Draft::of(&bad).is_none());
    }
}
