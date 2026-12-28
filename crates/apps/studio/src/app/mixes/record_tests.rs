//! Recording with an invented microphone: what it hears is what a test puts
//! in it. None of these opens a device.
use std::sync::Mutex;

use super::super::{Edit, MixAction};
use super::*;

/// The rate it hears at, a new sound's own.
pub(crate) const RATE: u32 = 44_100;

type Heard = Arc<Mutex<Vec<f32>>>;

struct Invented(Heard);

impl Ear for Invented {
    fn format(&self) -> Option<Result<(u32, usize), String>> {
        Some(Ok((RATE, 1)))
    }

    fn heard(&mut self) -> Vec<f32> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    fn late_ms(&self) -> f64 {
        0.0
    }

    fn lost(&self) -> Option<String> {
        None
    }
}

/// Turns one on for sound `id`, as a press of Record does: put in what it is
/// to hear.
pub(crate) fn on(app: &mut App, id: u64) -> Heard {
    let heard = Heard::default();
    app.mix_play_along(false);
    app.mix_hears(id, Box::new(Invented(heard.clone())));
    heard
}

fn new() -> (App, u64) {
    let mut app = App::new();
    app.audition.headless = true;
    app.run_mix(MixAction::New);
    let id = app.front_mix().unwrap();
    (app, id)
}

/// A take of `count` samples at `at`: its clip.
fn take(app: &mut App, heard: &Heard, id: u64, at: u64, count: usize) -> u64 {
    app.mix_take_begin(id, Some(at), None).unwrap();
    // No two takes are the same sound.
    let loud = 0.25 + count as f32 * 1e-5;
    heard.lock().unwrap().extend((0..count).map(|n| if n % 2 == 0 { loud } else { -loud }));
    app.mix_take_end().unwrap().unwrap()
}

#[test]
fn no_take_begins_until_a_person_has_turned_the_microphone_on() {
    let (mut app, id) = new();
    assert_eq!(app.mix_take_begin(id, None, None).unwrap_err(), OFF);
    assert_eq!(app.mix_take_end(), Ok(None));
    on(&mut app, id);
    app.mix_take_begin(id, None, None).unwrap();
    assert!(app.mix_take_begin(id, None, None).unwrap_err().contains("already"));
    app.mix_deafen();
    assert_eq!(app.mix_take_begin(id, None, None).unwrap_err(), OFF);
}

#[test]
fn an_api_input_confirmation_cannot_open_another_input() {
    let (mut app, id) = new();
    let heard = on(&mut app, id);
    app.mixes.kept.inputs.push(Input { id: "another".into(), name: "Another".into() });
    assert!(app.mix_confirm_input(id, None).is_ok());
    assert!(app.mix_confirm_input(id, Some(0)).unwrap_err().contains("Only a person"));
    app.mix_take_begin(id, None, None).unwrap();
    heard.lock().unwrap().extend([0.25; 8000]);
    app.mix_take_cancel(id).unwrap();
    assert!(app.mix_recorder(id).is_some());
    assert!(!app.mix_recorder(id).unwrap().is_taking());
    assert_eq!(app.mixes.get(id).unwrap().steps().count(), 0);
}

#[test]
fn a_take_is_a_clip_where_it_began_and_the_next_one_over_it_is_heard_in_its_place() {
    let (mut app, id) = new();
    let heard = on(&mut app, id);
    // What was heard before it began is no part of it.
    heard.lock().unwrap().extend([1.0; 50]);
    let first = take(&mut app, &heard, id, 100, 4410);
    let second = take(&mut app, &heard, id, 200, 2000);
    let clips = |app: &App| app.mixes.get(id).unwrap().project().tracks.iter().map(|t| t.clips.iter().map(|c| (c.id, c.at, c.len, c.mute)).collect()).collect::<Vec<Vec<_>>>();
    assert_eq!(clips(&app), [vec![(first, 100, 4410, true), (second, 200, 2000, false)]]);
    let mix = app.mixes.get(id).unwrap();
    assert_eq!(mix.steps().collect::<Vec<_>>(), ["Record", "Record"]);
    assert_eq!((mix.head, mix.project().clip(second).unwrap().name.as_str()), (200, "Take 2"));
    app.mix_edit(id, Edit::UseTake(first), None).unwrap();
    assert_eq!(clips(&app), [vec![(first, 100, 4410, false), (second, 200, 2000, true)]]);
}

