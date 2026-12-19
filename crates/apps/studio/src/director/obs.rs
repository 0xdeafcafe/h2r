//! The Director's game link is `incursion_live`'s; Studio adds the lab
//! relay behind a `lab://` endpoint.
pub use incursion_live::director::obs::*;

/// Lets [`ClientLink`] reach a lab game through `play::link`'s relay.
/// Called once as the app starts ([`crate::App::new`]).
pub(crate) fn register_lab_relay() {
    #[cfg(unix)]
    set_lab_opener(|endpoint, timeout| {
        crate::play::link::lab_client(endpoint, timeout)
            .map(|(client, hold)| (client, Box::new(hold) as Box<dyn std::any::Any + Send>))
    });
}
