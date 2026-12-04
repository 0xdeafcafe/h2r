//! The Firefight director's scenarios over real and invented definitions:
//! the wave script on the rules VM ([`super::FirefightHost`]), a fake world
//! that applies commands a tick later as the host runtime does, and seeded
//! random matches.

mod common;

mod bonus;
mod director;
mod pods;
mod script;
mod sets;
mod ship;
mod skulls;
mod teams;
