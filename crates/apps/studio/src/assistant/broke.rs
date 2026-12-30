//! What stands in the way of an answer that did not come, and what brings it
//! after all (docs/apps/studio/assistant.md, "When an answer does not come").
//!
//! ```text
//!   the connection went    it is tried again by itself, five times
//!   the plan is used up    another one goes on, or it goes once the plan is back
//!   signed out             it goes once the sign-in is done
//!   anything else          Try again
//! ```
//!
//! The message stays in the conversation all the while, and on disk with it.

use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a lost connection is tried again by itself.
pub(crate) const TRIES: u8 = 5;
/// How long before each of those, in seconds: longer each time.
const WAITS: [u64; TRIES as usize] = [4, 8, 16, 30, 60];
/// How long after a plan is back its message goes. Clocks differ a little.
const AFTER: u64 = 20;
/// How long a program that says it is signed in, and was not, is given for the
/// sign-in to be done.
const SIGNS_IN: Duration = Duration::from_secs(15);

/// Between two looks at whether a plan is back.
const LOOKS: Duration = Duration::from_secs(20);

/// Whether `text` says that the connection went, and nothing else. A refusal
/// must never be taken for one: it would be sent again and again.
pub(super) fn lost_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "connection error",
        "unable to connect",
        "could not connect",
        "failed to connect",
        "connection reset",
        "connection refused",
        "connection closed",
        "connection lost",
        "econnrefused",
        "econnreset",
        "enotfound",
        "etimedout",
        "enetunreach",
        "ehostunreach",
        "getaddrinfo",
        "fetch failed",
        "socket hang up",
        "network error",
        "network is unreachable",
        "request timed out",
        "stream disconnected",
        "error sending request",
        "dns error",
    ]
    .iter()
    .any(|hint| lower.contains(hint))
}

