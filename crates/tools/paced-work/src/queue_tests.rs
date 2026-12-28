use super::*;
use crate::pace::Heat;

const GIB: u64 = 1 << 30;

fn s(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn work(key: &str, rank: u32, needs: &[&str]) -> Work {
    Work { key: key.into(), name: key.to_uppercase(), needs: needs.iter().map(|&n| n.to_owned()).collect(), rank, room: GIB, most: 0 }
}

fn quiet() -> Facts {
    Facts { cores: 10, memory: Some(40 * GIB), memory_total: Some(64 * GIB), ..Facts::default() }
}

fn started(start: Start) -> Option<Ticket> {
    if let Start::Go(ticket, _) = start { Some(ticket) } else { None }
}

fn order(queue: &Queue) -> Vec<String> {
    queue.rows().into_iter().map(|row| row.key).collect()
}

#[test]
fn work_goes_by_rank_and_after_what_it_needs() {
    let mut q = Queue::default();
    let pictures = q.put(work("pictures", 1, &["palettes"]));
    let palettes = q.put(work("palettes", 2, &["disc"]));
    let plans = q.put(work("plans", 3, &[]));
    let all = [pictures, palettes, plans];
    assert_eq!(started(q.start(&all, s(0))), Some(palettes), "the disc is not in the queue, so it is done");
    q.ended(palettes, s(1));
    assert_eq!(q.rows()[0].state, State::After("PALETTES".into()));
    q.over(palettes, Ok(()));
    assert_eq!(started(q.start(&all, s(1))), Some(pictures));
    q.ended(pictures, s(2));
    q.over(pictures, Err("no".into()));
    q.over(plans, Ok(()));
    assert_eq!(q.start(&all, s(2)), Start::Gone);
    assert!(!q.is_left() && q.line().is_empty());
}

/// Put first, a piece takes what it needs with it.
#[test]
fn what_is_put_first_takes_what_it_needs_along() {
    let mut q = Queue::default();
    for (key, rank, needs) in [("disc", 0, &[][..]), ("plans", 1, &[]), ("palettes", 2, &[]), ("pictures", 3, &["palettes"])] {
        q.put(work(key, rank, needs));
    }
    assert_eq!(order(&q), ["disc", "plans", "palettes", "pictures"]);
    q.want(&["plans"]);
    assert_eq!(order(&q), ["plans", "disc", "palettes", "pictures"]);
    q.put_first(Some("pictures")).unwrap();
    assert_eq!(order(&q), ["palettes", "pictures", "plans", "disc"]);
    assert!(q.rows()[1].first && !q.rows()[0].first);
    let pictures = q.ticket("pictures").unwrap();
    q.over(pictures, Ok(()));
    assert_eq!(order(&q), ["plans", "disc", "palettes", "pictures"], "done, it is in front no longer");
    assert_eq!(q.put_first(Some("pictures")), Err("PICTURES is done".into()));
    assert_eq!(q.put_first(Some("tea")), Err("no work is called tea".into()));
}

/// A thread that waits for what comes later lets the one before it go.
#[test]
fn a_thread_gives_way_to_one_that_waits_for_more_pressing_work() {
    let mut q = Queue::default();
    q.facts(quiet(), s(0));
    let (early, late) = (q.put(work("early", 1, &[])), q.put(work("late", 2, &[])));
    q.asks(&[early], true);
    assert_eq!(q.start(&[late], s(0)), Start::Wait(None));
    assert_eq!(started(q.start(&[early], s(0))), Some(early));
    q.asks(&[early], false);
    assert_eq!(q.start(&[late], s(0)), Start::Wait(None), "one worker, and it is taken");
    q.facts(quiet(), s(10));
    assert_eq!(started(q.start(&[late], s(10))), Some(late), "two by now");
}

/// Beside a person at work, three quarters of the time are rest.
#[test]
fn a_worker_rests_in_proportion_to_its_unit() {
    let mut q = Queue::default();
    let ticket = q.put(work("disc", 0, &[]));
    q.facts(Facts { touched: Some(s(1)), ..quiet() }, s(0));
    assert_eq!(started(q.start(&[ticket], s(0))), Some(ticket));
    q.ended(ticket, s(2));
    assert_eq!(q.start(&[ticket], s(2)), Start::Wait(Some(s(6))));
    assert_eq!(q.start(&[ticket], s(7)), Start::Wait(Some(s(1))));
    // A page opens that needs it: no more rest.
    q.want(&["disc"]);
    assert_eq!(started(q.start(&[ticket], s(7))), Some(ticket));
    q.ended(ticket, s(9));
    q.want(&[]);
    q.start(&[ticket], s(9));
    q.ended(ticket, s(500));
    assert_eq!(q.start(&[ticket], s(500)), Start::Wait(Some(REST)), "however long it took");
}

/// Any fact that changes holds the next unit back, and the one under way ends.
#[test]
fn it_backs_off_within_one_unit() {
    let mut q = Queue::default();
    let ticket = q.put(work("disc", 0, &[]));
    q.facts(quiet(), s(0));
    q.facts(quiet(), s(30));
    assert_eq!((0..9).filter(|_| started(q.start(&[ticket], s(30))).is_some()).count(), 7);
    for facts in [Facts { battery: true, ..quiet() }, Facts { heat: Heat::Hot, ..quiet() }, Facts { disk: Some(1), ..quiet() }] {
        q.facts(facts, s(31));
        q.ended(ticket, s(31));
        assert!(matches!(q.start(&[ticket], s(31)), Start::Wait(_)), "{facts:?}");
    }
    q.facts(quiet(), s(32));
    q.pause(true);
    q.decide(s(32));
    assert_eq!((q.line().as_str(), q.start(&[ticket], s(32))), ("Paused", Start::Wait(None)));
    q.pause(false);
    q.decide(s(33));
    assert_eq!(q.line(), "Speeding up: nothing else is using this Mac");
}

/// Units never take more memory together than there is room for.
#[test]
fn units_side_by_side_fit_the_memory() {
    let mut q = Queue::default();
    let ticket = q.put(Work { room: 3 * GIB, ..work("pieces", 0, &[]) });
    let free = |gib| Facts { memory: Some(gib * GIB), ..quiet() };
    q.facts(free(15), s(0));
    q.facts(free(15), s(60));
    assert_eq!((0..9).filter(|_| started(q.start(&[ticket], s(60))).is_some()).count(), 2, "7 GB over the 8 that are kept");
    q.ended(ticket, s(61));
    q.ended(ticket, s(61));
    q.facts(free(10), s(62));
    assert_eq!(q.start(&[ticket], s(62)), Start::Wait(None));
    assert_eq!(q.line(), "Waiting: this Mac has little memory free");
}

/// With no word of the machine nothing waits: tests and runs with no window.
#[test]
fn with_no_facts_nothing_is_held_back() {
    let mut q = Queue::default();
    let ticket = q.put(work("disc", 0, &[]));
    q.decide(s(0));
    assert!(started(q.start(&[ticket], s(0))).is_some());
    q.pause(true);
    q.decide(s(0));
    assert_eq!(q.start(&[ticket], s(0)), Start::Wait(None));
}

/// Work put again is another piece: what the old one says is not heard.
#[test]
fn a_piece_put_again_starts_over() {
    let mut q = Queue::default();
    let old = q.put(work("index", 0, &[]));
    q.told(old, 3, 9);
    q.now_at(old, "Lockout");
    let new = q.put(work("index", 0, &[]));
    q.told(old, 4, 9);
    q.over(old, Ok(()));
    let row = &q.rows()[0];
    assert_eq!((row.done, row.of, row.now.as_str(), &row.state), (0, 0, "", &State::Waiting));
    assert_eq!(q.start(&[old], s(0)), Start::Gone);
    q.told(new, 1, 2);
    q.lost(new, "it does not read");
    q.over(new, Ok(()));
    let row = &q.rows()[0];
    assert_eq!((row.done, row.of, row.lost, &row.state), (2, 2, 1, &State::Done));
}

/// Only what somebody asks for, and what that needs.
#[test]
fn when_asked_only_what_is_asked_for_goes() {
    let mut q = Queue::default();
    let (disc, plans) = (q.put(work("disc", 0, &[])), q.put(work("plans", 1, &[])));
    q.set_mode(Mode::WhenAsked);
    q.facts(quiet(), s(0));
    assert_eq!(q.start(&[disc, plans], s(0)), Start::Wait(None));
    assert_eq!(q.line(), "Waiting until you ask for one");
    q.put_first(Some("plans")).unwrap();
    q.decide(s(1));
    assert_eq!(started(q.start(&[disc, plans], s(1))), Some(plans));
    assert_eq!(q.line(), "Going faster: you are waiting for PLANS");
}

/// What only one may write at a time keeps to one, however fast it goes, and
/// leaves the other workers to the rest.
#[test]
fn work_that_goes_one_at_a_time_leaves_room_for_others() {
    let mut q = Queue::default();
    let pack = q.put(Work { most: 1, ..work("pack", 0, &[]) });
    let plans = q.put(work("plans", 1, &[]));
    let all = [pack, plans];
    assert_eq!(started(q.start(&all, s(0))), Some(pack));
    assert_eq!(started(q.start(&all, s(0))), Some(plans));
    assert_eq!(q.start(&[pack], s(0)), Start::Wait(None));
    q.ended(pack, s(1));
    assert_eq!(started(q.start(&all, s(1))), Some(pack));
}
