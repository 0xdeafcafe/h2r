//! The first-person replay table across the dynamic passes of one view.
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

static FIRST: Mutex<Option<String>> = Mutex::new(None);
static EQUAL: AtomicU64 = AtomicU64::new(0);
static DIFFER: AtomicU64 = AtomicU64::new(0);
static UNREAD: AtomicU64 = AtomicU64::new(0);
static LAYOUT: AtomicU64 = AtomicU64::new(0);

pub(super) fn forget() {
    FIRST.lock().unwrap_or_else(|e| e.into_inner()).take();
}

pub fn first_mismatch() -> Option<String> {
    FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn counters() -> [(&'static str, u64); 5] {
    let equal = EQUAL.load(Ordering::Relaxed);
    let differ = DIFFER.load(Ordering::Relaxed);
    [
        ("scene_first_person_visibility_checked", equal + differ),
        ("scene_first_person_visibility_equal", equal),
        ("scene_first_person_visibility_differ", differ),
        (
            "scene_first_person_visibility_declined_unread",
            UNREAD.load(Ordering::Relaxed),
        ),
        (
            "scene_first_person_visibility_declined_layout",
            LAYOUT.load(Ordering::Relaxed),
        ),
    ]
}
