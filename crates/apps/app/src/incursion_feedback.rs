//! A private Incursion game owns the desktop arrow shortcuts for its lifetime.
//! The caller decides which revealed action to rate and how to store the vote.
use std::sync::{Arc, Mutex};

type Vote = dyn Fn(bool) -> Result<String, String> + Send + Sync;
static ACTIVE: Mutex<Option<Arc<Vote>>> = Mutex::new(None);

/// Keep this handle alive until the private game closes.
#[must_use]
pub struct Guard(Arc<Vote>);

/// The handler gets true for Up and false for Down. Its result is displayed
/// briefly on the game window. It runs on the input thread.
pub fn install(callback: impl Fn(bool) -> Result<String, String> + Send + Sync + 'static) -> Guard {
    let handler: Arc<Vote> = Arc::new(callback);
    *ACTIVE.lock().unwrap() = Some(handler.clone());
    Guard(handler)
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        if active.as_ref().is_some_and(|h| Arc::ptr_eq(h, &self.0)) {
            *active = None;
        }
    }
}

#[cfg(not(any(target_os = "tvos", target_os = "ios", target_os = "android")))]
pub(crate) mod desktop {
    use super::ACTIVE;
    use crate::{Notice, NoticeKind};
    use std::time::Duration;
    use timeline::host_clock::Instant;

    #[derive(Default)]
    pub(crate) struct Feedback {
        held: [bool; 2],
        pub toast: Option<(Notice, Instant)>,
    }

    impl Feedback {
        /// A press belongs to its original layer until released, even if a
        /// menu opens or the game ends while the player is holding the key.
        pub fn key(&mut self, like: bool, down: bool, repeat: bool, eligible: bool) -> bool {
            let held = &mut self.held[usize::from(like)];
            if *held {
                *held = down;
                return true;
            }
            if !eligible || !down || repeat {
                return false;
            }
            let Some(vote) = ACTIVE.lock().unwrap().clone() else {
                return false;
            };
            *held = true;
            let (kind, text) = match vote(like) {
                Ok(text) => (NoticeKind::Info, text),
                Err(text) => (NoticeKind::Error, text),
            };
            self.toast = Some((
                Notice { kind, text },
                Instant::now() + Duration::from_secs(2),
            ));
            true
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::incursion_feedback::install;
        use std::sync::{Arc, Mutex};

        #[test]
        fn private_votes_follow_press_ownership_and_leave_the_pad_alone_elsewhere() {
            let mut keys = Feedback::default();
            assert!(!keys.key(true, true, false, true));
            let stale = install(|_| panic!("stale handler"));
            let votes = Arc::new(Mutex::new(Vec::new()));
            let saved = votes.clone();
            let guard = install(move |like| {
                saved.lock().unwrap().push(like);
                if like {
                    Ok("Liked".into())
                } else {
                    Err("Disk full".into())
                }
            });
            drop(stale);
            // A press that began in a menu must never vote on repeat or release.
            assert!(!keys.key(false, true, false, false));
            assert!(!keys.key(false, true, true, true));
            assert!(!keys.key(false, false, false, true));
            assert!(keys.key(true, true, false, true));
            assert_eq!(keys.toast.as_ref().unwrap().0.text, "Liked");
            assert!(keys.key(true, true, true, true));
            assert!(keys.key(true, true, true, false));
            assert!(keys.key(true, false, false, false));
            assert!(keys.key(false, true, false, true));
            assert_eq!(keys.toast.as_ref().unwrap().0.kind, NoticeKind::Error);
            assert_eq!(*votes.lock().unwrap(), [true, false]);
            drop(guard);
            assert!(keys.key(false, false, false, true));
            assert!(!keys.key(false, true, false, true));
        }
    }
}
