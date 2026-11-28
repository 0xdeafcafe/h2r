//! Two of the per-effect bodies the effect walk calls, as typed Rust over
//! typed guest callouts (docs/engine/effects-parts.md, "The per-effect
//! bodies"; docs/engine/object-update.md, "Typed guest callouts"): the
//! cull `179730` and the delete `1774f0`. Each is `async` over a host
//! trait whose reads are the effect's fields and whose `async` methods are
//! the guest functions the body calls, in retail order. The live hosts are
//! `sim_bridge::sim_effect_bodies`; the register-level bodies they replace
//! are `engine::effect_update::{culled, delete}`.

use std::future::Future;

/// No handle, no object.
pub const NONE: u32 = u32::MAX;

/// Bits of an effect's flags word `+2`.
pub mod flag {
    /// Either keeps a newly flagged effect from asking `177610`.
    pub const KEEP_A: u16 = 1 << 1;
    pub const KEEP_B: u16 = 1 << 9;
    /// The bit the cull keeps equal to its answer.
    pub const SEEN: u16 = 1 << 3;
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
    fn cluster_test(&mut self, cluster: u16) -> impl Future<Output = bool> + Send;
    /// `11c080` when `second`, else `11c050` (`eax` the datum's `+1c`):
    /// `al`.
    fn seen_test(&mut self, second: bool) -> impl Future<Output = bool> + Send;
    /// `177610` (`eax` the handle): `al`.
    fn retire(&mut self) -> impl Future<Output = bool> + Send;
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
        seen = if host.cluster_test(cluster).await && host.object() != NONE {
            false
        } else if host.split_hidden() {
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
    fn salt_check(&mut self, handle: u32, salt: u16) -> impl Future<Output = ()> + Send;
    /// `1771a0(datum)`, `ret 4`.
    fn release(&mut self, index: u32) -> impl Future<Output = ()> + Send;
    /// `1773a0` (`eax` the handle).
    fn unlink(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `177460(datum)`, `ret 4`.
    fn clear(&mut self, index: u32) -> impl Future<Output = ()> + Send;
    /// The tail jump to `16ba40` (`eax` the handle, `edx` the header):
    /// its `eax`.
    fn free(&mut self, handle: u32) -> impl Future<Output = u32> + Send;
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
    host.unlink(handle).await;
    host.clear(index).await;
    host.free(handle).await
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
        async fn unlink(&mut self, handle: u32) {
            self.calls.push(format!("unlink {handle:#x}"));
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
    fn delete_checks_the_handle_then_calls_in_retail_order() {
        let mut h = Delete { salts: vec![0, 0xe001], attachment: 0x30002, ..Delete::default() };
        assert_eq!(block_on(delete(&mut h, 0xe001_0001)), 7);
        assert_eq!(
            h.calls,
            ["check 0xe0010001 0xe001", "detach 1 0x30002", "release 1", "unlink 0xe0010001", "clear 1", "free 0xe0010001"]
        );
        for (handle, eax) in [(NONE, NONE), (0xe001_0002, 2), (0xe001_0000, 0), (0xe002_0001, 0xe001)] {
            let mut h = Delete { salts: vec![0, 0xe001], ..Delete::default() };
            assert_eq!(block_on(delete(&mut h, handle)), eax, "{handle:#x}");
            assert!(h.calls.is_empty(), "{handle:#x}");
        }
    }
}
