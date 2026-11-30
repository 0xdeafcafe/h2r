//! The dedicated host's side of the Live datagram tunnel, in the browser:
//! there is none. A dedicated host listens for its peers' WebSockets on a
//! TCP port (tunnel_host.rs), which a page cannot do, so every Winsock call
//! takes XNet's ordinary path and the actor channel has no peers
//! (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use super::{Network, Op, Result as WsaResult};
use actor_net::{Packet, WireError};
use live_proto::tunnel::ACTOR_PICK_MACHINE;
use runtime::Runtime;

/// An upstream pick: the peer, the machine id it speaks for and the message.
pub type ActorPick = (u32, [u8; ACTOR_PICK_MACHINE], Vec<u8>);

impl crate::Hle {
    /// No tunnel peers without a tunnel host.
    pub fn actor_tunnel_peers(&self, _tick: u32) -> Vec<(u32, bool)> {
        Vec::new()
    }

    /// No picks without a tunnel host.
    pub fn take_actor_tunnel_picks(&self) -> Vec<ActorPick> {
        Vec::new()
    }

    /// No peer to queue for: always `false`, as for a missing peer.
    pub fn send_actor_tunnel_packet(&self, _peer: u32, _packet: &Packet) -> Result<bool, WireError> {
        Ok(false)
    }
}

/// No tunnel work: every operation continues down XNet's ordinary path.
pub(super) fn dispatch(_network: &Network, _op: Op, _a: &[u32], _rt: &Runtime) -> Option<WsaResult<u32>> {
    None
}
