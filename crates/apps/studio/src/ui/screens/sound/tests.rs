//! The Sound screen as a person works it: what stands in it, and what a
//! press, a drag and a key do.

use sound_edit::{Looping, Target, Wave};
use sound_edit::fx::Effect;
use sound_edit::project::Clip;

use super::*;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const RATE: u32 = 22_050;

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

/// Presses a tool of the page's bar, there or behind the arrow that has what
/// the bar has no room for.
fn press_tool(h: &mut Headless, app: &mut App, id: &str) {
    let part = format!("tools-sound>{id}");
    if h.scene.find(&part).is_ok() {
        return press(h, app, &part);
    }
    press(h, app, "tools-sound>##sound-edit-tools");
    press(h, app, &format!("##Popup>{id}"));
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// `test` on the page of a second of sound.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App, u64)) {
    page_of([1440.0, 900.0], name, test);
}

fn page_of(size: [f32; 2], name: &str, test: impl FnOnce(&mut Headless, &mut App, u64)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new(size, 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.audition.headless = true;
    let file = dir.0.join("door.wav");
    let pcm = (0..RATE as i32).map(|n| if n / 50 % 2 == 0 { 4000 } else { -4000 }).collect();
    std::fs::write(&file, Wave { channels: 1, rate: RATE, pcm }.to_wav()).unwrap();
    let id = app.mix_open(&file).unwrap();
    app.mix_finish(id).unwrap();
    app.frame.panes.edit("sound-edit").show(PROPERTIES, Place::Right);
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, id);
}

fn clips(app: &App, id: u64) -> Vec<Clip> {
    app.mixes.get(id).unwrap().project().tracks.iter().flat_map(|t| t.clips.clone()).collect()
}

/// A drag over the first clip's waveform from one part of its length to
/// another.
fn sweep(h: &mut Headless, app: &mut App, id: u64, from: f32, to: f32) {
    let ([left, top, right, foot], _) = h.scene.find(&format!("###sound-clip-{}", clips(app, id)[0].id)).unwrap();
    let y = top + (foot - top) * 0.7;
    let at = |part: f32| [left + (right - left) * part, y];
    for (part, down) in [(from, false), (from, true), ((from + to) * 0.5, true), (to, true), (to, true), (to, false)] {
        h.mouse(at(part), down);
        frames(h, app, 2);
    }
}

fn undo(h: &mut Headless, app: &mut App) {
    app.dispatch(Action::Undo);
    frames(h, app, 3);
}

