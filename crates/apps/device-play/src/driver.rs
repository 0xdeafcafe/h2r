//! What differs between a headset and a television: the tools that build,
//! install and start the app, and the folder both ends reach before the app
//! listens.

use std::net::IpAddr;

use device_link::pairing::{Listens, Where};

use crate::board::{Kind, Reach};
use crate::build::{App, Job};
use crate::route::Route;
use crate::tools::Fail;

/// A device that answers its tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Awake {
    pub reach: Reach,
    /// The device's end of the tool's own tunnel, where it has one. It works
    /// over a cable, the network or from device to device, whatever address
    /// the device has.
    pub tunnel: Option<IpAddr>,
}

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

    /// Brings the tool's connection to the device up, which finds one that
    /// its list has as away. Short: a device that is off is waited for no
    /// longer than one that answers takes.
    fn wake(&self, job: &Job) -> Result<Awake, Fail>;

    /// Whether the app is open there, on its screen or behind another.
    fn runs(&self, job: &Job, app: &App) -> Result<bool, Fail>;

    /// Brings the app to the device's screen. One that is open goes on where
    /// it was.
    fn bring(&self, job: &Job, app: &App) -> Result<(), Fail>;

    /// Where the port the app says it listens on is reached from here.
    fn reach(&self, job: &Job, at: &Where) -> Result<Vec<Route>, Fail>;
}

/// The Xbox has none: its recipe is one step (`crate::xbox`).
pub fn of(kind: Kind) -> Option<Box<dyn Driver>> {
    match kind {
        Kind::Phone | Kind::Tablet | Kind::AppleTv => Some(Box::new(crate::apple::Apple)),
        Kind::Quest => Some(Box::new(crate::quest::Quest)),
        Kind::Xbox => None,
    }
}
