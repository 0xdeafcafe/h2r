//! The host's FORGE as a member on Xbox Live sees it
//! (docs/extensions/game/party-lobby.md, "Other machines").
//!
//! FORGE is the one mode a member cannot tell from what retail
//! replicates. The leader marks its Live session as a Forge lobby's
//! (`flags: "forge"`, `live_proto::session::FORGE`), and a member reads the
//! mark from the session it joined as Live last answered it. Neither side
//! waits on the server.

use super::header::{Reading, Shown, live};
use super::{Place, RetailMode, Tab};

/// Whether this console's Live session is a Forge lobby's.
pub fn advertises(s: &Shown) -> bool {
    s.leader && s.place == Place::XboxLive && s.selected == Tab::Forge
}

/// Marks this console's Live session as the lobby `s` shows it; an
/// unchanged lobby sends nothing.
pub fn tell(s: &Shown) {
    if let Some(live) = live() {
        live.set_forge_lobby(advertises(s));
    }
}

/// Whether the lobby `r` can be another console's Forge lobby: a member's
/// custom lobby on Xbox Live.
pub fn may_be_forge(r: &Reading) -> bool {
    !r.leader && r.place == Place::XboxLive && r.retail == RetailMode::Custom
}

/// Whether the host's session is a Forge lobby's, as last read; false when
/// nothing says.
pub fn host_is_forge() -> bool {
    live().is_some_and(|live| live.cached_host_forge())
}
