use super::frames::{Beside, KEPT, Shown, beside};
use super::hold::{Amount, Moves, Point, Way, held_with};
use super::runs::{Head, Run, Runs, sample_rows};
use super::*;
use agent_proto_vr::{VrFitDid, VrFitEdit, VrHop, VrLane, VrStreamFramesReply, VrStreamMeasureReply};
use serde_json::json;

use crate::app::App;
use crate::play::testing::Temp;

fn desk(name: &str) -> (Temp, App) {
    let t = Temp::new(name);
    let mut app = App::new();
    crate::api::vr_desk::test_setup(&mut app, &t.0);
    app.vr_desk.discard();
    app.vr_desk.take_asks();
    (t, app)
}

fn rows(from: u64, to: u64) -> Vec<agent_proto_vr::VrFrameRow> {
    sample_rows(to).into_iter().filter(|r| r.n >= from).collect()
}

fn said(from: u64, to: u64) -> VrStreamFramesReply {
    VrStreamFramesReply { active: true, refresh_hz: Some(72.0), frames: rows(from, to), next: to, ..Default::default() }
}

#[test]
fn the_hand_holds_a_gun_before_one_is_picked() {
    let mut app = App::new();
    app.vr_desk.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr"));
    assert_eq!(app.vr_desk.hold.names.first().map(String::as_str), Some("assault_bomb"));
    assert_eq!(app.vr_desk.hold.weapon.as_deref(), Some("magnum"));
    // Where it has no hold, the first there is.
    app.vr_desk.hold.names.retain(|n| n != "magnum");
    assert_eq!(app.vr_desk.hold.first().map(String::as_str), Some("assault_bomb"));
}

#[test]
fn a_drag_is_one_step_and_the_next_one_another() {
    let (_t, mut app) = desk("vr-steps");
    let d = &mut app.vr_desk;
    for v in [2.5, 3.0, 3.5] {
        d.edit_pacing("calm_s", v, true).unwrap();
    }
    d.settle();
    d.edit_pacing("calm_s", 5.0, false).unwrap();
    assert_eq!(d.step(true).as_deref(), Some("Set Calm before a step up"));
    assert_eq!(d.pacing.now.calm_s, 3.5);
    d.step(true);
    assert!(!d.pacing_dirty() && !d.can_undo() && d.can_redo());
    d.step(false);
    assert_eq!(d.pacing.now.calm_s, 3.5);
    d.edit_pacing("window", 4.0, false).unwrap();
    assert!(!d.can_redo(), "a new edit ends what could be made again");
    // Back to where it began is no step.
    d.edit_pacing("window", 5.0, true).unwrap();
    d.edit_pacing("window", 4.0, true).unwrap();
    d.settle();
    d.step(true);
    assert_eq!(d.pacing.now.window, d.pacing.saved.window);
}

#[test]
fn a_point_moves_in_its_own_file_and_only_the_hand_goes_to_the_game() {
    let (_t, mut app) = desk("vr-points");
    let d = &mut app.vr_desk;
    d.choose_weapon("battle_rifle").unwrap();
    let docs = d.hold.docs().unwrap().clone();
    let retail = docs.grip.grip.support.unwrap().retail_palm;
    let mut to = docs.clone();
    assert!(Point::Support.put(&mut to, [0.1, 0.0, 0.02]));
    assert_eq!(to.grip.grip.support.unwrap().retail_palm, retail, "the measured palm stays");
    let palm = Point::Support.at(&to).unwrap();
    assert!((palm[0] - 0.1).abs() < 1e-6 && (palm[2] - 0.02).abs() < 1e-6, "{palm:?}");
    assert!(!Point::Shoulder.put(&mut to, [0.0; 3]), "it has none");
    d.edit_docs("Move Left hand", to.clone(), false).unwrap();
    assert!(d.take_asks().is_empty());
    assert!(Point::Hand.put(&mut to, [0.01, 0.0, 0.0]));
    d.edit_docs("Move Right hand", to, false).unwrap();
    assert!(matches!(d.take_asks().as_slice(), [Ask::Grip(_)]));

    // Another weapon in front keeps the first one's edits, and undo brings it back.
    d.choose_weapon("smg").unwrap();
    assert_eq!(d.unsaved(), ["Battle rifle's hold"]);
    d.step(true);
    assert_eq!(d.hold.weapon.as_deref(), Some("battle_rifle"));
}

