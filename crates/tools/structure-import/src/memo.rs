//! What was worked out for a scene's solid faces, kept for the next to ask.
//! A map is counted before it is built, and counted once more by the build
//! itself, each time over the same triangles; for a whole level that is most
//! of the work (docs/apps/studio/whole-levels.md, "What fits").
//!
//! An answer is known by all that goes into it, so one that is found is the
//! one that would come out.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError};

use super::*;

/// The solid triangles of a scene, by their numbers.
pub(super) type Key = [u64; 2];

/// How many scenes' answers are kept.
const KEPT: usize = 4;

/// The last answers, the newest last.
pub(super) struct Memo<T>(Mutex<Vec<(Key, T)>>);

impl<T: Clone> Memo<T> {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The answer for `key`: the one kept, or what `make` comes to. Nothing
    /// waits for another's `make`.
    pub(super) fn get(&self, key: Key, make: impl FnOnce() -> T) -> T {
        if let Some(known) = self.find(key) {
            return known;
        }
        let made = make();
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(k, _)| *k != key);
        if all.len() == KEPT {
            all.remove(0);
        }
        all.push((key, made.clone()));
        made
    }

    fn find(&self, key: Key) -> Option<T> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.iter().find(|(k, _)| *k == key).map(|(_, known)| known.clone())
    }
}

/// `tris` as what is solid of them reads: where each stands among the rest,
/// its corners, material, flags and object, and `apart`, whether every object
/// is to stand by itself.
pub(super) fn key(tris: &[Tri], resolved: &[Resolved], apart: bool) -> Key {
    let mut hashers = [DefaultHasher::new(), DefaultHasher::new()];
    1u8.hash(&mut hashers[1]);
    for h in &mut hashers {
        (tris.len(), apart).hash(h);
        for (i, t) in tris.iter().enumerate().filter(|(_, t)| t.collides) {
            (i, t.pts.map(|p| p.map(f32::to_bits)), t.slot, t.object, resolved[t.res].flags).hash(h);
        }
    }
    hashers.map(|h| h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_made_once_and_the_oldest_is_let_go() {
        let memo = Memo::new();
        assert_eq!(memo.get([0, 0], || 7), 7);
        assert_eq!(memo.get([0, 0], || unreachable!("it is kept")), 7);
        for n in 1..=KEPT as u64 {
            assert_eq!(memo.get([n, 0], || n), n);
        }
        assert_eq!(memo.get([0, 0], || 8), 8, "it was let go");
        assert_eq!(memo.get([2, 0], || unreachable!("it is kept")), 2);
    }
}
