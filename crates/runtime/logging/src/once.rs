//! Log a message once per key. The key is `target` plus either the
//! message's own text or a key the caller names; a later hit with the same
//! key logs nothing.

use std::collections::HashSet;
use std::fmt::Display;
use std::sync::Mutex;

/// A set of keys already seen.
#[derive(Default)]
pub struct Seen(Mutex<Option<HashSet<String>>>);

impl Seen {
    pub const fn new() -> Self {
        Seen(Mutex::new(None))
    }

    /// True the first time `key` is given, false after.
    pub fn first(&self, key: impl Display) -> bool {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        seen.get_or_insert_with(HashSet::new).insert(key.to_string())
    }
}

static GLOBAL: Seen = Seen::new();

/// [`Seen::first`] on the process-wide set the macros use.
pub fn first(key: impl Display) -> bool {
    GLOBAL.first(key)
}

/// Logs at `$level` the first time its key is seen this run. The key is the
/// target and the formatted message, or the target and `key: expr` when the
/// message holds something that changes (a count, a handle).
///
/// `warn_once!(target: "gap", "{name}; it draws as nothing")`
/// `warn_once!(target: "native_objects", key: handle, "object {handle:#x} ...")`
#[macro_export]
macro_rules! log_once {
    ($level:ident, target: $t:expr, key: $k:expr, $($arg:tt)+) => {
        if $crate::once::first(format_args!("{}\0{}", $t, $k)) {
            $crate::$level!(target: $t, $($arg)+);
        }
    };
    ($level:ident, target: $t:expr, $($arg:tt)+) => {
        if $crate::once::first(format_args!("{}\0{}", $t, format_args!($($arg)+))) {
            $crate::$level!(target: $t, $($arg)+);
        }
    };
}

#[macro_export]
macro_rules! warn_once {
    ($($arg:tt)+) => { $crate::log_once!(warn, $($arg)+) };
}

#[macro_export]
macro_rules! error_once {
    ($($arg:tt)+) => { $crate::log_once!(error, $($arg)+) };
}

#[macro_export]
macro_rules! debug_once {
    ($($arg:tt)+) => { $crate::log_once!(debug, $($arg)+) };
}

#[macro_export]
macro_rules! info_once {
    ($($arg:tt)+) => { $crate::log_once!(info, $($arg)+) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_new_once() {
        let seen = Seen::new();
        assert!(seen.first("a name"));
        assert!(!seen.first("a name"));
        assert!(seen.first("another name"));
        assert!(seen.first(7));
        assert!(!seen.first(7));
    }

    #[test]
    fn the_macros_log_once_by_text_and_by_key() {
        use crate::ring::{Query, Ring, RingLayer};
        use std::sync::Arc;
        use tracing_subscriber::layer::SubscriberExt;

        let ring = Arc::new(Ring::new(16));
        let subscriber = tracing_subscriber::registry().with(RingLayer::new(ring.clone()));
        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..3 {
                warn_once!(target: "once_test", "same text {}", 1);
            }
            warn_once!(target: "once_test", "same text {}", 2);
            for handle in [5u32, 5, 6] {
                warn_once!(target: "once_test", key: handle, "object {handle:#x} not drawn");
            }
        });
        let reply = ring.read(&Query::default());
        let texts: Vec<_> = reply.entries.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(
            texts,
            ["same text 1", "same text 2", "object 0x5 not drawn", "object 0x6 not drawn"]
        );
        assert!(reply.entries.iter().all(|e| e.level == "warn" && e.target == "once_test"));
    }
}