#[test]
fn a_weapon_is_found_by_its_tag() {
    let (_t, mut app) = desk("vr-tag");
    let d = &mut app.vr_desk;
    d.choose_tag(r"Objects\weapons\rifle\smg\SMG").unwrap();
    assert_eq!(d.hold.weapon.as_deref(), Some("smg"));
    assert!(d.choose_tag(r"objects\weapons\melee\stick\stick").is_err());
    assert_eq!(d.hold.weapon.as_deref(), Some("smg"));
}

#[test]
fn a_file_changed_by_somebody_else_is_not_written_over() {
    let (t, mut app) = desk("vr-clash");
    let d = &mut app.vr_desk;
    d.choose_weapon("smg").unwrap();
    let mut to = d.hold.docs().unwrap().clone();
    assert!(Amount::Roll.put(&mut to, 12.0));
    d.edit_docs("Turn it", to, false).unwrap();
    let path = t.0.join("vr/grips/smg.grip.yaml");
    let text = std::fs::read_to_string(&path).unwrap().replace("roll_deg: 0.0", "roll_deg: 3.0");
    std::fs::write(&path, &text).unwrap();
    assert!(d.save().unwrap_err().contains("changed on the disk"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    d.discard();
    assert_eq!(Amount::Roll.of(d.hold.docs().unwrap()), Some(3.0), "the file's own");
    assert!(!d.dirty());
}

#[test]
fn the_left_hand_goes_and_needs_a_gun_to_come_back() {
    let (_t, mut app) = desk("vr-hands");
    app.vr_desk.choose_weapon("battle_rifle").unwrap();
    let docs = app.vr_desk.hold.docs().unwrap().clone();
    assert_eq!(Way::of(&docs), Way::TwoHands);
    let one = held_with(&docs, Way::OneHand, None).unwrap();
    assert!(!one.two_hands() && one.check().is_ok());
    assert!(held_with(&one, Way::TwoHands, None).is_err(), "where the hand rests is not known");
    assert!(held_with(&docs, Way::Shoulder, None).is_err(), "nor where the stock ends");
    assert_eq!(held_with(&docs, Way::TwoHands, None).unwrap(), docs);
}

#[test]
fn a_hold_is_copied_to_other_weapons_as_one_step() {
    let (_t, mut app) = desk("vr-copies");
    let d = &mut app.vr_desk;
    d.choose_weapon("smg").unwrap();
    let own = d.hold.docs().unwrap().clone();
    d.choose_weapon("battle_rifle").unwrap();
    assert!(d.copy_to_alike().unwrap_err().contains("this way"), "the other one is held in one hand");
    let mut to = d.hold.docs().unwrap().clone();
    assert!(Point::Hand.put(&mut to, [0.02, 0.0, 0.0]) && Amount::Roll.put(&mut to, 5.0));
    d.edit_docs("Move Right hand", to, false).unwrap();
    assert_eq!(d.copy_hold(&["smg".to_owned(), "battle_rifle".to_owned()]).unwrap(), 1);
    assert!(d.copy_hold(&["smg".to_owned()]).unwrap_err().contains("already"));
    d.choose_weapon("smg").unwrap();
    let like = d.hold.docs().unwrap().clone();
    assert_eq!((Point::Hand.at(&like), Amount::Roll.of(&like)), (Some([0.02, 0.0, 0.0]), Some(5.0)));
    assert_eq!(Point::Muzzle.at(&like), Point::Muzzle.at(&own), "the ends of the gun are its own");
    assert_eq!(d.step(true).as_deref(), Some("Copy the hold"));
    d.choose_weapon("smg").unwrap();
    assert_eq!(d.hold.docs().unwrap(), &own);
}

#[test]
fn a_hold_moved_in_the_headset_is_a_step_and_is_not_sent_back() {
    let (_t, mut app) = desk("vr-worn");
    let d = &mut app.vr_desk;
    let did = |did, weapon: &str, at| VrFitEdit { n: 1, did, weapon: weapon.into(), at };
    d.fitted(&did(VrFitDid::Right, r"objects\weapons\rifle\smg\smg", [0.01, 0.0, 0.0])).unwrap();
    assert_eq!((d.hold.weapon.as_deref(), Point::Hand.at(d.hold.docs().unwrap())), (Some("smg"), Some([0.01, 0.0, 0.0])));
    assert!(d.take_asks().is_empty(), "the game is where it was moved");
    assert_eq!(d.step(true).as_deref(), Some("Move right hand in the headset"));
    assert!(matches!(d.take_asks().as_slice(), [Ask::Grip(_)]) && !d.dirty());
    assert!(d.fitted(&did(VrFitDid::Right, r"objects\weapons\nothing", [0.0; 3])).is_err());

    // The left hand's place, and a step back without taking the headset off.
    let rifle = r"objects\weapons\rifle\battle_rifle\battle_rifle";
    d.fitted(&did(VrFitDid::Left, rifle, [0.1, -0.02, 0.01])).unwrap();
    let left = Point::Support.at(d.hold.docs().unwrap()).unwrap();
    assert!((0..3).all(|i| (left[i] - [0.1, -0.02, 0.01][i]).abs() < 1e-6), "{left:?}");
    assert_eq!((d.hold.point, d.step_name(true)), (Point::Support, Some("Move left hand in the headset")));
    d.fitted(&did(VrFitDid::Undo, "", [0.0; 3])).unwrap();
    assert!(!d.dirty());
    assert!(d.fitted(&did(VrFitDid::Undo, "", [0.0; 3])).is_err(), "there is no more");
}

#[test]
fn a_movement_plays_from_when_it_was_asked_for() {
    let (_t, mut app) = desk("vr-plays");
    let hold = &mut app.vr_desk.hold;
    let now = Instant::now();
    hold.play(Moves::Reload, now);
    assert_eq!((hold.moves, hold.moves_since), (Moves::Reload, Some(now)));
    hold.play(Moves::Rest, now);
    assert_eq!(hold.moves_since, None);
}

#[test]
fn a_new_weapon_is_in_the_package_once() {
    let text = "[package]\nname = \"vr\"\n\n[[item]]\nsource = \"grips/smg.grip.yaml\"\n";
    assert_eq!(hold::in_package(text, "smg"), None);
    let with = hold::in_package(text, "magnum").unwrap();
    assert!(with.starts_with(text) && with.contains("source = \"grips/magnum.grip.yaml\""), "{with}");
    assert_eq!(hold::in_package(&with, "magnum"), None);
}

#[test]
fn save_keeps_the_tuning_files_other_lines() {
    let (t, mut app) = desk("vr-tuning");
    let path = t.0.join("vr/tuning.vr.yaml");
    let was = std::fs::read_to_string(&path).unwrap();
    app.vr_desk.edit_pacing("window", 3.0, false).unwrap();
    app.save_vr().unwrap();
    let now = std::fs::read_to_string(&path).unwrap();
    let changed: Vec<_> = was.lines().zip(now.lines()).filter(|(a, b)| a != b).collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].1.starts_with("  window: 3"));
    assert!(!app.vr_desk.dirty());
}

