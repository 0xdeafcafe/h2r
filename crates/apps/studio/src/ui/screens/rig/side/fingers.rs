//! Finger chains come from the posed graph's names and parent links.
//! The tag's base vector and range do not describe a usable curl axis
//! and endpoints. Edit the same rest-relative rotations as other bones.

use anim_edit::{Node, mirror::side_of};
use dear_imgui_rs::Ui;
use tags::anim_keys::Kind;

use super::{Hand, Side, limb_of, press, property, stays, tell, words_in};
use crate::app::App;
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::Shown;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;

const DIGITS: [(&str, &str); 6] = [
    ("thumb", "Thumb"),
    ("index", "Index"),
    ("middle", "Middle"),
    ("ring", "Ring"),
    ("pinky", "Pinky"),
    ("finger", "Finger"),
];

struct SideIds {
    left: bool,
    hand: &'static str,
    fingers: &'static str,
    pick: &'static str,
    name: &'static str,
}

const SIDES: [SideIds; 2] = [
    SideIds { left: true, hand: "Left hand", fingers: "Left fingers", pick: "rig-pick-1", name: "rig-left-fingers" },
    SideIds { left: false, hand: "Right hand", fingers: "Right fingers", pick: "rig-pick-2", name: "rig-right-fingers" },
];

struct HandBones {
    wrist: usize,
    digits: [Vec<usize>; DIGITS.len()],
}

