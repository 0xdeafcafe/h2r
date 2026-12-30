//! The addresses a device is reached at, which of them takes the most, and
//! how fast what is sent goes.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// With less than this to send, trying more than one address gains nothing.
pub const WORTH: u64 = if cfg!(test) { 4 << 20 } else { 32 << 20 };
/// What goes over an address to see how fast it is: this much, or as much as
/// goes in [`TRIED_FOR`]. The device keeps it, so none of it goes twice.
pub const TRIED: u64 = if cfg!(test) { 2 << 20 } else { 8 << 20 };
pub const TRIED_FOR: Duration = Duration::from_secs(3);
/// This many addresses are tried at once.
const MOST: usize = 4;
/// One that broke this often is the last to be used again.
const BREAKS: usize = 2;

/// What an address leads through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The link Apple's tools keep to a device, over a cable or the network.
    Tunnel,
    /// The device's own address.
    Network,
    Adb,
}

impl By {
    /// `Apple's developer tunnel`.
    pub fn words(self) -> &'static str {
        match self {
            Self::Tunnel => "Apple's developer tunnel",
            Self::Network => "the network",
            Self::Adb => "adb",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub at: SocketAddr,
    pub by: By,
}

/// `3.1 MB/s`.
pub fn speed_words(per_s: f64) -> String {
    if per_s < 1e6 {
        return format!("{} kB/s", (per_s / 1e3).round());
    }
    if per_s < 1e8 {
        return format!("{:.1} MB/s", per_s / 1e6);
    }
    format!("{} MB/s", (per_s / 1e6).round())
}

/// The addresses to try beside the one in use. Those of one kind that lead
/// the same way are tried once.
pub fn others(all: &[Route], used: SocketAddr) -> Vec<Route> {
    let has_v4 = all.iter().any(|r| r.by == By::Network && r.at.is_ipv4());
    let mut v6 = false;
    let mut out: Vec<Route> = all.iter().filter(|r| r.at != used).copied().collect();
    out.retain(|r| {
        if r.by != By::Network || r.at.is_ipv4() {
            return true;
        }
        let first = !std::mem::replace(&mut v6, true);
        first && !has_v4
    });
    out.truncate(MOST - 1);
    out
}

#[derive(Debug, Default)]
struct Known {
    all: Vec<Route>,
    quick: Option<SocketAddr>,
    tried: bool,
    broke: Vec<SocketAddr>,
}

impl Known {
    fn is_bad(&self, at: SocketAddr) -> bool {
        self.broke.iter().filter(|b| **b == at).count() >= BREAKS
    }
}

/// What one run has found out of the addresses.
#[derive(Debug, Default)]
pub struct Routes(Mutex<Known>);

impl Routes {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `all` in the order they are used in: the quickest first, and one
    /// that breaks last.
    pub fn arrange(&self, all: &mut [Route]) {
        let mut known = self.known();
        all.sort_by_key(|r| (known.is_bad(r.at), known.quick != Some(r.at)));
        known.all = all.to_vec();
    }

    pub fn by(&self, at: SocketAddr) -> Option<By> {
        self.known().all.iter().find(|r| r.at == at).map(|r| r.by)
    }

    /// Whether the addresses are still to be tried.
    pub fn untried(&self) -> bool {
        !self.known().tried
    }

    /// Those worth a try beside `used`.
    pub fn to_try(&self, used: SocketAddr) -> Vec<Route> {
        let known = self.known();
        let mut out = others(&known.all, used);
        out.retain(|r| !known.is_bad(r.at));
        out
    }

    /// Keeps the quickest of what was tried, each with its bytes a second.
    pub fn found(&self, rates: &[(Route, f64)]) {
        let mut known = self.known();
        known.tried = true;
        let went = rates.iter().filter(|(_, rate)| *rate > 0.0);
        let best = went.max_by(|a, b| a.1.total_cmp(&b.1));
        known.quick = best.map(|(route, _)| route.at);
    }