#[test]
fn comfort_and_the_buttons_are_saved_and_read_again() {
    let (t, mut app) = desk("vr-tuning-round");
    let d = &mut app.vr_desk;
    d.turn_dial("menu_width_m", 1.7, false).unwrap();
    d.put_button(Place::Vehicle, Act::Jump, Input::X, false).unwrap();
    assert_eq!(d.unsaved(), ["comfort, menus and HUD", "buttons"]);
    assert!(d.tuning.group_dirty(&[dials::Group::Menu]) && !d.tuning.group_dirty(&dials::Group::COMFORT));
    let set = d.tuning.now;
    d.save().unwrap();
    assert!(!d.dirty());
    let text = std::fs::read_to_string(t.0.join("vr/tuning.vr.yaml")).unwrap();
    let read = Tuning::parse(&text).unwrap();
    assert_eq!((read.menu, read.controls), (set.menu, set.controls));
    assert!(text.lines().filter(|l| l.trim_start().starts_with('#')).count() > 5, "its comments stay");
    d.step(true);
    d.step(true);
    assert_eq!(d.unsaved(), ["comfort, menus and HUD", "buttons"], "undone after a save is a change");
}

#[test]
fn a_setting_changed_in_the_headset_is_a_step_and_one_asked_for_here_is_one() {
    let (_t, mut app) = desk("vr-settings");
    let d = &mut app.vr_desk;
    let mut rows = d.settings.clone();
    d.edit_setting("Aim assist", "vr.snap", json!(false), json!(true));
    rows[0].value = json!(true);
    d.settings_are(&rows);
    assert_eq!(d.steps(true).collect::<Vec<_>>(), ["Set Aim assist"], "what comes back is no second step");
    rows[0].value = json!(false);
    d.settings_are(&rows);
    assert_eq!(d.step_name(true), Some("Set Aim assist in the headset"));
    d.take_asks();
    d.step(true);
    assert_eq!(d.take_asks(), [Ask::Setting { key: "vr.snap".into(), value: json!(true) }]);
}

