//! What the timeline's bars, keys and sounds become, over an invented
//! cinematic.
use ::workspace::cinematic::Ease;
use ::workspace::cinematic::timeline::{Camera, Sound, Stand};

use super::*;
use crate::app::cinematics::line;

/// Two shots that meet at 90, and a title over the second.
fn lake() -> Timeline {
    let mut line = Timeline::new();
    let shot = |point: &str| What::Camera(Camera::new(Stand::Point { point: point.into() }));
    let title = acts::title(&Document::new("Lake", "example"), &line, 100);
    line.apply(&[line::put(None, "wide", 0, 90, shot("a")), line::put(None, "low", 90, 60, shot("b")), title]).unwrap();
    line
}

fn sheet_of(line: &Timeline) -> Sheet {
    sheet::of_line(line, &Ask { open: &|_, _| true, object: &|_| true, curves: false })
}

fn clip_of(line: &Timeline, kind: Kind, n: usize) -> Clip {
    line::clips(line, kind)[n].clone()
}

#[test]
fn the_line_between_two_shots_moves_both_unless_what_is_after_goes_along() {
    let line = lake();
    let (a, b) = (clip_of(&line, Kind::Camera, 0), clip_of(&line, Kind::Camera, 1));
    let end = taken(&line, &a, 0, 100, false).unwrap();
    assert_eq!(trim(&end, 100), Change::Roll { left: a.id, right: b.id, to: 100 });
    let start = taken(&line, &b, 80, 150, false).unwrap();
    assert_eq!(trim(&start, 80), Change::Roll { left: a.id, right: b.id, to: 80 });
    let along = taken(&line, &a, 0, 100, true).unwrap();
    assert_eq!(trim(&along, 100), Change::Trim { clip: a.id, edge: Edge::End, to: 100, ripple: Ripple::All });
    // The last shot has nothing to meet, and a title meets nobody.
    let last = taken(&line, &b, 90, 170, false).unwrap();
    assert_eq!(trim(&last, 170), Change::Trim { clip: b.id, edge: Edge::End, to: 170, ripple: Ripple::Off });
    let t = clip_of(&line, Kind::Title, 0);
    let title = taken(&line, &t, t.at + 5, t.end(), false).unwrap();
    assert_eq!(trim(&title, t.at + 5), Change::Trim { clip: t.id, edge: Edge::Start, to: t.at + 5, ripple: Ripple::Off });
    assert!(taken(&line, &a, a.at, a.end(), false).is_none(), "neither end moved");
}

#[test]
fn a_wave_is_the_part_of_the_sound_the_bar_plays() {
    let heard = Heard { ticks: 60, wave: (0..60).map(|i| i as f32 / 60.0).collect(), reading: false };
    let mut line = Timeline::new();
    let sound = What::Sound(Sound::new(SoundSource::Tag { sound: "sound\\music".into(), looped: false }));
    let id = *line.apply(&[line::put(None, "music", 30, 120, sound)]).unwrap().last().unwrap();
    let mut clip = line.main.clip(id).unwrap().clone();
    let once = wave_of(&heard, &clip, false);
    assert_eq!(once.len(), 240);
    assert_eq!(once[0], 0.0);
    assert!((once[118] - 59.0 / 60.0).abs() < 1e-6, "{}", once[118]);
    assert!(once[120..].iter().all(|v| *v == 0.0), "it has ended");
    let round = wave_of(&heard, &clip, true);
    assert_eq!(round[..120], round[120..]);
    clip.from = 30.0;
    assert_eq!(wave_of(&heard, &clip, false)[0], 0.5, "it starts in the middle of the sound");
    assert!(wave_of(&Heard { ticks: 60, wave: Vec::new(), reading: false }, &clip, true).is_empty());
}

#[test]
fn keys_that_move_together_do_not_run_into_each_other() {
    let mut line = lake();
    let id = clip_of(&line, Kind::Camera, 0).id;
    line.apply(&[acts::lens(line.main.clip(id).unwrap(), 0, 60.0).unwrap()]).unwrap();
    let key = |at: u32, value: f64| Change::SetProp { clip: id, prop: "fov".into(), at, value: vec![value], key: true, ease: Some(Ease::Linear) };
    line.apply(&[key(10, 60.0), key(20, 40.0), key(30, 50.0)]).unwrap();
    let sheet = sheet_of(&line);
    let ids: Vec<(u32, u32)> = sheet.keys.iter().filter(|(_, k)| k.clip == id && k.prop == "fov").map(|(n, k)| (*n, k.at)).collect();
    let mut by_time = ids.clone();
    by_time.sort_by_key(|(_, at)| *at);
    assert_eq!(by_time.iter().map(|(_, at)| *at).collect::<Vec<_>>(), [10, 20, 30]);
    // Ten later each: the last goes first.
    let keys: Vec<kit::Key> = by_time.iter().map(|(n, at)| kit::Key { id: *n, at: secs(at + 10), value: None }).collect();
    let changes = keys_moved(&line, &sheet, &keys);
    let from: Vec<u32> = changes.iter().map(|c| if let Change::MoveKey { from, .. } = c { *from } else { panic!("{c:?}") }).collect();
    assert_eq!(from, [30, 20, 10]);
    line.apply(&changes).unwrap();
    let c = line.main.clip(id).unwrap();
    let (_, fov) = c.what.props().into_iter().find(|(p, _)| *p == "fov").unwrap();
    assert_eq!(fov.times(), [20.0, 30.0, 40.0]);
    assert_eq!(fov.value(30.0), [40.0]);
}

#[test]
fn a_bar_a_key_and_a_row_pick_what_they_are_of() {
    let line = lake();
    let sheet = sheet_of(&line);
    let shot = clip_of(&line, Kind::Camera, 0);
    assert_eq!(pick_of(&sheet, Item::Clip(shot.id as u32)), Some(Pick::Clip(shot.id)));
    let track = line.main.track_of(shot.id).unwrap().id;
    assert_eq!(pick_of(&sheet, Item::Track(track as u32)), Some(Pick::Track(track)));
    assert_eq!(item_of(Pick::Track(track)), Some(Item::Track(track as u32)));
    assert_eq!(item_of(Pick::Clip(shot.id)), Some(Item::Clip(shot.id as u32)));
    assert_eq!(item_of(Pick::Point(0)), None);
    // A row to drop on, for what it does not have yet, is nothing to pick.
    let missing = sheet.on.iter().find(|(_, on)| matches!(on, On::Missing(_))).map(|(id, _)| *id);
    if let Some(id) = missing {
        assert_eq!(pick_of(&sheet, Item::Track(id)), None);
    }
}
