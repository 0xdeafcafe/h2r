//! The live half of the Director. The pure planning and geometry are
//! `studio_director`'s; these modules talk to a running game.

pub use studio_director::director::{actions, gate, places, plan, policy, site, templates, terrain, trace};
pub mod expedition;
pub mod live;
pub mod obs;
