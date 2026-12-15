//! The typed `0x1cec30` against the lifted one on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each differential passes
//! without running), at retail's count: the allocator is a stub, `0x16b5f0`
//! runs lifted on one side and as `DatumArray::initialize_contiguous` on the
//! other, and the block's bytes and the global must match. The block starts
//! full of junk, so a byte either side writes and the other does not shows.
//!
//! A count over retail's, which no lifted body makes, runs on the typed
//! side alone.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, Writes, check, put};
use guest_layout::datum::{SIGNATURE, flags, layout};
use guest_layout::entry::{Regs, testing};
use guest_layout::memory::GuestMemory as _;
use guest_layout::testing::FakeGuest;

const JUNK: u32 = 0xdead_beef;
/// The allocator object and its vtable.
const OBJECT: u32 = 0x0068_0000;
const VTABLE: u32 = 0x0068_0010;
/// Where the stub allocator puts the block.
const BLOCK: u32 = 0x0060_0000;
/// The name as the image holds it, to its NUL's dword (`strncpy` reads by
/// dwords).
const NAME: &[u8] = b"havok components\0\0\0\0";

fn junk(w: &mut Writes, at: u32, len: u32) {
    w.push((at, (0..len).map(|i| (i.wrapping_mul(7).wrapping_add(5)) as u8).collect()));
}

/// The allocator, the name, junk over `len` bytes at `block` and in the
/// global.
fn world(block: u32, len: u32) -> Writes {
    let mut w = Writes::new();
    put(&mut w, pc::ALLOCATOR, OBJECT);
    put(&mut w, OBJECT, VTABLE);
    put(&mut w, VTABLE, pc::ALLOCATE);
    w.push((pc::NAME, NAME.to_vec()));
    junk(&mut w, block, len);
    put(&mut w, pc::ARRAY, JUNK);
    w
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ebp: JUNK, ..Default::default() }
}

fn retail(cx: Cx) -> EntryFuture {
    Box::pin(components_entry(cx, PhysicsLimits::RETAIL))
}

fn case(name: &str, answer: u32) {
    let len = pc::bytes(PhysicsLimits::RETAIL.components);
    let w = world(BLOCK, len);
    let stubs = [Stub::new(pc::ALLOCATE, 1, 4, answer)];
    let watch = [(BLOCK, len), (pc::ARRAY, 4)];
    let case = Case {
        point: points::PHYSICS_COMPONENTS_INITIALIZE.base,
        writes: &w,
        regs: regs(),
        stack: &[],
        stubs: &stubs,
        watch: &watch,
    };
    check(name, &case, &retail);
}

#[test]
fn the_component_setup_makes_what_the_lifted_one_makes() {
    case("1cec30 retail", BLOCK);
}

/// No block: no layout, and the global is 0.
#[test]
fn an_allocation_of_0_leaves_the_global_0_as_the_lifted_one_does() {
    case("1cec30 null allocation", 0);
}

/// Runs the typed entry at `limits` over a block at `block`; the run and
/// the bytes the allocator was asked for.
fn run_typed(limits: PhysicsLimits, block: u32) -> (testing::Run, Vec<u32>) {
    let len = pc::bytes(limits.components);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in world(block, len) {
        g.put(at, &bytes);
    }
    let entry = move |cx: Cx| -> EntryFuture { Box::pin(components_entry(cx, limits)) };
    let mut asked = Vec::new();
    let run = testing::run(&entry, g, Regs { esp: STACK, ..regs() }, |c, _| {
        assert_eq!(c.target, pc::ALLOCATE);
        assert_eq!(c.ecx, Some(OBJECT));
        asked.extend_from_slice(&c.args);
        Regs { eax: block, ..Default::default() }
    });
    (run, asked)
}

/// The typed side alone, at 2048 components: the allocator is asked for
/// the larger block, and the header holds the count, the element size,
/// the 16-byte aligned data and the bitmap after 2048 elements.
#[test]
fn a_raised_count_asks_for_its_bytes_and_lays_out_2048() {
    // Off a 16-byte boundary, so the data's alignment shows.
    const AT: u32 = 0x0060_0008;
    let limits = PhysicsLimits::scaled(0x800);
    let (run, asked) = run_typed(limits, AT);
    assert_eq!(asked, [pc::bytes(0x800)]);
    assert_eq!(asked[0], 0x5015b);
    assert_eq!(run.result.clone().unwrap().eax, 0);
    let m = &run.guest;
    assert_eq!(m.u32(pc::ARRAY).unwrap(), AT);
    assert_eq!(m.u32(AT + layout::MAXIMUM_COUNT).unwrap(), 0x800);
    assert_eq!(m.u32(AT + layout::ELEMENT_SIZE).unwrap(), pc::SIZE);
    assert_eq!(m.u32(AT + layout::SIGNATURE).unwrap(), SIGNATURE);
    assert_eq!(m.u32(AT + layout::ALLOCATOR).unwrap(), OBJECT);
    assert_eq!(m.u8(AT + layout::ALIGNMENT_BITS).unwrap(), pc::ALIGNMENT_BITS);
    let data = m.u32(AT + layout::DATA).unwrap();
    assert_eq!(data, 0x0060_0060, "header end rounded up to 16");
    let bitmap = m.u32(AT + layout::BITMAP).unwrap();
    assert_eq!(bitmap, data + 0x800 * pc::SIZE);
    assert!(bitmap + 0x100 <= AT + asked[0], "the bitmap ends inside the block");
    assert!((0..0x100).all(|i| m.u8(bitmap + i).unwrap() == 0), "the bitmap is clear");
    assert_ne!(m.u8(AT + layout::FLAGS).unwrap() & flags::CONTIGUOUS, 0);
    let mut name = [0u8; 16];
    for (i, b) in name.iter_mut().enumerate() {
        *b = m.u8(AT + i as u32).unwrap();
    }
    assert_eq!(&name, b"havok components");
}

/// At retail's count the typed side asks for retail's `0x1409b` bytes.
#[test]
fn retail_asks_for_retails_bytes() {
    let (run, asked) = run_typed(PhysicsLimits::RETAIL, BLOCK);
    assert_eq!(asked, [0x1409b]);
    assert_eq!(run.guest.u32(BLOCK + layout::MAXIMUM_COUNT).unwrap(), 0x200);
}

/// A count the array may not hold is refused: retail's count, a gap
/// logged once.
#[test]
fn a_count_past_a_handles_index_stays_retail() {
    assert_eq!(limits(PhysicsLimits::scaled(0x8000)), PhysicsLimits::RETAIL);
    assert_eq!(limits(PhysicsLimits::scaled(0)), PhysicsLimits::RETAIL);
    assert_eq!(limits(PhysicsLimits::scaled(0x800)), PhysicsLimits::scaled(0x800));
    assert_eq!(LIMITS, PhysicsLimits::RETAIL);
}
