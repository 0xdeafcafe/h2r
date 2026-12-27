//! Home (docs/apps/studio/home.md): where the user was, to carry on with,
//! between the ways in at the left ([`left`]) and what needs them at the
//! right ([`waits`]). Under the list is how far they are with the first
//! steps, and what can be made.
//!
//! While there is no disc the page asks for one ([`disc`]) in the place of
//! the list ([`was`]). In the browser it is [`browser`]: a page keeps no
//! list of what was open, so it has the levels of the disc in its place.

#[cfg(not(feature = "native"))]
mod browser;
#[cfg(not(feature = "native"))]
mod made;
#[cfg(feature = "native")]
mod disc;
#[cfg(feature = "native")]
mod left;
#[cfg(feature = "native")]
mod levels;
#[cfg(feature = "native")]
mod page;
mod parts;
#[cfg(all(test, feature = "native"))]
mod tests;
#[cfg(feature = "native")]
mod waits;
#[cfg(feature = "native")]
mod was;

#[cfg(not(feature = "native"))]
pub(super) use self::browser::{Home, Maps, busy, reading};
#[cfg(feature = "native")]
pub(super) use self::levels::Levels;
#[cfg(feature = "native")]
pub(super) use self::page::Home;
#[cfg(feature = "native")]
pub(super) use self::page::every_level;
#[cfg(feature = "native")]
pub(in crate::ui) use self::page::has_keys;
pub(super) use self::parts::Pen;