#[test]
fn the_frames_say_whose_fault_it_is() {
    use agent_proto_vr::VrFrameRow;
    let told = |stand_in, rows| frames::Told::of(&Run { head: Head { stand_in, refresh_hz: Some(72.0), ..Head::default() }, rows }).verdict();
    assert_eq!(told(false, sample_rows(5)).smooth, None, "too few to say");
    let v = told(false, sample_rows(30));
    assert_eq!((v.smooth, v.whose), (Some(false), Some(VrLane::Encoder)));
    assert!(v.line.starts_with("Not smooth: 3 of ") && v.change.contains("Edge detail"), "{v:?}");
    let good: Vec<VrFrameRow> = sample_rows(9);
    let good: Vec<VrFrameRow> = (0..5).flat_map(|k| good.iter().map(move |r| VrFrameRow { n: r.n + k * 9, at_ms: r.at_ms + (k * 9) as f64 * 1000.0 / 72.0, ..*r })).collect();
    let v = told(false, good);
    assert_eq!((v.smooth, v.whose, v.change.as_str()), (Some(true), None, ""));
}

#[test]
fn the_page_undoes_its_own_edits_and_says_what() {
    use crate::app::edit_owner::EditOwner;
    use crate::app::{Action, pending_edits::Scope};
    let (_t, mut app) = desk("vr-owner");
    app.vr_desk.edit_pacing("window", 3.0, false).unwrap();
    assert_eq!(app.pending_edits(Scope::Exit).len(), 1, "asked about at the exit");
    app.dispatch(Action::OpenEngineVr);
    assert_eq!(app.edit_owner(true), Some(EditOwner::Vr));
    assert_eq!(app.edit_menu_text(true), "Undo Set On the way at once");
    assert_eq!(app.save_action(), Ok(Action::SaveVr));
    app.dispatch(Action::Undo);
    assert!(!app.vr_desk.dirty());
    assert_eq!(app.edit_owner(true), None, "never a step of an editor behind the page");
    assert!(app.save_action().is_err());
}

#[test]
fn live_frames_are_followed_held_and_begin_again_with_another_client() {
    let (_t, mut app) = desk("vr-live");
    let f = &mut app.vr_desk.frames;
    let now = Instant::now();
    f.follow(Some(2));
    assert!(f.live().rows.is_empty(), "another game's frames");
    f.take(said(1, 15), None, now);
    f.take(said(12, 30), None, now);
    assert_eq!(f.live().rows.iter().map(|r| r.n).collect::<Vec<_>>(), (1..=30).collect::<Vec<_>>(), "each once");
    assert!(f.next_late(false));
    assert_eq!((f.picked, f.held()), (Some(10), true));
    assert!(f.next_late(false) && f.picked == Some(21) && !f.next_late(false));
    f.hold(false);
    assert_eq!(f.picked, None);
    f.take(VrStreamFramesReply { stand_in: true, ..said(31, 40) }, None, now);
    assert_eq!(f.live().rows.len(), 10);
    assert!(f.live().head.stand_in);
    f.take(VrStreamFramesReply { stand_in: true, ..said(41, 41 + KEPT as u64) }, None, now);
    assert_eq!(f.live().rows.len(), KEPT);
}