#[test]
fn a_take_over_another_sound_goes_on_a_track_of_its_own() {
    let (mut app, id) = new();
    let heard = on(&mut app, id);
    let first = take(&mut app, &heard, id, 0, 1000);
    let set = super::super::ClipSet { name: Some("Hum".into()), ..Default::default() };
    app.mix_edit(id, Edit::Clips { clips: vec![first], set }, None).unwrap();
    // As one that came from a file.
    app.mixes.get_mut(id).unwrap().step("Import", None, |p| p.clip_mut(first).map(|c| c.take = false)).unwrap();
    take(&mut app, &heard, id, 500, 1000);
    take(&mut app, &heard, id, 3000, 1001);
    let rows: Vec<Vec<u64>> = app.mixes.get(id).unwrap().project().tracks.iter().map(|t| t.clips.iter().map(|c| c.at).collect()).collect();
    assert_eq!(rows, [vec![0], vec![500, 3000]]);
}

#[test]
fn the_microphone_goes_off_when_another_tab_is_in_front_and_the_take_stays() {
    let (mut app, id) = new();
    let heard = on(&mut app, id);
    app.mix_take_begin(id, None, None).unwrap();
    heard.lock().unwrap().extend([0.5; 441]);
    app.poll_mixes();
    let r = app.mix_recorder(id).unwrap();
    assert!((r.loudest() - 0.5).abs() < 1e-6 && (r.seconds() - 0.01).abs() < 1e-9 && !r.is_deaf());
    assert_eq!(app.mix_head(id), 441);
    app.run_mix(MixAction::New);
    app.poll_mixes();
    assert!(app.mix_recorder(id).is_none());
    assert_eq!(app.mixes.get(id).unwrap().end(), 441);
}

#[test]
fn a_take_with_the_rest_playing_is_put_where_it_was_heard() {
    // Three looks, one of them out by a block.
    assert_eq!(middle(&[990.0, 1200.0, 995.0]), Some(995.0));
    assert_eq!(middle(&[]), None);
    let (mut app, id) = new();
    let mut place = |began: f64, loud: f32| {
        let mut take = Take::start(1, RATE).unwrap();
        take.append(&[loud; 1000]);
        let mix = app.mixes.get_mut(id).unwrap();
        let clip = mix.keep_take(take, 5000, Some(began), None, None).unwrap();
        let clip = mix.project().clip(clip).unwrap();
        (clip.at, clip.len)
    };
    // It was on its way before the sound was heard to begin, or after.
    assert_eq!(place(4900.0, 0.1), (5000, 900));
    assert_eq!(place(5100.0, 0.2), (5100, 1000));
}

#[test]
fn the_count_in_omits_its_samples_even_when_a_block_crosses_its_end() {
    let (mut app, id) = new();
    let options = TakeOptions { count_in: 0.01, ..TakeOptions::default() };
    assert_eq!(app.mix_take_begin_with(id, None, None, options).unwrap_err(), OFF);
    let heard = on(&mut app, id);
    app.mix_take_begin_with(id, Some(100), None, options).unwrap();
    heard.lock().unwrap().extend([0.95; 220]);
    app.poll_mixes();
    let r = app.mix_recorder(id).unwrap();
    assert!(r.count_in() > 0.0 && r.too_loud());
    {
        let mut block = heard.lock().unwrap();
        block.extend([0.95; 221]);
        block.extend([0.25; 441]);
    }
    app.poll_mixes();
    let r = app.mix_recorder(id).unwrap();
    assert_eq!(r.count_in(), 0.0);
    assert!(!r.too_loud());
    let new = app.mix_take_end().unwrap().unwrap();
    let mix = app.mixes.get(id).unwrap();
    let clip = mix.project().clip(new).unwrap();
    assert_eq!((clip.at, clip.len), (100, 441));
    assert_eq!(mix.waves[&clip.source].pcm, vec![8192; 441]);
}

#[test]
fn a_punch_stops_at_its_bound_preserves_either_side_and_is_one_undo() {
    let (mut app, id) = new();
    let heard = on(&mut app, id);
    let original = take(&mut app, &heard, id, 0, 1000);
    let track = app.mixes.get(id).unwrap().project().tracks[0].id;
    let options = TakeOptions { to: Some(600), ..TakeOptions::default() };
    app.mix_take_begin_with(id, Some(400), Some(track), options).unwrap();
    heard.lock().unwrap().extend([0.5; 441]);
    app.poll_mixes();
    let r = app.mix_recorder(id).unwrap();
    assert!(!r.is_taking());
    let new = r.last_clip().unwrap();
    let mix = app.mixes.get_mut(id).unwrap();
    let punch = mix.project().clip(new).unwrap();
    assert_eq!((punch.at, punch.len), (400, 200));
    let intervals: Vec<_> = mix.project().track(track).unwrap().clips.iter().filter(|c| c.id != new)
        .map(|c| (c.at, c.end(), c.mute)).collect();
    assert_eq!(intervals, [(0, 400, false), (400, 600, true), (600, 1000, false)]);
    assert_eq!(mix.undo_redo(true).as_deref(), Some("Punch in"));
    assert_eq!(mix.project().track(track).unwrap().clips.len(), 1);
    assert_eq!(mix.project().clip(original).unwrap().len, 1000);
}
