//! The machine's compile budget for the image build's workers
//! (docs/dev/build-speed.md, "The job pool").
//!
//! When `CARGO_MAKEFLAGS` (or `MAKEFLAGS`) names a jobserver, as the agents'
//! job pool hook sets for `h2` and cargo commands, every worker but the
//! first takes a token before each item and gives it back after. The first
//! runs on the process's implicit token. With no jobserver nothing is
//! taken and the workers run as before.
//!
//! ```ignore
//! let seats = budget::Seats::new();
//! std::thread::scope(|s| {
//!     for _ in 0..jobs {
//!         s.spawn(|| {
//!             let seat = seats.take();
//!             while let Some(item) = next() {
//!                 let _token = seat.token();
//!                 work(item);
//!             }
//!         });
//!     }
//! });
//! ```

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

fn client() -> Option<&'static jobserver::Client> {
    static CLIENT: OnceLock<Option<jobserver::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            // SAFETY: a fifo jobserver opens its path; an fd-passing one
            // names fds our parent left open for this purpose. Read once.
            unsafe { jobserver::Client::from_env() }
        })
        .as_ref()
}

/// Hands each worker of one pool its seat.
#[derive(Default)]
pub struct Seats(AtomicUsize);

impl Seats {
    pub const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// This worker's seat; the first taken runs free.
    pub fn take(&self) -> Seat {
        Seat { free: self.0.fetch_add(1, Ordering::Relaxed) == 0 }
    }
}

/// One worker's place in the budget.
pub struct Seat {
    free: bool,
}

impl Seat {
    /// A token for one item, held until dropped; none for the free seat or
    /// with no jobserver (or one that fails, which then limits nothing).
    pub fn token(&self) -> Option<jobserver::Acquired> {
        if self.free {
            return None;
        }
        client()?.acquire().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_seat_is_free() {
        let seats = Seats::new();
        assert!(seats.take().free);
        assert!(!seats.take().free);
        assert!(!seats.take().free);
    }

    #[cfg(unix)]
    #[test]
    fn a_jobserver_caps_the_workers_at_its_tokens_plus_the_free_seat() {
        use std::io::Write;
        use std::sync::atomic::AtomicUsize;
        let path = std::env::temp_dir().join(format!("emit-budget-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        // Held open read-write, so the token outlives any one reader.
        let mut held = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        held.write_all(b"+").unwrap();
        // SAFETY: this test's process (nextest runs one per test) reads it once.
        unsafe { std::env::set_var("CARGO_MAKEFLAGS", format!("--jobserver-auth=fifo:{}", path.display())) };
        let (seats, next, running, most) = (Seats::new(), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let seat = seats.take();
                    while next.fetch_add(1, Ordering::Relaxed) < 12 {
                        let _token = seat.token();
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        running.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
        });
        let _ = std::fs::remove_file(&path);
        assert!(client().is_some(), "the fifo jobserver was not read");
        assert_eq!(most.load(Ordering::SeqCst), 2, "one token plus the free seat");
    }
}
