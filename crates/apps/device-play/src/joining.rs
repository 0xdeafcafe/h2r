//! Which devices are looked at for a game that runs already, and when. One
//! with nothing to connect to is looked at less and less often, so that a
//! page that stays open costs a few calls of a tool every few minutes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::board::{Device, Joins};

/// The game there opens its level.
const STARTS: Duration = Duration::from_secs(5);
/// The first wait, which doubles.
const FIRST: Duration = Duration::from_secs(30);
/// The longest one for a device that answers, on which a person may open the
/// game at any time.
const HERE: Duration = Duration::from_secs(120);
/// The longest one for a device that is off or elsewhere.
const AWAY: Duration = Duration::from_secs(300);

/// What a look at a device found, as far as the next one goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    Runs,
    Starts,
    Here,
    Away,
}

/// One device's looks.
#[derive(Debug)]
struct Look {
    due: Instant,
    /// Before the next one after that.
    wait: Duration,
    under: bool,
    /// The person asked for it, or it is the first: it is shown.
    shows: bool,
    /// A device that isn't linked is woken once when somebody looks again.
    asked: bool,
    /// The app is to be brought to its screen.
    opens: bool,
    stands: Option<Joins>,
}

/// What is due.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Due {
    pub id: String,
    pub asked: bool,
    pub opens: bool,
}

#[derive(Default)]
pub(crate) struct Joining {
    /// Looks are made by themselves.
    pub on: bool,
    /// Those that were seen before, until a list has them.
    pub known: Vec<Device>,
    looks: BTreeMap<String, Look>,
    /// Wakes whoever polls when the next look is due, and what it was told.
    timer: Option<(Sender<Instant>, Option<Instant>)>,
}

impl Joining {
    /// Looks at `id` from `now` on, unless it is looked at already.
    pub fn add(&mut self, id: &str, now: Instant) {
        self.looks.entry(id.to_owned()).or_insert(Look {
            due: now,
            wait: FIRST,
            under: false,
            shows: true,
            asked: false,
            opens: false,
            stands: None,
        });
    }

    /// Looks at once, because something changed there.
    pub fn soon(&mut self, id: &str, now: Instant) {
        self.add(id, now);
        if let Some(look) = self.looks.get_mut(id) {
            (look.due, look.wait) = (now, FIRST);
        }
    }

    /// The person looks again at all of them.
    pub fn again(&mut self, now: Instant) {
        for look in self.looks.values_mut() {
            (look.due, look.wait) = (now, FIRST);
            (look.shows, look.asked) = (true, true);
        }
    }

    /// The person has the game opened there.
    pub fn open(&mut self, id: &str, now: Instant) {
        self.soon(id, now);
        if let Some(look) = self.looks.get_mut(id) {
            (look.shows, look.opens) = (true, true);
        }
    }

    /// The devices that are looked at.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.looks.keys().map(String::as_str)
    }

    pub fn forget(&mut self, id: &str) {
        self.looks.remove(id);
        self.known.retain(|d| d.id != id);
    }

    /// Those to look at now. `free` says whether a device has no game or run
    /// of its own; one that has is asked about later.
    pub fn due(&mut self, now: Instant, free: impl Fn(&str) -> bool) -> Vec<Due> {
        let on = self.on;
        let mut out = Vec::new();
        for (id, look) in &mut self.looks {
            if look.under || look.due > now || !(on || look.opens) {
                continue;
            }
            if !free(id) {
                look.due = now + FIRST;
                (look.asked, look.opens, look.stands) = (false, false, None);
                continue;
            }
            look.under = true;
            out.push(Due {
                id: id.clone(),
                asked: std::mem::take(&mut look.asked),
                opens: std::mem::take(&mut look.opens),
            });
        }
        out
    }

    /// A look ended.
    pub fn done(&mut self, id: &str, now: Instant, after: After, stands: Option<Joins>) {
        let Some(look) = self.looks.get_mut(id) else {
            return;
        };
        look.under = false;
        look.stands = stands;
        // One that was asked for meanwhile stays due, and shown.
        if look.asked || look.opens {
            return;
        }
        look.shows = false;
        let most = if after == After::Away { AWAY } else { HERE };
        match after {
            After::Starts => look.due = now + STARTS,
            After::Runs => (look.due, look.wait) = (now + FIRST, FIRST),
            After::Here | After::Away => {
                look.due = now + look.wait.min(most);
                look.wait = (look.wait * 2).min(most);
            }
        }
    }

    /// How each stands, for the board.
    pub fn stands(&self) -> Vec<(String, Joins)> {
        let of = |look: &Look| {
            let tries = (look.under && look.shows).then_some(Joins::Tries);
            tries.or_else(|| look.stands.clone())
        };
        self.looks.iter().filter_map(|(id, look)| Some((id.clone(), of(look)?))).collect()
    }

    /// Has `wake` called when the next look is due. Its thread sleeps until
    /// then, and ends with this.
    pub fn waits(&mut self, wake: &Arc<dyn Fn() + Send + Sync>) {
        if !self.on {
            return;
        }
        let next = self.looks.values().filter(|l| !l.under).map(|l| l.due).min();
        let (to, told) = self.timer.get_or_insert_with(|| (timer(Arc::clone(wake)), None));
        if let Some(at) = next
            && *told != next
        {
            *told = next;
            let _ = to.send(at);
        }
    }
}

