//! The picture over an invented ring: the test writes the frames the game
//! would, into a file of its own, and a second mapping reads them.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};

use super::*;

struct Fake {
    path: PathBuf,
    game: Ring,
}

impl Fake {
    fn new(tag: &str) -> Fake {
        let path = std::env::temp_dir().join(format!("h2s-picture-{tag}-{}.ring", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Fake {
            game: Ring::create(&path, (8, 8)).unwrap(),
            path,
        }
    }

    fn opened(&self) -> Opened {
        Opened {
            id: 1,
            transport: Transport::Ring,
            path: Some(self.path.clone()),
            size: [8, 8],
            format: "rgba8".into(),
            fps: 60,
        }
    }

    fn picture(&self, now: Instant) -> Picture {
        Picture::with_ring(Ring::open(&self.path).unwrap(), self.opened(), now)
    }

    /// Frame `n`, 4x2 pixels of the value `n`, taken at tick `10 * n`.
    fn publish(&self, n: u64) {
        self.game.publish(
            SlotMeta {
                camera: Some(agent_proto::picture::PictureCamera {
                    position: [n as f32, 0.0, 0.0], forward: [1.0, 0.0, 0.0],
                    up: [0.0, 0.0, 1.0], fov: 1.0, near: 0.1, far: 100.0,
                }),
                frame: n,
                tick: Some(10 * n),
                present: 100 + n,
                time_us: n * 16_000,
                width: 4,
                height: 2,
            },
            &[n as u8; 4 * 2 * 4],
        );
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[test]
fn a_frame_is_taken_once_with_its_stamp() {
    let fake = Fake::new("once");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    assert!(!picture.poll(t0), "nothing is published yet");
    assert_eq!(picture.state(t0), State::Open);
    fake.publish(1);
    assert!(picture.poll(t0));
    let frame = picture.frame().unwrap();
    assert_eq!((frame.width, frame.height), (4, 2));
    assert_eq!(frame.rgba, vec![1u8; 32]);
    assert_eq!((frame.number, frame.tick, frame.present), (1, Some(10), 101));
    assert_eq!(frame.camera.unwrap().position[0], 1.0);
    assert_eq!(frame.rev, 1);
    assert!(!picture.poll(t0), "the same frame is not taken again");
    fake.publish(2);
    assert!(picture.poll(t0));
    assert_eq!(picture.frame().unwrap().rgba, vec![2u8; 32]);
    assert_eq!(picture.frame().unwrap().rev, 2);
    assert_eq!(picture.frame().unwrap().camera.unwrap().position[0], 2.0);
    assert_eq!(picture.stats(t0).frames, 2);
    assert_eq!(picture.stats(t0).dropped, 0);
}

#[test]
fn frames_published_between_polls_count_as_dropped() {
    let fake = Fake::new("dropped");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    fake.publish(1);
    assert!(picture.poll(t0));
    fake.publish(2);
    fake.publish(3);
    fake.publish(4);
    assert!(picture.poll(t0));
    // The newest is shown; the two between were never taken.
    assert_eq!(picture.frame().unwrap().number, 4);
    let stats = picture.stats(t0);
    assert_eq!((stats.frames, stats.dropped), (2, 2));
    assert_eq!(stats.tick, Some(40));
}

#[test]
fn a_stalled_ring_shows_its_age() {
    let fake = Fake::new("stalled");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    // No frame at all since the ring opened.
    assert_eq!(picture.state(t0 + Duration::from_secs(1)), State::Open);
    assert_eq!(picture.state(t0 + Duration::from_secs(3)), State::Stalled);
    fake.publish(1);
    let t1 = t0 + Duration::from_secs(4);
    assert!(picture.poll(t1));
    assert_eq!(picture.state(t1), State::Open);
    let later = t1 + Duration::from_millis(2500);
    let stats = picture.stats(later);
    assert_eq!(stats.state, State::Stalled);
    assert_eq!(stats.age, Some(Duration::from_millis(2500)));
    // The last frame stays to be shown, with its age.
    assert_eq!(picture.frame().unwrap().number, 1);
    // A new frame ends the stall.
    fake.publish(2);
    assert!(picture.poll(later));
    assert_eq!(picture.state(later), State::Open);
}

#[test]
fn the_rate_counts_the_last_second() {
    let fake = Fake::new("rate");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    for n in 1..=10 {
        fake.publish(n);
        assert!(picture.poll(t0 + Duration::from_millis(100 * n)));
    }
    let at = t0 + Duration::from_millis(1000);
    assert_eq!(picture.stats(at).fps, 10.0);
    // Half a second on, the frames of the first half second have aged out.
    let at = t0 + Duration::from_millis(1500);
    assert_eq!(picture.stats(at).fps, 6.0);
}

#[test]
fn a_closed_ring_is_closed_and_asks_for_a_new_picture() {
    let fake = Fake::new("closed");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    fake.publish(1);
    picture.poll(t0);
    assert!(!picture.dead());
    fake.game.mark_closed();
    assert_eq!(picture.state(t0), State::Closed);
    assert!(picture.dead());
    // What it showed last is still there to look at.
    assert_eq!(picture.frame().unwrap().number, 1);
}

#[test]
fn a_picture_that_could_not_open_says_why() {
    let picture = Picture::failed("no frames here");
    assert_eq!(picture.state(Instant::now()), State::Failed("no frames here".into()));
    assert!(picture.dead());
    assert_eq!(picture.stats(Instant::now()).state.name(), "failed");
    let tcp = Picture::open(Endpoint::Tcp("127.0.0.1:9".into()));
    assert!(matches!(tcp.state(Instant::now()), State::Failed(why) if why.contains("JPEG")));
}

#[test]
fn an_answer_that_is_not_a_ring_fails_the_picture() {
    let mut picture = Picture::empty(Shared {
        opened: Some(Opened {
            id: 1,
            transport: Transport::Ring,
            path: Some(std::env::temp_dir().join("h2s-picture-missing.ring")),
            size: [8, 8],
            format: "rgba8".into(),
            fps: 60,
        }),
        ..Shared::default()
    });
    let now = Instant::now();
    assert!(!picture.poll(now));
    assert!(matches!(picture.state(now), State::Failed(why) if why.contains("mapping")));
}

#[test]
fn a_refused_surface_asks_for_the_ring_and_a_refused_ring_ends() {
    assert_eq!(after_refusal(Transport::Surface), Some(Transport::Ring));
    assert_eq!(after_refusal(Transport::Ring), None);
}

/// A fake game's surface picture: the block and a pair of real shared
/// surfaces, each frame written on the CPU as the value of its number.
#[cfg(target_os = "macos")]
struct FakeSurfaces {
    path: PathBuf,
    block: agent_proto::picture_surface::SurfaceBlock,
    surfaces: [gfx::surface::SharedSurface; 3],
}

#[cfg(target_os = "macos")]
impl FakeSurfaces {
    fn new(tag: &str) -> FakeSurfaces {
        use agent_proto::picture_surface::{Pair, SurfaceBlock};
        let path = std::env::temp_dir().join(format!("h2s-surface-{tag}-{}.surf", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let block = SurfaceBlock::create(&path).unwrap();
        let surfaces = [(); 3].map(|_| gfx::surface::SharedSurface::create((4, 2)).unwrap());
        block.set_pair(Pair { generation: 1, ids: [surfaces[0].id(), surfaces[1].id(), surfaces[2].id()], size: (4, 2) });
        FakeSurfaces { path, block, surfaces }
    }

    fn picture(&self, now: Instant) -> Picture {
        let opened = Opened { id: 1, transport: Transport::Surface, path: Some(self.path.clone()), size: [0, 0], format: "rgba8".into(), fps: 240 };
        Picture::with_surfaces(agent_proto::picture_surface::SurfaceBlock::open(&self.path).unwrap(), opened, now)
    }

    /// Frame `n` into the free slot; `false` when the reader holds all.
    fn publish(&self, n: u64) -> bool {
        let Some(w) = self.block.begin_write() else { return false };
        self.surfaces[w.slot].write_rgba(&[n as u8; 4 * 2 * 4]).unwrap();
        self.block.publish(
            w,
            agent_proto::picture_surface::SurfaceMeta { camera: None, frame: n, generation: 1, tick: Some(10 * n), present: 100 + n, time_us: 0, width: 4, height: 2 },
        );
        true
    }
}

#[cfg(target_os = "macos")]
impl Drop for FakeSurfaces {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_surface_frame_is_drawn_from_its_held_slot() {
    let fake = FakeSurfaces::new("held");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    assert!(!picture.poll(t0), "nothing is published yet");
    assert!(fake.publish(1));
    assert!(picture.poll(t0));
    let frame = picture.frame().unwrap();
    assert_eq!((frame.width, frame.height, frame.number, frame.tick), (4, 2, 1, Some(10)));
    assert!(frame.rgba.is_empty(), "no pixels cross the CPU");
    let first = frame.surface.clone().unwrap();
    assert_eq!(fake.block.holds(first.slot), 1, "the shown slot is held");
    // The still reads the held surface.
    assert_eq!(picture.snapshot(t0).unwrap().rgba, vec![1u8; 32]);
    // The shown frame was never drawn (no GPU submission): a newer frame
    // gives its slot back at once, the game is never held up by it.
    assert!(fake.publish(2));
    assert!(picture.poll(t0));
    let second = picture.frame().unwrap().surface.clone().unwrap();
    assert_ne!(second.slot, first.slot);
    assert!(std::sync::Arc::ptr_eq(&first.pair, &second.pair), "one pair, opened once");
    assert_eq!(fake.block.holds(first.slot), 0, "an undrawn slot goes back at once");
    for n in 3..20 {
        assert!(fake.publish(n), "frame {n}: the game always has a free slot");
        assert!(picture.poll(t0));
    }
    let held: u64 = (0..3).map(|s| fake.block.holds(s)).sum();
    assert_eq!(held, 1, "only the shown slot is held");
    // A drawn slot waits for the GPU; the third surface keeps the game
    // writing meanwhile, and nothing else is held.
    assert!(picture.submitted().is_none(), "nothing waits yet");
    assert!(fake.publish(20));
    assert!(picture.poll(t0));
    let held: u64 = (0..3).map(|s| fake.block.holds(s)).sum();
    assert_eq!(held, 2, "the shown slot and the one the GPU finishes with");
    assert!(fake.publish(21), "a third slot is free");
    // The GPU is done with the drawn slot: its release frees it.
    assert!(picture.poll(t0));
    let (block, slots) = picture.submitted().expect("the drawn slot waits for the GPU");
    assert_eq!(slots.len(), 1);
    for slot in slots {
        block.release(slot);
    }
    let held: u64 = (0..3).map(|s| fake.block.holds(s)).sum();
    assert_eq!(held, 1, "only the shown slot");
    // A slot no submission released (headless) goes after a while.
    // (The submission above drew the shown slot, so the next frame sends
    // it to wait for the GPU.)
    assert!(fake.publish(22));
    assert!(picture.poll(t0));
    let held: u64 = (0..3).map(|s| fake.block.holds(s)).sum();
    assert_eq!(held, 2, "the drawn slot waits for a GPU that never reports");
    assert!(!picture.poll(t0 + Duration::from_secs(2)));
    let held: u64 = (0..3).map(|s| fake.block.holds(s)).sum();
    assert_eq!(held, 1);
    let stats = picture.stats(t0);
    assert_eq!((stats.transport, stats.fell_back), (Some(Transport::Surface), None));
    drop(picture);
    assert_eq!(fake.block.holds(0) + fake.block.holds(1) + fake.block.holds(2), 0, "a dropped picture lets go");
}

#[cfg(target_os = "macos")]
#[test]
fn surfaces_studio_cannot_open_fall_back_once_with_the_reason() {
    use agent_proto::picture_surface::Pair;
    let fake = FakeSurfaces::new("bogus");
    // The game names surfaces nobody can look up.
    fake.block.set_pair(Pair { generation: 2, ids: [u32::MAX, u32::MAX - 1, u32::MAX - 2], size: (4, 2) });
    let w = fake.block.begin_write().unwrap();
    fake.block.publish(
        w,
        agent_proto::picture_surface::SurfaceMeta { camera: None, frame: 1, generation: 2, tick: None, present: 1, time_us: 0, width: 4, height: 2 },
    );
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    assert!(!picture.poll(t0));
    let stats = picture.stats(t0);
    assert!(stats.fell_back.as_deref().is_some_and(|why| why.contains("IOSurfaceLookup")), "{stats:?}");
    assert_eq!(fake.block.holds(0) + fake.block.holds(1) + fake.block.holds(2), 0, "the taken slot is given back");
    // A panel that could not make the texture falls back the same way.
    let fake = FakeSurfaces::new("import");
    let mut picture = fake.picture(t0);
    assert!(fake.publish(1));
    assert!(picture.poll(t0));
    picture.import_failed("Metal made no texture");
    picture.import_failed("a second reason is not kept");
    assert!(!picture.poll(t0));
    assert_eq!(picture.stats(t0).fell_back.as_deref(), Some("Metal made no texture"));
    // The last surface frame stays on show, as pixels.
    assert_eq!(picture.frame().unwrap().rgba, vec![1u8; 32]);
}

#[test]
fn a_shown_picture_keeps_reading_every_turn_and_a_hidden_one_does_not() {
    let fake = Fake::new("pump");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    fake.publish(1);
    // Never shown: the pump leaves the frame to the game's idle skip.
    assert!(!picture.pump(t0));
    picture.show(t0);
    assert!(picture.pump(t0));
    // Every frame published while the pane is shown is read, with no
    // pane draw in between, until the pane stops saying it shows it.
    for n in 2..=5u64 {
        fake.publish(n);
        let t = t0 + Duration::from_millis(100 * (n - 1));
        picture.show(t);
        assert!(picture.pump(t), "frame {n} read");
    }
    assert_eq!(picture.stats(t0 + Duration::from_millis(400)).dropped, 0);
    fake.publish(6);
    assert!(!picture.pump(t0 + Duration::from_millis(400) + SHOWN_FOR * 2));
}

#[test]
fn the_stats_give_game_fps_read_fps_and_input_to_photon() {
    let fake = Fake::new("stats");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    for n in 1..=4u64 {
        fake.publish(n);
        assert!(picture.poll(t0 + Duration::from_millis(100 * n)));
    }
    // A camera sent after frame 4 was taken: frame 5 may predate it, 6 not.
    picture.note_input(t0 + Duration::from_millis(450));
    fake.publish(5);
    picture.poll(t0 + Duration::from_millis(480));
    assert_eq!(picture.stats(t0 + Duration::from_millis(480)).input_to_photon_ms, None);
    fake.publish(6);
    let now = t0 + Duration::from_millis(520);
    picture.poll(now);
    let s = picture.stats(now);
    assert_eq!(s.input_to_photon_ms.map(|m| m.round()), Some(70.0));
    assert!(s.game_fps > 0.0 && s.fps > 0.0, "{s:?}");
    // Input ends the rest at once; the tick standing still starts it.
    assert!(!picture.at_rest(now));
    assert!(picture.at_rest(now + REST_AFTER * 2));
    picture.note_input(now + REST_AFTER * 2);
    assert!(!picture.at_rest(now + REST_AFTER * 2));
}

#[test]
fn back_on_screen_the_rates_start_again_and_say_nothing_for_a_second() {
    let fake = Fake::new("resume");
    let t0 = Instant::now();
    let mut picture = fake.picture(t0);
    picture.show(t0);
    fake.publish(1);
    assert!(picture.pump(t0));
    assert!(picture.stats(t0).measuring, "less than a second of frames");
    // Shown every turn for over a second: the rates are whole.
    let mut settled = t0;
    while settled < t0 + Duration::from_millis(1100) {
        settled += Duration::from_millis(100);
        picture.show(settled);
    }
    assert!(!picture.stats(settled).measuring);
    // Hidden for a while: the game publishes frames nobody asked for.
    for n in 2..=60u64 {
        fake.publish(n);
    }
    let back = settled + SHOWN_FOR * 4;
    picture.show(back);
    assert!(picture.pump(back));
    let stats = picture.stats(back);
    assert_eq!((stats.dropped, stats.dropped_per_s), (0, 0), "frames published while hidden are not drops");
    assert!(stats.measuring);
    // A frame missed while shown still counts.
    fake.publish(62);
    picture.show(back);
    assert!(picture.pump(back));
    assert_eq!(picture.stats(back).dropped_per_s, 1);
}
