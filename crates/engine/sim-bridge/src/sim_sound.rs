//! The sound table's bridge (docs/engine/sim-sound/sound-instances.md): the outside
//! sound entries as Rust bodies over `sim_sound::instances::Sounds`
//! ([`entries`]), the tick's sound phase, and the readers that hand the
//! table its inputs while tags, units and class state live in guest
//! memory. The table runs on every run; the game's own sound pool and
//! mixer loop never run.

pub mod ambience;
pub mod clock;
pub mod follow;
pub mod frame_clock;
pub mod entries;
pub mod gate;
pub mod guest_tags;
pub mod levels;
pub mod listeners;
pub mod lifecycle;
pub mod methods;
mod callback_abi;
pub mod channel_methods;
pub mod game_loops;
pub mod spatial_methods;
pub mod mixer_feed;
pub mod mouth;
pub mod owner_host;
pub mod playback;
pub mod promotion;
pub mod request;
pub mod reverb;
pub mod scalars;
pub mod scene;
pub mod units;
pub mod voice_fx;
