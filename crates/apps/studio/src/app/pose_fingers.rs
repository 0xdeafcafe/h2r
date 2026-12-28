//! The hands of a posed skeleton (docs/apps/studio/pose-studio.md,
//! "Hands"): which bones are the fingers, how far a hand is curled, and the
//! grips the game's own clips have.
//!
//! Finger chains come from the graph's names and parent links. How they
//! bend is [`anim_edit::curl`]'s, read off the hand at rest.

use anim_edit::curl::Curl;
use anim_edit::{Gesture, Node, mirror::side_of};
use tags::anim_keys::Kind;

use super::App;
use super::pose::opposite;

pub(crate) const DIGITS: [(&str, &str); 6] = [
    ("thumb", "Thumb"),
    ("index", "Index"),
    ("middle", "Middle"),
    ("ring", "Ring"),
    ("pinky", "Pinky"),
    ("finger", "Finger"),
];

pub(crate) struct HandBones {
    pub(crate) wrist: usize,
    pub(crate) digits: [Vec<usize>; DIGITS.len()],
}

impl HandBones {
    pub(crate) fn read(nodes: &[Node], left: bool) -> Option<Self> {
        let mut wrists = nodes.iter().enumerate().filter_map(|(i, node)| {
            let (side, name, _) = sided(node.name.as_deref()?)?;
            (side == left && name == "hand").then_some(i)
        });
        let wrist = wrists.next()?;
        if wrists.next().is_some() {
            return None;
        }
        let digits = std::array::from_fn(|digit| {
            let mut chain = Vec::new();
            let mut parent = wrist;
            loop {
                let mut children = nodes.iter().enumerate().filter_map(|(i, node)| {
                    (usize::try_from(node.parent).ok() == Some(parent)
                        && node.name.as_deref().and_then(|name| digit_of(name, left)) == Some(digit)).then_some(i)
                });
                let Some(joint) = children.next() else { break };
                // Competing roots or links are ambiguous.
                if children.next().is_some() {
                    break;
                }
                chain.push(joint);
                parent = joint;
            }
            chain
        });
        Some(Self { wrist, digits })
    }

    pub(crate) fn has_fingers(&self) -> bool {
        self.digits.iter().any(|chain| !chain.is_empty())
    }

    pub(crate) fn bones(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(self.wrist).chain(self.digits.iter().flatten().copied())
    }
}

/// Accept the retail separated names (including Bip01) and joined side
/// prefixes used by imported skeletons. Separate the side from the bone.
fn sided(name: &str) -> Option<(bool, String, bool)> {
    let name = name.to_ascii_lowercase();
    let mut parts = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty());
    let prefix = parts.next()?;
    let bip = prefix == "bip01";
    let side = if bip || prefix == "frame" { parts.next()? } else { prefix };
    if let Some(left) = side_of(side) {
        return Some((left, parts.collect(), bip));
    }
    for (prefix, left) in [("left", true), ("right", false)] {
        if let Some(rest) = side.strip_prefix(prefix) {
            let body = std::iter::once(rest).chain(parts).collect();
            return Some((left, body, bip));
        }
    }
    None
}

fn digit_of(name: &str, left: bool) -> Option<usize> {
    let (side, body, bip) = sided(name)?;
    if side != left {
        return None;
    }
    let body = body.strip_prefix("hand").unwrap_or(&body);
    // Bip01 Finger0/01/02 are the thumb; Finger1/11/12 the index, etc.
    if bip && let Some(number) = body.strip_prefix("finger")
        && !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
    {
        return (number.as_bytes()[0] - b'0' < 5).then(|| usize::from(number.as_bytes()[0] - b'0'));
    }
    DIGITS.iter().enumerate().find_map(|(digit, (prefix, _))| {
        let prefix = *prefix;
        let suffix = body.strip_prefix(prefix).or_else(|| {
            (prefix == "pinky").then(|| body.strip_prefix("little")).flatten()
        })?;
        (matches!(suffix, "" | "low" | "mid" | "tip")
            || suffix.bytes().all(|c| c.is_ascii_digit())).then_some(digit)
    })
}

pub(crate) fn mirror_pairs(nodes: &[Node], from: &HandBones, to: &HandBones) -> Vec<(usize, usize)> {
    if opposite(nodes, from.wrist) != Some(to.wrist) {
        return Vec::new();
    }
    from.bones().filter_map(|node| {
        let other = opposite(nodes, node)?;
        to.bones().any(|n| n == other).then_some((other, node))
    }).collect()
}

