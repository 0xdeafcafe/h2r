//! The three per-effect bodies the effect walk runs in Rust, as typed
//! kernels over typed guest callouts (docs/engine/sim-effects/effects-parts.md, "The
//! per-effect bodies"; docs/engine/sim-objects/object-update.md, "Typed guest
//! callouts"): the alive test `1794e0`, the cull `179730` and the delete
//! `1774f0`. Each is `async` over a host trait whose reads are the
//! effect's fields and whose `async` methods are the guest functions the
//! body calls, in retail order. The walk's hosts are
//! `engine::effects_seam` (a `World` row's callouts); the cull and the
//! delete also run as guest entries for the lifted callers that remain
//! (`sim_bridge::sim_effect_bodies`).

use std::future::Future;

pub use crate::table::{NONE, flag};

/// The effect's fields and callees `1794e0` reads and calls.
pub trait AliveHost {
    /// The object `+48`.
    fn object(&self) -> u32;
    /// The flags word `+2`, as it stands.
    fn flags(&self) -> u16;
    /// The definition's flags dword `+0`.
    fn definition_flags(&self) -> u32;
    /// The two function indices `+10` and `+14`, and the colour function
    /// `+18`.
    fn function_a(&self) -> u32;
    fn function_b(&self) -> u32;
    fn colour_function(&self) -> u16;
    /// `badc0(-1)` with `eax` the object: whether the object is there.
    fn object_valid(&mut self, object: u32) -> impl Future<Output = bool>;
    /// `baf80` (`ecx` the object): `eax`, the object's handle.
    fn object_datum(&mut self, object: u32) -> impl Future<Output = u32>;
    /// The effect takes its object's placement: with the object's body
    /// bit 8, its offset `+30..+3c` and location `+1c`, `+20` from the
    /// body's `+88` and `+28`, `+2c`; otherwise -1 and the default marker.
    /// `datum` is `object_datum`'s answer.
    fn follow(&mut self, datum: u32);
    /// `1794a0(object)`: `al`.
    fn active(&mut self) -> impl Future<Output = bool>;
    /// `bab40(object, function, &value)`: the first value (`second` false,
    /// `+10` into `+6c`) or the second (`+14` into `+70`); `al`.
    fn function_value(&mut self, second: bool) -> impl Future<Output = bool>;
    /// `bad50` (`eax` the object, `edi` the colour function, `esi` the
    /// effect's `+24`).
    fn change_colour(&mut self) -> impl Future<Output = ()>;
    /// No function values: `+6c` and `+70` zero, and with a colour
    /// function the default colour into `+24`.
    fn no_values(&mut self);
    /// `177260(0)`.
    fn restart(&mut self) -> impl Future<Output = ()>;
    /// `177310(handle)`.
    fn stop(&mut self) -> impl Future<Output = ()>;
    /// `177610` (`eax` the handle): `al`.
    fn retire(&mut self) -> impl Future<Output = bool>;
    /// `3ddd0(datum)`, and from the render-state record it names (when it
    /// names one and the record's byte `+2` is set) `+2c` into `+104` and
    /// `+28` into `+108`.
    fn light(&mut self, datum: u32) -> impl Future<Output = ()>;
    /// `1774f0` on this effect.
    fn delete(&mut self) -> impl Future<Output = ()>;
}