    /// The connection to `at` was lost: another may do better.
    pub fn broke(&self, at: SocketAddr) {
        let mut known = self.known();
        known.broke.push(at);
        if known.quick == Some(at) || known.quick.is_none() {
            known.quick = None;
            known.tried = false;
        }
    }
}

/// `Apple's developer tunnel took 3.0 MB/s, the network 9.4 MB/s. The files
/// go over the network`.
pub fn found_words(rates: &[(Route, f64)], used: By) -> String {
    let each: Vec<String> = rates
        .iter()
        .map(|(route, rate)| {
            let words = route.by.words();
            if *rate > 0.0 {
                format!("{words} took {}", speed_words(*rate))
            } else {
                format!("{words} broke off")
            }
        })
        .collect();
    let mut words = format!("{}. The files go over {}", each.join(", "), used.words());
    words[..1].make_ascii_uppercase();
    words
}

/// How fast bytes go, of the last few seconds.
#[derive(Debug, Default)]
pub struct Pace(VecDeque<(Instant, u64)>);

impl Pace {
    const OVER: Duration = Duration::from_secs(8);
    const LEAST: Duration = Duration::from_secs(1);

    /// `went` bytes went until `now`.
    pub fn add(&mut self, now: Instant, went: u64) {
        while self.0.front().is_some_and(|(at, _)| now - *at > Self::OVER) {
            self.0.pop_front();
        }
        self.0.push_back((now, went));
    }

    /// Bytes a second, once enough went to tell.
    pub fn per_s(&self) -> Option<f64> {
        let ((first, had), (last, has)) = (self.0.front()?, self.0.back()?);
        let took = *last - *first;
        if took < Self::LEAST {
            return None;
        }
        Some(has.saturating_sub(*had) as f64 / took.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(at: &str, by: By) -> Route {
        Route {
            at: at.parse().unwrap(),
            by,
        }
    }

    fn three() -> [Route; 3] {
        [
            route("[fd12::1]:4722", By::Tunnel),
            route("10.0.0.7:4722", By::Network),
            route("[2001:db8::7]:4722", By::Network),
        ]
    }

    #[test]
    fn the_quickest_is_first_until_it_breaks() {
        let routes = Routes::default();
        let mut all = three();
        let [tunnel, network, _] = all;
        routes.arrange(&mut all);
        assert_eq!(all, three(), "as they were given, before any is tried");
        assert!(routes.untried());
        assert_eq!(
            routes.to_try(tunnel.at),
            [network],
            "not the same way twice"
        );
        assert_eq!(routes.by(network.at), Some(By::Network));

        routes.found(&[(tunnel, 3e6), (network, 9e6)]);
        assert!(!routes.untried());
        routes.arrange(&mut all);
        assert_eq!(all[..2], [network, tunnel]);

        routes.broke(tunnel.at);
        assert!(!routes.untried(), "it was not the one in use");
        routes.broke(network.at);
        assert!(routes.untried());
        routes.found(&[(tunnel, 3e6), (network, 9e6)]);
        routes.broke(network.at);
        routes.arrange(&mut all);
        assert_eq!(all[2], network, "it broke twice");
        assert!(routes.to_try(tunnel.at).is_empty());
    }

    #[test]
    fn one_that_broke_in_the_trial_is_not_the_quickest() {
        let routes = Routes::default();
        let mut all = three();
        let [tunnel, network, _] = all;
        let rates = [(tunnel, 0.0), (network, 2e5)];
        routes.found(&rates);
        routes.arrange(&mut all);
        assert_eq!(all[0], network);
        assert_eq!(
            found_words(&rates, By::Network),
            "Apple's developer tunnel broke off, the network took 200 kB/s. The files go over the network"
        );
    }

    #[test]
    fn a_pace_is_of_the_last_seconds() {
        let began = Instant::now();
        let mut pace = Pace::default();
        pace.add(began, 0);
        pace.add(began + Duration::from_millis(500), 1 << 20);
        assert_eq!(pace.per_s(), None, "too soon to tell");
        for s in 1..=20 {
            pace.add(began + Duration::from_secs(s), s * 3_100_000);
        }
        assert_eq!(speed_words(pace.per_s().unwrap()), "3.1 MB/s");
        assert_eq!(speed_words(250e6), "250 MB/s");
    }
}
