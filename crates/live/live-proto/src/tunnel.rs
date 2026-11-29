//! Dedicated host datagrams: one frame per binary WebSocket message, and,
//! when the host offers it, the same frames as UDP datagrams beside the
//! WebSocket (docs/live/netcode-options.md, "The datagram path").

pub const MAX_PAYLOAD: usize = 1264;
pub const HEADER_LEN: usize = 8;
pub const MAX_PORT: u16 = 6;

/// An upgrade opts in to the actor channel. The host acknowledges the
/// offered version by appending it to its four-byte binary Hello payload.
pub const ACTOR_CHANNEL_HEADER: &str = "x-h2-actor-channel";
pub const ACTOR_CHANNEL_VERSION: u8 = 1;
pub const ACTOR_CHANNEL_OFFER: &str = "1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Datagram = 0,
    Hello = 1,
    Bye = 2,
    Actor = 3,
    ActorKeyRequest = 4,
    /// Client to host, on a negotiated actor channel: one upstream actor
    /// message. Its payload is the sending machine's id
    /// ([`ACTOR_PICK_MACHINE`] bytes) and then the message
    /// ([`ACTOR_PICK_MESSAGE_MAX`] bytes at most; a loadout pick is three).
    ActorPick = 5,
    /// The datagram path only: a client's probe, and the host's echo of it.
    /// It binds the client's UDP source to its peer and keeps the path
    /// alive; never on the WebSocket.
    DatagramProbe = 6,
}

/// The token that opens every datagram on the UDP path: it names the
/// WebSocket connection the datagram belongs to, so a datagram from any
/// source is the authenticated peer's or nobody's.
pub const DATAGRAM_TOKEN: usize = 16;
/// The tag that opens a [`DatagramOffer`] in the host's hello payload.
pub const DATAGRAM_OFFER_TAG: u8 = 0xd1;
/// The offer's length in the hello: tag, IPv4, port, token.
pub const DATAGRAM_OFFER_LEN: usize = 1 + 4 + 2 + DATAGRAM_TOKEN;
/// The longest UDP datagram: token, frame header, payload.
pub const DATAGRAM_MAX: usize = DATAGRAM_TOKEN + HEADER_LEN + MAX_PAYLOAD;
/// A path is down once nothing valid came over it for this long; both ends
/// fall back to the WebSocket until it is heard again.
pub const DATAGRAM_SILENCE: std::time::Duration = std::time::Duration::from_secs(3);
/// The client's probe period while its path is up.
pub const DATAGRAM_PROBE_UP: std::time::Duration = std::time::Duration::from_secs(1);
/// The client's probe period while its path is not yet up, or lost.
pub const DATAGRAM_PROBE_DOWN: std::time::Duration = std::time::Duration::from_millis(250);

/// The host's offer of the UDP path, appended to its hello. An unspecified
/// IPv4 means the host of the tunnel URL.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DatagramOffer {
    pub ip: std::net::Ipv4Addr,
    pub port: u16,
    pub token: [u8; DATAGRAM_TOKEN],
}

impl DatagramOffer {
    pub fn encode(&self) -> [u8; DATAGRAM_OFFER_LEN] {
        let mut out = [0; DATAGRAM_OFFER_LEN];
        out[0] = DATAGRAM_OFFER_TAG;
        out[1..5].copy_from_slice(&self.ip.octets());
        out[5..7].copy_from_slice(&self.port.to_le_bytes());
        out[7..].copy_from_slice(&self.token);
        out
    }

    /// The offer, or `None` for anything but exactly one well-formed offer.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != DATAGRAM_OFFER_LEN || bytes[0] != DATAGRAM_OFFER_TAG {
            return None;
        }
        let port = u16::from_le_bytes([bytes[5], bytes[6]]);
        (port != 0).then(|| Self {
            ip: std::net::Ipv4Addr::new(bytes[1], bytes[2], bytes[3], bytes[4]),
            port,
            token: bytes[7..].try_into().expect("the offer's token"),
        })
    }
}

/// A fresh connection token from the OS random source.
pub fn datagram_token() -> [u8; DATAGRAM_TOKEN] {
    let mut token = [0; DATAGRAM_TOKEN];
    getrandom::fill(&mut token).expect("the OS random source failed");
    token
}

/// One UDP datagram: the connection's token, then the frame.
pub fn encode_datagram(token: &[u8; DATAGRAM_TOKEN], frame: &Frame) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(DATAGRAM_TOKEN + HEADER_LEN + frame.payload.len());
    bytes.extend_from_slice(token);
    bytes.extend_from_slice(&encode(frame));
    bytes
}

