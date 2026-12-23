//! The scenery update `10a2f0` (the `scen` descriptor's slot `+40`,
//! docs/engine/sim-objects/object-update-bodies-types.md) as a typed system over
//! [`SceneryHost`]: advance the animation block the body holds, look the
//! block's animation up, and wake the scenery for the post walk when that
//! animation has more than one frame.
//!
//! The animation block is [`AnimationBlock`], a record of the body at the
//! offset [`ObjectCore::ANIMATION_MANAGER`](crate::ObjectCore) names. The
//! host answers what the guest still owns: the animation advance `1cb710`,
//! the animation lookup `1daea0` and the wake `bba20`, each a callout
//! (`sim_bridge::sim_scenery`).

use std::future::Future;

guest_layout::record! {
    /// The animation block of an object's body (`body + animation_manager`),
    /// the fields the scenery update reads once the advance has run.
    pub struct AnimationBlock: 0x6c, storage = bytes {
        /// The animation graph's tag datum, all ones for none.
        tag @ 0x00: u32,
        /// The low half of the lookup key (the word at `+4`).
        key_low @ 0x04: u16,
        /// The animation index, `0xffff` for none (the key's high half).
        index @ 0x06: u16,
        /// Byte: bit 1 the block has ended; bits 0 and 3 clear keep a weapon's
        /// block counted as still playing.
        phase @ 0x11: u8,
        /// Byte: bit 0 the block is active (a weapon's update counts it as
        /// still playing).
        active @ 0x12: u8,
        /// Byte: bit 0 the block is playing.
        playing @ 0x14: u8,
        /// The state word, all ones for none.
        state @ 0x68: u32,
    }
}

impl AnimationBlock {
    /// The dword at `+4` the lookup `1daea0` takes on the stack.
    pub fn key(&self) -> u32 {
        u32::from(self.key_low()) | u32::from(self.index()) << 16
    }
}

/// Fields of an animation block past its record's end.
pub mod block_tail {
    use guest_layout::Off;

    /// Block `+64`: the blend's output (its address only).
    pub const BLEND_AT: u32 = 0x64;
    /// Block `+65`: non-zero once the pose is on.
    pub const POSE_ON: Off<u8> = Off::new(0x65);
    /// Block `+67`: bit 1 skips the blend.
    pub const POSE_FLAGS: Off<u8> = Off::new(0x67);
    /// Block `+6c`: bit 0 stops the post-state query, bit 4 is the object's own rate's.
    pub const FLAGS: Off<u8> = Off::new(0x6c);
    /// Block `+70`: the earlier state name.
    pub const STATE_NAME: Off<u32> = Off::new(0x70);
    /// Block `+7c`: the overlay name.
    pub const OVERLAY_NAME: Off<u32> = Off::new(0x7c);
}

const NONE: u32 = u32::MAX;

/// What the lookup answered: `eax`, and the animation's frame count
/// (`answer + 0x14`, signed 16 bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lookup {
    pub eax: u32,
    pub frames: i16,
}

/// What `10a2f0` returns: `al` (1 when it woke the scenery) over the high
/// bytes of the last `eax` retail left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub eax_hi: u32,
    pub woke: bool,
}

impl Outcome {
    pub fn eax(self) -> u32 {
        (self.eax_hi & !0xff) | u32::from(self.woke)
    }
}

/// The body fields and guest calls of `10a2f0`, answered by the caller.
pub trait SceneryHost {
    /// The body's address, the high bytes of `eax` when there is no block.
    fn body(&self) -> u32;
    /// Body `+12a`: the animation block's offset from the body, -1 none.
    fn manager(&self) -> i16;
    /// The block, as it is now (after the advance, once it has run).
    fn block(&self) -> AnimationBlock;
    /// The tag table's definition address for a tag datum.
    fn definition(&self, tag: u32) -> u32;
    /// `1cb710(callback, object, 0, 0, 0)` with `esi` the block's address;
    /// its `eax`.
    fn advance(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `1daea0(edx: definition, stack: key)`.
    fn lookup(&mut self, definition: u32, key: u32) -> impl Future<Output = Lookup> + Send;
    /// `bba20(eax: object)`, the wake for the post walk; its `eax`.
    fn wake(&mut self, object: u32) -> impl Future<Output = u32> + Send;
}

/// `10a2f0 (object: stack 0) -> al`; `ret 4`.
pub async fn update<H: SceneryHost>(host: &mut H, object: u32) -> Outcome {
    if host.manager() == -1 {
        return Outcome { eax_hi: host.body(), woke: false };
    }
    let advanced = host.advance(object).await;
    let block = host.block();
    let none = |eax| Outcome { eax_hi: eax, woke: false };
    if block.state() == NONE {
        return none(advanced);
    }
    let tag = block.tag();
    if tag == NONE || block.index() == 0xffff {
        return none(tag);
    }
    let definition = host.definition(tag);
    let answer = host.lookup(definition, block.key()).await;
    if answer.frames <= 1 {
        return none(answer.eax);
    }
    let eax = host.wake(object).await;
    Outcome { eax_hi: eax, woke: true }
}

#[cfg(test)]
mod tests;
