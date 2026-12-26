//! The right column: the **Bone** tab (the selected bone, its limb and the
//! whole pose) and the **Look** tab (the stage's backdrop, and its light
//! in `lighting.rs`), a card each (`controls::card`).

use super::*;

/// The column: the tabs and the fold, then the tab shown.
pub(super) fn right_column(ui: &Ui, app: &mut App, st: &mut PoseUi, gpu: &mut Gpu<'_>, c: &pose::Character) {
    let names: Vec<&str> = RightTab::ALL.iter().map(|t| t.label()).collect();
    let at = RightTab::ALL.iter().position(|t| *t == app.pose.panels.right).unwrap_or(0);
    let fold_w = theme::control_h();
    let tabs_w = (ui.content_region_avail()[0] - fold_w - 4.0).max(60.0);
    let top = ui.cursor_screen_pos();
    let tabs_h = theme::control_h() + 4.0;
    // The tabs in a box of their own, so the fold stands beside them.
    let spacing = ui.clone_style().item_spacing()[1];
    let still = dear_imgui_rs::WindowFlags::NO_SCROLLBAR | dear_imgui_rs::WindowFlags::NO_SCROLL_WITH_MOUSE;
    crate::theme::scroll_region(ui, "##pose-right-tabs", [tabs_w, tabs_h + spacing], still, dear_imgui_rs::ChildFlags::NONE, "the tabs, beside the fold", || {
            if let Some(i) = controls::section_tabs(ui, "pose-right-tabs", &names, at) {
                app.pose.panels.right = RightTab::ALL[i];
            }
        });
    ui.same_line_with_spacing(0.0, 4.0);
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], top[1] + 2.0]);
    if theme::chevron_button(ui, "pose-right-fold", &keys::tip("Fold the column to its rail", "fold"), theme::Chevron::Right) {
        app.pose.panels.right_folded = true;
    }
    ui.set_cursor_screen_pos([top[0], top[1] + tabs_h + ui.clone_style().item_spacing()[1]]);
    ui.dummy([0.0, 0.0]);
    match app.pose.panels.right {
        RightTab::Bone => bone_tab(ui, app, st, c),
        RightTab::Look => {
            background_card(ui, app, st);
            lighting_card(ui, app, st, gpu);
        }
    }
}

/// The Bone tab: the selected bone, the limb it is part of, the whole
/// pose; with nothing selected, the way to pick one.
fn bone_tab(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    use controls::drawer::Act;
    if app.pose.tool == Tool::Look {
        look_card(ui, app);
    }
    match app.pose.selected {
        None => no_selection(ui, app),
        Some(node) => {
            // The bone's name heads its card; Reset is the card's command.
            let title = app.pose_bone_name(node);
            let posed = app.pose_keyed(node).unwrap_or([false; 2]);
            let rest = (!posed[0] && !posed[1]).then_some("The bone is at rest");
            let tip = keys::tip("This bone back to the model's rest, one step", "reset_bone");
            let acts = [Act::button("Reset", "pose-reset-bone", ButtonKind::Ghost).off(rest).tip(&tip)];
            let head = controls::CardHead::new(&title).acts(&acts);
            if controls::card(ui, "##pose-bone-card", head, || bone(ui, app, st, c, node)).is_some() {
                reset_bone(app, node);
            }
            limb_card(ui, app, node);
        }
    }
    whole_pose(ui, app);
}