/// A UDP datagram's token and frame. Only [`Kind::Datagram`] and
/// [`Kind::DatagramProbe`] travel this way; the rest stay on the WebSocket.
pub fn decode_datagram(bytes: &[u8]) -> Result<([u8; DATAGRAM_TOKEN], Frame), TunnelError> {
    let Some((token, rest)) = bytes.split_at_checked(DATAGRAM_TOKEN) else {
        return Err(TunnelError::Truncated(bytes.len()));
    };
    let frame = decode(rest)?;
    if !matches!(frame.kind, Kind::Datagram | Kind::DatagramProbe) {
        return Err(TunnelError::Kind(frame.kind as u8));
    }
    Ok((token.try_into().expect("split at the token"), frame))
}

/// The machine id that opens an [`Kind::ActorPick`] payload: the six bytes
/// of the player's machine, which the game replicates to every machine, so
/// the host finds the roster slots the sender sits in.
pub const ACTOR_PICK_MACHINE: usize = 6;
/// The longest message after the machine id.
pub const ACTOR_PICK_MESSAGE_MAX: usize = 16;

/// Whether `payload` is a well-formed [`Kind::ActorPick`] payload: a
/// machine id and one to [`ACTOR_PICK_MESSAGE_MAX`] message bytes.
pub fn actor_pick_fits(payload: &[u8]) -> bool {
    (ACTOR_PICK_MACHINE + 1..=ACTOR_PICK_MACHINE + ACTOR_PICK_MESSAGE_MAX).contains(&payload.len())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub kind: Kind,
    /// Destination channel offset from the XNet base port.
    pub port: u16,
    pub peer: u32,
    pub payload: Vec<u8>,
}

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum TunnelError {
    #[error("truncated tunnel frame ({0} bytes)")]
    Truncated(usize),
    #[error("unsupported tunnel version {0}")]
    Version(u8),
    #[error("unknown tunnel kind {0}")]
    Kind(u8),
    #[error("invalid tunnel port offset {0}")]
    Port(u16),
    #[error("tunnel payload too large ({0} bytes)")]
    Oversize(usize),
}

/// Serializes a frame. Callers enforce the channel and payload limits before sending.
pub fn encode(frame: &Frame) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_LEN + frame.payload.len());
    bytes.extend_from_slice(&[1, frame.kind as u8]);
    bytes.extend_from_slice(&frame.port.to_le_bytes());
    bytes.extend_from_slice(&frame.peer.to_le_bytes());
    bytes.extend_from_slice(&frame.payload);
    bytes
}