#[test]
fn the_page_has_its_tools_its_tracks_and_its_pane() {
    page("sound-parts", |h, app, id| {
        for part in ["win:screen-sound", "win:pane-sound-edit-properties", "tools-sound>###sound-page-edit",
            "tools-sound>###sound-page-record", "tools-sound>###sound-page-game", "screen-sound>##sound-play",
            "win:pane-sound-edit-effects", "pane-sound-edit-properties>###sound-into"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        let clip = format!("screen-sound>###sound-clip-{}", clips(app, id)[0].id);
        assert!(h.scene.find(&clip).is_ok());
        assert!(has_keys(app));
    });
}

#[test]
fn a_blank_track_name_keeps_the_saved_name_and_the_field() {
    page("sound-track-rename", |h, app, id| {
        let name = |app: &App| app.mixes.get(id).unwrap().project().tracks[0].name.clone();
        let saved = name(app);
        press(h, app, "pane-sound-edit-properties>##sound-track-name");
        key(h, app, Key::Home);
        h.hold(Key::ModShift, true);
        key(h, app, Key::End);
        h.hold(Key::ModShift, false);
        key(h, app, Key::Backspace);
        key(h, app, Key::Enter);
        assert_eq!(name(app), saved);

        h.step(app, &Step::Type("Quiet track".into())).unwrap();
        key(h, app, Key::Enter);
        assert_eq!(name(app), "Quiet track");
    });
}

#[test]
fn a_new_sound_asks_for_one() {
    page("sound-new", |h, app, _| {
        app.dispatch(act(MixAction::New));
        frames(h, app, 3);
        for id in ["sound-import", "sound-library", "sound-mic", "sound-voice"] {
            assert!(h.scene.find(&format!("screen-sound>###{id}")).is_ok(), "{id}");
        }
        assert!(h.scene.find("win:pane-sound-edit-takes").is_ok());
        assert!(h.scene.find("pane-sound-edit-properties>###sound-whole-even").is_ok(), "its place and its finish can be set first");
    });
}

#[test]
fn a_drag_over_the_waveform_picks_a_stretch_and_delete_closes_the_gap() {
    page("sound-sweep", |h, app, id| {
        sweep(h, app, id, 0.25, 0.75);
        let picked = app.mixes.get(id).unwrap().stretch.clone().expect("a stretch is picked");
        let near = |at: u64, part: f32| (at as f32 / RATE as f32 - part).abs() < 0.01;
        assert!(near(picked.from, 0.25) && near(picked.to, 0.75), "{picked:?}");
        key(h, app, Key::Delete);
        let left: Vec<(u64, u64)> = clips(app, id).iter().map(|c| (c.at, c.len)).collect();
        assert_eq!(left, [(0, picked.from), (picked.from, u64::from(RATE) - picked.to)]);
        undo(h, app);
        assert_eq!(clips(app, id).len(), 1, "one step of Undo");
    });
}

#[test]
fn every_key_is_a_change_on_what_is_picked() {
    page("sound-keys", |h, app, id| {
        sweep(h, app, id, 0.25, 0.75);
        key(h, app, Key::UpArrow);
        assert_eq!(clips(app, id).iter().map(|c| c.gain_db).collect::<Vec<_>>(), [0.0, 1.0, 0.0]);
        undo(h, app);
        key(h, app, Key::Escape);
        assert!(app.mixes.get(id).unwrap().stretch.is_none());
        key(h, app, Key::LeftBracket);
        assert_eq!(clips(app, id)[0].fade_in.len, u64::from(RATE), "with nothing picked it is on all of it");
        undo(h, app);
        key(h, app, Key::R);
        assert!(clips(app, id)[0].effects.reversed());
        undo(h, app);
        key(h, app, Key::M);
        assert!(app.mixes.get(id).unwrap().project().tracks[0].mute);
        undo(h, app);
        key(h, app, Key::T);
        assert_eq!(app.mixes.get(id).unwrap().project().tracks.len(), 2);
        undo(h, app);
        key(h, app, Key::L);
        assert!(app.mixes.get(id).unwrap().repeat);
        assert!(!app.mixes.get(id).unwrap().is_changed(), "Repeat is not of the sound");
    });
}

#[test]
fn a_volume_point_is_made_dragged_and_deleted_on_the_waveform() {
    page("sound-line", |h, app, id| {
        let points = |app: &App| clips(app, id)[0].volume.points().to_vec();
        key(h, app, Key::V);
        let ([left, top, right, foot], _) = h.scene.find(&format!("###sound-clip-{}", clips(app, id)[0].id)).unwrap();
        // Where the line is with no change: four fifths up what is under the
        // clip's name, which is as tall as the track leaves it.
        let room = foot - top - 20.0;
        let on = [(left + right) * 0.5, top + 17.0 + room * 0.2];
        let mouse = |h: &mut Headless, app: &mut App, down: bool, by: f32| {
            h.mouse([on[0], on[1] + by], down);
            frames(h, app, 3);
        };
        mouse(h, app, false, 0.0);
        mouse(h, app, true, 0.0);
        let made = points(app);
        assert!(made.len() == 1 && made[0].db == 0.0, "a press on the line adds a point and changes nothing: {made:?}");
        assert!(app.mixes.get(id).unwrap().stretch.is_none());
        mouse(h, app, true, room * 0.25);
        mouse(h, app, true, room * 0.5);
        mouse(h, app, false, room * 0.5);
        let low = points(app);
        assert!(low.len() == 1 && (-32.0..-28.0).contains(&low[0].db), "half the track down: {low:?}");
        assert_eq!(app.mixes.get(id).unwrap().steps().collect::<Vec<_>>(), ["Volume line"], "one step of Undo");
        key(h, app, Key::UpArrow);
        assert!(points(app)[0].db > low[0].db, "the arrows move the point");
        assert_eq!(clips(app, id)[0].gain_db, 0.0, "and not the clip's own volume");
        key(h, app, Key::Delete);
        assert_eq!((points(app).len(), clips(app, id).len()), (0, 1), "the point goes and the sound stays");
    });
}

#[test]
fn a_volume_point_goes_at_the_playhead_with_a_key_and_is_set_at_the_right() {
    page("sound-line-key", |h, app, id| {
        app.mix_seek(id, 1000, false).unwrap();
        key(h, app, Key::P);
        assert_eq!(clips(app, id)[0].volume.points().iter().map(|p| (p.at, p.db)).collect::<Vec<_>>(), [(1000, 0.0)]);
        for part in ["pane-sound-edit-properties>##sound-point-level", "pane-sound-edit-properties>##sound-point-at"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        // Now the track's own.
        key(h, app, Key::V);
        key(h, app, Key::P);
        let track = app.mixes.get(id).unwrap().project().tracks[0].volume.clone();
        assert_eq!(track.points().len(), 1);
        key(h, app, Key::V);
        assert!(h.scene.find("pane-sound-edit-properties>##sound-point-level").is_err(), "no line is on show");
    });
}

#[test]
fn a_track_shows_its_spectrogram_and_is_cut_on_it() {
    page("sound-spectrogram", |h, app, id| {
        let track = app.mixes.get(id).unwrap().project().tracks[0].id;
        let on = |app: &App| app.mixes.get(id).unwrap().look.spectrograms.contains(&track);
        press(h, app, &format!("screen-sound>###sound-track-{track}-view-2"));
        assert!(on(app), "the switch beside its name");
        for _ in 0..200 {
            frames(h, app, 1);
        }
        assert!(!app.mixes.get(id).unwrap().is_busy(), "worked out a few milliseconds a frame");
        sweep(h, app, id, 0.25, 0.75);
        key(h, app, Key::Delete);
        assert_eq!(clips(app, id).len(), 2, "a stretch of it is picked and cut the same");
        assert!(!app.mixes.get(id).unwrap().steps().any(|s| s != "Delete"), "how it is drawn is no step");
        key(h, app, Key::G);
        assert!(!on(app));
    });
}

#[test]
fn the_controls_beside_a_tracks_name_take_a_press() {
    page("sound-rail", |h, app, id| {
        let track = app.mixes.get(id).unwrap().project().tracks[0].id;
        let set = |app: &App| {
            let mix = app.mixes.get(id).unwrap();
            (mix.project().tracks[0].mute, mix.project().tracks[0].solo)
        };
        press(h, app, &format!("screen-sound>###sound-track-{track}-mute"));
        assert_eq!(set(app), (true, false));
        press(h, app, &format!("screen-sound>###sound-track-{track}-solo"));
        assert_eq!(set(app), (true, true));
    });
}

#[test]
fn the_part_that_goes_round_has_its_join_drawn_and_heard_with_a_key() {
    page("sound-round", |h, app, id| {
        assert!(h.scene.find("pane-sound-edit-properties>###sound-loop-hear").is_err(), "nothing goes round yet");
        key(h, app, Key::J);
        assert!(!app.mix_joining(id));
        app.mix_edit(id, Edit::Repeat(Some(Loop { from: 6400, to: 12_800 })), None).unwrap();
        app.mix_finish(id).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("pane-sound-edit-properties>###sound-loop-hear").is_ok());
        let parts = app.mixes.get_mut(id).unwrap().parts().unwrap();
        assert_eq!((parts.start.as_ref().map(Wave::frames), parts.body.frames()), (Some(6400), 6400));
        // Both ends are at the same place in the tone, 128 of its half waves
        // apart.
        assert!(!parts.join(5.0).clicks());
        key(h, app, Key::J);
        assert!(app.mix_joining(id));
        key(h, app, Key::J);
        assert!(!app.mix_joining(id));
    });
}

#[test]
fn record_wants_a_window_and_then_a_take_is_begun_and_ended_by_a_press() {
    page("sound-record", |h, app, id| {
        press(h, app, "tools-sound>###sound-record");
        assert!(app.mix_recorder(id).is_none(), "a script is no person");
        press(h, app, "tools-sound>###sound-page-record");
        assert!(app.mix_recorder(id).is_none(), "visiting Record keeps the microphone closed");
        let heard = crate::app::mixes::record_tests::on(app, id);
        frames(h, app, 3);
        press(h, app, "screen-sound>###record-take");
        assert!(app.mix_recorder(id).unwrap().is_taking());
        let count = app.mix_recorder(id).unwrap().count_in();
        let rate = crate::app::mixes::record_tests::RATE;
        {
            let mut heard = heard.lock().unwrap();
            heard.extend(std::iter::repeat_n(0.0, (count * f64::from(rate)).round() as usize));
            heard.extend([0.3; 4410]);
        }
        frames(h, app, 2);
        press(h, app, "screen-sound>###record-take");
        assert!(!app.mix_recorder(id).unwrap().is_taking());
        let clips = clips(app, id);
        assert_eq!(clips.iter().map(|c| (c.take, c.len)).collect::<Vec<_>>(), [(false, u64::from(RATE)), (true, 2205)]);
        key(h, app, Key::Escape);
        assert!(app.mix_recorder(id).is_none());
    });
}

#[test]
fn a_new_sound_is_offered_one_more_take_once_it_is_saved() {
    page_of([1440.0, 2600.0], "sound-takes", |h, app, id| {
        let take = "pane-sound-edit-properties>###sound-into-take";
        assert!(h.scene.find(take).is_err());
        assert_eq!(app.mixes.get(id).unwrap().package(), None, "it is of no package to start a level with");
        app.mix_save(id, None).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(take).is_ok());
        assert_eq!(app.mix_takes(id).count, 1);
        assert_eq!(app.mixes.get(id).unwrap().package(), Some("scratch"));
        assert!(h.scene.find("pane-sound-edit-properties>###sound-in-level").is_ok());

        // Its first take stays, and one that is added is taken out again.
        let out = "pane-sound-edit-properties>###sound-into-take-out";
        assert!(h.scene.find(out).is_err());
        let target = app.mixes.get(id).unwrap().project().target.clone().unwrap();
        app.mix_edit(id, Edit::Target(Some(Target { permutation: 1, ..target.clone() })), None).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(out).is_err(), "it is not saved yet");
        app.mix_save(id, None).unwrap();
        frames(h, app, 3);
        press(h, app, out);
        assert!(app.mixes.get(id).unwrap().project().target.is_none());
        app.mix_edit(id, Edit::Target(Some(target)), None).unwrap();
        assert_eq!(app.mix_takes(id).count, 1);
    });
}

