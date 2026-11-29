//! Events: an event's priority for one viewing machine (`0x8b2a0`) and the
//! per-machine queue an event waits in until a packet carries it and the
//! machine acknowledges the packet.
//!
//! ```text
//!  0x8b2a0 (the events client's priority; the type's row from 0x4ced60, stride 0x14)
//!      every entity the event names must be ready on the machine     else: not sent
//!      row.fixed > 0                                                 => row.fixed
//!      span = row.high - row.low
//!      span > 0                                                      => relevance(entities, row.range) * span + row.low
//!      else                                                          => row.low
//! ```
//!
//! Relevance is [`crate::relevance::relevance`] over the event's entities
//! (the wrapper `0xa44b0` hands it the ids at `event + 0x10`). The readiness
//! checks of `0x8b2d6` (each named entity's row, two of the definition's
//! virtuals and `0x979f0`) are the caller's: it passes `ready`.
//!
//! The wire form of an event in a packet is the layer's own until the
//! events client's writer (`0xb5a70`) is read: a 3-bit tag
//! ([`crate::replicate::TAG_EVENT`]), the type in [`EVENT_KIND_BITS`] bits,
//! then the payload the type's codec ([`crate::events`]) wrote.

use crate::relevance::{Target, ViewerPlayer, relevance};
use crate::tuning::{EVENT_TYPES, NetTuning};
use crate::wire::index_bits;

/// Bits of an event type on the wire.
pub const EVENT_KIND_BITS: u32 = index_bits(EVENT_TYPES);

/// An event that waits longer than this for a machine that cannot take it
/// is dropped for that machine (**Design**: retail's expiry is not read).
pub const EXPIRY_MS: i32 = 10_000;

/// What `0x8b2a0` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventSend<'a> {
    pub kind: u16,
    /// The entities the event names (at most two), as the viewer sees them.
    pub targets: &'a [Target],
    /// Every named entity is ready on the machine.
    pub ready: bool,
}

/// `0x8b2a0`: the priority, or `None` when the event cannot be sent now.
pub fn event_priority(t: &NetTuning, s: &EventSend<'_>, viewer: &[ViewerPlayer]) -> Option<f32> {
    if !s.ready {
        return None;
    }
    let row = &t.events[usize::from(s.kind)];
    if row.fixed_priority > 0.0 {
        return Some(row.fixed_priority);
    }
    let span = row.high - row.low;
    // Retail's `xorps` zero stands in for the relevance when the span is
    // not over 0, so the product is the signed zero and the sum is `low`.
    let rel = if span > 0.0 { relevance(t, s.targets, row.range, viewer).value } else { 0.0 };
    Some(rel * span + row.low)
}

/// One event, its payload already written by its type's codec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetEvent {
    pub kind: u16,
    /// The entity ids it names (at most two).
    pub entities: Vec<u32>,
    payload: Vec<u8>,
    payload_bits: u32,
}

impl NetEvent {
    pub fn new(kind: u16, entities: Vec<u32>, payload: Vec<u8>, payload_bits: u32) -> Self {
        assert!(usize::from(kind) < EVENT_TYPES, "sim-net: event type {kind} (retail has {EVENT_TYPES})");
        assert!(entities.len() <= 2, "sim-net: an event names {} entities (retail's name at most two)", entities.len());
        assert!(
            payload.len() * 8 >= payload_bits as usize,
            "sim-net: an event payload of {payload_bits} bits in {} bytes",
            payload.len()
        );
        Self { kind, entities, payload, payload_bits }
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn payload_bits(&self) -> u32 {
        self.payload_bits
    }

    /// Bits it takes in a packet: the tag, the type and the payload.
    pub fn bits(&self) -> u32 {
        3 + EVENT_KIND_BITS + self.payload_bits
    }
}

/// An event waiting for one machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub serial: u64,
    pub event: NetEvent,
    /// The host clock when it was queued, ms.
    pub queued: i32,
    /// The sequence of the packet carrying it, until that packet is
    /// acknowledged or lost.
    pub flight: Option<u16>,
}

