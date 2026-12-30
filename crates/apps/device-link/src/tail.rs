//! What the app writes on its standard output and error, kept for whoever
//! follows it. Without a computer beside it an app's words go nowhere.
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::wire::Line;

/// How many lines are kept. The start of a game is a few hundred.
const KEPT: usize = 20_000;

pub struct Tail {
    lines: Mutex<Lines>,
    more: Condvar,
    began: Instant,
}

#[derive(Default)]
struct Lines {
    kept: VecDeque<Line>,
    next: u64,
}

impl Default for Tail {
    fn default() -> Self {
        Self {
            lines: Mutex::default(),
            more: Condvar::new(),
            began: Instant::now(),
        }
    }
}

impl Tail {
    fn lines(&self) -> MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, text: &str) {
        let mut lines = self.lines();
        let n = lines.next;
        lines.next += 1;
        if lines.kept.len() == KEPT {
            lines.kept.pop_front();
        }
        lines.kept.push_back(Line {
            n,
            at_s: self.began.elapsed().as_secs_f32(),
            text: text.to_owned(),
        });
        self.more.notify_all();
    }

    /// The number the next line gets.
    pub fn next(&self) -> u64 {
        self.lines().next
    }

    /// Up to 500 lines from `from` on, once there are any, or none after `wait`.
    pub fn after(&self, from: u64, wait: Duration) -> Vec<Line> {
        let lines = self.lines();
        let (lines, _) = self
            .more
            .wait_timeout_while(lines, wait, |l| l.next <= from)
            .unwrap_or_else(|e| e.into_inner());
        let first = lines.kept.front().map_or(lines.next, |l| l.n);
        let skip = from.saturating_sub(first) as usize;
        lines.kept.iter().skip(skip).take(500).cloned().collect()
    }

    /// Takes the app's standard output and error from here on. They still go
    /// where they went, and to `also`.
    pub fn catch(self: &Arc<Self>, also: Option<fn(&str)>) -> io::Result<()> {
        // Who started the app may have read its output, and be gone. Outside a
        // Rust program's own start, writing to nobody would end the app.
        // SAFETY: no handler of this process is taken away but the system's.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        let mut ends = [0; 2];
        // SAFETY: `ends` has room for the two descriptors `pipe` writes.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both were just made, and nothing else has them.
        let (reads, writes) =
            unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        // SAFETY: a copy of a descriptor of this process, checked below.
        let was = unsafe { libc::dup(2) };
        if was < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: just made, and nothing else has it.
        let mut was = unsafe { File::from_raw_fd(was) };
        for standard in [1, 2] {
            // SAFETY: both are open descriptors of this process.
            if unsafe { libc::dup2(writes.as_raw_fd(), standard) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let tail = Arc::clone(self);
        thread::Builder::new()
            .name("device-log".into())
            .spawn(move || {
                let mut reads = BufReader::new(reads);
                let mut line = Vec::new();
                while reads.read_until(b'\n', &mut line).is_ok_and(|n| n != 0) {
                    let _ = was.write_all(&line);
                    let text = String::from_utf8_lossy(&line);
                    let text = text.trim_end();
                    if !text.is_empty() {
                        tail.add(text);
                        if let Some(also) = also {
                            also(text);
                        }
                    }
                    line.clear();
                }
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follower_gets_what_it_lacks_and_waits_for_more() {
        let tail = Arc::new(Tail::default());
        tail.add("one");
        tail.add("two");
        let texts = |lines: Vec<Line>| lines.into_iter().map(|l| (l.n, l.text)).collect::<Vec<_>>();
        assert_eq!(texts(tail.after(1, Duration::ZERO)), [(1, "two".into())]);
        assert!(tail.after(2, Duration::from_millis(1)).is_empty());
        let later = {
            let tail = Arc::clone(&tail);
            thread::spawn(move || tail.after(2, Duration::from_secs(10)))
        };
        tail.add("three");
        assert_eq!(texts(later.join().unwrap()), [(2, "three".into())]);
        assert_eq!(tail.next(), 3);
    }

    #[test]
    fn the_oldest_lines_go_and_a_late_follower_gets_the_rest() {
        let tail = Tail::default();
        for n in 0..KEPT + 10 {
            tail.add(&n.to_string());
        }
        let first = tail.after(0, Duration::ZERO);
        assert_eq!((first[0].n, first.len()), (10, 500));
    }
}
