//! The two cleanups the destruction `d6bc0` ends with, as typed kernels
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, slice K): `d6b60`, which walks an
//! object's children, and `e6460`, which spawns what a destroyed unit
//! leaves. Each is read at its address with `h2 disasm`; the object is the
//! stack's one word and each answers `eax`, whole, as retail leaves it.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `108fd0` child test | stack: child | `al` |
//! | `b9dd0` place | `eax` object, `esi` the `0xc`-byte record | the record |
//! | `1e0fe0` spawn | `eax` the record; stack: object, definition `+30c`, definition word `+310` | `eax` |

use std::future::Future;
use std::pin::Pin;

use super::leaves::NONE;

/// The reads and the call [`detach_children`] makes.
pub trait ChildrenHost: Send {
    /// The body's address of the object `handle` names.
    fn body_address(&self, handle: u32) -> u32;
    /// The word at body `+10`: the first child, none for no children.
    fn first_child(&self, handle: u32) -> u32;
    /// The word at body `+0c`: the next sibling, none for the last.
    fn next_sibling(&self, handle: u32) -> u32;
    /// `108fd0(child)`: its `eax`, `al` set when the child's type's
    /// function (its virtual `+64`) answers for it.
    fn child_test(&mut self, child: u32) -> impl Future<Output = u32> + Send;
}

/// `d6b60 (object: stack 0) -> eax`; `ret 4`. Each child in turn (its
/// next sibling read before the call) is tested (`108fd0`); one the test
/// does not claim has its own children walked, recursively. `eax` is the
/// last callee's, or the body's address for an object without children.
pub fn detach_children<'a, H: ChildrenHost>(host: &'a mut H, object: u32) -> Pin<Box<dyn Future<Output = u32> + Send + 'a>> {
    Box::pin(async move {
        let mut eax = host.body_address(object);
        let mut child = host.first_child(object);
        if child == NONE {
            return eax;
        }
        loop {
            let next = host.next_sibling(child);
            eax = host.child_test(child).await;
            if eax as u8 == 0 {
                eax = detach_children(host, child).await;
            }
            if next == NONE {
                return eax;
            }
            child = next;
        }
    })
}

/// The reads and the calls [`unit_destroyed`] makes.
pub trait UnitDestroyedHost {
    /// The object's body address.
    fn body_address(&self) -> u32;
    /// Definition dword `+30c`: the thing it leaves, none for nothing.
    fn leaves(&self) -> u32;
    /// Definition dword `+1f0`.
    fn flags(&self) -> u32;
    /// Definition word `+310`.
    fn leaves_word(&self) -> u16;
    /// `b9dd0(eax: object, esi: record)`: fills the record.
    fn place(&mut self) -> impl Future<Output = ()> + Send;
    /// `1e0fe0(eax: record; object, leaves, word)`: its `eax`.
    fn spawn(&mut self, leaves: u32, word: u32) -> impl Future<Output = u32> + Send;
}

/// `e6460 (object: stack 0) -> eax`; `ret 4`: a definition that leaves
/// something (`+30c`) and has bit 8 of its `+1f0` set places a record and
/// spawns it. `eax` is `1e0fe0`'s; the flags shifted right 8 when the bit is
/// clear; the body's address when nothing is left.
pub async fn unit_destroyed<H: UnitDestroyedHost>(host: &mut H) -> u32 {
    let leaves = host.leaves();
    if leaves == NONE {
        return host.body_address();
    }
    let flags = host.flags() >> 8;
    if flags & 1 == 0 {
        return flags;
    }
    host.place().await;
    let word = u32::from(host.leaves_word());
    host.spawn(leaves, word).await
}

#[cfg(test)]
mod tests;
