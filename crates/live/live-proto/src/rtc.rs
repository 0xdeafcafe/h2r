//! WebRTC peers: a browser's game traffic to another player's console over
//! a data channel (docs/live/live-hle/webrtc-peers.md).
//!
//! - Signalling goes through Live, scoped to one session:
//!   `POST /v1/sessions/{id}/rtc` sends one [`Outgoing`] and
//!   `GET /v1/sessions/{id}/rtc?after=<seq>` reads the [`Inbox`] of signals
//!   to the caller, both with a [`crate::lxm::SESSIONS_RTC`] bearer.
//! - A joiner offers to the session's host (`to: None`); the host answers
//!   the account that offered. One offer starts one link, named by the
//!   offerer's [`Outgoing::link`].
//! - A player who cannot have the session's map tells the host so in place
//!   of joining ([`Signal::Refused`]): it opens no link.
//! - On the data channel (unordered, no retransmits, so it behaves as UDP)
//!   each message is one game datagram: [`encode_frame`]'s channel byte
//!   (the XNet port offset, 0 to [`MAX_CHANNEL`]) and the payload.

use serde::{Deserialize, Serialize};

use crate::Xuid;
use crate::maps::MapId;

/// The data channel's label.
pub const CHANNEL_LABEL: &str = "h2";
/// The highest channel byte: the XNet port offsets, as the tunnel's.
pub const MAX_CHANNEL: u8 = crate::tunnel::MAX_PORT as u8;
/// The largest datagram a frame carries, as the tunnel's.
pub const MAX_PAYLOAD: usize = crate::tunnel::MAX_PAYLOAD;
/// The channel a QoS lookup and its answer ride (the responder at the
/// XNet base + 2).
pub const QOS_CHANNEL: u8 = 2;
/// The STUN servers every peer gathers its public candidates from. Free and
/// public; there is no TURN server, so two peers whose NATs both refuse a
/// direct path cannot connect.
pub const STUN_SERVERS: &[&str] = &["stun:stun.cloudflare.com:3478", "stun:stun.l.google.com:19302"];

/// How long the server keeps a signal for its recipient.
pub const SIGNAL_TTL_S: i64 = 60;
/// The most signals the server keeps for one recipient in one session; past
/// it the oldest go.
pub const INBOX_MAX: usize = 64;
/// The longest SDP or candidate line the server takes.
pub const MAX_SIGNAL_TEXT: usize = 16 * 1024;
/// The longest link id.
pub const MAX_LINK: usize = 64;
/// The longest refusal name.
pub const MAX_REFUSAL: usize = 32;

/// One signalling message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Signal {
    /// The joiner's session description.
    Offer { sdp: String },
    /// The host's.
    Answer { sdp: String },
    /// One ICE candidate (`candidate:...`, as `RTCIceCandidate.candidate`),
    /// with its media id when it has one.
    Candidate {
        candidate: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mid: Option<String>,
    },
    /// The link is over.
    Bye,
    /// The sender cannot have the session's map, so it does not join.
    Refused {
        map_id: MapId,
        /// The refusal's name, 1 to [`MAX_REFUSAL`] of `[a-z_]`, as
        /// `variant_base_missing`. Never a sentence: the host writes its
        /// own, so no player puts words on another's screen.
        code: String,
    },
}

impl Signal {
    /// The longest text it carries.
    pub fn text_len(&self) -> usize {
        match self {
            Signal::Offer { sdp } | Signal::Answer { sdp } => sdp.len(),
            Signal::Candidate { candidate, mid } => candidate.len() + mid.as_ref().map_or(0, String::len),
            Signal::Bye => 0,
            Signal::Refused { code, .. } => code.len(),
        }
    }

    /// Whether what it carries is well formed: a refusal's name is one. An
    /// SDP or a candidate is the peer's to read.
    pub fn valid(&self) -> bool {
        match self {
            Signal::Refused { code, .. } => {
                (1..=MAX_REFUSAL).contains(&code.len())
                    && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            }
            _ => true,
        }
    }
}

/// `POST /v1/sessions/{id}/rtc`'s body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outgoing {
    /// The recipient; None is the session's host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Xuid>,
    /// The offerer's name for the link, 1 to [`MAX_LINK`] of `[A-Za-z0-9_-]`.
    pub link: String,
    pub signal: Signal,
}

/// `POST /v1/sessions/{id}/rtc`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub seq: u64,
}

/// One signal to the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incoming {
    /// Increasing per server; read again with `?after=` the last one seen.
    pub seq: u64,
    pub from: Xuid,
    pub link: String,
    pub signal: Signal,
}

/// `GET /v1/sessions/{id}/rtc`'s answer: the signals to the caller after
/// `?after=`, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox {
    pub signals: Vec<Incoming>,
}

