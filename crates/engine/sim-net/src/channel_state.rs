//! Network channels, their observer slots and the connection's packet window.
//! Field readers are lazy. A closed channel may have no connection, and an
//! unused observer slot need not have a channel or an owner.

#[derive(Clone, Copy)]
pub struct ChannelState(pub u32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    Inactive,
    Opening,
    Remote,
}

impl ChannelState {
    pub fn endpoint(self) -> Endpoint {
        match self.0 {
            0 => Endpoint::Inactive,
            1 => Endpoint::Opening,
            _ => Endpoint::Remote,
        }
    }

    pub fn service<E>(
        self,
        service: Service,
        flags: impl FnOnce() -> Result<u8, E>,
    ) -> Result<ServiceAccess, E> {
        Ok(ServiceAccess(
            self.0 == 5 && ChannelFlags(flags()?).has(service),
        ))
    }
}

pub struct ServiceAccess(bool);

impl ServiceAccess {
    /// All four window queries read as zero when the service is absent.
    pub fn measure<E>(self, read: impl FnOnce() -> Result<i32, E>) -> Result<i32, E> {
        if self.0 { read() } else { Ok(0) }
    }
}

pub fn simulation_is_authority(authority: Option<u8>) -> bool {
    authority.is_some_and(|flag| flag != 0)
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Service {
    Connection = 8,
    Messages = 16,
}

#[derive(Clone, Copy)]
pub struct ChannelFlags(u8);

impl ChannelFlags {
    /// The two end pairs are mutually exclusive. The middle four bits
    /// form a dependency chain, with bit 2 excluding the connection.
    pub fn validate(bits: u32) -> Option<Self> {
        let flags = Self(u8::try_from(bits).ok()?);
        let connection = flags.has(Service::Connection);
        let messages = flags.has(Service::Messages);
        let valid = bits & 3 != 3
            && bits & 0xc0 != 0xc0
            && (!connection || bits & 4 == 0)
            && (connection || !messages)
            && (messages || bits & 32 == 0);
        valid.then_some(flags)
    }

    pub fn has(self, service: Service) -> bool {
        self.0 & service as u8 != 0
    }
}

pub struct SendWindow {
    pub newest: i32,
    pub acknowledged: i32,
}

impl SendWindow {
    pub fn packets(self) -> i32 {
        self.newest.wrapping_sub(self.acknowledged)
    }
}

pub struct SequenceRoom {
    pub distance: i32,
}

impl SequenceRoom {
    pub const HALF_RANGE: i32 = 128;

    pub fn new(newest: i32, confirmed: i32) -> Self {
        Self {
            distance: confirmed.wrapping_sub(newest),
        }
    }

    pub fn remaining(&self) -> i32 {
        self.distance.wrapping_add(Self::HALF_RANGE)
    }
}

pub struct MessageSpace {
    pub slots: i32,
}

impl MessageSpace {
    pub const SLOT_SHIFT: u32 = 5;

    pub fn new(produced: i32, consumed: i32) -> Self {
        Self {
            slots: consumed.wrapping_sub(produced).wrapping_add(512),
        }
    }

    pub fn bytes(&self) -> i32 {
        self.slots << Self::SLOT_SHIFT
    }
}

/// Acknowledgements can be due independently of payload data.
pub fn pending_acknowledgement<E>(
    receiving: bool,
    mut sequence: impl FnMut(Sequence) -> Result<i32, E>,
) -> Result<bool, E> {
    let pending = if receiving {
        let received = sequence(Sequence::Received)?;
        sequence(Sequence::Sent)? < received || sequence(Sequence::Confirmed)? < received
    } else {
        false
    };
    Ok(pending)
}

pub fn has_data_to_transmit(pending: bool, up_to_date: bool) -> bool {
    pending || !up_to_date
}

pub enum Sequence {
    Received,
    Sent,
    Confirmed,
}

pub const OBSERVER_SLOTS: u32 = crate::NetLimits::RETAIL.machines as u32 - 1;

pub trait ObserverChannels {
    type Error;
    fn active(&mut self, slot: u32) -> Result<bool, Self::Error>;
    fn channel(&mut self, slot: u32) -> Result<i32, Self::Error>;
    fn owners(&mut self, slot: u32, owner: u32) -> Result<u8, Self::Error>;
}

/// Packet notification looks up any active channel. The owner-specific
/// query additionally requires the corresponding bit in the owner set.
pub fn find_channel<R: ObserverChannels>(
    channels: &mut R,
    channel: i32,
    owner: Option<u32>,
) -> Result<Option<u32>, R::Error> {
    for slot in 0..OBSERVER_SLOTS {
        if !channels.active(slot)? || channels.channel(slot)? != channel {
            continue;
        }
        if let Some(owner) = owner {
            let mask = 1u32.wrapping_shl(owner) as u8;
            if channels.owners(slot, owner)? & mask == 0 {
                continue;
            }
        }
        return Ok(Some(slot));
    }
    Ok(None)
}

/// Smaller expansion scores sort first. Equal or unordered scores do
/// not precede each other.
pub fn expansion_precedes(first: f32, second: f32) -> bool {
    first < second
}

#[derive(Clone, Copy)]
pub enum LinkHeader {
    Plain,
    Tagged,
}

impl LinkHeader {
    pub fn bytes(self) -> i32 {
        match self {
            Self::Plain => 44,
            Self::Tagged => 45,
        }
    }
}

pub struct LinkSize {
    pub header: LinkHeader,
    pub padded: i32,
}

impl LinkSize {
    pub fn new(packet_type: u32, payload: i32) -> Self {
        let remainder = payload % 8;
        let padding = if remainder > 0 { 8 - remainder } else { 0 };
        Self {
            header: if packet_type == 3 {
                LinkHeader::Plain
            } else {
                LinkHeader::Tagged
            },
            padded: payload.wrapping_add(padding),
        }
    }

    pub fn with_header(&self, extra: i32) -> i32 {
        extra.wrapping_add(self.header.bytes())
    }

    pub fn on_wire(&self, extra: i32) -> i32 {
        self.with_header(extra).wrapping_add(self.padded)
    }
}

pub trait OutgoingPackets {
    type Error;
    fn retired(&mut self) -> Result<i32, Self::Error>;
    fn newest(&mut self) -> Result<i32, Self::Error>;
    fn count(&mut self) -> Result<i32, Self::Error>;
    fn head(&mut self, offset: i32) -> Result<i32, Self::Error>;
    fn capacity(&mut self, cursor: RingCursor) -> Result<i32, Self::Error>;
}

#[derive(Clone, Copy)]
pub struct RingCursor {
    pub offset: i32,
    pub head: i32,
}

impl RingCursor {
    pub fn position(self) -> i32 {
        self.offset.wrapping_add(self.head)
    }
}

pub enum PacketSlot {
    Missing,
    Found(i32),
    InvalidDivision,
}

/// Both the lookup and the send notification address the same ring.
pub fn outgoing_packet<R: OutgoingPackets>(
    packets: &mut R,
    sequence: i32,
) -> Result<PacketSlot, R::Error> {
    let retired = packets.retired()?;
    if sequence <= retired || sequence > packets.newest()? {
        return Ok(PacketSlot::Missing);
    }
    let offset = sequence.wrapping_sub(retired).wrapping_sub(1);
    let head = if packets.count()? == 0 {
        -1
    } else {
        packets.head(offset)?
    };
    let cursor = RingCursor { offset, head };
    let capacity = packets.capacity(cursor)?;
    Ok(match cursor.position().checked_rem(capacity) {
        None => PacketSlot::InvalidDivision,
        Some(-1) => PacketSlot::Missing,
        Some(index) => PacketSlot::Found(index),
    })
}

pub fn notify_packet_sent(outstanding: i32, packet_bytes: i32) -> i32 {
    outstanding.wrapping_add(packet_bytes)
}

/// Removing a binding only invalidates its session. There need not be
/// an identifier or key available when the session is being cleared.
pub enum OwnerKeyChange {
    Unbind,
    Bind { session: i32 },
}

impl OwnerKeyChange {
    pub fn for_session(session: i32) -> Self {
        match session {
            -1 => Self::Unbind,
            session => Self::Bind { session },
        }
    }
}