/// The Look tool's card, first in the Bone tab while the tool is picked:
/// what it turns and how. (The Look tab is the stage's backdrop and
/// light, not where the head looks.)
fn look_card(ui: &Ui, app: &App) {
    let nodes = app.pose_nodes().unwrap_or(&[]);
    let turns = crate::app::pose_ik::head_and_neck(nodes);
    controls::card(ui, "##pose-look-card", controls::CardHead::new("Look at"), || {
        let Some((head, neck)) = turns else {
            controls::note(ui, "This skeleton has no head bone to turn.", Some(theme::DIM));
            return;
        };
        controls::note(ui, "Drag the circle on the stage: the head and neck turn to it, one step a drag.", Some(theme::DIM));
        let column = controls::field_column(ui, &[("Turns", "")]);
        let names = match neck {
            Some(n) => format!("{} and {}", node_label(nodes, head), node_label(nodes, n)),
            None => node_label(nodes, head).to_owned(),
        };
        controls::fact_row(ui, "Turns", "", &names, column, None);
    });
}

/// This bone back to rest, one step, said in the stat line.
pub(super) fn reset_bone(app: &mut App, node: usize) {
    let title = app.pose_bone_name(node);
    let r = app.pose_reset(Some(node)).map(|_| format!("{title} is back at rest")).map_err(|e| e.to_string());
    said(app, r);
}

/// This bone mirrored onto its opposite, one step, said in the stat line.
pub(super) fn mirror_bone(app: &mut App, node: usize) {
    let r = app.pose_mirror(Some(node)).map(|_| "Mirrored onto the other side".to_owned()).map_err(|e| e.to_string());
    said(app, r);
}

/// The hand on one side (`left`): a limb's end named for a hand.
pub(super) fn hand(app: &App, left: bool) -> Option<usize> {
    let nodes = app.pose_nodes().ok()?;
    crate::app::pose_ik::limbs(nodes).into_iter().map(|l| l.end).find(|&end| {
        let name = node_label(nodes, end).to_ascii_lowercase();
        let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
        name.contains("hand")
            && if left {
                words.iter().any(|w| matches!(*w, "l" | "left"))
            } else {
                words.iter().any(|w| matches!(*w, "r" | "right"))
            }
    })
}

/// No bone selected: the empty state and the bones most posed, those of
/// the three the skeleton has.
fn no_selection(ui: &Ui, app: &mut App) {
    let head = crate::app::pose_ik::head_and_neck(app.pose_nodes().unwrap_or(&[])).map(|(h, _)| h);
    let quick: Vec<(&str, &str, usize)> = [("Head", "pose-pick-head", head), ("Left hand", "pose-pick-left-hand", hand(app, true)), ("Right hand", "pose-pick-right-hand", hand(app, false))]
        .into_iter()
        .filter_map(|(label, id, bone)| Some((label, id, bone?)))
        .collect();
    let mut pick = None;
    controls::card(ui, "##pose-no-bone-card", controls::CardHead::new("Bone"), || {
        controls::note(ui, "Pick a bone on the character or in the list.", Some(theme::DIM));
        if quick.is_empty() {
            return;
        }
        controls::action_group(ui, |g| {
            for (label, id, bone) in &quick {
                if g.action_off(label, id, None) {
                    pick = Some(*bone);
                }
            }
        });
    });
    if let Some(b) = pick {
        app.pose.selected = Some(b);
    }
}

