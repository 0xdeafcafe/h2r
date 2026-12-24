use super::*;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

struct Probe {
    owner: thread::ThreadId,
    log: Sender<u32>,
    gate: Receiver<()>,
    tick: u32,
}

impl TableHost for Probe {
    fn event(&mut self, e: &TableEvent) {
        assert_ne!(thread::current().id(), self.owner);
        self.log.send(e.handle().raw()).unwrap();
    }
    fn playback(&mut self, _: Handle, fx: &PlaybackFx) {
        self.log.send(fx.seed).unwrap();
    }
    fn environment(&mut self, env: [u32; 12]) {
        self.log.send(env[0]).unwrap();
    }
    fn prefetch(&mut self, tag: TagIndex, _: i8, _: i8) {
        self.log.send(tag.0).unwrap();
    }
    fn frame(&mut self, scene: &Scene) {
        self.tick = scene.tick;
        self.log.send(scene.tick).unwrap();
        if self.tick == 5 {
            self.gate.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }
    fn clear(&mut self) {
        self.tick = 0;
        self.log.send(0).unwrap();
    }
    fn counters(&self) -> Vec<(&'static str, u64)> {
        vec![("tick", u64::from(self.tick))]
    }
}

fn probe() -> (Playback, Receiver<u32>, Sender<()>) {
    let (log, rx) = mpsc::channel();
    let (tx, gate) = mpsc::channel();
    let host = Probe { owner: thread::current().id(), log, gate, tick: 0 };
    (Playback::spawn(host, |_, _| {}).unwrap(), rx, tx)
}

#[test]
fn a_busy_player_accepts_the_next_frame_and_clear_joins_prior_work() {
    let (mut player, log, gate) = probe();
    let handle = Handle::from_raw(2);
    player.prefetch(TagIndex(1), 0, 0);
    player.event(&TableEvent::Stopped { handle, fade_ticks: 1, tick: 5 });
    player.playback(handle, &PlaybackFx { seed: 3, ..Default::default() });
    player.environment([4; 12]);
    player.submit(Scene { tick: 5, ..Scene::default() });
    for expected in 1..=5 {
        assert_eq!(log.recv_timeout(Duration::from_secs(5)).unwrap(), expected);
    }
    // The first frame cannot finish until this thread releases it.
    player.submit(Scene { tick: 6, ..Scene::default() });
    gate.send(()).unwrap();
    assert_eq!(player.counters(), [("tick", 6)]);
    player.environment([7; 12]); // Unsubmitted state belongs to the old map.
    player.clear();
    assert_eq!(log.try_iter().collect::<Vec<_>>(), [6, 0]);
    assert_eq!(player.counters(), [("tick", 0)]);
    player.submit(Scene { tick: 8, ..Scene::default() });
    drop(player);
    assert_eq!(log.into_iter().collect::<Vec<_>>(), [8]);
}

#[test]
fn each_frame_selects_the_map_then_applies_only_its_own_updates() {
    let (log, rx) = mpsc::channel();
    let (_tx, gate) = mpsc::channel();
    let host = Probe { owner: thread::current().id(), log, gate, tick: 0 };
    let mut player = Playback::spawn(host, |host, _| host.log.send(100).unwrap()).unwrap();
    let handle = Handle::from_raw(7);
    player.event(&TableEvent::Stopped { handle, fade_ticks: 1, tick: 1 });
    player.frame(&Scene { tick: 1, ..Scene::default() });
    player.frame(&Scene { tick: 2, ..Scene::default() });
    // A request returns only after both frames have run.
    player.counters();
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [100, 7, 1, 100, 2]);
}

#[test]
fn only_one_frame_waits_behind_a_busy_player() {
    let (mut player, log, gate) = probe();
    player.submit(Scene { tick: 5, ..Scene::default() });
    assert_eq!(log.recv_timeout(Duration::from_secs(5)).unwrap(), 5);
    player.submit(Scene { tick: 6, ..Scene::default() });
    thread::scope(|s| {
        let (done, sent) = mpsc::channel();
        let player = &mut player;
        s.spawn(move || {
            player.submit(Scene { tick: 7, ..Scene::default() });
            done.send(()).unwrap();
        });
        assert!(sent.recv_timeout(Duration::from_millis(100)).is_err(), "the queue is full");
        gate.send(()).unwrap();
        sent.recv_timeout(Duration::from_secs(5)).expect("room made");
    });
    player.counters();
    assert_eq!(log.try_iter().collect::<Vec<_>>(), [6, 7]);
}
