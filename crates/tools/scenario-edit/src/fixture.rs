//! The invented caches of `scenario_core::fixture`, and the layered ones
//! the native viewport's tests draw.
pub use scenario_core::fixture::*;

#[cfg(feature = "native-preview")]
mod layered;
#[cfg(feature = "native-preview")]
pub use layered::*;
