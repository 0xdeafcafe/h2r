use super::frames::{Beside, KEPT, Shown, beside};
use super::hold::{Amount, Point, two_hands};
use super::runs::{Head, Run, Runs, sample_rows};
use super::*;
use agent_proto_vr::{VrHop, VrLane, VrStreamFramesReply, VrStreamMeasureReply};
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
    let one = two_hands(&docs, false, None).unwrap();
    assert!(!one.two_hands() && one.check().is_ok());
    assert!(two_hands(&one, true, None).is_err(), "where the hand rests is not known");
    assert_eq!(two_hands(&docs, true, None).unwrap(), docs);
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

#[test]
fn a_button_moved_on_the_controller_is_a_step() {
    let (_t, mut app) = desk("vr-keys");
    let d = &mut app.vr_desk;
    let was = d.keys.clone();
    let mut now = was.clone();
    now.bind("jump", "x").unwrap();
    d.keys_moved(&now);
    assert!(d.keys_dirty() && d.can_undo());
    d.step(true);
    assert_eq!(d.keys, was);
    assert_eq!(d.take_asks(), [Ask::Keys(was)]);
    d.edit_setting("Snap turn", "vr.snap", json!(false), json!(true));
    d.step(true);
    assert_eq!(d.take_asks().len(), 2, "the change, and its undo");
}