/// Whether `link` is a link id ([`Outgoing::link`]).
pub fn valid_link(link: &str) -> bool {
    (1..=MAX_LINK).contains(&link.len())
        && link
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// One game datagram as a data channel message.
pub fn encode_frame(channel: u8, payload: &[u8]) -> Option<Vec<u8>> {
    if channel > MAX_CHANNEL || payload.len() > MAX_PAYLOAD {
        return None;
    }
    let mut out = Vec::with_capacity(1 + payload.len());
    out.push(channel);
    out.extend_from_slice(payload);
    Some(out)
}

/// A data channel message's channel byte and datagram; None for one that
/// is no frame.
pub fn decode_frame(message: &[u8]) -> Option<(u8, &[u8])> {
    let (&channel, payload) = message.split_first()?;
    (channel <= MAX_CHANNEL && payload.len() <= MAX_PAYLOAD).then_some((channel, payload))
}

/// The first byte of the XNADDR's `abEnet` a browser's console carries
/// (locally administered, unicast; a native console's is 2,
/// `live-hle`'s `network::xnaddr`): a peer that can be reached only over a
/// WebRTC link.
pub const BROWSER_ENET: u8 = 0x0e;

/// Whether `xnaddr` (36 bytes) is a browser's ([`BROWSER_ENET`]).
pub fn browser_xnaddr(xnaddr: &[u8]) -> bool {
    xnaddr.len() == 36 && xnaddr[10] == BROWSER_ENET
}

/// The addresses a host gives the peers it hears over WebRTC links:
/// `10.78.x.y`, one per link, never on any wire.
pub const PEER_NET: [u8; 2] = [10, 78];

/// Whether `ip` is a WebRTC peer's address ([`PEER_NET`]).
pub fn peer_ip(ip: std::net::Ipv4Addr) -> bool {
    ip.octets()[..2] == PEER_NET
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_are_tagged_by_kind() {
        let o = Outgoing {
            to: None,
            link: "a1".into(),
            signal: Signal::Candidate { candidate: "candidate:1 1 udp 1 10.0.0.1 5000 typ host".into(), mid: Some("0".into()) },
        };
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!(v["signal"]["kind"], "candidate");
        assert_eq!(v.get("to"), None);
        assert_eq!(serde_json::from_value::<Outgoing>(v).unwrap(), o);
        let bye: Signal = serde_json::from_str(r#"{"kind":"bye"}"#).unwrap();
        assert_eq!(bye, Signal::Bye);
        assert!(serde_json::from_str::<Signal>(r#"{"kind":"offer"}"#).is_err());
    }

    #[test]
    fn a_refusal_carries_a_name_and_never_a_sentence() {
        let refused = |code: &str| Signal::Refused { map_id: MapId([0xab; 32]), code: code.into() };
        let r = refused("variant_base_missing");
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind": "refused", "map_id": "ab".repeat(32), "code": "variant_base_missing"})
        );
        assert_eq!(serde_json::from_value::<Signal>(v).unwrap(), r);
        assert!(r.valid());
        for bad in ["", "You lost.", "Variant", &"a".repeat(MAX_REFUSAL + 1)] {
            assert!(!refused(bad).valid(), "{bad:?}");
        }
    }

    #[test]
    fn frames_carry_a_channel_byte_up_to_the_last_xnet_port() {
        let f = encode_frame(3, b"hi").unwrap();
        assert_eq!(f, [3, b'h', b'i']);
        assert_eq!(decode_frame(&f), Some((3, &b"hi"[..])));
        assert_eq!(encode_frame(MAX_CHANNEL + 1, b""), None);
        assert_eq!(encode_frame(0, &vec![0; MAX_PAYLOAD + 1]), None);
        assert_eq!(decode_frame(&[7, 1]), None);
        assert_eq!(decode_frame(&[]), None);
    }

    #[test]
    fn link_ids_are_short_and_plain() {
        assert!(valid_link("Ab-9_z"));
        assert!(!valid_link(""));
        assert!(!valid_link("a b"));
        assert!(!valid_link(&"a".repeat(MAX_LINK + 1)));
    }

    #[test]
    fn a_browser_is_told_by_its_xnaddr() {
        let mut x = [0u8; 36];
        x[10] = 2;
        assert!(!browser_xnaddr(&x));
        x[10] = BROWSER_ENET;
        assert!(browser_xnaddr(&x));
        assert!(!browser_xnaddr(&x[..35]));
        assert!(peer_ip(std::net::Ipv4Addr::new(10, 78, 0, 1)));
        assert!(!peer_ip(std::net::Ipv4Addr::new(10, 77, 0, 1)));
    }
}
