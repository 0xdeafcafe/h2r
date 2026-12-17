//! The machine's compile budget for the image build's workers
//! (docs/dev/build-worktrees.md, "The job pool").
//!
//! Each item runs on the process's implicit worker or borrows a jobserver
//! token. Workers can share the implicit worker even when every extra token
//! has been withdrawn. Without a jobserver they run unrestricted.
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

use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// The implicit permit belongs to the pool, not to the first thread.
/// Pinning it to one thread can strand the last chunks on other threads
/// when the scheduler reduces a running build to one worker.
#[derive(Default)]
pub struct Seats(Mutex<()>);

impl Seats {
    pub const fn new() -> Self {
        Self(Mutex::new(()))
    }

    pub fn take(&self) -> Seat<'_> {
        Seat { implicit: &self.0, client: client() }
    }
}

pub struct Seat<'a> {
    implicit: &'a Mutex<()>,
    client: Option<&'a jobserver::Client>,
}

pub enum Permit<'a> {
    Implicit(MutexGuard<'a, ()>),
    Borrowed(jobserver::Acquired),
}

impl Seat<'_> {
    /// Hold until this item finishes. If every token is in use, wait on
    /// the local lock, which always comes back even with an empty FIFO.
    pub fn token(&self) -> Option<Permit<'_>> {
        let client = self.client?;
        if let Ok(guard) = self.implicit.try_lock() {
            return Some(Permit::Implicit(guard));
        }
        if let Ok(Some(token)) = client.try_acquire() {
            return Some(Permit::Borrowed(token));
        }
        Some(Permit::Implicit(self.implicit.lock().unwrap_or_else(|e| e.into_inner())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(unix)]
    #[test]
    fn a_jobserver_caps_the_workers_at_its_tokens_plus_the_free_seat() {
        use std::io::Write;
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
        // Withdraw the only spare token. A worker other than the first
        // still has to finish the final item.
        let _withdrawn = client().unwrap().try_acquire().unwrap().unwrap();
        assert!(matches!(seats.take().token(), Some(Permit::Implicit(_))));
        let _ = std::fs::remove_file(&path);
        assert!(client().is_some(), "the fifo jobserver was not read");
        assert_eq!(most.load(Ordering::SeqCst), 2, "one token plus the free seat");
    }
}
