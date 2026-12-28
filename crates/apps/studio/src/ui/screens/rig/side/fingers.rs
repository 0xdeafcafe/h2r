//! The Hands band: each hand to pick, the grips of the game's own clips, a
//! curl for each hand, then every finger joint's own turn. The chains and
//! the way they bend are `app::pose_fingers`'.

use dear_imgui_rs::Ui;
use tags::anim_keys::Kind;

use super::{Hand, Side, limb_of, press, property, stays, tell};
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::pose_fingers::{DIGITS, FingerTurn, HandBones, mirror_pairs};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Combo, Shown, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;

struct SideIds {
    left: bool,
    hand: &'static str,
    fingers: &'static str,
    pick: &'static str,
    name: &'static str,
    curls: &'static str,
    curl: &'static str,
}

const SIDES: [SideIds; 2] = [
    SideIds { left: true, hand: "Left hand", fingers: "Left fingers", pick: "rig-pick-1", name: "rig-left-fingers", curls: "Left curls", curl: "rig-curl-left" },
    SideIds { left: false, hand: "Right hand", fingers: "Right fingers", pick: "rig-pick-2", name: "rig-right-fingers", curls: "Right curls", curl: "rig-curl-right" },
];

pub(super) fn draw(side: &mut Side, ui: &Ui, app: &mut App, hand: &mut Hand) {
    if !side.band(ui, "rig-hands", "Hands", "", true) {
        return;
    }
    let Ok(nodes) = app.pose_nodes() else { return };
    let hands = SIDES.each_ref().map(|ids| HandBones::read(nodes, ids.left));
    for (ids, bones) in SIDES.iter().zip(&hands) {
        pick_hand(ui, app, ids, bones.as_ref());
    }
    side.grips.draw(ui, app);
    for ids in &SIDES {
        curls(ui, app, hand, ids);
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

/// The grip that was last picked, and what is still to read for it.
#[derive(Default)]
pub(super) struct Grips {
    held: Option<(String, Vec<FingerTurn>)>,
    /// The clip whose first frame is being read, and the pose it was asked
    /// for on.
    reading: Option<(String, String, Option<u64>)>,
}

impl Grips {
    fn draw(&mut self, ui: &Ui, app: &mut App) {
        if let Some((name, clip, serial)) = self.reading.take()
            && serial == app.pose_serial()
        {
            self.hold(app, name, clip);
        }
        let grips = app.pose_grips();
        let off = match &grips {
            Err(why) if is_reading(why) => {
                crate::perf::keep_drawing("grips");
                Some("His clips are being read")
            }
            Err(why) => Some(why.as_str()),
            Ok(all) => all.is_empty().then_some("None of his clips shows him holding a weapon"),
        };
        let rests = app.pose_fingers_rest();
        let held = self.held.as_ref().filter(|(_, turns)| !rests && app.pose_grips_as(turns)).map(|(name, _)| name.as_str());
        let shown = match (&self.reading, held) {
            (Some(_), _) => "Reading",
            (_, Some(name)) => name,
            _ if rests => "None",
            _ => "By hand",
        };
        let all = grips.as_deref().unwrap_or_default();
        let names: Vec<&str> = std::iter::once("None").chain(all.iter().map(|grip| grip.name.as_str())).collect();
        let at = names.iter().position(|name| *name == shown).unwrap_or(names.len());
        let tip = Tip::new("Grips", "The fingers of both hands as the game's own clip has them with this in hand");
        let mut picked = None;
        property(ui, "rig-grips", tip, "", off, |w| {
            picked = Combo::new("rig-grips-field", tip, shown, w).off(off).choose(ui, &names, at);
        });
        match picked.map(|n| n.checked_sub(1).map(|n| all[n].clone())) {
            Some(Some(grip)) => self.hold(app, grip.name, grip.clip),
            Some(None) => {
                self.held = None;
                let done = app.pose_grip(None).map(|_| ());
                tell(app, done);
            }
            None => {}
        }
    }

    fn hold(&mut self, app: &mut App, name: String, clip: String) {
        match app.pose_grip(Some(&clip)) {
            Ok(turns) => {
                self.held = Some((name, turns));
                tell(app, Ok(()));
            }
            Err(why) if is_reading(&why) => {
                self.reading = Some((name, clip, app.pose_serial()));
                crate::perf::keep_drawing("grip");
            }
            Err(why) => tell(app, Err(why)),
        }
    }
}

/// How far a hand's fingers are closed.
fn curls(ui: &Ui, app: &mut App, hand: &mut Hand, ids: &SideIds) {
    let curled = app.pose_curl(ids.left);
    let off = curled.as_ref().err().map(String::as_str);
    let tip = Tip::new(ids.curls, "Closes the fingers and the thumb together. A joint keeps its turns to the side");
    let mut to = curled.as_ref().map_or(0.0, |amount| (amount * 100.0).clamp(0.0, 100.0));
    let id = format!("{}-field", ids.curl);
    let mut changed = false;
    property(ui, ids.curl, tip, "", off, |w| {
        changed = (Slider { id: &id, tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off }).show(ui, &mut to);
    });
    if changed {
        let both = hand.mirrors(ui);
        let done = hand.step(app, ids.curl).and_then(|step| app.pose_curl_set(ids.left, (to / 100.0).clamp(0.0, 1.0), both, Some(step)));
        tell(app, done);
    }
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
                .size([360.0, 760.0], Condition::Always).build(|| {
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
        ctx.io_mut().set_display_size([640.0, 800.0]);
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