/// One machine's events, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventQueue {
    next_serial: u64,
    pending: Vec<Pending>,
}

impl EventQueue {
    pub fn push(&mut self, event: NetEvent, now: i32) -> u64 {
        let serial = self.next_serial;
        self.next_serial += 1;
        self.pending.push(Pending { serial, event, queued: now, flight: None });
        serial
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Pending> {
        self.pending.get(index)
    }

    /// Events not on a packet, with their index.
    pub fn waiting(&self) -> impl Iterator<Item = (usize, &Pending)> {
        self.pending.iter().enumerate().filter(|(_, p)| p.flight.is_none())
    }

    /// Drops events queued more than [`EXPIRY_MS`] before `now` that no
    /// packet carries.
    pub fn expire(&mut self, now: i32) {
        self.pending.retain(|p| p.flight.is_some() || now.wrapping_sub(p.queued) <= EXPIRY_MS);
    }

    pub fn mark_sent(&mut self, serial: u64, sequence: u16) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.serial == serial) {
            p.flight = Some(sequence);
        }
    }

    /// The packet carrying it arrived: it is done.
    pub fn ack(&mut self, serial: u64) {
        self.pending.retain(|p| p.serial != serial);
    }

    /// The packet carrying it was lost: it waits again.
    pub fn lost(&mut self, serial: u64) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.serial == serial) {
            p.flight = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relevance::Place;

    const T: NetTuning = NetTuning::RETAIL;

    fn viewer() -> [ViewerPlayer; 1] {
        [ViewerPlayer { unit: 9, position: [0.0; 3], forward: [0.0, 0.0, 1.0], zoom: 0xff }]
    }

    fn at(x: f32) -> Target {
        Target { handle: 3, place: Some(Place { position: [x, 0.0, 0.0], aimable: false }) }
    }

    #[test]
    fn an_event_not_ready_is_not_sent() {
        let s = EventSend { kind: 0, targets: &[at(1.0)], ready: false };
        assert_eq!(event_priority(&T, &s, &viewer()), None);
    }

    #[test]
    fn priority_runs_from_the_rows_low_to_its_high_by_relevance() {
        let row = T.events[0];
        let v = viewer();
        let near = event_priority(&T, &EventSend { kind: 0, targets: &[at(0.0)], ready: true }, &v).unwrap();
        let far = event_priority(&T, &EventSend { kind: 0, targets: &[at(500.0)], ready: true }, &v).unwrap();
        assert_eq!(far, row.low);
        assert!((near - row.high).abs() < 1e-6);
    }

    #[test]
    fn a_wire_event_takes_its_tag_type_and_payload() {
        let e = NetEvent::new(12, vec![1, 2], vec![0xff, 0x01], 9);
        assert_eq!(e.bits(), 3 + EVENT_KIND_BITS + 9);
        assert_eq!(EVENT_KIND_BITS, 5);
    }

    #[test]
    #[should_panic(expected = "names 3 entities")]
    fn an_event_naming_three_entities_panics() {
        NetEvent::new(0, vec![1, 2, 3], vec![], 0);
    }

    #[test]
    fn a_queued_event_waits_flies_and_is_done_or_waits_again() {
        let mut q = EventQueue::default();
        let s = q.push(NetEvent::new(1, vec![], vec![], 0), 0);
        assert_eq!(q.waiting().count(), 1);
        q.mark_sent(s, 7);
        assert_eq!(q.waiting().count(), 0);
        q.lost(s);
        assert_eq!(q.waiting().count(), 1);
        q.mark_sent(s, 8);
        q.ack(s);
        assert!(q.is_empty());
    }

    #[test]
    fn an_unsent_event_expires() {
        let mut q = EventQueue::default();
        q.push(NetEvent::new(1, vec![], vec![], 0), 0);
        q.expire(EXPIRY_MS);
        assert_eq!(q.len(), 1);
        q.expire(EXPIRY_MS + 1);
        assert!(q.is_empty());
    }
}
