//! Two independent launch steps run at once: one on a thread of its own,
//! one on the boot thread. The boot uses it where a step reads only what
//! nothing beside it writes (docs/runtime/boot.md, "Steps run at once").

/// Runs `side` on a thread of its own while `main` runs on this thread,
/// and returns both results. A panic in `side` resumes on this thread
/// once `main` has returned, as the two in turn would have panicked.
pub(crate) fn beside<A: Send, B>(
    side: impl FnOnce() -> A + Send,
    main: impl FnOnce() -> B,
) -> (A, B) {
    std::thread::scope(|s| {
        let side = s.spawn(side);
        let main = main();
        let side = side
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (side, main)
    })
}

#[cfg(test)]
mod tests {
    use super::beside;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn both_results_come_back_in_order() {
        let (side, main) = beside(|| "campaigns", || 47usize);
        assert_eq!((side, main), ("campaigns", 47));
    }

    #[test]
    fn the_side_step_runs_while_the_main_step_does() {
        // The main step waits for the side step's word: in turn, it would
        // wait for a step that only starts after it ends.
        let (tx, rx) = mpsc::channel();
        let (side, main) = beside(
            move || {
                tx.send(std::thread::current().id()).unwrap();
                "sent"
            },
            || rx.recv_timeout(Duration::from_secs(10)),
        );
        assert_eq!(side, "sent");
        let side_thread = main.expect("the side step ran while the main step waited");
        assert_ne!(
            side_thread,
            std::thread::current().id(),
            "the side step has a thread of its own"
        );
    }

    #[test]
    fn a_side_panic_reaches_the_caller_after_the_main_step() {
        let main_done = std::sync::atomic::AtomicBool::new(false);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            beside(
                || -> u8 { panic!("the side step failed") },
                || main_done.store(true, std::sync::atomic::Ordering::SeqCst),
            )
        }));
        let panic = caught.expect_err("the side step's panic is the caller's");
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"the side step failed"));
        assert!(
            main_done.load(std::sync::atomic::Ordering::SeqCst),
            "the main step ran to its end first"
        );
    }
}