/// `1794e0 (effect: stack 0) -> al`: the effect's object bookkeeping before
/// its update; true when the effect is gone (docs/engine/sim-effects/effects-parts.md).
///
/// With an object (`+48` not -1):
///
/// 1. `badc0` false: the effect is deleted and the answer is true;
/// 2. the object's placement ([`AliveHost::follow`]);
/// 3. with [`flag::KEEP_A`] or [`flag::KEEP_B`], `1794a0`: true reads the
///    two function values and the change colour, false zeroes the values;
/// 4. then, by the definition's bit 0 and the effect's bits: ended
///    (`177610`, true answers true), stopped (`177310`) or restarted
///    (`177260`);
/// 5. with the definition's bit 3 or 4, the render-state record's words.
pub async fn alive<H: AliveHost>(host: &mut H) -> bool {
    /// The labels of retail's tail, in the order they lead to one another.
    enum Step {
        /// `17962b`: the definition's bit 0 ends the effect; else a
        /// restart unless the effect is stopped.
        Definition,
        /// `179677`: stopped asks the end when ending, else stops.
        Flags,
        /// `17968c`: asks the end; true answers "gone".
        Retire,
        /// `1796ae`: the render-state record.
        Light,
    }
    let object = host.object();
    if object == NONE {
        return false;
    }
    if !host.object_valid(object).await {
        host.delete().await;
        return true;
    }
    let datum = host.object_datum(object).await;
    host.follow(datum);
    let mut step = if host.flags() & (flag::KEEP_A | flag::KEEP_B) == 0 {
        Step::Light
    } else if !host.active().await {
        host.no_values();
        Step::Definition
    } else {
        let first = host.function_a() == 0 || host.function_value(false).await;
        host.function_value(true).await;
        if host.colour_function() != 0 {
            host.change_colour().await;
        }
        if first { Step::Flags } else { Step::Definition }
    };
    loop {
        step = match step {
            Step::Definition => {
                if host.definition_flags() & 1 != 0 {
                    Step::Retire
                } else {
                    if host.flags() & flag::STOPPED == 0 {
                        host.restart().await;
                    }
                    Step::Light
                }
            }
            Step::Flags => {
                let word = host.flags();
                if word & flag::STOPPED == 0 {
                    Step::Light
                } else if word & flag::ENDING != 0 {
                    Step::Retire
                } else {
                    host.stop().await;
                    Step::Light
                }
            }
            Step::Retire => {
                if host.retire().await {
                    return true;
                }
                Step::Light
            }
            Step::Light => {
                let def = host.definition_flags();
                if def & 8 != 0 || def & 0x10 != 0 {
                    let object = host.object();
                    if host.object_valid(object).await {
                        let datum = host.object_datum(object).await;
                        host.light(datum).await;
                    }
                }
                return false;
            }
        };
    }
}

/// The effect's fields and callees `179730` reads and calls.
pub trait CullHost {
    /// The flags word `+2`, as it stands.
    fn flags(&self) -> u16;
    /// Writes the flags' low byte `+2`.
    fn set_flags_low(&mut self, v: u8);
    /// The cluster word `+20`.
    fn cluster(&self) -> u16;
    /// The object `+48`.
    fn object(&self) -> u32;
    /// The definition's flags dword `+0`.
    fn definition(&self) -> u32;
    /// The split-screen record `[510c50]` exists and its byte `+5` is set.
    fn split_hidden(&self) -> bool;
    /// `3eb20` (`edx` the cluster word sign-extended): `al`.
    fn cluster_test(&mut self, cluster: u16) -> impl Future<Output = bool>;
    /// `11c080` when `second`, else `11c050` (`eax` the datum's `+1c`):
    /// `al`.
    fn seen_test(&mut self, second: bool) -> impl Future<Output = bool>;
    /// `177610` (`eax` the handle): `al`.
    fn retire(&mut self) -> impl Future<Output = bool>;
}

/// `179730 (effect: ebx) -> al`: whether the walk skips the effect.
///
/// `seen` starts true and is worked out only for an effect with a cluster
/// word: a true `3eb20` with an object, or a hidden split screen, makes it
/// false; otherwise it is the inverse of `11c080`/`11c050` by the
/// definition's bit 2. When it differs from [`flag::SEEN`] the bit follows
/// it; a bit newly set with neither [`flag::KEEP_A`] nor [`flag::KEEP_B`]
/// asks `177610`, whose answer is the result.
pub async fn culled<H: CullHost>(host: &mut H) -> bool {
    let mut seen = true;
    let cluster = host.cluster();
    if cluster != 0xffff {
        seen = if (host.cluster_test(cluster).await && host.object() != NONE) || host.split_hidden() {
            false
        } else {
            let second = host.definition() & 4 != 0;
            !host.seen_test(second).await
        };
    }
    let flags = host.flags();
    if seen == (flags & flag::SEEN != 0) {
        return false;
    }
    if !seen {
        host.set_flags_low(flags as u8 & !(flag::SEEN as u8));
        return false;
    }
    host.set_flags_low(flags as u8 | flag::SEEN as u8);
    if host.flags() & (flag::KEEP_A | flag::KEEP_B) != 0 {
        return false;
    }
    host.retire().await
}