#[test]
fn a_measurement_keeps_its_own_frames_when_its_stream_ends() {
    let (_t, mut app) = desk("vr-measure");
    let f = &mut app.vr_desk.frames;
    let now = Instant::now();
    let of = agent_proto_vr::VrStreamMeasureParams { seconds: 5.0, ..Default::default() };
    f.measure(&VrStreamMeasureReply { running: true, of: Some(of), from: 31 }, now);
    assert!(f.measuring());
    // The stream has not begun yet: that is not its end.
    assert!(f.take(VrStreamFramesReply { next: 30, ..Default::default() }, None, now).is_none());
    assert!(f.take(VrStreamFramesReply { stand_in: true, ..said(31, 60) }, None, now).is_none());
    let done = VrStreamFramesReply { active: false, stand_in: true, frames: rows(61, 70), next: 70, ..Default::default() };
    let id = f.take(done, Some(Pacing::default()), now).unwrap().unwrap();
    assert_eq!(f.shown, Shown::Kept(id.clone()));
    let run = f.showing().unwrap();
    assert_eq!((run.rows.len(), run.head.stand_in, run.head.of), (40, true, Some(of)));
    assert_eq!(run.head.pacing, Some(Pacing::default()));

    f.measure(&VrStreamMeasureReply { running: true, of: Some(of), from: 71 }, now);
    let late = now + Duration::from_secs(9);
    assert!(f.take(VrStreamFramesReply { next: 70, ..Default::default() }, None, late).unwrap().is_err(), "no frame came of it");
    assert!(!f.measuring());
}

#[test]
fn kept_runs_are_read_again_and_a_broken_file_is_left_out() {
    let t = Temp::new("vr-runs");
    let mut runs = Runs::default();
    runs.open(&t.0);
    let run = |ended, count| Run { head: Head { name: "A".into(), ended, ..Head::default() }, rows: sample_rows(count) };
    let old = runs.add(run(5, 12)).unwrap();
    let twin = runs.add(run(5, 3)).unwrap();
    assert_ne!(old, twin, "two of one moment are two");
    runs.rename(&old, "  Before ").unwrap();
    assert!(runs.rename(&old, " ").is_err());
    std::fs::write(t.0.join("9.vrframes"), "not one").unwrap();

    let mut again = Runs::default();
    again.open(&t.0);
    assert_eq!(again.list().len(), 2);
    assert_eq!(again.entry(&old).unwrap().head.name, "Before");
    assert_eq!(again.get(&old).unwrap().rows, sample_rows(12));
    again.delete(&twin).unwrap();
    assert!(again.get(&twin).is_err() && !t.0.join(format!("{twin}.vrframes")).exists());
}

#[test]
fn what_the_frames_come_to_is_told_and_held_against_another() {
    let told = frames::Told::of(&Run { head: Head { refresh_hz: Some(72.0), ..Head::default() }, rows: sample_rows(30) });
    assert_eq!((told.judged.missed_by(VrLane::Encoder), told.judged.missed_by(VrLane::Headset)), (2, 1));
    assert_eq!(told.photon.map(|p| p[0]), Some(34.0));
    let fps = told.fps.unwrap();
    assert!((60.0..72.0).contains(&fps), "{fps}");
    let mut quick = sample_rows(30);
    for r in &mut quick {
        // The client says nothing of its panel.
        (r.queued, r.decoded, r.displayed, r.pose_to_photon_ms) = (None, None, None, None);
    }
    let was = frames::Told::of(&Run { rows: quick, ..Run::default() });
    assert_eq!((was.photon, was.refresh_said), (None, false));
    let list = beside(&told, Some(&was));
    let of = |hop| list.iter().find(|b: &&Beside| b.hop == hop).copied().unwrap();
    assert_eq!(of(VrHop::Encode).was, Some(told.judged.usual_ms(VrHop::Encode).unwrap()));
    assert_eq!(of(VrHop::Decode).was, None);
}
