//! What the host desktop, or the browser, offers an app, behind one typed
//! interface (docs/platform/host-shell/host-shell.md). An app asks here and
//! never names a platform itself.

mod machine;

pub use machine::{Machine, Memory, Power, Pressure, machine};