/// The limb the selected bone is part of: its bones, the IK tool, the pin.
fn limb_card(ui: &Ui, app: &mut App, node: usize) {
    let Ok(nodes) = app.pose_nodes().map(<[_]>::to_vec) else {
        return;
    };
    let Some(l) = crate::app::pose_ik::limbs(&nodes).into_iter().find(|l| [l.upper, l.lower, l.end].contains(&node)) else {
        return;
    };
    let pinned = app.pose.pins.iter().any(|p| p.end == l.end);
    let chain = format!("{} \u{2192} {} \u{2192} {}", node_label(&nodes, l.upper), node_label(&nodes, l.lower), node_label(&nodes, l.end));
    let end = node_label(&nodes, l.end).to_owned();
    let mut pin = None;
    let mut reach = false;
    controls::card(ui, "##pose-limb-card", controls::CardHead::new("Limb"), || {
        let column = controls::field_column(ui, &[("Bones", ""), ("Pin", ""), ("IK", "")]);
        controls::fact_row(ui, "Bones", "", &chain, column, None);
        controls::field_row(ui, "Pin", "", column, |_| {
            let mut on = pinned;
            if controls::toggle(ui, "Hold in place", "pose-limb-pin", &mut on) {
                pin = Some(on);
            }
            ui.set_item_tooltip(keys::tip(&format!("Keep {end} where it is while the body moves"), "pin"));
        });
        controls::field_row(ui, "IK", "", column, |_| {
            let on_it = app.pose.tool == Tool::Move && app.pose.selected == Some(l.end);
            let off = on_it.then_some("The Move tool is on it: drag its handle on the stage");
            reach = controls::action_off(ui, &format!("Drag {end}"), "pose-limb-ik", off);
            if !on_it {
                ui.set_item_tooltip(keys::tip(&format!("The Move tool on {end}: drag it and the limb follows"), "move"));
            }
        });
    });
    if let Some(on) = pin {
        let r = app.pose_pin(l.end, on).map(|on| if on { format!("{end} is pinned") } else { format!("{end} is free") }).map_err(|e| e.to_string());
        said(app, r);
    }
    if reach {
        app.pose.tool = Tool::Move;
        app.pose.selected = Some(l.end);
    }
}

/// The whole pose: how many bones are posed, Reset pose and Mirror pose.
fn whole_pose(ui: &Ui, app: &mut App) {
    let n = app.pose_nodes().map_or(0, <[_]>::len);
    let posed = (0..n).filter(|&i| app.pose_keyed(i).is_ok_and(|k| k[0] || k[1])).count();
    let mut act = None;
    controls::card(ui, "##pose-whole-card", controls::CardHead::new("Whole pose"), || {
        let words = match posed {
            0 => "Every bone at rest".to_owned(),
            1 => "1 bone posed".to_owned(),
            n => format!("{n} bones posed"),
        };
        controls::note(ui, &words, Some(theme::DIM));
        controls::action_group(ui, |g| {
            let rest = (posed == 0).then_some("Every bone is at rest");
            if g.action_off("Reset pose", "pose-whole-reset", rest) {
                act = Some(0);
            }
            if rest.is_none() {
                ui.set_item_tooltip(keys::tip("Every bone back to the model's rest pose, one step", "reset_pose"));
            }
            if g.action_off("Mirror pose", "pose-whole-mirror", None) {
                act = Some(1);
            }
            ui.set_item_tooltip(keys::tip("Swap the pose left for right across the character's middle", "mirror_pose"));
        });
    });
    match act {
        Some(0) => reset_pose(app),
        Some(_) => mirror_pose(app),
        None => {}
    }
}