pub fn decode(bytes: &[u8]) -> Result<Frame, TunnelError> {
    let Some((header, payload)) = bytes.split_at_checked(HEADER_LEN) else {
        return Err(TunnelError::Truncated(bytes.len()));
    };
    if header[0] != 1 {
        return Err(TunnelError::Version(header[0]));
    }
    let kind = match header[1] {
        0 => Kind::Datagram,
        1 => Kind::Hello,
        2 => Kind::Bye,
        3 => Kind::Actor,
        4 => Kind::ActorKeyRequest,
        5 => Kind::ActorPick,
        6 => Kind::DatagramProbe,
        other => return Err(TunnelError::Kind(other)),
    };
    let port = u16::from_le_bytes([header[2], header[3]]);
    if port > MAX_PORT {
        return Err(TunnelError::Port(port));
    }
    if payload.len() > MAX_PAYLOAD {
        return Err(TunnelError::Oversize(payload.len()));
    }
    Ok(Frame {
        kind,
        port,
        peer: u32::from_le_bytes([header[4], header[5], header[6], header[7]]),
        payload: payload.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_datagram_uses_little_endian_fields_and_raw_payload() {
        let frame = Frame {
            kind: Kind::Datagram,
            port: 6,
            peer: 0x12345678,
            payload: vec![0, 0xff],
        };
        let wire = [1, 0, 6, 0, 0x78, 0x56, 0x34, 0x12, 0, 0xff];
        assert_eq!(encode(&frame), wire);
        assert_eq!(decode(&wire), Ok(frame));
    }

    #[test]
    fn every_kind_and_channel_round_trips_at_both_payload_limits() {
        for (tag, kind) in [
            Kind::Datagram,
            Kind::Hello,
            Kind::Bye,
            Kind::Actor,
            Kind::ActorKeyRequest,
            Kind::ActorPick,
            Kind::DatagramProbe,
        ]
        .into_iter()
        .enumerate()
        {
            for port in 0..=MAX_PORT {
                for size in [0, 1, MAX_PAYLOAD] {
                    let frame = Frame {
                        kind,
                        port,
                        peer: u32::MAX,
                        payload: vec![0xaa; size],
                    };
                    let bytes = encode(&frame);
                    assert_eq!(bytes[1], tag as u8);
                    assert_eq!(bytes.len(), HEADER_LEN + size);
                    assert_eq!(decode(&bytes), Ok(frame));
                }
            }
        }
    }

    #[test]
    fn the_pick_frame_is_kind_five_and_holds_a_machine_then_a_message() {
        let mut payload = vec![2, 0, 0, 0, 0, 9];
        payload.extend([3, 0, 1]);
        let frame = Frame {
            kind: Kind::ActorPick,
            port: 0,
            peer: 0,
            payload: payload.clone(),
        };
        let mut wire = vec![1, 5, 0, 0, 0, 0, 0, 0];
        wire.extend(&payload);
        assert_eq!(encode(&frame), wire);
        assert_eq!(decode(&wire), Ok(frame));
        assert!(actor_pick_fits(&payload));
        assert!(!actor_pick_fits(&payload[..ACTOR_PICK_MACHINE]));
        assert!(!actor_pick_fits(&[0; ACTOR_PICK_MACHINE + ACTOR_PICK_MESSAGE_MAX + 1]));
        assert!(actor_pick_fits(&[0; ACTOR_PICK_MACHINE + ACTOR_PICK_MESSAGE_MAX]));
    }

    #[test]
    fn every_short_header_is_truncated() {
        for len in 0..HEADER_LEN {
            assert_eq!(
                decode(&[1; HEADER_LEN][..len]),
                Err(TunnelError::Truncated(len))
            );
        }
    }

    #[test]
    fn rejects_other_versions_kinds_offsets_and_oversize_messages() {
        for byte in 0..=255 {
            if byte != 1 {
                assert_eq!(
                    decode(&[byte, 0, 0, 0, 0, 0, 0, 0]),
                    Err(TunnelError::Version(byte))
                );
            }
            if byte > Kind::DatagramProbe as u8 {
                assert_eq!(
                    decode(&[1, byte, 0, 0, 0, 0, 0, 0]),
                    Err(TunnelError::Kind(byte))
                );
            }
        }
        for port in [7u16, 256, u16::MAX] {
            let [lo, hi] = port.to_le_bytes();
            assert_eq!(
                decode(&[1, 0, lo, hi, 0, 0, 0, 0]),
                Err(TunnelError::Port(port))
            );
        }
        let mut bytes = vec![0; HEADER_LEN + MAX_PAYLOAD + 1];
        bytes[0] = 1;
        assert_eq!(decode(&bytes), Err(TunnelError::Oversize(MAX_PAYLOAD + 1)));
    }

    #[test]
    fn the_datagram_offer_is_tag_ip_port_token() {
        let offer = DatagramOffer {
            ip: std::net::Ipv4Addr::new(203, 0, 113, 7),
            port: 0x7d00,
            token: [0x5a; DATAGRAM_TOKEN],
        };
        let bytes = offer.encode();
        assert_eq!(&bytes[..7], &[DATAGRAM_OFFER_TAG, 203, 0, 113, 7, 0x00, 0x7d]);
        assert_eq!(DatagramOffer::decode(&bytes), Some(offer));
        assert_eq!(DatagramOffer::decode(&bytes[..DATAGRAM_OFFER_LEN - 1]), None);
        let mut zero_port = bytes;
        zero_port[5..7].copy_from_slice(&[0, 0]);
        assert_eq!(DatagramOffer::decode(&zero_port), None);
        let mut wrong_tag = bytes;
        wrong_tag[0] = ACTOR_CHANNEL_VERSION;
        assert_eq!(DatagramOffer::decode(&wrong_tag), None);
    }

    #[test]
    fn a_udp_datagram_is_the_token_then_the_frame_and_carries_only_datagrams() {
        let token = [7; DATAGRAM_TOKEN];
        let frame = Frame {
            kind: Kind::Datagram,
            port: 1,
            peer: 9,
            payload: vec![1, 2, 3],
        };
        let bytes = encode_datagram(&token, &frame);
        assert_eq!(&bytes[..DATAGRAM_TOKEN], &token);
        assert_eq!(&bytes[DATAGRAM_TOKEN..], encode(&frame).as_slice());
        assert_eq!(decode_datagram(&bytes), Ok((token, frame)));
        let probe = Frame {
            kind: Kind::DatagramProbe,
            port: 0,
            peer: 0,
            payload: vec![],
        };
        assert_eq!(decode_datagram(&encode_datagram(&token, &probe)), Ok((token, probe)));
        let hello = Frame {
            kind: Kind::Hello,
            port: 0,
            peer: 0,
            payload: vec![],
        };
        assert_eq!(decode_datagram(&encode_datagram(&token, &hello)), Err(TunnelError::Kind(1)));
        assert_eq!(decode_datagram(&token[..5]), Err(TunnelError::Truncated(5)));
        let full = Frame {
            kind: Kind::Datagram,
            port: 0,
            peer: 0,
            payload: vec![0; MAX_PAYLOAD],
        };
        assert_eq!(encode_datagram(&token, &full).len(), DATAGRAM_MAX);
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(datagram_token(), datagram_token());
    }
}
