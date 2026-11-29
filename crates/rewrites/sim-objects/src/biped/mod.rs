//! The biped update's typed systems (docs/engine/sim-world-design.md,
//! slice K3), each `async` over [`BipedHost`]. The host reads and writes the
//! guest's memory (a biped's body is read in place, byte for byte as retail
//! does) and answers the guest functions a system still needs; the live
//! host is `sim_bridge::sim_biped`.

use guest_layout::points;

pub mod actions;
pub mod look;
pub mod post;
pub mod state;

/// The "no object" handle.
pub const NONE: u32 = u32::MAX;

/// What the biped systems need of the guest: its memory and the guest
/// functions they call.
#[allow(async_fn_in_trait)]
pub trait BipedHost {
    fn read8(&self, addr: u32) -> u8;
    fn read16(&self, addr: u32) -> u16;
    fn read32(&self, addr: u32) -> u32;
    fn write8(&mut self, addr: u32, v: u8);
    fn write16(&mut self, addr: u32, v: u16);
    fn write32(&mut self, addr: u32, v: u32);

    /// The body of `object` in guest memory
    /// (`[[objects] + 0x44] + (object & ffff) * 12 + 8`).
    fn body(&self, object: u32) -> u32 {
        let array = self.read32(points::OBJECTS.base);
        let data = self.read32(array.wrapping_add(0x44));
        self.read32(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8))
    }

    /// A tag's data (`[[tags] + (datum & ffff) * 16 + 8]`).
    fn tag_data(&self, datum: u32) -> u32 {
        let tags = self.read32(points::TAG_ENTRIES.base);
        self.read32(tags.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
    }

    /// An action callback of the action table (`e6830`): `ecx` the object,
    /// `(object, index)` on the stack; its `al`.
    async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool;

    /// `e6900`: `eax` the object, `edi` an eight-word request.
    async fn request_action(&mut self, object: u32, request: [u32; 8]);
    /// `e5930`: `eax` the object.
    async fn timer_begin(&mut self, object: u32);
    /// `10f430`: `eax` 2, stack: the object, the four names last first,
    /// 0, 0.
    async fn timer_notice(&mut self, object: u32, names: [u32; 4]);
    /// `bfa40`: `eax` the object, stack: 0.
    async fn timer_unwake(&mut self, object: u32);
    /// `1faf30`: `eax` a block of the body.
    async fn timer_state_two(&mut self, block: u32);
    /// `ba1d0`: `eax` the object, `ecx` a three-word out frame, stack: 0;
    /// the frame.
    async fn root_velocity(&mut self, object: u32) -> [u32; 3];
    /// `e4d90`: `edx` 2, stack: the object, a kind, a float.
    async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32);

    /// `10f820`: `eax` the object; whether the look is held.
    async fn look_blocked(&mut self, object: u32) -> bool;
    /// `SIM_MARKER_TRANSFORMS`: `eax` the body, `ebx` a buffer whose words
    /// `+60..+6c` are `position` before and after, `ecx` 0, `esi` the node
    /// matrices, stack: the object, the marker name, 1; whether `ax` found
    /// it, and the position the buffer holds.
    async fn look_marker(&mut self, object: u32, body: u32, matrices: u32, name: u32, position: [u32; 3]) -> (bool, [u32; 3]);
    /// `cba50` (`UNIT_CLAMP_DIRECTION`): `eax` the object, stack: `&aim`
    /// (three words, clamped in place), 0.
    async fn look_clamp(&mut self, object: u32, aim: [u32; 3]) -> [u32; 3];
    /// `de080`: `esi` the body's `+7c`, `edx` `&aim`, `ecx` and `edi` two
    /// three-word frames it fills; the first two words of each.
    async fn look_basis(&mut self, node: u32, aim: [u32; 3]) -> ([u32; 2], [u32; 2]);

    /// `25aad0`: `eax` the actor, `edx` the actors' data, `ecx` `&rate`,
    /// stack: `&rate`; the rate (a float) it left there.
    async fn crouch_rate(&mut self, actor: u32, actors: u32, rate: u32) -> u32;
    /// `e4770`: `edi` the object, `esi` its body, stack: the object; `al`.
    async fn jump(&mut self, object: u32, body: u32) -> bool;
    /// `badc0`: `eax` the contact, stack: none (-1); the whole `eax`.
    async fn contact_accepts(&mut self, contact: u32) -> u32;
    /// `1c9c00`: `eax` the contact.
    async fn contact_notice(&mut self, contact: u32);
    /// `1fb6f0`: stack: the object; `al`.
    async fn contact_target(&mut self, object: u32) -> bool;
}