/// The selected bone: its parent, its turn as three dials, its move as
/// three bars, and Mirror to its opposite.
pub(super) fn bone(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character, node: usize) {
    let Ok(nodes) = app.pose_nodes().map(<[_]>::to_vec) else {
        return;
    };
    let other = pose::opposite(&nodes, node);
    let column = controls::field_column(ui, &[("Parent", ""), ("Turn", ""), ("Move", "")]);
    let parent = parent_of(&nodes, node).map_or_else(|| "None (the root)".to_owned(), |p| node_label(&nodes, p).to_owned());
    controls::fact_row(ui, "Parent", "", &parent, column, None);
    let Ok((rotation, translation)) = app.pose_local(node) else {
        return;
    };
    let posed = app.pose_keyed(node).unwrap_or([false; 2]);
    let mut angles = rotation_to_angles(rotation);
    let mut turned = false;
    for (k, name) in ["Yaw", "Pitch", "Roll"].iter().enumerate() {
        if k > 0 {
            ui.same_line();
        }
        let d = Dial { label: name, lo: -180.0, hi: 180.0, unit: "\u{b0}", decimals: 0, compass: false };
        turned |= controls::dial(ui, &format!("pose-turn-{k}"), &mut angles[k], d);
    }
    if !posed[0] {
        controls::note(ui, "Turn: the model's rest", Some(theme::FAINT));
    }
    // The bars run a model's reach either side of the bone's rest.
    let reach = c.rest.iter().flat_map(|r| r.translation).fold(0.25f32, |a, v| a.max(v.abs() * 2.0));
    let rest = c.rest.get(node).map_or([0.0; 3], |r| r.translation);
    let mut moved = translation;
    let mut shifted = false;
    let width = ui.content_region_avail()[0];
    for (k, name) in ["X", "Y", "Z"].iter().enumerate() {
        let bar = ValueBar { label: name, lo: rest[k] - reach, hi: rest[k] + reach, decimals: 3, unit: "" };
        shifted |= theme::value_bar(ui, &format!("pose-move-{k}"), &mut moved[k], width, bar);
    }
    if turned || shifted {
        let gesture = match st.dial {
            Some((g, n)) if n == node => Some(g),
            _ => None,
        };
        if let Ok(doc) = app.anim_doc_mut(c.doc) {
            let gesture = gesture.unwrap_or_else(|| doc.begin_gesture());
            let before = doc.step_serial();
            st.dial = Some((gesture, node));
            let r = if turned {
                doc.set_key_during_gesture(node, Kind::Rotation, 0, angles_to_rotation(angles), None, Some(gesture))
            } else {
                let [x, y, z] = moved;
                doc.set_key_during_gesture(node, Kind::Translation, 0, [x, y, z, 0.0], None, Some(gesture))
            };
            let verb = if turned { "Rotate" } else { "Move" };
            app.pose_title(before, format!("{verb} {}", app.pose_bone_name(node)));
            if let Err(e) = r {
                app.pose.said = Some(Err(e));
            }
        }
    }
    let mirror = other.map(|o| format!("Mirror to {}", node_label(&nodes, o)));
    let label = mirror.as_deref().unwrap_or("Mirror");
    if controls::action_off(ui, label, "pose-mirror-bone", other.is_none().then_some("No bone on the other side")) {
        mirror_bone(app, node);
    }
    if other.is_some() {
        ui.set_item_tooltip(keys::tip("This bone's turn onto its opposite, one step", "mirror_bone"));
    }
}

/// The face: the brows, for a skeleton that has them, over the mouth.
pub(super) fn face(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    brows(ui, app, st, c);
    mouth(ui, app, st);
}

/// The dial number of the first brow slider, past every bone's.
const BROW_DIAL: usize = usize::MAX - 4;

/// A slider for each end of the brows, both sides at once or each its own.
fn brows(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    use crate::app::pose_brow::Part;
    let Ok(have) = app.pose_brows() else { return };
    if have.is_empty() {
        return;
    }
    controls::toggle(ui, "Brows together", "pose-brows-paired", &mut st.brows_paired);
    ui.set_item_tooltip("Each slider moves the left and the right brow; off, each side has its own");
    let sides: &[(Option<bool>, &str)] = if st.brows_paired { &[(None, "Brow")] } else { &[(Some(true), "Left"), (Some(false), "Right")] };
    let width = ui.content_region_avail()[0];
    let rows = sides.iter().flat_map(|side| Part::ALL.map(|part| (side, part)));
    for (row, ((side, word), part)) in rows.enumerate() {
        let on: Vec<(usize, f32)> = have
            .iter()
            .filter(|(b, _)| b.part == part && side.is_none_or(|left| b.left == left))
            .map(|(b, weight)| (b.node, *weight))
            .collect();
        if on.is_empty() {
            continue;
        }
        let mut weight = on.iter().map(|w| w.1).sum::<f32>() / on.len() as f32;
        let label = format!("{word} {}", part.name());
        let bar = ValueBar { label: &label, lo: -1.0, hi: 1.0, decimals: 2, unit: "" };
        if theme::value_bar(ui, &format!("pose-brow-{}-{}", word.to_lowercase(), part.name()), &mut weight, width, bar) {
            let gesture = match st.dial {
                Some((g, n)) if n == BROW_DIAL + row => Some(g),
                _ => app.anim_doc_mut(c.doc).ok().map(anim_edit::AnimDoc::begin_gesture),
            };
            st.dial = gesture.map(|g| (g, BROW_DIAL + row));
            let set: Vec<(usize, f32)> = on.iter().map(|w| (w.0, weight.clamp(-1.0, 1.0))).collect();
            if let Err(e) = app.pose_brow(&set, gesture) {
                said(app, Err(e.to_string()));
            }
        }
        ui.set_item_tooltip("Raise (1) or lower (-1) this end of the brow; double-click for an exact value");
    }
}