/// Calls `wake` at the last time it was sent.
fn timer(wake: Arc<dyn Fn() + Send + Sync>) -> Sender<Instant> {
    let (to, from) = channel::<Instant>();
    let waits = move || {
        let mut next: Option<Instant> = None;
        loop {
            let came = match next {
                Some(at) => from.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => from.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match came {
                Ok(at) => next = Some(at),
                Err(RecvTimeoutError::Timeout) => {
                    next = None;
                    wake();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    };
    if let Err(e) = thread::Builder::new().name("device-waits".to_owned()).spawn(waits) {
        eprintln!("devices: nothing looks for games by itself: {e}");
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(joining: &mut Joining, now: Instant) -> usize {
        joining.due(now, |_| true).len()
    }

    #[test]
    fn a_device_with_no_game_is_looked_at_less_and_less_often() {
        let start = Instant::now();
        let mut joining = Joining { on: true, ..Joining::default() };
        joining.add("tv", start);
        for (after, most) in [(After::Here, HERE), (After::Away, AWAY)] {
            joining.soon("tv", start);
            let (mut now, mut waits) = (start, Vec::new());
            for _ in 0..6 {
                assert_eq!(due(&mut joining, now), 1);
                assert_eq!(due(&mut joining, now), 0, "one look at a time");
                joining.done("tv", now, after, None);
                let next = joining.looks["tv"].due;
                assert_eq!(due(&mut joining, next - Duration::from_millis(1)), 0);
                waits.push(next - now);
                now = next;
            }
            assert_eq!(waits[..2], [FIRST, FIRST * 2]);
            assert_eq!(waits[5], most);
        }
    }

    #[test]
    fn only_what_is_first_or_asked_for_is_shown_as_it_goes_on() {
        let now = Instant::now();
        let away = Joins::Away(crate::board::Trouble {
            what: "Living Room can't be reached".into(),
            todo: String::new(),
            mend: None,
            said: String::new(),
        });
        let mut joining = Joining { on: true, ..Joining::default() };
        joining.add("tv", now);
        assert_eq!(due(&mut joining, now), 1);
        assert_eq!(joining.stands(), [("tv".to_owned(), Joins::Tries)]);
        joining.done("tv", now, After::Away, Some(away.clone()));
        let later = now + FIRST;
        assert_eq!(due(&mut joining, later), 1);
        assert_eq!(joining.stands(), [("tv".to_owned(), away.clone())], "the words stand still");
        // Looking again while a look is under way is one more look.
        joining.again(later);
        assert_eq!(joining.stands(), [("tv".to_owned(), Joins::Tries)]);
        joining.done("tv", later, After::Away, Some(away));
        let next = joining.due(later, |_| true);
        assert!(next[0].asked && !next[0].opens);
    }

    #[test]
    fn a_device_that_plays_is_left_alone_and_nothing_is_looked_at_unasked() {
        let now = Instant::now();
        let mut joining = Joining::default();
        joining.add("tv", now);
        assert_eq!(due(&mut joining, now), 0, "it is off");
        joining.open("tv", now);
        assert!(joining.due(now, |_| true)[0].opens, "a person asked");
        let mut joining = Joining { on: true, ..Joining::default() };
        joining.add("tv", now);
        assert!(joining.due(now, |_| false).is_empty());
        assert!(joining.stands().is_empty());
        assert_eq!(due(&mut joining, now + FIRST), 1);
    }

    #[test]
    fn whoever_polls_is_woken_when_the_next_look_is_due() {
        let (to, from) = channel();
        let to = std::sync::Mutex::new(to);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = to.lock().unwrap().send(());
        });
        let mut joining = Joining { on: true, ..Joining::default() };
        joining.add("tv", Instant::now() + Duration::from_millis(30));
        joining.waits(&wake);
        joining.waits(&wake);
        from.recv_timeout(Duration::from_secs(20)).expect("woken");
    }
}