/// Has ick look now and then for as long as it is kept.
#[derive(Debug)]
struct Alarm(#[allow(dead_code, reason = "its thread ends once it is dropped")] Arc<()>);

impl Alarm {
    fn every(step: Duration) -> Self {
        let kept = Arc::new(());
        #[cfg(any(unix, windows))]
        {
            let theirs = Arc::downgrade(&kept);
            let run = move || loop {
                std::thread::sleep(step);
                if theirs.strong_count() == 0 {
                    return;
                }
                crate::api::server::wake();
            };
            // Without one it goes on at the next look for another reason.
            let _ = std::thread::Builder::new().name("assistant-alarm".into()).spawn(run);
        }
        Self(kept)
    }
}

/// The next try of a lost connection.
#[derive(Debug)]
pub(crate) struct Again {
    /// Which one of [`TRIES`] it is, from 1.
    pub n: u8,
    when: When,
}

#[derive(Debug)]
enum When {
    At(Instant, #[allow(dead_code, reason = "it wakes ick while it counts")] Alarm),
    /// It never comes: a picture of the panel.
    Posed(u64),
}

impl Again {
    /// Try `n`, from 1. None once all were had.
    pub(super) fn after(n: u8) -> Option<Self> {
        let wait = WAITS.get(usize::from(n).checked_sub(1)?)?;
        let at = Instant::now() + Duration::from_secs(*wait);
        Some(Self { n, when: When::At(at, Alarm::every(Duration::from_millis(500))) })
    }

    pub(crate) fn posed(n: u8, left: u64) -> Self {
        Self { n, when: When::Posed(left) }
    }

    /// The seconds until it, as they are counted down: never 0 before it is due.
    pub(crate) fn left(&self, now: Instant) -> u64 {
        match &self.when {
            When::At(at, _) => at.saturating_duration_since(now).as_millis().div_ceil(1000) as u64,
            When::Posed(left) => *left,
        }
    }

    fn is_due(&self, now: Instant) -> bool {
        matches!(&self.when, When::At(at, _) if *at <= now)
    }
}

/// The message goes by itself once the plan is back.
#[derive(Debug)]
pub(crate) struct Sends {
    /// When the plan is back, in seconds since the epoch.
    pub at: u64,
    #[allow(dead_code, reason = "it wakes ick while it waits")]
    alarm: Alarm,
}

impl Sends {
    pub(super) fn when(at: u64) -> Self {
        Self { at, alarm: Alarm::every(LOOKS) }
    }

    fn is_due(&self, clock: u64) -> bool {
        clock >= self.at + AFTER
    }
}

/// A sign-in the person began.
#[derive(Debug)]
pub(crate) struct SignIn {
    since: Instant,
    /// The program said that it is signed out since, or before. One that says
    /// it is signed in all along is given some time.
    out: bool,
    #[allow(dead_code, reason = "it wakes ick while it waits")]
    alarm: Alarm,
}

impl SignIn {
    pub(super) fn began(out: bool) -> Self {
        Self { since: Instant::now(), out, alarm: Alarm::every(Duration::from_secs(3)) }
    }

    /// Whether it is done, by how the connection stands.
    pub(super) fn is_done(&mut self, signed_out: bool, ready: bool, now: Instant) -> bool {
        self.out |= signed_out;
        ready && (self.out || now.saturating_duration_since(self.since) >= SIGNS_IN)
    }
}

/// Why the last answer did not come.
#[derive(Debug)]
pub(crate) enum Broke {
    /// The connection went: `again` is the next try, while it tries by itself.
    Lost { why: String, again: Option<Again> },
    /// The plan is used up, in the program's words.
    UsedUp { said: String, sends: Option<Sends> },
    /// It needs a sign-in: what the program said.
    SignedOut { said: String, opened: Option<SignIn> },
    /// Anything else. The conversation says what.
    Failed,
}

impl Broke {
    /// It goes on without the person: what they send next waits behind it.
    pub(crate) fn by_itself(&self) -> bool {
        match self {
            Self::Lost { again, .. } => again.is_some(),
            Self::UsedUp { sends, .. } => sends.is_some(),
            Self::SignedOut { opened, .. } => opened.is_some(),
            Self::Failed => false,
        }
    }

    /// The message was never answered for a reason that has nothing to do
    /// with it, so it goes before the next one.
    pub(super) fn keeps_message(&self) -> bool {
        !matches!(self, Self::Failed)
    }

    /// Whether the time it waits for is there. A sign-in has no time.
    pub(super) fn is_due(&self, now: Instant, clock: u64) -> bool {
        match self {
            Self::Lost { again: Some(again), .. } => again.is_due(now),
            Self::UsedUp { sends: Some(sends), .. } => sends.is_due(clock),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_told_from_a_refusal() {
        for lost in ["API Error: Connection error.", "Unable to connect to API (ECONNREFUSED)", "stream disconnected before completion", "TypeError: fetch failed"] {
            assert!(lost_error(lost), "{lost}");
        }
        for not in ["You have reached your limit. It resets at 3pm", "Credit balance is too low", "Overloaded", "I can't help with that", "Ollama does not answer. Open it, then try again", "Please run /login"] {
            assert!(!lost_error(not), "{not}");
        }
    }

    #[test]
    fn it_is_tried_five_times_and_waits_longer_each_time() {
        let now = Instant::now();
        let mut was = 0;
        for n in 1..=TRIES {
            let again = Again::after(n).unwrap();
            let left = again.left(now);
            assert!(left > was, "try {n} waits {left} s after {was} s");
            assert!(!again.is_due(now));
            was = left;
        }
        assert!(Again::after(TRIES + 1).is_none() && Again::after(0).is_none());
    }

    #[test]
    fn the_countdown_says_whole_seconds_and_no_nought_before_it_is_due() {
        let again = Again::after(2).unwrap();
        let When::At(at, _) = &again.when else { unreachable!() };
        let before = |ms: u64| *at - Duration::from_millis(ms);
        assert_eq!([8000, 7001, 7000, 1, 0].map(|ms| again.left(before(ms))), [8, 8, 7, 1, 0]);
        assert!(!again.is_due(before(1)) && again.is_due(before(0)));
        let posed = Again::posed(2, 8);
        assert!(posed.left(now_far()) == 8 && !posed.is_due(now_far()), "a picture of it never fires");
    }

    fn now_far() -> Instant {
        Instant::now() + Duration::from_secs(3600)
    }

    #[test]
    fn a_plan_that_is_back_is_given_a_moment() {
        let broke = Broke::UsedUp { said: String::new(), sends: Some(Sends::when(1000)) };
        assert!(broke.by_itself() && !broke.is_due(Instant::now(), 1000));
        assert!(broke.is_due(Instant::now(), 1000 + AFTER));
        assert!(!Broke::UsedUp { said: String::new(), sends: None }.is_due(Instant::now(), u64::MAX), "nothing goes without a press");
    }

    #[test]
    fn a_sign_in_is_done_once_the_program_says_so_after_it_said_otherwise() {
        let now = Instant::now();
        let mut out = SignIn::began(true);
        assert!(!out.is_done(true, false, now) && out.is_done(false, true, now));
        // It said "signed in" all along, and the answer said it was not.
        let mut odd = SignIn::began(false);
        assert!(!odd.is_done(false, true, now));
        assert!(odd.is_done(false, true, now + SIGNS_IN + Duration::from_secs(1)));
    }
}
