//! Takes from invented blocks (no device, no game data).
use super::*;

fn setup() -> (Project, Pool, u64) {
    let mut project = Project::new(8_000);
    let track = project.add_track("voice");
    (project, Pool::new(), track)
}

#[test]
fn blocks_of_any_length_make_one_clip_where_it_began() {
    let (mut project, mut pool, track) = setup();
    let mut take = Take::start(2, 8_000).unwrap();
    assert_eq!(take.append(&[0.5, -0.25, 0.125]), 0.5);
    // Half a frame is not counted until the rest of it comes.
    assert_eq!(take.frames(), 1);
    assert_eq!(take.append_i16(&[-32768]), 1.0);
    assert_eq!(take.append(&[f32::NAN, 0.0]), 0.0);
    assert_eq!(take.frames(), 3);
    let done = take
        .finish(
            &mut project,
            &mut pool,
            (track, 500),
            "take 1",
            "takes/1.wav",
        )
        .unwrap();
    assert_eq!(done.wave.pcm, [16384, -8192, 4096, -32768, 0, 0]);
    let clip = project.clip(done.clip).unwrap();
    assert_eq!((clip.at, clip.len, clip.take), (500, 3, true));
    assert_eq!(pool.get("take 1").unwrap().frame(1), [0.125, -1.0]);
    project.check().unwrap();
}

#[test]
fn what_the_device_heard_late_is_left_out() {
    let mut take = Take::start(1, 8_000).unwrap();
    take.append(&[0.1; 7]);
    take.late(1.0).unwrap();
    assert_eq!(take.frames(), 0);
    take.append(&[0.2; 3]);
    assert_eq!(take.samples(), [0.2; 2]);
    assert!(take.late(-1.0).is_err() && take.late(f64::NAN).is_err());
}

#[test]
fn a_new_take_mutes_the_ones_under_it_and_another_can_be_chosen() {
    let (mut project, mut pool, track) = setup();
    let mut ids = Vec::new();
    for (name, at) in [("1", 0), ("2", 50), ("3", 500)] {
        let mut take = Take::start(1, 8_000).unwrap();
        take.append(&[0.5; 100]);
        ids.push(
            take.finish(&mut project, &mut pool, (track, at), name, name)
                .unwrap()
                .clip,
        );
    }
    let mutes = |p: &Project| {
        ids.iter()
            .map(|&id| p.clip(id).unwrap().mute)
            .collect::<Vec<_>>()
    };
    assert_eq!(mutes(&project), [true, false, false]);
    project.choose_take(ids[0]).unwrap();
    assert_eq!(mutes(&project), [false, true, false]);
}

#[test]
fn an_empty_take_and_a_track_that_is_gone_are_refused() {
    let (mut project, mut pool, track) = setup();
    assert!(Take::start(3, 8_000).is_err());
    assert!(Take::start(1, 0).is_err());
    let mut take = Take::start(1, 8_000).unwrap();
    let mut end = |take: &Take, track| take.finish(&mut project, &mut pool, (track, 0), "a", "a");
    assert!(end(&take, track).is_err());
    take.append(&[0.5]);
    assert!(end(&take, 99).is_err());
    assert!(project.sources.is_empty());
}