/// The effect's fields and callees `1774f0` reads and calls.
pub trait DeleteHost {
    /// The array header's count `+38`.
    fn count(&self) -> i32;
    /// Slot `index`'s salt word.
    fn salt(&self, index: u32) -> u16;
    /// Slot `index`'s attachment `+8`.
    fn attachment(&self, index: u32) -> u32;
    /// Sets bit 1 of byte `+4` of the attachment's record in `[4ed28c]`
    /// and slot `index`'s `+8` to -1.
    fn detach(&mut self, index: u32, attachment: u32);
    /// `177590` (`esi` the handle, `edx` the salt sign-extended).
    fn salt_check(&mut self, handle: u32, salt: u16) -> impl Future<Output = ()>;
    /// `1771a0(datum)`, `ret 4`.
    fn release(&mut self, index: u32) -> impl Future<Output = ()>;
    /// The count of location chains the effect's definition names (`+c`,
    /// signed), which `1773a0` frees.
    fn location_count(&self, index: u32) -> i32;
    /// Slot `index`'s chain head number `slot` (`+7c + 4 * slot`).
    fn location(&self, index: u32, slot: i32) -> u32;
    /// Frees the location chain `head` names (`event::free_locations`, the
    /// port of the chain walk of `1773a0` over `datum_delete`).
    fn free_locations(&mut self, head: u32);
    /// Sets slot `index`'s chain head number `slot` to -1.
    fn clear_location(&mut self, index: u32, slot: i32);
    /// `177460(datum)`, `ret 4`.
    fn clear(&mut self, index: u32) -> impl Future<Output = ()>;
    /// The tail jump to `16ba40` (`eax` the handle, `edx` the header):
    /// its `eax`.
    fn free(&mut self, handle: u32) -> impl Future<Output = u32>;
}

/// `1774f0 (effect: eax)`: delete an effect. A handle of -1, an index at
/// or past the count, a free slot or a stale salt returns at once; the
/// result is the `eax` retail leaves (the handle, the index or the salt
/// word on those exits, `16ba40`'s otherwise).
pub async fn delete<H: DeleteHost>(host: &mut H, handle: u32) -> u32 {
    if handle == NONE {
        return handle;
    }
    let index = handle & 0xffff;
    if index as i32 >= host.count() {
        return index;
    }
    let salt = host.salt(index);
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return u32::from(salt);
    }
    host.salt_check(handle, salt).await;
    let attachment = host.attachment(index);
    if attachment != NONE {
        host.detach(index, attachment);
    }
    host.release(index).await;
    unlink(host, handle);
    host.clear(index).await;
    host.free(handle).await
}

/// `1773a0 (effect: eax)`: frees the effect's location chains, then marks
/// each chain head none. The handle is checked again, as retail checks it:
/// a handle of -1, an index at or past the count, a free slot or a stale
/// salt does nothing.
///
/// A head whose salt half is 0 names no location: the pool's `datum_new`
/// (`16b840`) zero-fills a new effect, and `178360` unlinks the effect
/// before it makes its locations, so a fresh effect's heads read 0, not -1.
/// Retail's `16ba40` frees by index alone, so retail frees location element
/// 0 and the chain its `+4` names for each such head, whoever owns them.
/// Here such a head is cleared and frees nothing.
pub fn unlink<H: DeleteHost>(host: &mut H, handle: u32) {
    if handle == NONE {
        return;
    }
    let index = handle & 0xffff;
    if index as i32 >= host.count() {
        return;
    }
    let salt = host.salt(index);
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return;
    }
    let count = host.location_count(index);
    let mut slot = 0;
    while slot < count {
        let head = host.location(index, slot);
        if head != NONE && head >> 16 != 0 {
            host.free_locations(head);
        }
        host.clear_location(index, slot);
        slot += 1;
    }
}