/// Fingers as they stand in a clip of the game's, by what the hands hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grip {
    /// What is held: "Rifle", or "Rifle, br" for the clips of one weapon.
    pub name: String,
    pub clip: String,
}

/// The grip a clip shows: how he stands with a class of weapon in hand
/// (`combat:rifle:any:idle`). None for every other clip.
fn grip(clip: &str) -> Option<Grip> {
    let parts: Vec<&str> = clip.split(':').collect();
    let (class, weapon) = match parts[..] {
        ["combat", class, "idle"] | ["combat", class, "any", "idle"] => (class, None),
        ["combat", class, weapon, "idle"] => (class, Some(weapon)),
        _ => return None,
    };
    let spoken = if class == "any" { "any weapon".to_owned() } else { class.replace('_', " ") };
    let mut letters = spoken.chars();
    let first = letters.next()?.to_uppercase();
    let name: String = first.chain(letters).chain(weapon.into_iter().flat_map(|w| [", ", w]).flat_map(str::chars)).collect();
    Some(Grip { name, clip: clip.to_owned() })
}

/// A finger joint's own turn, and none where it is at rest.
pub(crate) type FingerTurn = (usize, Option<[f32; 4]>);

fn same_turn(a: [f32; 4], b: [f32; 4]) -> bool {
    (0..4).map(|k| a[k] * b[k]).sum::<f32>().abs() > 1.0 - 1e-6
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn pose_hand_bones(&self, left: bool) -> Result<HandBones, String> {
        let nodes = self.pose_nodes().map_err(|e| e.to_string())?;
        HandBones::read(nodes, left).ok_or_else(|| "This rig has no unambiguous hand bone on this side".to_owned())
    }

    fn pose_curling(&self, left: bool) -> Result<Curl, String> {
        let hand = self.pose_hand_bones(left)?;
        let rest: Vec<_> = self.pose_character().map_err(|e| e.to_string())?.rest.iter().map(|r| (r.rotation, r.translation)).collect();
        let [thumb, fingers @ ..] = &hand.digits;
        let fingers: Vec<&[usize]> = fingers.iter().filter(|chain| !chain.is_empty()).map(Vec::as_slice).collect();
        Curl::of(self.pose_nodes().map_err(|e| e.to_string())?, &rest, hand.wrist, &fingers, thumb)
            .ok_or_else(|| "This hand has too few fingers, or rests too flat, to say which way they bend".to_owned())
    }

    /// How far a hand is curled, 0 as it rests and 1 closed; why it cannot
    /// be.
    pub fn pose_curl(&self, left: bool) -> Result<f32, String> {
        let curl = self.pose_curling(left)?;
        Ok(curl.amount(|node| self.pose_off_rest(node).map_or(super::pose::IDENTITY, |off| off.0)))
    }

    /// Curl a hand this far, 0 to 1, one undo step or part of `gesture`'s:
    /// "Curl left hand". Each joint keeps its turns to the side. With
    /// `both`, the other hand stands as this one does.
    pub fn pose_curl_set(&mut self, left: bool, to: f32, both: bool, gesture: Option<Gesture>) -> Result<(), String> {
        if !(0.0..=1.0).contains(&to) {
            return Err("a curl is 0 (as it rests) to 1 (closed)".into());
        }
        let curl = self.pose_curling(left)?;
        let mut set = Vec::new();
        for (node, turn) in curl.turns(to, |node| self.pose_off_rest(node).map_or(super::pose::IDENTITY, |off| off.0)) {
            let rests = same_turn(turn, super::pose::IDENTITY);
            let value = self.pose_on_rest(node, turn, [0.0; 3]).map_err(|e| e.to_string())?.0;
            set.push((node, Kind::Rotation, (!rests).then_some(value)));
        }
        let before = self.pose_serial();
        let step = self.pose_gesture(gesture).map_err(|e| e.to_string())?;
        self.pose_keys(&set, step).map_err(|e| e.to_string())?;
        if both {
            self.pose_across(&curl.joints().collect::<Vec<_>>(), step).map_err(|e| e.to_string())?;
        }
        self.pose_title(before, match (both, left) {
            (true, _) => "Curl both hands",
            (_, true) => "Curl left hand",
            _ => "Curl right hand",
        });
        Ok(())
    }

    fn pose_finger_joints(&self) -> Result<Vec<usize>, String> {
        let joints: Vec<usize> = [true, false].into_iter().filter_map(|left| self.pose_hand_bones(left).ok())
            .flat_map(|hand| hand.digits.into_iter().flatten()).collect();
        if joints.is_empty() {
            return Err("Neither hand has finger joints this knows".into());
        }
        Ok(joints)
    }

    /// The grips his clips show, by name.
    pub fn pose_grips(&mut self) -> Result<Vec<Grip>, String> {
        self.pose_finger_joints()?;
        let mut out: Vec<Grip> = self.pose_clips()?.iter().filter_map(|entry| grip(&entry.name)).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out.dedup_by(|a, b| a.name == b.name);
        Ok(out)
    }

    /// The fingers of both hands as they stand in the first frame of `clip`,
    /// or back at rest without one, one undo step. How each joint stands
    /// after it.
    pub fn pose_grip(&mut self, clip: Option<&str>) -> Result<Vec<FingerTurn>, String> {
        let joints = self.pose_finger_joints()?;
        let (turns, title) = match clip {
            None => (joints.iter().map(|&node| (node, None)).collect::<Vec<_>>(), "Open both hands".to_owned()),
            Some(clip) => {
                let name = grip(clip).ok_or_else(|| format!("{clip:?} does not show how he holds a weapon"))?.name;
                let start = self.pose_clip_start(clip)?;
                let turns: Vec<_> = joints.iter().map(|&node| (node, start.sample.nodes.get(node).filter(|n| n.has_rotation).map(|n| n.rotation))).collect();
                if turns.iter().all(|turn| turn.1.is_none()) {
                    return Err(format!("{clip} does not move his fingers"));
                }
                (turns, format!("Grip as {name}"))
            }
        };
        let before = self.pose_serial();
        let step = self.pose_drag().map_err(|e| e.to_string())?;
        let set: Vec<_> = turns.iter().map(|&(node, turn)| (node, Kind::Rotation, turn)).collect();
        self.pose_keys(&set, step).map_err(|e| e.to_string())?;
        self.pose_title(before, title);
        Ok(turns)
    }

    /// Whether the fingers still stand as [`App::pose_grip`] left them.
    pub(crate) fn pose_grips_as(&self, turns: &[FingerTurn]) -> bool {
        turns.iter().all(|&(node, turn)| match turn {
            Some(turn) => self.pose_local(node).is_ok_and(|now| same_turn(now.0, turn)),
            None => self.pose_keyed(node).is_ok_and(|keyed| !keyed[0]),
        })
    }

    /// Whether every finger is at rest.
    pub(crate) fn pose_fingers_rest(&self) -> bool {
        self.pose_finger_joints().is_ok_and(|joints| joints.iter().all(|&node| self.pose_keyed(node).is_ok_and(|keyed| !keyed[0])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(rows: &[(&str, i16)]) -> Vec<Node> {
        rows.iter().map(|&(name, parent)| Node { name: Some(name.into()), parent }).collect()
    }

    #[test]
    fn digits_use_the_actual_chain_and_its_order() {
        let nodes = nodes(&[
            ("l_index2", 3), ("l_hand", 6), ("r_hand", 6), ("l_index1", 1),
            ("l_pinky_low", 1), ("r_index1", 2), ("base", -1),
            ("l_index3", 2), ("l_ring2", 4), ("r_index2", 5),
            ("l_thumb_tip", 6), ("l_pinky_decor", 4),
        ]);
        let left = HandBones::read(&nodes, true).unwrap();
        let right = HandBones::read(&nodes, false).unwrap();
        assert_eq!(left.wrist, 1);
        assert_eq!(left.bones().collect::<Vec<_>>(), [1, 3, 0, 4]);
        assert_eq!(right.bones().collect::<Vec<_>>(), [2, 5, 9]);
        assert_eq!(mirror_pairs(&nodes, &left, &right), [(2, 1), (5, 3), (9, 0)]);
    }

    #[test]
    fn first_person_and_bip_names_use_their_own_chains() {
        let nodes = nodes(&[
            ("Bip01 L Hand", -1), ("Bip01 L Finger0", 0), ("Bip01 L Finger01", 1),
            ("Bip01 L Finger1", 0), ("Bip01 L Finger11", 3),
            ("r_hand", -1), ("r_middle_low", 5), ("r_middle_mid", 6), ("r_middle_tip", 7),
        ]);
        let left = HandBones::read(&nodes, true).unwrap();
        let right = HandBones::read(&nodes, false).unwrap();
        assert_eq!(left.digits[0], [1, 2]);
        assert_eq!(left.digits[1], [3, 4]);
        assert_eq!(right.digits[2], [6, 7, 8]);
        assert_eq!(digit_of("LeftHandIndex1", true), Some(1));
        assert_eq!(digit_of("right hand index 1", true), None);
    }

    #[test]
    fn missing_or_ambiguous_joints_have_no_controls() {
        let nodes = nodes(&[
            ("l_hand", -1), ("collar", 0), ("l_index1", 0), ("l_index_low", 0),
            ("l_index2", 2), ("r_index1", 0),
        ]);
        assert!(!HandBones::read(&nodes, true).unwrap().has_fingers());
        assert!(HandBones::read(&nodes, false).is_none());
    }

    #[test]
    fn a_grip_is_named_by_what_is_held() {
        let named = |clip: &str| grip(clip).map(|g| g.name);
        assert_eq!(named("combat:rifle:idle").as_deref(), Some("Rifle"));
        assert_eq!(named("combat:rifle:any:idle").as_deref(), Some("Rifle"));
        assert_eq!(named("combat:rifle:br:idle").as_deref(), Some("Rifle, br"));
        assert_eq!(named("combat:support_high:any:idle").as_deref(), Some("Support high"));
        assert_eq!(named("combat:rifle:any:move_front"), None);
        assert_eq!(named("crouch:rifle:any:idle"), None);
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_hand_curls_and_opens_in_one_step() {
        use crate::app::{rig::bones::BoneEdit, tag_tests};

        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp = Temp(std::env::temp_dir().join(format!("h2s-pose-curl-{}", std::process::id())));
        std::fs::create_dir_all(&temp.0).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(
            &temp.0, crate::api::anim::tests::anim_map_with(true, true), tags::registry::Registry::builtin(),
        );
        app.dispatch(crate::app::Action::SetAllowGrowth(true));
        let find = |group| app.shown_tags().tags().iter()
            .find(|tag| tag.group.0 == group && tag.name == r"invented\stickman").unwrap().id;
        let (mode, biped) = (find(*b"mode"), find(*b"bipd"));
        // Palms down, two fingers across y that lean down at each joint.
        let edits: Vec<BoneEdit> = [("l", 1.0), ("r", -1.0)].into_iter().flat_map(|(side, y)| {
            [
                ("hand", "body", [0.0, 0.3 * y, 0.0]),
                ("index1", "hand", [0.1, 0.03, 0.0]), ("index2", "index1", [0.04, 0.0, -0.01]), ("index3", "index2", [0.03, 0.0, -0.02]),
                ("ring1", "hand", [0.1, -0.03, 0.0]), ("ring2", "ring1", [0.04, 0.0, -0.01]), ("ring3", "ring2", [0.03, 0.0, -0.02]),
            ].map(|(name, parent, at)| BoneEdit::Add {
                name: format!("{side}_{name}"),
                parent: anim_edit::Bone::Name(if parent == "body" { parent.to_owned() } else { format!("{side}_{parent}") }),
                at,
                turn: [0.0, 0.0, 0.0, 1.0],
            })
        }).collect();
        app.edit_bones(mode, &edits, None).unwrap();
        app.pose_open(biped).unwrap();
        let near = |app: &App, left, want: f32| {
            let now = app.pose_curl(left).unwrap();
            assert!((now - want).abs() < 1e-3, "{now} is not {want}");
        };
        near(&app, true, 0.0);
        let knuckle = app.pose_node("l_index1").unwrap();
        let tip = app.pose_node("l_index3").unwrap();
        let height = app.pose_world().unwrap()[tip].1[2];
        app.pose_curl_set(true, 0.5, false, None).unwrap();
        near(&app, true, 0.5);
        near(&app, false, 0.0);
        assert!(app.pose_world().unwrap()[tip].1[2] < height, "the fingers close to the palm");
        assert!(app.pose_undo(false).unwrap());
        near(&app, true, 0.0);
        assert_eq!(app.pose_keyed(knuckle).unwrap(), [false, false], "one step for every joint");
        app.pose_curl_set(true, 0.8, true, None).unwrap();
        near(&app, false, 0.8);
        app.pose_curl_set(true, 0.0, false, None).unwrap();
        assert_eq!(app.pose_keyed(knuckle).unwrap(), [false, false], "an open hand has no keys");
        assert!(!app.pose_fingers_rest(), "the right hand is still closed");
        app.pose_grip(None).unwrap();
        assert!(app.pose_fingers_rest());
        assert!(app.pose_curl_set(true, 1.5, false, None).is_err());
    }
}