#[test]
fn a_marked_loop_makes_a_new_looping_sound_with_a_tick() {
    // As tall as all of the pane.
    page_of([1440.0, 2600.0], "sound-new-loop", |h, app, id| {
        let (tick, track) = ("pane-sound-edit-properties>###sound-into-loops", "pane-sound-edit-properties>###sound-into-round");
        assert!(h.scene.find(tick).is_err(), "nothing goes round yet");
        app.mix_edit(id, Edit::Repeat(Some(Loop { from: 6400, to: 12_800 })), None).unwrap();
        // How it joins is drawn above the tick once it is worked out.
        app.mix_finish(id).unwrap();
        frames(h, app, 3);
        h.into_sight(app, "pane-sound-edit-properties", tick);
        press(h, app, tick);
        let last = app.log().last().map(|l| l.status.clone());
        assert!(app.mixes.get(id).unwrap().project().target.is_some(), "the tick names a new sound: {last:?}");
        let target = |app: &App| app.mixes.get(id).unwrap().project().target.clone().unwrap();
        assert_eq!((target(app).tag.as_str(), target(app).looping), (r"sounds\door", Some(Default::default())));
        assert!(h.scene.find(track).is_err(), "it has no track before it is saved");
        app.mix_save(id, None).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(track).is_ok());

        // A detail says how often it is heard, and is taken out once it is in.
        let detail = Target { looping: Some(Looping::detail(0)), ..target(app) };
        app.mix_edit(id, Edit::Target(Some(detail.clone())), None).unwrap();
        frames(h, app, 3);
        let out = "pane-sound-edit-properties>###sound-into-remove";
        for part in ["###sound-into-soonest", "###sound-into-latest", "###sound-into-when"] {
            assert!(h.scene.find(&format!("pane-sound-edit-properties>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find(out).is_err(), "nothing is saved there yet");
        app.mix_save(id, None).unwrap();
        frames(h, app, 3);
        press(h, app, out);
        assert!(app.mixes.get(id).unwrap().project().target.is_none());

        app.mix_edit(id, Edit::Target(Some(detail)), None).unwrap();
        app.mix_finish(id).unwrap();
        frames(h, app, 3);
        h.into_sight(app, "pane-sound-edit-properties", tick);
        press(h, app, tick);
        assert_eq!(target(app).looping, None);
    });
}

#[test]
fn a_change_that_asks_for_a_number_is_put_back_whole() {
    page("sound-ask", |h, app, id| {
        let evened = |app: &App| clips(app, id)[0].effects.slots.iter().any(|s| s.effect == Effect::NormalisePeak { dbfs: EVEN });
        press_tool(h, app, "###sound-change");
        press(h, app, "###menu-sound-even");
        assert!(evened(app), "evened out as the panel opens");
        press(h, app, "###sound-asked-back");
        assert!(!evened(app));
        assert!(h.scene.find("###sound-asked-back").is_err(), "and the panel is gone");
        press_tool(h, app, "###sound-change");
        press(h, app, "###menu-sound-even");
        press(h, app, "###sound-asked-keep");
        assert!(evened(app));
        undo(h, app);
        assert!(!evened(app), "one step of Undo");
    });
}

#[test]
fn an_effect_is_added_turned_off_and_taken_away_at_the_right() {
    page("sound-effects", |h, app, id| {
        let clip = clips(app, id)[0].id;
        app.mixes.get_mut(id).unwrap().picked = vec![clip];
        frames(h, app, 3);
        press(h, app, "pane-sound-edit-properties>###sound-fx-clip-add");
        press(h, app, "###menu-sound-fx-reverse");
        let slots = |app: &App| clips(app, id)[0].effects.slots.clone();
        assert_eq!(slots(app).iter().map(|s| (s.on, s.effect.clone())).collect::<Vec<_>>(), [(true, Effect::Reverse)]);
        press(h, app, "pane-sound-edit-properties>###sound-fx-clip-0-on");
        assert!(!slots(app)[0].on);
        press(h, app, "pane-sound-edit-properties>###sound-fx-clip-0-gone");
        assert!(slots(app).is_empty());
    });
}

#[test]
fn a_sound_too_loud_for_a_file_is_brought_down_from_the_status_bar() {
    page("sound-loud", |h, app, id| {
        app.mix_edit(id, Edit::Volume(24.0), None).unwrap();
        app.mix_finish(id).unwrap();
        frames(h, app, 3);
        let over = |app: &App| app.mixes.get(id).unwrap().level().map(|l| l.over);
        assert!(over(app).unwrap() > 0);
        press(h, app, "###sound-loud");
        app.mix_finish(id).unwrap();
        frames(h, app, 3);
        assert_eq!(over(app), Some(0));
    });
}

#[test]
fn a_distance_is_a_way_to_look_and_no_change() {
    page("sound-away", |h, app, id| {
        press(h, app, "pane-sound-edit-properties>##sound-away-press");
        h.step(app, &Step::Type("10".into())).unwrap();
        key(h, app, Key::Enter);
        let mix = app.mixes.get(id).unwrap();
        assert_eq!((mix.away, mix.is_changed()), (Some(10.0), false));
    });
}

#[test]
fn edit_copy_and_keyboard_cut_and_paste_share_the_app_clipboard() {
    use crate::app::interact::{Clip, ClipAction, Source};

    page("sound-clipboard", |h, app, id| {
        sweep(h, app, id, 0.25, 0.75);
        let picked = app.mixes.get(id).unwrap().stretch.clone().expect("a stretch");
        h.pick_menu_item(app, "copy", false);
        frames(h, app, 3);
        assert!(matches!(app.clip(), Some(Clip::Sound(_))));
        assert_eq!(clips(app, id).len(), 1);

        let command = |h: &mut Headless, app: &mut App, button| {
            h.hold(Key::ModCtrl, true);
            key(h, app, button);
            h.hold(Key::ModCtrl, false);
            frames(h, app, 2);
        };
        command(h, app, Key::X);
        assert!(matches!(app.clip(), Some(Clip::Sound(_))));
        let left: Vec<_> = clips(app, id).iter().map(|clip| (clip.at, clip.len)).collect();
        assert_eq!(left, [(0, picked.from), (picked.from, u64::from(RATE) - picked.to)]);
        command(h, app, Key::V);
        let pasted = clips(app, id);
        assert!(pasted.iter().any(|clip| clip.at == picked.from && clip.len == picked.to - picked.from));

        app.dispatch(Action::Clipboard(ClipAction::Copy(Source::Text("from another page".into()))));
        frames(h, app, 2);
        command(h, app, Key::V);
        assert_eq!(clips(app, id), pasted);
        assert!(matches!(app.clip(), Some(Clip::Text(_))));
    });
}

#[test]
fn one_escape_lowers_the_ring_and_clears_the_sound_selection() {
    page("sound-escape-ring", |h, app, id| {
        sweep(h, app, id, 0.25, 0.75);
        key(h, app, Key::Tab);
        assert!(crate::ui::kit::keys::steering());
        assert!(app.mixes.get(id).unwrap().stretch.is_some());
        key(h, app, Key::Escape);
        assert!(!crate::ui::kit::keys::steering());
        assert!(app.mixes.get(id).unwrap().stretch.is_none());
    });
}

fn disc_page(bytes: Vec<u8>, tag: &str, check: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("sound-page");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir.0, bytes, tags::registry::Registry::builtin());
    app.audition.headless = true;
    app.frame.world_beside = Some(false);
    app.dispatch(Action::OpenAsset { asset: format!("tag:{tag}"), map: None });
    // The test map's third tag is its only recording. Warm the same
    // reader as sound.read so that frames do not race the worker.
    app.sound_rows(scenario_edit::fixture::id(2)).unwrap();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 5);
    check(&mut h, &mut app);
}

#[test]
fn fading_a_disc_take_keeps_its_destination_and_undo() {
    disc_page(crate::api::sound::tests::sound_map(), r"snd!:objects\test\blaster", |h, app| {
        for part in ["###sound-wave-clip-1", "##sound-perm-0-0", "###sound-replace", "##sound-play", "##sound-perm-play-0-0", "###sound-tree-root", "###sound-pick-0-0"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        press(h, app, "tools-sound>###sound-rise");
        let id = front(app).expect("the editable sound");
        let target = app.mixes.get(id).unwrap().project().target.as_ref().unwrap();
        assert_eq!(target.tag, r"objects\test\blaster");
        assert_eq!((target.range, target.permutation), (0, 0));
        assert_eq!(clips(app, id)[0].fade_in.len, 38_400);
        undo(h, app);
        assert_eq!(clips(app, id)[0].fade_in.len, 0);
        assert!(h.scene.find("###sound-clip-").is_ok());
    });
}

#[test]
fn cutting_a_stretch_of_a_disc_wave_opens_one_undoable_edit() {
    disc_page(crate::api::sound::tests::sound_map(), r"snd!:objects\test\blaster", |h, app| {
        let ([x, y, right, bottom], _) = h.scene.find("###sound-wave-clip-1").unwrap();
        for (f, down) in [(0.25, false), (0.25, true), (0.5, true), (0.75, true), (0.75, false)] {
            h.mouse([x + f * (right - x), y + 0.6 * (bottom - y)], down);
            frames(h, app, 2);
        }
        press(h, app, "tools-sound>##sound-cut");
        let id = front(app).expect("a stretch was cut on tracks");
        let end = app.mixes.get(id).unwrap().end();
        assert!((18_000..20_400).contains(&end), "{end} frames after cutting the middle half");
        undo(h, app);
        assert_eq!(app.mixes.get(id).unwrap().end(), 38_400);
    });
}

#[test]
fn two_pieces_using_one_recording_are_separate_on_the_clock() {
    use crate::api::lsnd::tests::{LSND, music_map};
    disc_page(music_map(), LSND, |h, app| {
        press(h, app, "###sound-loop-view-1");
        // The recording is read on a thread of its own.
        for _ in 0..600 {
            if h.scene.find("###sound-pieces-clip-2").is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            frames(h, app, 1);
        }
        assert!(h.scene.find("###sound-pieces-clip-1").is_ok());
        press(h, app, "###sound-pieces-clip-2");
        h.into_sight(app, "pane-sound-properties", "###sound-whole-loop");
        let there = h.account(app, "###sound-whole-loop");
        press(h, app, "###sound-whole-loop");
        let id = front(app).unwrap_or_else(|| panic!("the loop did not open on tracks. Before the press {there}\nafter it {}", h.account(app, "###sound-whole-loop")));
        let mix = app.mixes.get(id).unwrap();
        assert_eq!(mix.project().target.as_ref().unwrap().looping, Some(Looping::track(0, false)));
        assert!(mix.project().loop_points.is_some());
    });
}

#[test]
fn a_dialogue_uses_assigned_lines_even_after_an_empty_slot() {
    use scenario_edit::fixture::{INDEX, META, META_FILE, id, put};
    let mut map = crate::api::lsnd::tests::music_map();
    let group = map::FourCC(*b"udlg").as_u32();
    put(&mut map, INDEX + 32 + 4 * 12, group);
    put(&mut map, INDEX + 32 + 5 * 12 + 4 * 16, group);
    let at = META_FILE + 0x1500;
    map[at..at + 0x100].fill(0);
    put(&mut map, at + 12, 2);
    put(&mut map, at + 16, META + 0x1540);
    put(&mut map, at + 0x4c, u32::MAX);
    put(&mut map, at + 0x58, map::FourCC(*b"snd!").as_u32());
    put(&mut map, at + 0x5c, id(2).0);
    disc_page(map, r"udlg:sound\music\test_loop", |h, app| {
        assert!(h.scene.find("###sound-line-0").is_ok());
        assert!(h.scene.find("###sound-line-1").is_err());
        assert!(h.scene.find("###sound-wave-clip-1").is_ok());
        assert!(h.scene.find("##sound-perm-0-0").is_ok());
        // The bar has no room for it: it is under the arrow.
        press(h, app, "tools-sound>##sound-disc-more");
        press(h, app, "###sound-tracks");
        let mix = app.mixes.get(front(app).unwrap()).unwrap();
        assert_eq!(mix.project().target.as_ref().unwrap().tag, r"objects\test\blaster");
    });
}

/// Exercise actual disc maps through Studio's tag entry points, including
/// the executable tables for the menu music and shared dialogue resources.
#[test]
#[ignore = "requires H2_DISC or disc/halo2.iso"]
fn retail_sound_music_and_dialogue_open_on_recordings() {
    use serde_json::json;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let disc = std::env::var_os("H2_DISC").map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    let dir = Temp::new("sound-disc");
    let mut app = App::new();
    app.session.build_scenes = false;
    app.set_data_root(dir.0.join("data"));
    app.audition.headless = true;
    app.dispatch(Action::OpenSource(disc));
    app.frame.world_beside = Some(false);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut api = crate::api::Api::new();
    api.call(&mut app, "shell.open", json!({"map":"05a_deltaapproach"})).unwrap();
    let all = api.call(&mut app, "tag.list", json!({"group":"udlg"})).unwrap();
    assert!(all["total"].as_u64().unwrap() > 0);
    let lines = app.shown_tags().tags().iter().find(|t| {
        t.group.0 == *b"udlg" && !matches!(t.access, crate::app::tag_doc::Access::None(_))
            && disc::recorded_lines(app.shown_tags(), t.id) > 0
    }).expect("a character with recordings").id;
    api.call(&mut app, "tag.open", json!({"tag":lines.0,"tab":"lines"})).unwrap();
    let check = |h: &mut Headless, app: &mut App, wave: &str, other: &str| {
        for _ in 0..600 {
            frames(h, app, 1);
            if h.scene.find(wave).is_ok() && h.scene.find(other).is_ok() && h.scene.find("###sound-replace").is_ok() {
                return;
            }
        }
        panic!("missing {wave}, {other} or the take controls on {:?}", app.front_doc());
    };
    check(&mut h, &mut app, "###sound-wave-clip-1", "###sound-line-0");
    let sound = r"snd!:sound\dialog\levels\05_deltatemple\cinematics\x05_0110_mir";
    api.call(&mut app, "tag.open", json!({"tag":sound,"tab":"wave"})).unwrap();
    let info = api.call(&mut app, "sound.read", json!({"tag":sound})).unwrap();
    assert!(info["selected"]["frames"].as_u64().unwrap() > 0);
    check(&mut h, &mut app, "###sound-wave-clip-1", "##sound-perm-0-0");
    api.call(&mut app, "shell.open", json!({"map":"mainmenu"})).unwrap();
    let music = r"lsnd:sound\ui\main_menu_music\main_menu_music";
    api.call(&mut app, "tag.open", json!({"tag":music,"tab":"music"})).unwrap();
    frames(&mut h, &mut app, 5);
    press(&mut h, &mut app, "###sound-loop-view-1");
    check(&mut h, &mut app, "###sound-pieces-clip-1", "##music-mute-2");
}