/// What `177610` reads and writes beyond the delete's: the effect's two
/// system list heads (`+fc`, the event list the walk calls its lifetime,
/// and `+100`), the systems' own flags and its flags' bits 2 and 6.
pub trait RetireHost: DeleteHost {
    /// Slot `index`'s event system list head `+fc`, -1 for none.
    fn lifetime(&self, index: u32) -> u32;
    /// Slot `index`'s second system list head `+100`, -1 for none.
    fn systems(&self, index: u32) -> u32;
    /// Clears bit 0 of the flag word `+c` of the system `first` and of each
    /// system its link `+3c` names after it, until a link of -1
    /// ([`crate::event::stop_systems`]).
    fn stop_systems(&mut self, first: u32);
    /// Sets bits 2 and 6 of slot `index`'s flags byte `+2` ([`flag::STOPPED`],
    /// [`flag::RETIRES`]).
    fn mark_stopped(&mut self, index: u32);
}

/// `177610 (effect: eax) -> al`: asks the effect to end. True when the
/// handle names no live effect or the effect was deleted (no event
/// systems, `+fc` of -1, so nothing is left to wait for); false when it
/// was left to run out: its second system list stops emitting and it is
/// marked stopped and retiring.
///
/// A handle of -1, an index at or past the count, a free slot or a stale
/// salt answers true and does nothing. Otherwise the salt check `177590`
/// forgets the effect in its object, the attachment is released as the
/// delete releases it, and an event list head of -1 runs the delete
/// `1774f0`.
pub async fn retire<H: RetireHost>(host: &mut H, handle: u32) -> bool {
    if handle == NONE {
        return true;
    }
    let index = handle & 0xffff;
    if index as i32 >= host.count() {
        return true;
    }
    let salt = host.salt(index);
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return true;
    }
    host.salt_check(handle, salt).await;
    let attachment = host.attachment(index);
    if attachment != NONE {
        host.detach(index, attachment);
    }
    if host.lifetime(index) == NONE {
        delete(host, handle).await;
        return true;
    }
    let first = host.systems(index);
    if first != NONE {
        host.stop_systems(first);
    }
    host.mark_stopped(index);
    false
}

/// What `177260` reads and writes beyond the end's: the effect's flags
/// byte `+2`.
pub trait RestartHost: RetireHost {
    /// Whether slot `index`'s flags byte `+2` has bit 1 set
    /// ([`flag::KEEP_A`]).
    fn looping(&self, index: u32) -> bool;
    /// Sets bit 2 ([`flag::STOPPED`]) of slot `index`'s flags byte `+2`,
    /// with bit 4 ([`flag::ENDING`]) set when `ending` and cleared
    /// otherwise.
    fn mark_restart(&mut self, index: u32, ending: bool);
}

