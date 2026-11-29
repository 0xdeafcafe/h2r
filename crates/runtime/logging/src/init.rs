//! Installing the subscriber: filter, stderr, ring, JSON lines file.

use std::sync::{Arc, OnceLock};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::ring::{CAPACITY, Ring, RingLayer};

/// The level filter, in `EnvFilter` syntax: `warn`, `info,native_lights=debug`.
pub const ENV_FILTER: &str = "H2_LOG";
/// A path to append JSON lines to, for agents.
pub const ENV_JSON: &str = "H2_LOG_JSON";

static RING: OnceLock<Arc<Ring>> = OnceLock::new();

/// The process-wide ring `log.read` reads.
pub fn ring() -> Arc<Ring> {
    RING.get_or_init(|| Arc::new(Ring::new(CAPACITY))).clone()
}

/// [`init_with`] at `info`.
pub fn init() {
    init_with("info");
}

/// Installs the subscriber once; a later call does nothing. `H2_LOG` wins
/// over `default`. A filter that does not parse is reported on stderr and
/// `default` is used.
pub fn init_with(default: &str) {
    static DONE: OnceLock<()> = OnceLock::new();
    if DONE.set(()).is_err() {
        return;
    }
    let filter = match std::env::var(ENV_FILTER) {
        Ok(spec) => EnvFilter::try_new(&spec).unwrap_or_else(|why| {
            eprintln!("{ENV_FILTER}={spec:?} is not a filter ({why}); using {default}");
            EnvFilter::new(default)
        }),
        Err(_) => EnvFilter::new(default),
    };
    let mut ring_layer = RingLayer::new(ring());
    if let Some(path) = std::env::var_os(ENV_JSON).filter(|p| !p.is_empty()) {
        match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => ring_layer = ring_layer.with_json(file),
            Err(why) => eprintln!("{ENV_JSON}={path:?}: {why}; no JSON lines file"),
        }
    }
    let stderr = tracing_subscriber::fmt::layer()
        .compact()
        .without_time()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr);
    // A subscriber another part already set (a test harness) stays.
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(stderr)
        .with(ring_layer)
        .try_init();
}