/// The mouth: what drives it, its weight by hand, and a sound's lip sync.
fn mouth(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let drive = st.picture.as_ref().and_then(|p| p.1.as_ref().ok()).map(|f| f.drive.clone());
    let line = match &drive {
        Some(Drive::Talk) | Some(Drive::Overlay) => "The mouth: the graph's talk overlay, as the game blends it".to_owned(),
        Some(Drive::Jaw(name)) => format!("The mouth: bone {name} turned (schematic, not the game's)"),
        Some(Drive::None) | None => "No talk overlay or jaw bone: the mouth does not move".to_owned(),
    };
    controls::note(ui, &line, Some(theme::DIM));
    let width = ui.content_region_avail()[0];
    let mut weight = app.pose.mouth.weight;
    let bar = ValueBar { label: "Mouth", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
    if theme::value_bar(ui, "pose-mouth", &mut weight, width, bar) {
        let _ = app.pose_mouth(weight.clamp(0.0, 1.0));
    }
    ui.set_item_tooltip("Open the mouth by hand: 0 closed, 1 open");
    if controls::action(ui, "Sound\u{2026}", "pose-sound-choose") {
        app.pose.sounds.open = true;
        app.pose.sounds.rows = Some(Ok(app.pose_sounds()));
    }
    ui.set_item_tooltip("Drive the mouth from a sound's lip-sync curve");
    let Some((sound, name)) = app.pose.mouth.sound.clone() else {
        return;
    };
    ui.same_line();
    controls::readout(ui, short_name(&name), None);
    let state = app.sound_state();
    let playing = state.playing && state.tag == Some(sound);
    if playing {
        let _ = app.pose_lipsync(sound, state.position_ms);
        crate::perf::keep_drawing("pose-lipsync");
    }
    let length_ms = app.pose.mouth.ticks.map(|t| t as u64 * 1000 / u64::from(tags::sound::MOUTH_HZ));
    if controls::action(ui, if playing { "Stop" } else { "Play" }, "pose-sound-play") {
        if playing {
            app.sound_stop();
        } else {
            let from = app.pose.mouth.at_ms;
            let from = if length_ms.is_some_and(|l| from + 50 >= l) { 0 } else { from };
            if let Err(e) = app.sound_play(sound, 0, 0, from) {
                app.pose.said = Some(Err(e.to_string()));
            }
        }
    }
    let Some(length) = length_ms.filter(|l| *l > 0) else {
        controls::note(ui, "No lip-sync curve: the mouth stays closed", None);
        return;
    };
    ui.same_line();
    let mut at = app.pose.mouth.at_ms as f32;
    let bar = ValueBar { label: "At", lo: 0.0, hi: length as f32, decimals: 0, unit: "ms" };
    if theme::value_bar(ui, "pose-sound-at", &mut at, ui.content_region_avail()[0], bar) {
        if playing {
            app.sound_stop();
        }
        let _ = app.pose_lipsync(sound, at.max(0.0) as u64);
    }
    ui.set_item_tooltip("Scrub the sound: the mouth takes the curve's weight there");
}
