//! `d6bc0`, the object's destruction as a typed kernel (docs/engine/
//! lifted-to-rust-map.md, slice K). Read at its address with `h2 disasm`;
//! the object is the stack's one word and it answers `eax` from its last
//! callee.
//!
//! In order: the depletion `d6800(object, owner, 1, 0)` (`owner` is the word
//! at `[0x467420]`); the object's damage information (`d5b60`); a zeroed
//! `0x34`-byte record on the stack; for each of the information's sections
//! (count `+bc`, records `0x38` bytes at `+c0`) whose flag byte `+4` has bit
//! 3 set, the section's effect `dae60(info, object, owner, index, record)`
//! with the one record, which the callee fills and the next call finds as it
//! was left; `e6460(object)` for an object whose type byte (`+aa`) is 0;
//! `d6b60(object)`; and `b8540(object)`, whose `eax` is the answer.

use std::future::Future;

/// The reads and calls the destruction makes.
pub trait DestroyedHost {
    /// The body's type byte (`+aa`).
    fn kind(&self) -> u8;
    /// `d5b60(object)`: the damage information, 0 for none (the Rust
    /// leaf, [`leaves::info`](super::leaves::info)).
    fn info(&mut self) -> u32;
    /// The word at `[0x467420]`.
    fn owner(&self) -> u32;
    /// The information's section count (`+bc`), read each time round the
    /// loop as retail does.
    fn count(&self, info: u32) -> i32;
    /// Byte `+4` of the information's section `index`.
    fn section_flags(&self, info: u32, index: u32) -> u8;
    /// Zeroes the `0x34`-byte record `dae60` fills (`rep stosd`).
    fn clear_record(&mut self);
    /// `d6800(object, owner, 1, 0)`.
    fn deplete(&mut self, owner: u32) -> impl Future<Output = ()> + Send;
    /// `dae60(info, object, owner, index, &record)`.
    fn section_effect(&mut self, info: u32, owner: u32, index: u32) -> impl Future<Output = ()> + Send;
    /// `e6460(object)`.
    fn unit_destroyed(&mut self) -> impl Future<Output = ()> + Send;
    /// `d6b60(object)`.
    fn detach_children(&mut self) -> impl Future<Output = ()> + Send;
    /// `b8540(object)`: its `eax`.
    fn finish(&mut self) -> impl Future<Output = u32> + Send;
}

/// `d6bc0 (object: stack 0) -> eax`; `ret 4`.
pub async fn destroyed<H: DestroyedHost>(host: &mut H) -> u32 {
    let first = host.owner();
    host.deplete(first).await;
    let info = host.info();
    host.clear_record();
    if info != 0 && host.count(info) > 0 {
        let mut index = 0u32;
        loop {
            if host.section_flags(info, index) & 8 != 0 {
                // `mov ecx, [467420]`: the word is read again each time.
                let owner = host.owner();
                host.section_effect(info, owner, index).await;
            }
            index += 1;
            if (index as i32) >= host.count(info) {
                break;
            }
        }
    }
    if host.kind() == 0 {
        host.unit_destroyed().await;
    }
    host.detach_children().await;
    host.finish().await
}

#[cfg(test)]
mod tests;