/// `177260 (edi: handle, ending: stack 0)`: restarts the effect `handle`
/// names, or does nothing for a handle of -1, an index at or past the
/// count, a free slot or a stale salt. The attachment is released as the
/// delete releases it, then the looping sounds ([`DeleteHost::release`]).
/// An effect with flag bit 1 is marked stopped, and ending when `ending`;
/// any other asks the end `177610` and ignores its answer.
pub async fn restart<H: RestartHost>(host: &mut H, handle: u32, ending: bool) {
    if handle == NONE {
        return;
    }
    let index = handle & 0xffff;
    if index as i32 >= host.count() {
        return;
    }
    let salt = host.salt(index);
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return;
    }
    let attachment = host.attachment(index);
    if attachment != NONE {
        host.detach(index, attachment);
    }
    host.release(index).await;
    if host.looping(index) {
        host.mark_restart(index, ending);
    } else {
        retire(host, handle).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            std::task::Poll::Pending => panic!("the test host never answers"),
        }
    }

    #[derive(Default)]
    struct Cull {
        flags: u16,
        cluster: u16,
        object: u32,
        definition: u32,
        split: bool,
        answers: [bool; 3],
        calls: Vec<&'static str>,
    }

    impl CullHost for Cull {
        fn flags(&self) -> u16 {
            self.flags
        }
        fn set_flags_low(&mut self, v: u8) {
            self.flags = (self.flags & 0xff00) | u16::from(v);
        }
        fn cluster(&self) -> u16 {
            self.cluster
        }
        fn object(&self) -> u32 {
            self.object
        }
        fn definition(&self) -> u32 {
            self.definition
        }
        fn split_hidden(&self) -> bool {
            self.split
        }
        async fn cluster_test(&mut self, _: u16) -> bool {
            self.calls.push("cluster");
            self.answers[0]
        }
        async fn seen_test(&mut self, second: bool) -> bool {
            self.calls.push(if second { "seen b" } else { "seen a" });
            self.answers[1]
        }
        async fn retire(&mut self) -> bool {
            self.calls.push("retire");
            self.answers[2]
        }
    }

    #[test]
    fn no_cluster_sets_the_bit_and_retires() {
        let mut h = Cull { cluster: 0xffff, answers: [false, false, true], ..Cull::default() };
        assert!(block_on(culled(&mut h)));
        assert_eq!((h.flags, h.calls.as_slice()), (flag::SEEN, ["retire"].as_slice()));
    }

    #[test]
    fn a_seen_effect_clears_the_bit_and_is_not_skipped() {
        let mut h = Cull { flags: flag::SEEN | 0x200, cluster: 3, definition: 4, answers: [false, true, true], ..Cull::default() };
        assert!(!block_on(culled(&mut h)));
        assert_eq!((h.flags, h.calls.as_slice()), (0x200, ["cluster", "seen b"].as_slice()));
    }

    #[test]
    fn a_kept_effect_does_not_ask_the_retire() {
        let mut h = Cull { flags: flag::KEEP_B, cluster: 0xffff, answers: [false, false, true], ..Cull::default() };
        assert!(!block_on(culled(&mut h)));
        assert_eq!(h.flags, flag::KEEP_B | flag::SEEN);
        assert!(h.calls.is_empty());
    }

    #[derive(Default)]
    struct Delete {
        salts: Vec<u16>,
        attachment: u32,
        locations: Vec<u32>,
        calls: Vec<String>,
    }

    impl DeleteHost for Delete {
        fn count(&self) -> i32 {
            self.salts.len() as i32
        }
        fn salt(&self, index: u32) -> u16 {
            self.salts[index as usize]
        }
        fn attachment(&self, _: u32) -> u32 {
            self.attachment
        }
        fn detach(&mut self, index: u32, attachment: u32) {
            self.calls.push(format!("detach {index} {attachment:#x}"));
        }
        async fn salt_check(&mut self, handle: u32, salt: u16) {
            self.calls.push(format!("check {handle:#x} {salt:#x}"));
        }
        async fn release(&mut self, index: u32) {
            self.calls.push(format!("release {index}"));
        }
        fn location_count(&self, _: u32) -> i32 {
            self.locations.len() as i32
        }
        fn location(&self, _: u32, slot: i32) -> u32 {
            self.locations[slot as usize]
        }
        fn free_locations(&mut self, head: u32) {
            self.calls.push(format!("free chain {head:#x}"));
        }
        fn clear_location(&mut self, _: u32, slot: i32) {
            self.calls.push(format!("none {slot}"));
        }
        async fn clear(&mut self, index: u32) {
            self.calls.push(format!("clear {index}"));
        }
        async fn free(&mut self, handle: u32) -> u32 {
            self.calls.push(format!("free {handle:#x}"));
            7
        }
    }

    #[test]
    fn a_fresh_effects_zero_heads_free_no_location() {
        // `datum_new` zero-fills the element: heads of 0, not -1.
        let mut h = Delete { salts: vec![0, 0xe001], locations: vec![0, 0, 0x30001], ..Delete::default() };
        unlink(&mut h, 0xe001_0001);
        assert_eq!(h.calls, ["none 0", "none 1", "free chain 0x30001", "none 2"]);
    }

    #[test]
    fn delete_checks_the_handle_then_calls_in_retail_order() {
        let mut h =
            Delete { salts: vec![0, 0xe001], attachment: 0x30002, locations: vec![0x30001, NONE], ..Delete::default() };
        assert_eq!(block_on(delete(&mut h, 0xe001_0001)), 7);
        assert_eq!(
            h.calls,
            [
                "check 0xe0010001 0xe001",
                "detach 1 0x30002",
                "release 1",
                "free chain 0x30001",
                "none 0",
                "none 1",
                "clear 1",
                "free 0xe0010001"
            ]
        );
        for (handle, eax) in [(NONE, NONE), (0xe001_0002, 2), (0xe001_0000, 0), (0xe002_0001, 0xe001)] {
            let mut h = Delete { salts: vec![0, 0xe001], ..Delete::default() };
            assert_eq!(block_on(delete(&mut h, handle)), eax, "{handle:#x}");
            assert!(h.calls.is_empty(), "{handle:#x}");
        }
    }

    #[derive(Default)]
    struct Retire {
        base: Delete,
        lifetime: u32,
        systems: u32,
        stopped: Vec<u32>,
        marked: Vec<u32>,
    }

    impl DeleteHost for Retire {
        fn location_count(&self, index: u32) -> i32 {
            self.base.location_count(index)
        }
        fn location(&self, index: u32, slot: i32) -> u32 {
            self.base.location(index, slot)
        }
        fn free_locations(&mut self, head: u32) {
            self.base.free_locations(head);
        }
        fn clear_location(&mut self, index: u32, slot: i32) {
            self.base.clear_location(index, slot);
        }
        fn count(&self) -> i32 {
            self.base.count()
        }
        fn salt(&self, index: u32) -> u16 {
            self.base.salt(index)
        }
        fn attachment(&self, index: u32) -> u32 {
            self.base.attachment(index)
        }
        fn detach(&mut self, index: u32, attachment: u32) {
            self.base.detach(index, attachment);
        }
        async fn salt_check(&mut self, handle: u32, salt: u16) {
            self.base.salt_check(handle, salt).await;
        }
        async fn release(&mut self, index: u32) {
            self.base.release(index).await;
        }
        async fn clear(&mut self, index: u32) {
            self.base.clear(index).await;
        }
        async fn free(&mut self, handle: u32) -> u32 {
            self.base.free(handle).await
        }
    }

    impl RetireHost for Retire {
        fn lifetime(&self, _: u32) -> u32 {
            self.lifetime
        }
        fn systems(&self, _: u32) -> u32 {
            self.systems
        }
        fn stop_systems(&mut self, first: u32) {
            self.stopped.push(first);
        }
        fn mark_stopped(&mut self, index: u32) {
            self.marked.push(index);
        }
    }

    fn a_retire(lifetime: u32, systems: u32, attachment: u32) -> Retire {
        Retire {
            base: Delete { salts: vec![0, 0xe001], attachment, ..Delete::default() },
            lifetime,
            systems,
            ..Retire::default()
        }
    }

    #[test]
    fn a_handle_that_names_no_effect_retires_at_once() {
        for handle in [NONE, 0xe001_0002, 0xe001_0000, 0xe002_0001] {
            let mut h = a_retire(0, 5, NONE);
            assert!(block_on(retire(&mut h, handle)), "{handle:#x}");
            assert!(h.base.calls.is_empty() && h.stopped.is_empty() && h.marked.is_empty(), "{handle:#x}");
        }
    }

    #[test]
    fn a_lifetime_of_minus_one_runs_the_delete_after_the_attachment_is_released() {
        let mut h = a_retire(NONE, 5, 0x30002);
        assert!(block_on(retire(&mut h, 0xe001_0001)));
        // The delete's own salt check follows retire's, as in retail.
        assert_eq!(h.base.calls[0], "check 0xe0010001 0xe001");
        assert_eq!(h.base.calls[1], "detach 1 0x30002");
        assert_eq!(h.base.calls.last().map(String::as_str), Some("free 0xe0010001"));
        assert!(h.stopped.is_empty() && h.marked.is_empty());
    }

    #[test]
    fn a_finite_lifetime_stops_the_systems_and_marks_the_effect() {
        let mut h = a_retire(0x4000_0000, 0xe000_0003, NONE);
        assert!(!block_on(retire(&mut h, 0xe001_0001)));
        assert_eq!(h.base.calls, ["check 0xe0010001 0xe001"]);
        assert_eq!(h.stopped, [0xe000_0003]);
        assert_eq!(h.marked, [1]);
        // No systems: only the mark.
        let mut h = a_retire(0x4000_0000, NONE, 0x30002);
        assert!(!block_on(retire(&mut h, 0xe001_0001)));
        assert_eq!(h.base.calls, ["check 0xe0010001 0xe001", "detach 1 0x30002"]);
        assert!(h.stopped.is_empty());
        assert_eq!(h.marked, [1]);
    }

    #[derive(Default)]
    struct Alive {
        object: u32,
        flags: u16,
        definition: u32,
        functions: (u32, u32, u16),
        valid: [bool; 2],
        active: bool,
        first: bool,
        retired: bool,
        calls: Vec<&'static str>,
    }

    impl AliveHost for Alive {
        fn object(&self) -> u32 {
            self.object
        }
        fn flags(&self) -> u16 {
            self.flags
        }
        fn definition_flags(&self) -> u32 {
            self.definition
        }
        fn function_a(&self) -> u32 {
            self.functions.0
        }
        fn function_b(&self) -> u32 {
            self.functions.1
        }
        fn colour_function(&self) -> u16 {
            self.functions.2
        }
        async fn object_valid(&mut self, _: u32) -> bool {
            let n = self.calls.iter().filter(|c| **c == "valid").count();
            self.calls.push("valid");
            self.valid[n.min(1)]
        }
        async fn object_datum(&mut self, _: u32) -> u32 {
            self.calls.push("datum");
            3
        }
        fn follow(&mut self, datum: u32) {
            assert_eq!(datum, 3);
            self.calls.push("follow");
        }
        async fn active(&mut self) -> bool {
            self.calls.push("active");
            self.active
        }
        async fn function_value(&mut self, second: bool) -> bool {
            self.calls.push(if second { "value b" } else { "value a" });
            self.first
        }
        async fn change_colour(&mut self) {
            self.calls.push("colour");
        }
        fn no_values(&mut self) {
            self.calls.push("no values");
        }
        async fn restart(&mut self) {
            self.calls.push("restart");
        }
        async fn stop(&mut self) {
            self.calls.push("stop");
        }
        async fn retire(&mut self) -> bool {
            self.calls.push("retire");
            self.retired
        }
        async fn light(&mut self, datum: u32) {
            assert_eq!(datum, 3);
            self.calls.push("light");
        }
        async fn delete(&mut self) {
            self.calls.push("delete");
        }
    }

    fn an_alive(flags: u16, definition: u32) -> Alive {
        Alive { object: 7, flags, definition, valid: [true, true], ..Alive::default() }
    }

    #[test]
    fn no_object_is_not_gone_and_calls_nothing() {
        let mut h = Alive { object: NONE, ..Alive::default() };
        assert!(!block_on(alive(&mut h)));
        assert!(h.calls.is_empty());
    }

    #[test]
    fn a_missing_object_deletes_the_effect_and_is_gone() {
        let mut h = Alive { object: 7, valid: [false, false], ..Alive::default() };
        assert!(block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "delete"]);
    }

    #[test]
    fn an_effect_with_no_function_flags_goes_to_the_render_state() {
        let mut h = an_alive(0, 8);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow", "valid", "datum", "light"]);
        let mut h = an_alive(0, 0);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow"]);
    }

    #[test]
    fn an_inactive_object_zeroes_the_values_and_restarts_unless_stopped() {
        let mut h = an_alive(flag::KEEP_A, 0);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow", "active", "no values", "restart"]);
        let mut h = an_alive(flag::KEEP_B | flag::STOPPED, 0);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow", "active", "no values"]);
    }

    #[test]
    fn the_definition_ending_bit_asks_the_end_and_its_answer_is_the_result() {
        let mut h = an_alive(flag::KEEP_A, 1);
        h.retired = true;
        assert!(block_on(alive(&mut h)));
        assert_eq!(h.calls.last(), Some(&"retire"));
        let mut h = an_alive(flag::KEEP_A, 1);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls.last(), Some(&"retire"));
    }

    #[test]
    fn active_values_read_both_functions_then_the_colour_then_the_flags() {
        let mut h = an_alive(flag::KEEP_A | flag::STOPPED, 0);
        h.active = true;
        h.first = true;
        h.functions = (5, 6, 2);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(
            h.calls,
            ["valid", "datum", "follow", "active", "value a", "value b", "colour", "stop"]
        );
        // The first value false: the definition decides, not the flags.
        let mut h = an_alive(flag::KEEP_A | flag::STOPPED, 0);
        h.active = true;
        h.functions = (5, 6, 0);
        assert!(!block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow", "active", "value a", "value b"]);
        // No first function: no call for it, and the value is taken as set.
        let mut h = an_alive(flag::KEEP_A | flag::STOPPED | flag::ENDING, 0);
        h.active = true;
        h.retired = true;
        assert!(block_on(alive(&mut h)));
        assert_eq!(h.calls, ["valid", "datum", "follow", "active", "value b", "retire"]);
    }

    #[derive(Default)]
    struct Restart {
        base: Retire,
        looping: bool,
        marks: Vec<(u32, bool)>,
    }

    impl DeleteHost for Restart {
        fn location_count(&self, index: u32) -> i32 {
            self.base.location_count(index)
        }
        fn location(&self, index: u32, slot: i32) -> u32 {
            self.base.location(index, slot)
        }
        fn free_locations(&mut self, head: u32) {
            self.base.free_locations(head);
        }
        fn clear_location(&mut self, index: u32, slot: i32) {
            self.base.clear_location(index, slot);
        }
        fn count(&self) -> i32 {
            self.base.count()
        }
        fn salt(&self, index: u32) -> u16 {
            self.base.salt(index)
        }
        fn attachment(&self, index: u32) -> u32 {
            self.base.attachment(index)
        }
        fn detach(&mut self, index: u32, attachment: u32) {
            self.base.detach(index, attachment);
        }
        async fn salt_check(&mut self, handle: u32, salt: u16) {
            self.base.salt_check(handle, salt).await;
        }
        async fn release(&mut self, index: u32) {
            self.base.release(index).await;
        }
        async fn clear(&mut self, index: u32) {
            self.base.clear(index).await;
        }
        async fn free(&mut self, handle: u32) -> u32 {
            self.base.free(handle).await
        }
    }

    impl RetireHost for Restart {
        fn lifetime(&self, index: u32) -> u32 {
            self.base.lifetime(index)
        }
        fn systems(&self, index: u32) -> u32 {
            self.base.systems(index)
        }
        fn stop_systems(&mut self, first: u32) {
            self.base.stop_systems(first);
        }
        fn mark_stopped(&mut self, index: u32) {
            self.base.mark_stopped(index);
        }
    }

    impl RestartHost for Restart {
        fn looping(&self, _: u32) -> bool {
            self.looping
        }
        fn mark_restart(&mut self, index: u32, ending: bool) {
            self.marks.push((index, ending));
        }
    }

    fn a_restart(looping: bool, attachment: u32) -> Restart {
        Restart { base: a_retire(0x4000_0000, NONE, attachment), looping, ..Restart::default() }
    }

    #[test]
    fn a_restart_of_a_looping_effect_releases_then_marks_it() {
        let mut h = a_restart(true, 0x30002);
        block_on(restart(&mut h, 0xe001_0001, true));
        assert_eq!(h.base.base.calls, ["detach 1 0x30002", "release 1"]);
        assert_eq!(h.marks, [(1, true)]);
        let mut h = a_restart(true, NONE);
        block_on(restart(&mut h, 0xe001_0001, false));
        assert_eq!(h.base.base.calls, ["release 1"]);
        assert_eq!(h.marks, [(1, false)]);
    }

    #[test]
    fn a_restart_of_another_effect_asks_the_end() {
        let mut h = a_restart(false, NONE);
        block_on(restart(&mut h, 0xe001_0001, false));
        // The release, then the end's salt check; a finite lifetime marks it stopped.
        assert_eq!(h.base.base.calls, ["release 1", "check 0xe0010001 0xe001"]);
        assert_eq!(h.base.marked, [1]);
        assert!(h.marks.is_empty());
    }

    #[test]
    fn a_restart_of_no_effect_does_nothing() {
        for handle in [NONE, 0xe001_0002, 0xe001_0000, 0xe002_0001] {
            let mut h = a_restart(true, 0x30002);
            block_on(restart(&mut h, handle, true));
            assert!(h.base.base.calls.is_empty() && h.marks.is_empty(), "{handle:#x}");
        }
    }
}