#[cfg(test)]
pub(crate) mod fake {
    //! A host over a byte map whose callouts are scripted.

    use super::BipedHost;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    #[derive(Default)]
    pub(crate) struct Fake {
        pub(crate) mem: HashMap<u32, u8>,
        pub(crate) body: u32,
        pub(crate) answers: HashMap<u32, bool>,
        pub(crate) calls: Vec<(u32, u32, u32)>,
        /// The other callouts, as `name(args)`.
        pub(crate) log: Vec<String>,
        /// What `root_velocity` answers.
        pub(crate) velocity: [u32; 3],
    }

    impl Fake {
        pub(crate) fn put(&mut self, at: u32, v: u32) {
            self.write32(at, v);
        }
    }

    impl BipedHost for Fake {
        fn read8(&self, a: u32) -> u8 {
            *self.mem.get(&a).unwrap_or(&0)
        }
        fn read16(&self, a: u32) -> u16 {
            u16::from_le_bytes([self.read8(a), self.read8(a + 1)])
        }
        fn read32(&self, a: u32) -> u32 {
            u32::from_le_bytes([self.read8(a), self.read8(a + 1), self.read8(a + 2), self.read8(a + 3)])
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.mem.insert(a, v);
        }
        fn write16(&mut self, a: u32, v: u16) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.mem.insert(a + i as u32, b);
            }
        }
        fn write32(&mut self, a: u32, v: u32) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.mem.insert(a + i as u32, b);
            }
        }
        fn body(&self, _: u32) -> u32 {
            self.body
        }
        async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool {
            self.calls.push((callback, object, index));
            self.answers[&index]
        }
        async fn request_action(&mut self, object: u32, request: [u32; 8]) {
            self.log.push(format!("request_action({object:#x}, {request:x?})"));
        }
        async fn timer_begin(&mut self, object: u32) {
            self.log.push(format!("timer_begin({object:#x})"));
        }
        async fn timer_notice(&mut self, object: u32, names: [u32; 4]) {
            self.log.push(format!("timer_notice({object:#x}, {names:x?})"));
        }
        async fn timer_unwake(&mut self, object: u32) {
            self.log.push(format!("timer_unwake({object:#x})"));
        }
        async fn timer_state_two(&mut self, block: u32) {
            self.log.push(format!("timer_state_two({block:#x})"));
        }
        async fn root_velocity(&mut self, object: u32) -> [u32; 3] {
            self.log.push(format!("root_velocity({object:#x})"));
            self.velocity
        }
        async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32) {
            self.log.push(format!("fall_impact({object:#x}, {kind}, {weight:#x})"));
        }
        async fn look_blocked(&mut self, _: u32) -> bool {
            false
        }
        async fn look_marker(&mut self, _: u32, _: u32, _: u32, _: u32, position: [u32; 3]) -> (bool, [u32; 3]) {
            (true, position)
        }
        async fn look_clamp(&mut self, _: u32, aim: [u32; 3]) -> [u32; 3] {
            aim
        }
        async fn look_basis(&mut self, _: u32, _: [u32; 3]) -> ([u32; 2], [u32; 2]) {
            ([0; 2], [0; 2])
        }
        async fn crouch_rate(&mut self, _: u32, _: u32, rate: u32) -> u32 {
            rate
        }
        async fn jump(&mut self, _: u32, _: u32) -> bool {
            false
        }
        async fn contact_accepts(&mut self, _: u32) -> u32 {
            0
        }
        async fn contact_notice(&mut self, _: u32) {}
        async fn contact_target(&mut self, _: u32) -> bool {
            false
        }
    }

    /// Runs a future whose host never waits.
    pub(crate) fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("a scripted host answers every callout at once"),
        }
    }
}
