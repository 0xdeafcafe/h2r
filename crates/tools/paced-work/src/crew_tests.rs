use std::sync::mpsc::{Receiver, Sender, channel};

use super::*;
use crate::queue::{Row, State};

/// Three units, the second kept already. Each says what it does.
struct Three {
    says: Mutex<Sender<String>>,
    broken: Option<usize>,
    left: Arc<AtomicUsize>,
}

impl Units for Three {
    fn list(&self) -> Result<Vec<Unit>, String> {
        self.says.lock().unwrap().send("list".into()).unwrap();
        Ok((0..3).map(|n| Unit { name: format!("level {n}"), kept: n == 1 }).collect())
    }

    fn make(&self, at: usize) -> Result<(), String> {
        self.says.lock().unwrap().send(format!("make {at}")).unwrap();
        assert_ne!(self.broken, Some(at), "a unit that breaks");
        Ok(())
    }

    fn end(&self) {
        self.says.lock().unwrap().send("end".into()).unwrap();
    }

    fn leave(&self) {
        self.left.fetch_add(1, Ordering::AcqRel);
    }
}

fn crew() -> Crew {
    Crew::new(Arc::new(Desk::new(std::time::Duration::default, |_| {})))
}

fn put(crew: &Crew, broken: Option<usize>) -> Receiver<String> {
    let (says, heard) = channel();
    let work = Work { key: "three".into(), name: "Three".into(), ..Work::default() };
    crew.put(work, Arc::new(Three { says: Mutex::new(says), broken, left: Arc::default() }));
    heard
}

/// The row once the work is over: `heard` ends when its units are let go.
fn over(crew: &Crew, heard: &Receiver<String>) -> (Vec<String>, Row) {
    let mut said: Vec<String> = heard.iter().collect();
    said[1..].sort();
    while crew.shared.alive.load(Ordering::Acquire) > 0 {
        std::thread::yield_now();
    }
    (said, crew.desk.look().rows().remove(0))
}

#[test]
fn each_unit_is_done_once_and_one_that_is_kept_not_at_all() {
    let crew = crew();
    let heard = put(&crew, None);
    crew.tend().unwrap();
    let (said, row) = over(&crew, &heard);
    assert_eq!(said, ["list", "end", "make 0", "make 2"]);
    assert_eq!((row.done, row.of, row.lost, row.state), (3, 3, 0, State::Done));
}

#[test]
fn a_unit_that_breaks_is_told_and_the_rest_goes_on() {
    let crew = crew();
    let heard = put(&crew, Some(0));
    crew.tend().unwrap();
    let (said, row) = over(&crew, &heard);
    assert!(said.contains(&"make 2".to_owned()));
    assert_eq!((row.lost, row.why.as_str(), row.state), (1, "level 0: it stopped short", State::Done));
}

#[test]
fn nothing_starts_while_it_is_paused() {
    let crew = crew();
    let heard = put(&crew, None);
    crew.desk.ask(|queue| queue.pause(true));
    crew.tend().unwrap();
    assert_eq!(crew.desk.look().rows()[0].state, State::Waiting);
    assert!(heard.try_recv().is_err());
    crew.desk.ask(|queue| queue.pause(false));
    assert_eq!(over(&crew, &heard).1.state, State::Done);
}

#[test]
fn work_that_is_taken_out_ends_its_threads() {
    let crew = crew();
    let _heard = put(&crew, None);
    crew.desk.ask(|queue| queue.pause(true));
    crew.tend().unwrap();
    crew.desk.with(|queue| queue.drop("three"));
    while crew.shared.alive.load(Ordering::Acquire) > 0 {
        std::thread::yield_now();
    }
    assert!(crew.shared.open().is_empty());
}

/// A worker closes what it held open once, when it has no more of it.
#[test]
fn a_worker_lets_go_of_what_it_did_last() {
    let (says, heard) = channel();
    let left = Arc::new(AtomicUsize::new(0));
    let units: Arc<dyn Units> = Arc::new(Three { says: Mutex::new(says), broken: None, left: left.clone() });
    drop(heard);
    let mut desk = crate::Queue::default();
    let [one, two] = ["one", "two"].map(|key| desk.put(Work { key: key.into(), ..Work::default() }));
    let mut held = Held::default();
    held.turn_to(one, &units);
    held.turn_to(one, &units);
    assert_eq!(left.load(Ordering::Acquire), 0);
    held.turn_to(two, &units);
    assert_eq!(left.load(Ordering::Acquire), 1);
    drop(held);
    assert_eq!(left.load(Ordering::Acquire), 2);
}

/// What is taken out before a worker came to it is never begun, and no
/// worker comes for it.
#[test]
fn work_taken_out_is_not_begun() {
    let crew = crew();
    let heard = put(&crew, None);
    crew.drop_work("three");
    crew.tend().unwrap();
    assert_eq!(heard.iter().count(), 0);
    assert_eq!(crew.shared.alive.load(Ordering::Acquire), 0);
    assert!(crew.desk.look().rows().is_empty());
}