impl HandBones {
    fn read(nodes: &[Node], left: bool) -> Option<Self> {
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

    fn has_fingers(&self) -> bool {
        self.digits.iter().any(|chain| !chain.is_empty())
    }

    fn bones(&self) -> impl Iterator<Item = usize> + '_ {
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

pub(super) fn draw(side: &mut Side, ui: &Ui, app: &mut App, hand: &mut Hand) {
    if !side.band(ui, "rig-hands", "Hands", "", true) {
        return;
    }
    let Ok(nodes) = app.pose_nodes() else { return };
    let hands = SIDES.each_ref().map(|ids| HandBones::read(nodes, ids.left));
    for (ids, bones) in SIDES.iter().zip(&hands) {
        pick_hand(ui, app, ids, bones.as_ref());
    }
    hand_actions(ui, app, &hands);
    for (ids, bones) in SIDES.iter().zip(&hands) {
        let Some(bones) = bones.as_ref().filter(|b| b.has_fingers()) else {
            let why = "This hand has no recognised finger joints";
            let tip = Tip::new(ids.fingers, why);
            property(ui, ids.name, tip, "", Some(why), |w| {
                let id = format!("{}-field", ids.name);
                let mut field = Shown::new(&id, tip, "Unavailable", w);
                field.off = Some(why);
                field.show(ui);
            });
            continue;
        };
        if !side.band(ui, ids.name, ids.fingers, "", false) {
            continue;
        }
        words_in(ui, "A curl slider needs calibrated bend axes and limits. Turn each joint on its own axes.");
        for ((key, digit), chain) in DIGITS.iter().zip(&bones.digits) {
            for (index, &joint) in chain.iter().enumerate() {
                let number = index + 1;
                let id = format!("{}-{key}-{number}", ids.name);
                let name = format!("{digit} {number}");
                let detail = app.pose_bone_name(joint);
                let tip = Tip::new(&name, "Turns this joint from rest about its local X, Y and Z, in degrees").note(&detail);
                side.turn.draw(ui, app, hand, joint, &id, tip);
            }
        }
    }
}

fn pick_hand(ui: &Ui, app: &mut App, ids: &SideIds, bones: Option<&HandBones>) {
    let wrist = bones.map(|b| b.wrist);
    let pinned = wrist.is_some_and(|node| stays(app, node));
    let can_pin = wrist.is_some_and(|node| app.pose_limb(node).is_some());
    let shown = match (wrist, pinned, can_pin) {
        (None, _, _) => "Unavailable",
        (_, true, _) => "Pinned",
        (_, false, true) => "Free",
        _ => "Select",
    };
    let does = "Picks the hand in the rig";
    let off = wrist.is_none().then_some("This rig has no unambiguous hand bone on this side");
    let tip = Tip::new(ids.hand, does);
    property(ui, ids.pick, tip, "", off, |w| {
        let icon = if pinned { Icon::Pin } else { Icon::Bone };
        if press(ui, &format!("{}-field", ids.pick), shown, does, w, icon, off) {
            app.pose.selected = wrist;
        }
    });
}

fn hand_actions(ui: &Ui, app: &mut App, hands: &[Option<HandBones>; 2]) {
    let selected = app.pose.selected;
    let arm_end = selected.and_then(|n| limb_of(app, n)).map(|l| l.end);
    let active = hands.iter().position(|bones| {
        bones.as_ref().is_some_and(|b| b.bones().any(|n| Some(n) == selected)
            || arm_end == Some(b.wrist))
    });
    let from = active.and_then(|i| hands[i].as_ref());
    let pairs = active.and_then(|i| {
        Some(mirror_pairs(app.pose_nodes().ok()?, hands[i].as_ref()?, hands[1 - i].as_ref()?))
    }).unwrap_or_default();
    let mirror_off = if from.is_none() {
        Some("Pick a hand first")
    } else {
        pairs.is_empty().then_some("This hand has no matching hand on the other side")
    };
    let rest = from.map(|b| b.bones().collect::<Vec<_>>()).unwrap_or_default();
    let rest_off = if from.is_none() {
        Some("Pick a hand first")
    } else {
        (!rest.iter().any(|&node| app.pose_keyed(node).is_ok_and(|keyed| keyed[0]))).then_some("The hand and fingers are at rest")
    };
    bar::action_group(ui, |row| {
        if row.show(Button::new("rig-hand-mirror", "Mirror hand", "Reflects the selected hand and its matching finger turns to the other side")
            .icon(Icon::Mirror).off(mirror_off))
        {
            let done = mirror_hand(app, &pairs);
            tell(app, done);
        }
        if row.show(Button::new("rig-hand-rest", "Back to rest", "Resets the turns of the selected hand and its fingers")
            .off(rest_off))
        {
            let done = app.pose_rest(&rest, &[Kind::Rotation]).map_err(|e| e.to_string());
            tell(app, done);
        }
    });
}

fn mirror_pairs(nodes: &[Node], from: &HandBones, to: &HandBones) -> Vec<(usize, usize)> {
    use crate::app::pose::opposite;
    if opposite(nodes, from.wrist) != Some(to.wrist) {
        return Vec::new();
    }
    from.bones().filter_map(|node| {
        let other = opposite(nodes, node)?;
        to.bones().any(|n| n == other).then_some((other, node))
    }).collect()
}

fn mirror_hand(app: &mut App, pairs: &[(usize, usize)]) -> Result<(), String> {
    let values = {
        let nodes = app.pose_nodes().map_err(|e| e.to_string())?;
        let local = (0..nodes.len()).map(|i| app.pose_local(i)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let rest = &app.pose_character().map_err(|e| e.to_string())?.rest;
        crate::app::pose::mirror_values(nodes, rest, &local, pairs)
    };
    let before = app.pose_serial();
    let step = app.pose_drag().map_err(|e| e.to_string())?;
    for (node, kind, value) in values {
        if kind == Kind::Rotation {
            app.pose_put(node, kind, value, step).map_err(|e| e.to_string())?;
        }
    }
    app.pose_title(before, "Mirror hand");
    Ok(())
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

    #[cfg(feature = "native")]
    #[test]
    fn a_hand_pick_pin_and_finger_edit_use_the_pose_document() {
        use crate::app::{rig::bones::BoneEdit, tag_tests};
        use crate::probe::{self, Item};
        use dear_imgui_rs::{Condition, Context, MouseButton};

        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn frame(ctx: &mut Context, app: &mut App, side: &mut Side, hand: &mut Hand) -> Vec<Item> {
            let ui = ctx.frame();
            if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() {
                hand.drag = None;
            }
            probe::want(vec!["##rig-left-fingers-index-2-field-2".into()]);
            probe::begin();
            ui.window("Pose hands test").position([0.0, 0.0], Condition::Always)
                .size([360.0, 620.0], Condition::Always).build(|| {
                    if let Some(limb) = app.pose.selected.and_then(|n| limb_of(app, n)) {
                        side.holds(ui, app, hand, limb);
                    }
                    draw(side, ui, app, hand);
                });
            let items = probe::items();
            probe::want(Vec::new());
            let _ = ctx.render_legacy();
            items
        }

        let temp = Temp(std::env::temp_dir().join(format!("h2s-rig-hands-{}", std::process::id())));
        std::fs::create_dir_all(&temp.0).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(
            &temp.0, crate::api::anim::tests::anim_map_with(true, true), tags::registry::Registry::builtin(),
        );
        app.dispatch(crate::app::Action::SetAllowGrowth(true));
        let find = |group| app.shown_tags().tags().iter()
            .find(|tag| tag.group.0 == group && tag.name == r"invented\stickman").unwrap().id;
        let (mode, biped) = (find(*b"mode"), find(*b"bipd"));
        let edits = [
            ("l_upperarm", "body"), ("l_forearm", "l_upperarm"), ("l_hand", "l_forearm"),
            ("l_index1", "l_hand"), ("l_index2", "l_index1"),
            ("r_upperarm", "body"), ("r_forearm", "r_upperarm"), ("r_hand", "r_forearm"),
            ("r_index1", "r_hand"), ("r_index2", "r_index1"),
        ].map(|(name, parent)| BoneEdit::Add {
            name: name.into(),
            parent: anim_edit::Bone::Name(parent.into()),
            at: [0.2, 0.0, 0.0],
            turn: [0.0, 0.0, 0.0, 1.0],
        });
        app.edit_bones(mode, &edits, None).unwrap();
        app.pose_open(biped).unwrap();
        let left = app.pose_node("l_hand").unwrap();
        let right = app.pose_node("r_hand").unwrap();
        let first = app.pose_node("l_index1").unwrap();
        let second = app.pose_node("l_index2").unwrap();
        let opposite = app.pose_node("r_index2").unwrap();

        let _lock = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 660.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let mut side = Side::default();
        let mut hand = Hand::default();
        let mut gesture = |app: &mut App, id: &str, dx: f32| {
            let items = frame(&mut ctx, app, &mut side, &mut hand);
            let item = items.iter().find(|item| {
                item.label.strip_prefix("##") == Some(id) || item.label.split_once("###").is_some_and(|(_, key)| key == id)
            }).expect(id);
            let [l, t, r, b] = item.rect;
            let at = [(l + r) * 0.5, (t + b) * 0.5];
            ctx.io_mut().add_mouse_pos_event(at);
            frame(&mut ctx, app, &mut side, &mut hand);
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, true);
            frame(&mut ctx, app, &mut side, &mut hand);
            if dx != 0.0 {
                for step in [0.5, 1.0] {
                    ctx.io_mut().add_mouse_pos_event([at[0] + dx * step, at[1]]);
                    frame(&mut ctx, app, &mut side, &mut hand);
                }
            }
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, false);
            frame(&mut ctx, app, &mut side, &mut hand)
        };

        gesture(&mut app, "rig-pick-2-field", 0.0);
        assert_eq!(app.pose.selected, Some(right));
        let items = gesture(&mut app, "rig-stays-field", 0.0);
        assert!(stays(&app, right));
        assert!(items.iter().any(|i| i.label == "Pinned###rig-pick-2-field"));
        gesture(&mut app, "rig-pick-1-field", 0.0);
        assert_eq!(app.pose.selected, Some(left));
        let items = gesture(&mut app, "rig-left-fingers", 0.0);
        assert!(items.iter().any(|i| i.label.ends_with("##rig-left-fingers-index-2-field-2")));
        assert!(!items.iter().any(|i| i.label.ends_with("###rig-left-fingers-middle-1-name")));
        gesture(&mut app, "rig-left-fingers-index-2-field-2", -16.0);
        assert_eq!(app.pose_keyed(first).unwrap(), [false, false]);
        assert_eq!(app.pose_keyed(second).unwrap(), [true, false]);
        assert_eq!(app.pose_keyed(opposite).unwrap(), [false, false]);
        assert!(stays(&app, right));
        assert!(app.pose_undo(false).unwrap());
        assert_eq!(app.pose_keyed(second).unwrap(), [false, false], "one undo for both drag frames");

        gesture(&mut app, "rig-left-fingers-index-2-field-2", -16.0);
        gesture(&mut app, "rig-hand-mirror", 0.0);
        assert_eq!(app.pose_keyed(opposite).unwrap(), [true, false]);
        gesture(&mut app, "rig-hand-rest", 0.0);
        assert_eq!(app.pose_keyed(second).unwrap(), [false, false]);
        assert_eq!(app.pose_keyed(opposite).unwrap(), [true, false]);
        assert!(stays(&app, right));
    }
}
