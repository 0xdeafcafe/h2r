//! What differs between a headset and a television: the tools that build,
//! install and start the app, and the folder both ends reach before the app
//! listens.

use std::net::SocketAddr;

use device_link::pairing::{Listens, Where};

use crate::board::Kind;
use crate::build::{App, Job};
use crate::tools::Fail;

pub trait Driver: Send + Sync {
    /// What has to be there before anything begins. Quick.
    fn check(&self, job: &Job) -> Result<(), Fail>;

    /// The app as the sources are now. What is current is left as it is.
    fn build(&self, job: &Job) -> Result<App, Fail>;

    /// The id of the app that is built, when it is made of the sources as
    /// they are now: asked without building.
    fn current(&self, job: &Job) -> Result<Option<String>, Fail>;

    /// The app that was built last, current or not.
    fn known(&self, job: &Job) -> Result<Option<App>, Fail>;

    /// Whether the device has exactly this app.
    fn has(&self, job: &Job, app: &App) -> Result<bool, Fail>;

    /// Puts it there. Its files, with the saves, stay.
    fn install(&self, job: &Job, app: &App) -> Result<(), Fail>;

    /// Who can reach the port the app listens on.
    fn listens(&self) -> Listens;

    /// Puts a small file in the folder the app and this computer share.
    fn give(&self, job: &Job, app: &App, name: &str, bytes: &[u8]) -> Result<(), Fail>;

    /// Reads one back.
    fn take(&self, job: &Job, app: &App, name: &str) -> Result<Vec<u8>, Fail>;

    /// Opens the app. One that is open is ended first.
    fn start(&self, job: &Job, app: &App) -> Result<(), Fail>;

    /// Where the port the app says it listens on is reached from here.
    fn reach(&self, job: &Job, at: &Where) -> Result<Vec<SocketAddr>, Fail>;
}

/// The Xbox has none: its recipe is one step (`crate::xbox`).
pub fn of(kind: Kind) -> Option<Box<dyn Driver>> {
    match kind {
        Kind::Phone | Kind::Tablet | Kind::AppleTv => Some(Box::new(crate::apple::Apple)),
        Kind::Quest => Some(Box::new(crate::quest::Quest)),
        Kind::Xbox => None,
    }
}
