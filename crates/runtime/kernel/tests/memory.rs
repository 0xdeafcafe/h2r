use crate::common::*;
use kernel::{memory::*, status};
use runtime::{
    Event,
    guest::{Access, Permissions},
};

#[test]
fn pool_exports_track_tags_alignment_size_lifetime_and_reuse() {
    let mut h = Harness::new();
    let p = h.success(15, &[31, 0x48414c4f]);
    assert_ne!(p, 0);
    assert_eq!(p % 16, 0);
    assert_eq!(h.success(23, &[p]), 32);
    h.bytes(p, &[1, 2, 3, 4]);
    assert_eq!(h.success(17, &[p]), 0xfeedface);
    h.stopped(17, &[p]);
    h.stopped(23, &[p]);
    let reused = h.success(14, &[16]);
    assert_eq!(reused, p);
    assert_eq!(h.success(23, &[reused]), 16);
    assert_eq!(h.success(14, &[u32::MAX]), 0);
    h.success(17, &[reused]);
    let p = h.success(14, &[0]);
    assert_ne!(p, 0);
    h.success(17, &[p]);
}

#[test]
fn virtual_reserve_commit_query_rounding_zero_fill_and_conflicts() {
    let mut h = Harness::new();
    let base = DATA;
    let size = DATA + 4;
    let info = DATA + 0x40;
    h.set(base, 0x12001234);
    h.set(size, 0x1000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_RESERVE, PAGE_READWRITE]),
        status::SUCCESS
    );
    assert_eq!(h.get(base), 0x12000000);
    assert_eq!(h.get(size), 0x3000);
    assert!(h.runtime.memory().u32(0x12000000).is_err());
    assert_eq!(h.success(217, &[0x12000000, info]), status::SUCCESS);
    assert_eq!(h.get(info + 12), 0x3000);
    assert_eq!(h.get(info + 16), MEM_RESERVE);
    h.set(base, 0x12001001);
    h.set(size, 0xfff);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READWRITE]),
        status::SUCCESS
    );
    assert_eq!(h.get(base), 0x12001000);
    assert_eq!(h.get(size), 0x1000);
    assert_eq!(h.get(0x12001000), 0);
    h.set(0x12001000, 0x12345678);
    // Recommit preserves contents and original protection.
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READONLY]),
        status::SUCCESS
    );
    assert_eq!(h.get(0x12001000), 0x12345678);
    assert_eq!(h.success(179, &[0x12001004]), PAGE_READWRITE);
    assert_eq!(h.success(180, &[0x12001004]), 0x3000);
    assert_eq!(h.success(217, &[0x12001004, info]), status::SUCCESS);
    assert_eq!(h.get(info), 0x12001000);
    assert_eq!(h.get(info + 12), 0x1000);
    assert_eq!(h.get(info + 16), MEM_COMMIT);
    assert_eq!(h.get(info + 20), PAGE_READWRITE);
    h.set(base, 0x12000000);
    h.set(size, 0x1000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_RESERVE, PAGE_READWRITE]),
        status::CONFLICTING_ADDRESSES
    );
    // Decommit unmaps the committed page; the reservation remains.
    h.set(base, 0x12001000);
    assert_eq!(h.success(199, &[base, size, MEM_DECOMMIT]), status::SUCCESS);
    assert!(h.runtime.memory().u32(0x12001000).is_err());
    assert_eq!(h.success(217, &[0x12001000, info]), status::SUCCESS);
    assert_eq!(h.get(info + 16), MEM_RESERVE);
}

#[test]
fn reserved_only_release_is_real_and_query_reports_free_space() {
    let mut h = Harness::new();
    h.set(DATA, 0);
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE, PAGE_READWRITE]),
        0
    );
    let address = h.get(DATA);
    h.set(DATA + 4, 0);
    assert_eq!(h.success(199, &[DATA, DATA + 4, MEM_RELEASE]), 0);
    assert_eq!(h.success(217, &[address, DATA + 0x100]), 0);
    assert_eq!(h.get(DATA + 0x110), MEM_FREE);
    assert_eq!(
        h.success(199, &[DATA, DATA + 4, MEM_RELEASE]),
        status::MEMORY_NOT_ALLOCATED
    );
    assert_eq!(
        h.success(217, &[0x90000000, DATA + 0x100]),
        status::INVALID_PARAMETER
    );
}

#[test]
fn virtual_failures_do_not_allocate_or_modify_output_pointers() {
    let mut h = Harness::new();
    for (size, zero, flags, expected) in [
        (0, 0, MEM_COMMIT, status::INVALID_PARAMETER),
        (1, 22, MEM_COMMIT, status::INVALID_PARAMETER),
        (1, 0, 0, status::INVALID_PARAMETER),
        (u32::MAX, 0, MEM_COMMIT, status::NO_MEMORY),
    ] {
        h.set(DATA, 0);
        h.set(DATA + 4, size);
        let before = h.runtime.memory().mappings().to_vec();
        assert_eq!(
            h.success(184, &[DATA, zero, DATA + 4, flags, PAGE_READWRITE]),
            expected
        );
        assert_eq!(h.get(DATA), 0);
        assert_eq!(h.get(DATA + 4), size);
        assert_eq!(h.runtime.memory().mappings(), before);
    }
    h.set(DATA, 0);
    h.set(DATA + 4, 4096);
    h.stopped(184, &[DATA, 0, DATA + 4, MEM_COMMIT, 0x104]);
    let before = h.runtime.memory().mappings().to_vec();
    let t = h.call(184, &[0, 0, DATA + 4, MEM_COMMIT, PAGE_READWRITE]);
    assert!(matches!(
        h.ctx.event(t.event_id),
        Some(Event::MemoryFault { .. })
    ));
    assert_eq!(h.runtime.memory().mappings(), before);
}

#[test]
fn committed_readonly_pages_enforce_permissions_and_release_unmaps_them() {
    let mut h = Harness::new();
    h.set(DATA, 0);
    h.set(DATA + 4, 1);
    assert_eq!(
        h.success(
            184,
            &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, PAGE_READONLY]
        ),
        0
    );
    let base = h.get(DATA);
    assert_eq!(h.get(DATA + 4), 4096);
    assert_eq!(h.get(base), 0);
    assert!(h.runtime.memory().set_u32(base, 99).is_err());
    h.set(DATA + 4, 0);
    assert_eq!(h.success(199, &[DATA, DATA + 4, MEM_RELEASE]), 0);
    assert_eq!([h.get(DATA), h.get(DATA + 4)], [base, 4096]);
    assert!(h.runtime.memory().u32(base).is_err());
}

#[test]
fn contiguous_constraints_physical_translation_and_mmio_policy() {
    let mut h = Harness::new();
    let p = h.success(
        166,
        &[5000, 0x01000000, 0x0100ffff, 0x10000, PAGE_READWRITE],
    );
    assert_eq!(p, 0x81000000);
    assert_eq!(h.success(173, &[p + 123]), 0x01000000 + 123);
    assert_eq!(h.success(179, &[p + 123]), PAGE_READWRITE);
    assert_eq!(h.success(180, &[p + 123]), 8192);
    h.set(p, 0x87654321);
    // An explicit second VA demonstrates shared physical identity.
    h.runtime
        .memory()
        .map(0x20000000, 4096, 0x01000000, Permissions::RW)
        .unwrap();
    assert_eq!(h.get(0x20000000), 0x87654321);
    // Freeing unmaps p; the explicit alias still sees the bytes.
    h.success(171, &[p]);
    assert!(h.runtime.memory().u32(p).is_err());
    assert_eq!(h.get(0x20000000), 0x87654321);
    assert_eq!(
        h.success(166, &[4096, 0x01000000, 0x01000fff, 4096, PAGE_READWRITE]),
        0
    );
    assert_eq!(h.success(166, &[4096, 0, u32::MAX, 3, PAGE_READWRITE]), 0);
    assert_eq!(h.success(165, &[u32::MAX]), 0);
    assert_ne!(h.success(165, &[1]), 0);
    assert_ne!(h.success(166, &[4096, 0, u32::MAX, 4096, 0x404]), 0);
    h.stopped(177, &[0xfd000000, 4096, PAGE_READWRITE]);
    assert!(
        h.runtime
            .memory()
            .check(0xfd000000, 4, Access::Read, 1)
            .is_err()
    );
    h.stopped(173, &[0xdead0000]);
    h.stopped(179, &[0xdead0000]);
    h.stopped(180, &[0xdead0000]);
}

#[test]
fn virtual_commits_use_scattered_physical_pages_and_preflight_mapping_conflicts() {
    let mut h = Harness::new();
    h.runtime
        .memory()
        .map(0xc0000000, 0x01000000, 0, Permissions::RW)
        .unwrap();
    h.runtime
        .memory()
        .map(0xc1000000, 4096, 0x01001000, Permissions::RW)
        .unwrap();
    h.runtime
        .memory()
        .map(
            0xc2000000,
            (runtime::guest::RAM_SIZE as u32) - 0x01003000,
            0x01003000,
            Permissions::RW,
        )
        .unwrap();
    assert_eq!(h.success(165, &[8192]), 0);
    h.set(DATA, 0);
    h.set(DATA + 4, 8192);
    assert_eq!(
        h.success(
            184,
            &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]
        ),
        0
    );
    let base = h.get(DATA);
    assert_eq!(h.success(173, &[base]), 0x01000000);
    assert_eq!(h.success(173, &[base + 4096]), 0x01002000);
    assert_eq!(h.get(base), 0);
    assert_eq!(h.get(base + 4096), 0);

    let mut h = Harness::new();
    h.set(DATA, 0x12000000);
    h.set(DATA + 4, 4096);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE, PAGE_READWRITE]),
        0
    );
    h.runtime
        .memory()
        .map(0x12000000, 4096, 0x03000000, Permissions::RW)
        .unwrap();
    let before = h.runtime.memory().mappings().to_vec();
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_COMMIT, PAGE_READWRITE]),
        status::CONFLICTING_ADDRESSES
    );
    assert_eq!(h.runtime.memory().mappings(), before);
}

#[test]
fn zero_bits_can_select_low_addresses_and_unclassified_mappings_do_not_fake_image_metadata() {
    let mut h = Harness::new();
    h.set(DATA, 0);
    h.set(DATA + 4, 4096);
    assert_eq!(
        h.success(
            184,
            &[DATA, 8, DATA + 4, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]
        ),
        0
    );
    let base = h.get(DATA);
    assert!((0x10000..0x01000000).contains(&base));
    assert_eq!(h.success(217, &[base, DATA + 0x100]), 0);
    assert_eq!(h.get(DATA + 0x118), MEM_PRIVATE);
    h.stopped(217, &[CODE, DATA + 0x100]);
    h.set(DATA, 0);
    h.set(DATA + 4, 8192);
    assert_eq!(
        h.success(
            184,
            &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]
        ),
        0
    );
    let base = h.get(DATA);
    h.set(DATA, base + 4096);
    h.set(DATA + 4, 4096);
    assert_eq!(h.success(199, &[DATA, DATA + 4, MEM_DECOMMIT]), 0);
    assert_eq!(h.get(base), 0);
    assert!(h.runtime.memory().u32(base + 4096).is_err());
}

#[test]
fn physical_translation_of_the_last_guest_byte_does_not_overflow() {
    let mut h = Harness::new();
    h.runtime
        .memory()
        .map(0xffff_f000, 4096, 0x100000, Permissions::RW)
        .unwrap();
    assert_eq!(h.success(173, &[0xffff_ffff]), 0x100fff);
    assert_eq!(h.success(173, &[0xffff_f000]), 0x100000);
}

#[test]
fn hle_reserved_range_is_never_allocated_to_the_guest() {
    assert_eq!(HLE_RESERVED, 0xa000_0000..0xa100_0000);
    let mut h = Harness::new();
    for (base, size) in [
        (HLE_RESERVED_START, 0x10000),
        (HLE_RESERVED_END - 0x1000, 0x1000),
        (HLE_RESERVED_START - 0x10000, 0x20000),
    ] {
        for flags in [MEM_RESERVE, MEM_RESERVE | MEM_COMMIT] {
            h.set(DATA, base);
            h.set(DATA + 4, size);
            assert_eq!(
                h.success(184, &[DATA, 0, DATA + 4, flags, 4]),
                status::CONFLICTING_ADDRESSES
            );
            assert_eq!(h.get(DATA), base);
        }
    }
    // Automatic placement and contiguous memory land elsewhere.
    h.set(DATA, 0);
    h.set(DATA + 4, 0x10000);
    assert_eq!(h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE, 4]), 0);
    assert!(!HLE_RESERVED.contains(&h.get(DATA)));
    let contiguous = h.success(165, &[0x10000]);
    assert_ne!(contiguous, 0);
    assert!(!HLE_RESERVED.contains(&contiguous));
    for _ in 0..4 {
        let pool = h.success(14, &[0x8000]);
        assert!(!HLE_RESERVED.contains(&pool));
    }
}

fn readable(h: &Harness, va: u32) -> bool {
    h.runtime.memory().check(va, 4, Access::Read, 1).is_ok()
}

/// The retail caller at 0x335653: MmCreateKernelStack(0x6000, FALSE) returns
/// the top, and the stack is later deleted as (top, top - 0x6000).
#[test]
fn kernel_stacks_are_kernel_owned_guarded_zeroed_and_reused() {
    let mut h = Harness::new();
    let top = h.success(169, &[0x6000, 0]);
    let bottom = top - 0x6000;
    assert_eq!(top % 4096, 0);
    assert!((0xa100_0000..0xb000_0000).contains(&bottom), "{bottom:#x}");
    assert!(!HLE_RESERVED.contains(&bottom) && !HLE_RESERVED.contains(&(top - 1)));
    assert!(readable(&h, bottom) && readable(&h, top - 4));
    assert!(!readable(&h, bottom - 4), "guard page below the stack");
    assert_eq!(h.get(top - 4), 0);
    h.set(top - 4, 0x1234_5678);
    // A second live stack is distinct, and not adjacent to the first.
    let other = h.success(169, &[0x5001, 0]);
    assert_ne!(other, top);
    assert!(!readable(&h, other - 0x6000 - 4));
    h.success(170, &[top, bottom]);
    // Double delete and foreign ranges stop.
    h.stopped(170, &[top, bottom]);
    h.stopped(170, &[0x7000_0000, 0x6fff_a000]);
    // A deleted stack of the same size is handed out again, zeroed.
    assert_eq!(h.success(169, &[0x6000, 0]), top);
    assert_eq!(h.get(top - 4), 0);
    // Mismatched bounds are not that stack.
    h.stopped(170, &[top, bottom + 0x1000]);
    h.stopped(169, &[0x6000, 1]);
    h.stopped(169, &[0, 0]);
}

#[test]
fn mem_top_down_places_new_reservations_highest_first() {
    let mut h = Harness::new();
    let reserve = |h: &mut Harness, base: u32, zero_bits: u32, flags: u32| {
        h.set(DATA, base);
        h.set(DATA + 4, 0x10000);
        let s = h.success(184, &[DATA, zero_bits, DATA + 4, flags, PAGE_READWRITE]);
        (s, h.get(DATA))
    };
    let td = MEM_RESERVE | MEM_TOP_DOWN;
    assert_eq!(reserve(&mut h, 0, 0, td), (0, 0x7ffe_0000));
    assert_eq!(reserve(&mut h, 0, 0, td | MEM_COMMIT), (0, 0x7ffd_0000));
    assert_eq!(h.get(0x7ffd_0000), 0);
    // Bottom-up placement is unaffected.
    let (s, low) = reserve(&mut h, 0, 0, MEM_RESERVE);
    assert_eq!(s, 0);
    assert!(low < 0x7000_0000, "{low:#x}");
    // ZeroBits bounds the top.
    assert_eq!(reserve(&mut h, 0, 4, td), (0, 0x0fff_0000));
    // A fixed base ignores the flag.
    assert_eq!(reserve(&mut h, 0x3000_0000, 0, td), (0, 0x3000_0000));
    // TOP_DOWN alone, or with unknown flags, is invalid.
    assert_eq!(
        reserve(&mut h, 0, 0, MEM_TOP_DOWN).0,
        status::INVALID_PARAMETER
    );
    assert_eq!(
        reserve(&mut h, 0, 0, td | 0x40_0000).0,
        status::INVALID_PARAMETER
    );
}

/// A Runtime physical reservation (Halo 2's is `LoadOptions::halo2()`'s
/// 0x61000..0x3145000 with alias 0x80061000) is never used by kernel
/// placements, and only contiguous requests bounded by it map onto it.
#[test]
fn physical_reservations_are_only_used_by_requests_inside_them() {
    const WINDOW: std::ops::Range<u32> = 0x10_0000..0x20_0000;
    let mut h = Harness::with_guest(kernel::Config::default(), |g| {
        g.reserve_physical(
            WINDOW.start,
            WINDOW.end - WINDOW.start,
            &[0x8010_0000],
            "test",
        )
        .unwrap();
    });
    let physical = |h: &mut Harness, va: u32| h.success(173, &[va]);
    for _ in 0..8 {
        let pool = h.success(14, &[0x8000]);
        assert!(!WINDOW.contains(&physical(&mut h, pool)));
    }
    let top = h.success(169, &[0x6000, 0]);
    for page in (top - 0x6000..top).step_by(4096) {
        assert!(!WINDOW.contains(&physical(&mut h, page)));
    }
    // Bounds straddling the window do not open it.
    let straddle = h.success(166, &[0x1000, 0x10_0000, 0x2f_ffff, 0, 4]);
    assert_ne!(straddle, 0);
    assert!(!WINDOW.contains(&physical(&mut h, straddle)));
    // 4 MiB of committed pages skip the whole window.
    h.set(DATA, 0);
    h.set(DATA + 4, 0x40_0000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, 4]),
        0
    );
    let base = h.get(DATA);
    for page in (base..base + 0x40_0000).step_by(4096) {
        assert!(!WINDOW.contains(&physical(&mut h, page)), "{page:#x}");
    }
    let anywhere = h.success(165, &[0x10000]);
    assert!(!WINDOW.contains(&physical(&mut h, anywhere)));
    // Requests bounded by the reservation map onto it at 0x80000000 + phys.
    let arena = h.success(166, &[0x4000, 0x10_0000, 0x1f_ffff, 0, 4]);
    assert_eq!(arena, 0x8010_0000);
    assert_eq!(physical(&mut h, arena + 0x10), 0x10_0010);
    let next = h.success(166, &[0x1000, 0x10_0000, 0x1f_ffff, 0x2000, 4]);
    assert_eq!(next, 0x8010_4000);
    h.set(arena, 0x1234_5678);
    // The whole reservation is no longer free; too big is 0.
    assert_eq!(h.success(166, &[0x10_0000, 0x10_0000, 0x1f_ffff, 0, 4]), 0);
    // Freed reserved pages stay reserved, keep their bytes, and come back.
    h.success(171, &[arena]);
    assert!(h.runtime.memory().u32(arena).is_err());
    assert_eq!(h.success(166, &[0x4000, 0x10_0000, 0x1f_ffff, 0, 4]), arena);
    assert_eq!(h.get(arena), 0x1234_5678);
}

#[test]
fn a_reservation_without_the_contiguous_alias_stops() {
    let mut h = Harness::with_guest(kernel::Config::default(), |g| {
        g.reserve_physical(0x10_0000, 0x10_0000, &[0x9000_0000], "test")
            .unwrap();
    });
    h.stopped(166, &[0x1000, 0x10_0000, 0x1f_ffff, 0, 4]);
}

#[test]
fn freeing_contiguous_memory_unmaps_it_and_frees_its_pages() {
    let mut h = Harness::new();
    let p = h.success(166, &[0x2000, 0x0100_0000, 0x0100_ffff, 0, 4]);
    assert_eq!(p, 0x8100_0000);
    h.success(182, &[p, 0x1000, 0x404]);
    h.success(178, &[p, 0x2000, 1]);
    assert_eq!(h.kernel.persistent_pages(), [p, p + 0x1000]);
    h.success(171, &[p]);
    assert!(h.kernel.persistent_pages().is_empty());
    assert!(h.runtime.memory().u32(p).is_err());
    h.stopped(171, &[p]);
    h.stopped(179, &[p]);
    // The physical pages are free for the next allocation.
    assert_eq!(h.success(166, &[0x2000, 0x0100_0000, 0x0100_ffff, 0, 4]), p);
    assert_eq!(h.success(179, &[p]), PAGE_READWRITE);
    h.stopped(171, &[p + 0x1000]);
}

#[test]
fn decommit_and_release_unmap_committed_pages() {
    let mut h = Harness::new();
    let (base_ptr, size_ptr) = (DATA, DATA + 4);
    h.set(base_ptr, 0);
    h.set(size_ptr, 0x4000);
    assert_eq!(
        h.success(184, &[base_ptr, 0, size_ptr, MEM_RESERVE | MEM_COMMIT, 4]),
        0
    );
    let base = h.get(base_ptr);
    let used = h.success(173, &[base + 0x1000]);
    // Decommit one unaligned page's worth: whole pages, rounded out.
    h.set(base_ptr, base + 0x1010);
    h.set(size_ptr, 0x10);
    assert_eq!(h.success(199, &[base_ptr, size_ptr, MEM_DECOMMIT]), 0);
    assert_eq!([h.get(base_ptr), h.get(size_ptr)], [base + 0x1000, 0x1000]);
    assert!(h.runtime.memory().u32(base + 0x1000).is_err());
    assert_eq!(h.get(base), 0);
    assert_eq!(h.success(217, &[base + 0x1000, DATA + 0x40]), 0);
    assert_eq!(h.get(DATA + 0x40 + 16), MEM_RESERVE);
    // Its physical page is free again.
    assert!(h.runtime.memory().physical_free(used, 0x1000));
    // Recommit gives zeroed memory.
    h.set(base_ptr, base + 0x1000);
    h.set(size_ptr, 0x1000);
    assert_eq!(h.success(184, &[base_ptr, 0, size_ptr, MEM_COMMIT, 4]), 0);
    assert_eq!(h.get(base + 0x1000), 0);
    // Decommit with size 0 runs to the end of the allocation.
    h.set(base_ptr, base + 0x2000);
    h.set(size_ptr, 0);
    assert_eq!(h.success(199, &[base_ptr, size_ptr, MEM_DECOMMIT]), 0);
    assert_eq!(h.get(size_ptr), 0x2000);
    assert!(h.runtime.memory().u32(base + 0x3000).is_err());
    // Past the allocation stops; release needs size 0 and the base.
    h.set(base_ptr, base);
    h.set(size_ptr, 0x5000);
    h.stopped(199, &[base_ptr, size_ptr, MEM_DECOMMIT]);
    assert_eq!(
        h.success(199, &[base_ptr, size_ptr, MEM_RELEASE]),
        status::INVALID_PARAMETER
    );
    h.set(size_ptr, 0);
    assert_eq!(h.success(199, &[base_ptr, size_ptr, MEM_RELEASE]), 0);
    assert_eq!([h.get(base_ptr), h.get(size_ptr)], [base, 0x4000]);
    assert!(h.runtime.memory().u32(base).is_err());
    assert_eq!(
        h.success(199, &[base_ptr, size_ptr, MEM_RELEASE]),
        status::MEMORY_NOT_ALLOCATED
    );
}

/// Halo's observed calls keep RW and only add write-combining (0x404) or
/// restate PAGE_READWRITE, on contiguous and committed memory.
#[test]
fn set_address_protect_changes_exactly_the_requested_pages() {
    let mut h = Harness::new();
    let p = h.success(165, &[0x3000]);
    h.set(p + 0x1000, 7);
    h.success(182, &[p + 0x1000, 0x1000, 0x404]);
    assert_eq!(h.success(179, &[p + 0x1000]), 0x404);
    assert_eq!(h.success(179, &[p]), PAGE_READWRITE);
    assert_eq!(h.get(p + 0x1000), 7, "contents survive");
    // Size 0 is a no-op.
    h.success(182, &[p, 0, PAGE_READONLY]);
    assert_eq!(h.success(179, &[p]), PAGE_READWRITE);
    // One page in the middle of a single mapping: only that page changes.
    let writable = |h: &Harness, va: u32| h.runtime.memory().check(va, 4, Access::Write, 1).is_ok();
    h.success(182, &[p + 0x1000, 0x1000, PAGE_READONLY]);
    assert_eq!(h.success(179, &[p + 0x1000]), PAGE_READONLY);
    assert!(writable(&h, p) && !writable(&h, p + 0x1000) && writable(&h, p + 0x2000));
    assert_eq!(h.get(p + 0x1000), 7, "still readable");
    // PAGE_NOACCESS faults every access.
    h.success(182, &[p + 0x2000, 0x1000, PAGE_NOACCESS]);
    assert!(h.runtime.memory().u32(p + 0x2000).is_err());
    assert_eq!(h.success(179, &[p + 0x2000]), PAGE_NOACCESS);
    // An alias of the same physical pages keeps its own protection.
    let phys = h.success(173, &[p + 0x1000]);
    h.runtime
        .memory()
        .map(0x2000_0000, 0x1000, phys, Permissions::RW)
        .unwrap();
    h.set(0x2000_0000, 9);
    assert_eq!(h.get(p + 0x1000), 9);
    // The whole allocation, across the split pieces.
    h.success(182, &[p, 0x3000, PAGE_READWRITE]);
    assert!(writable(&h, p) && writable(&h, p + 0x1000) && writable(&h, p + 0x2000));
    h.success(182, &[p, 0x3000, PAGE_READONLY]);
    assert_eq!(h.success(179, &[p + 0x2000]), PAGE_READONLY);
    assert!(!writable(&h, p));
    // Committed virtual memory, unaligned base and length.
    h.set(DATA, 0);
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, 4]),
        0
    );
    let v = h.get(DATA);
    h.success(182, &[v + 0x10, 0x1ff0, 0x404]);
    assert_eq!(h.success(179, &[v + 0x1800]), 0x404);
    // Reserved-only and unallocated pages stop.
    h.set(DATA, 0);
    h.set(DATA + 4, 0x1000);
    assert_eq!(h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE, 4]), 0);
    let reserved = h.get(DATA);
    h.stopped(182, &[reserved, 0x1000, 4]);
    h.stopped(182, &[0x5000_0000, 0x1000, 4]);
    h.stopped(182, &[p, 0x1000, 0x1234]);
}

/// Pages Runtime guards as lifted code (`Guest::guard_code`) cannot lose
/// Execute or be unmapped: 182, 171 and 199 stop and change nothing.
#[test]
fn lifted_code_pages_refuse_protection_loss_and_frees() {
    let mut h = Harness::new();
    let p = h.success(
        166,
        &[0x2000, 0x0100_0000, 0x0100_ffff, 0, PAGE_EXECUTE_READWRITE],
    );
    assert_ne!(p, 0);
    h.runtime.memory().guard_code(p + 0x1000, 0x10).unwrap();
    h.stopped(182, &[p + 0x1000, 0x1000, PAGE_READWRITE]);
    assert_eq!(h.success(179, &[p + 0x1000]), PAGE_EXECUTE_READWRITE);
    // Keeping Execute is allowed.
    h.success(182, &[p + 0x1000, 0x1000, PAGE_EXECUTE_READ]);
    h.stopped(171, &[p]);
    assert!(h.runtime.memory().u32(p).is_ok());
    assert_eq!(h.success(180, &[p]), 0x2000);
    // Committed virtual memory: decommit and release stop before unmapping.
    h.set(DATA, 0);
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(
            184,
            &[
                DATA,
                0,
                DATA + 4,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_EXECUTE_READWRITE
            ]
        ),
        0
    );
    let v = h.get(DATA);
    h.runtime.memory().guard_code(v + 0x1000, 0x1000).unwrap();
    h.set(DATA + 4, 0);
    h.stopped(199, &[DATA, DATA + 4, MEM_DECOMMIT]);
    h.stopped(199, &[DATA, DATA + 4, MEM_RELEASE]);
    assert!(h.runtime.memory().u32(v).is_ok() && h.runtime.memory().u32(v + 0x1000).is_ok());
    // The unguarded first page alone can still be decommitted.
    h.set(DATA + 4, 0x1000);
    assert_eq!(h.success(199, &[DATA, DATA + 4, MEM_DECOMMIT]), 0);
    assert!(h.runtime.memory().u32(v).is_err());
}

fn last_stop(h: &Harness) -> &'static str {
    h.kernel
        .stop_reasons()
        .last()
        .expect("a stop was recorded")
        .1
}

/// A reservation's alias window can only be filled by `map_reserved`, so a
/// virtual allocation there is refused up front rather than reaching
/// `Guest::map` (which returns `Reserved`).
#[test]
fn virtual_allocations_avoid_reservation_alias_windows() {
    let mut h = Harness::with_guest(kernel::Config::default(), |g| {
        g.reserve_physical(0x0300_0000, 0x1000, &[0x1200_0000], "test")
            .unwrap();
    });
    for flags in [MEM_RESERVE, MEM_RESERVE | MEM_COMMIT] {
        h.set(DATA, 0x1200_0000);
        h.set(DATA + 4, 0x1000);
        assert_eq!(
            h.success(184, &[DATA, 0, DATA + 4, flags, PAGE_READWRITE]),
            status::CONFLICTING_ADDRESSES
        );
        assert_eq!([h.get(DATA), h.get(DATA + 4)], [0x1200_0000, 0x1000]);
    }
    // A reservation made after the kernel reserved (but did not commit)
    // the range: committing there is refused, and nothing is committed.
    h.set(DATA, 0x1300_0000);
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE, PAGE_READWRITE]),
        0
    );
    h.runtime
        .memory()
        .reserve_physical(0x0310_0000, 0x1000, &[0x1300_1000], "late")
        .unwrap();
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_COMMIT, PAGE_READWRITE]),
        status::CONFLICTING_ADDRESSES
    );
    assert!(!readable(&h, 0x1300_0000), "no partial commit");
    assert_eq!(h.success(217, &[0x1300_0000, DATA + 0x40]), 0);
    assert_eq!(h.get(DATA + 0x40 + 16), MEM_RESERVE);
    // The page outside the window still commits.
    h.set(DATA, 0x1300_0000);
    h.set(DATA + 4, 0x1000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_COMMIT, PAGE_READWRITE]),
        0
    );
    assert!(readable(&h, 0x1300_0000));
    assert!(h.kernel.stop_reasons().is_empty());
}

/// MmDeleteKernelStack over a range Runtime refuses to unmap (an HLE claim
/// on its last page) stops, and the stack stays live, mapped and guarded.
#[test]
fn kernel_stack_delete_inside_a_claim_stops_and_keeps_the_stack() {
    let mut h = Harness::new();
    let top = h.success(169, &[0x2000, 0]);
    let bottom = top - 0x2000;
    h.runtime
        .memory()
        .claim_virtual(top - 0x1000, 0x1000, "test")
        .unwrap();
    h.stopped(170, &[top, bottom]);
    assert_eq!(
        last_stop(&h),
        "deleting a kernel stack inside an HLE-owned claim"
    );
    assert!(readable(&h, bottom) && readable(&h, top - 4));
    // Still the same live stack: deleting it again hits the claim again,
    // not "not created".
    h.stopped(170, &[top, bottom]);
    assert_eq!(
        last_stop(&h),
        "deleting a kernel stack inside an HLE-owned claim"
    );
    // Its guard is still tracked.
    for _ in 0..8 {
        let pool = h.success(14, &[0x1000]);
        assert!(!(bottom - 0x1000..top).contains(&pool), "{pool:#x}");
    }
}

/// NtFreeVirtualMemory is all-or-nothing: with the second of two committed
/// pages claimed by HLE, MEM_RELEASE and MEM_DECOMMIT both stop before the
/// first page is unmapped or forgotten.
#[test]
fn virtual_free_refusal_changes_nothing() {
    let mut h = Harness::new();
    h.set(DATA, 0);
    h.set(DATA + 4, 0x2000);
    assert_eq!(
        h.success(184, &[DATA, 0, DATA + 4, MEM_RESERVE | MEM_COMMIT, 4]),
        0
    );
    let base = h.get(DATA);
    let first = h.success(173, &[base]);
    h.set(base, 0x1234_5678);
    h.runtime
        .memory()
        .claim_virtual(base + 0x1000, 0x1000, "test")
        .unwrap();
    for (kind, size) in [(MEM_RELEASE, 0), (MEM_DECOMMIT, 0x2000)] {
        h.set(DATA, base);
        h.set(DATA + 4, size);
        h.stopped(199, &[DATA, DATA + 4, kind]);
        assert_eq!(
            last_stop(&h),
            "freeing virtual memory inside an HLE-owned claim"
        );
        assert_eq!([h.get(DATA), h.get(DATA + 4)], [base, size]);
        assert_eq!(h.get(base), 0x1234_5678, "first page still mapped");
        assert!(readable(&h, base + 0x1000));
        assert!(!h.runtime.memory().physical_free(first, 0x1000));
        for page in [base, base + 0x1000] {
            assert_eq!(h.success(217, &[page, DATA + 0x40]), 0);
            assert_eq!(h.get(DATA + 0x40 + 16), MEM_COMMIT, "{page:#x}");
        }
    }
    // The unclaimed page alone still decommits.
    h.set(DATA, base);
    h.set(DATA + 4, 0x1000);
    assert_eq!(h.success(199, &[DATA, DATA + 4, MEM_DECOMMIT]), 0);
    assert!(!readable(&h, base));
    assert!(h.runtime.memory().physical_free(first, 0x1000));
}

/// A live kernel stack's guard page is never handed to a later kernel
/// allocation, even though it is unmapped.
#[test]
fn kernel_stack_guard_is_not_reused_while_the_stack_lives() {
    let mut h = Harness::new();
    let top = h.success(169, &[0x2000, 0]);
    let guard = top - 0x2000 - 0x1000;
    assert!(!readable(&h, guard));
    // Page-sized pool blocks fill the internal range lowest first; keep
    // going until one lands above the stack, so every gap below it is used.
    let mut above = false;
    for _ in 0..64 {
        let pool = h.success(14, &[0x1000]);
        assert_ne!(pool, 0);
        assert!(
            !(guard..top).contains(&pool),
            "{pool:#x} inside the stack span"
        );
        if pool > top {
            above = true;
            break;
        }
    }
    assert!(above, "pool allocations never passed the stack");
    assert!(!readable(&h, guard), "guard page still unmapped");
    // Deleting the stack frees its guard along with it.
    h.success(170, &[top, top - 0x2000]);
    let pool = h.success(14, &[0x1000]);
    assert!(pool < top, "{pool:#x}");
}

#[test]
fn query_statistics_checks_length_and_counts_what_the_allocators_hold() {
    let mut h = Harness::new();
    let out = DATA + 0x100;
    let stats = |h: &Harness| -> Vec<u32> { (0..9).map(|i| h.get(out + 4 * i)).collect() };
    // A wrong Length is refused and nothing else is written.
    h.set(out, 0x20);
    h.set(out + 4, 0xdead);
    assert_eq!(h.success(181, &[out]), status::INVALID_PARAMETER);
    assert_eq!((h.get(out), h.get(out + 4)), (0x20, 0xdead));

    h.set(out, MM_STATISTICS_SIZE);
    assert_eq!(h.success(181, &[out]), status::SUCCESS);
    let before = stats(&h);
    assert_eq!(before[0], 0x24);
    assert_eq!(
        before[1] as usize,
        runtime::guest::RAM_SIZE / 4096,
        "every page of guest RAM"
    );
    assert!(before[2] > 0 && before[2] < before[1], "{before:x?}");

    // 16 KiB of contiguous memory: four pages fewer available.
    let c = h.success(165, &[0x4000]);
    assert_ne!(c, 0);
    // Reserve 64 KiB, commit 8 KiB of it.
    let (base, size) = (DATA, DATA + 4);
    h.set(base, 0);
    h.set(size, 0x1_0000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_RESERVE, PAGE_READWRITE]),
        status::SUCCESS
    );
    let region = h.get(base);
    h.set(size, 0x2000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READWRITE]),
        status::SUCCESS
    );
    assert_eq!(h.get(base), region);
    h.set(out, MM_STATISTICS_SIZE);
    assert_eq!(h.success(181, &[out]), status::SUCCESS);
    let after = stats(&h);
    assert_eq!(after[1], before[1]);
    assert_eq!(
        before[2] - after[2],
        4 + 2,
        "contiguous and committed pages"
    );
    assert_eq!(after[3] - before[3], 0x2000, "committed bytes");
    assert_eq!(after[4] - before[4], 0x1_0000, "reserved bytes");
}

/// The flat RAM window holds a 16 KiB host page only when its guest pages
/// sit in one physical host page at their own offsets
/// (`Guest::physical_beside`), so committed pages are placed that way,
/// whether they come in one commit or several with other allocations
/// between them.
#[test]
fn committed_pages_of_one_host_page_share_one_physical_host_page() {
    let mut h = Harness::new();
    let (base, size) = (DATA, DATA + 4);
    let allocate = |h: &mut Harness, va: u32, len: u32, flags: u32| {
        h.set(base, va);
        h.set(size, len);
        assert_eq!(h.success(184, &[base, 0, size, flags, PAGE_READWRITE]), status::SUCCESS);
    };
    let physical = |h: &Harness, va: u32| {
        let memory = h.runtime.memory();
        let m = memory.mappings().iter().find(|m| m.virtual_start == va).cloned().unwrap();
        m.physical_start
    };
    allocate(&mut h, 0x1200_0000, 0x1_0000, MEM_RESERVE);
    allocate(&mut h, 0x1200_1000, 0x1000, MEM_COMMIT);
    // Another allocation takes physical memory in between.
    allocate(&mut h, 0x1300_0000, 0x1000, MEM_RESERVE | MEM_COMMIT);
    for va in [0x1200_2000, 0x1200_0000, 0x1200_3000] {
        allocate(&mut h, va, 0x1000, MEM_COMMIT);
    }
    let first = physical(&h, 0x1200_0000);
    assert_eq!(first % 0x4000, 0, "congruent with its virtual address");
    for i in 1..4 {
        assert_eq!(physical(&h, 0x1200_0000 + i * 0x1000), first + i * 0x1000, "page {i}");
    }
    assert_ne!(physical(&h, 0x1300_0000) & !0x3fff, first, "the other allocation's own block");
    // One commit of two host pages: each is one physical host page.
    allocate(&mut h, 0x1400_0000, 0x8000, MEM_RESERVE | MEM_COMMIT);
    for group in [0x1400_0000u32, 0x1400_4000] {
        let p = physical(&h, group);
        assert_eq!(p % 0x4000, 0);
        for i in 1..4 {
            assert_eq!(physical(&h, group + i * 0x1000), p + i * 0x1000, "{group:#x} page {i}");
        }
    }
}

/// Runs `ordinal` and returns the guest fault it ends in; fails if it ends
/// any other way.
fn faulted(h: &mut Harness, ordinal: u32, args: &[u32]) -> runtime::GuestFault {
    let transfer = h.call(ordinal, args);
    let Some(Event::MemoryFault { fault, .. }) = h.ctx.event(transfer.event_id) else {
        panic!(
            "ordinal {ordinal} did not fault: {:?}",
            h.ctx.event(transfer.event_id)
        );
    };
    fault.clone()
}

/// The end of the harness's DATA mapping: the first unmapped byte.
const DATA_END: u32 = DATA + 0x20000;

/// A commit over a reservation that already holds committed pages maps only
/// the others, keeps the committed pages' bytes and protection, and reports
/// the new protection only for the pages it added.
#[test]
fn committing_inside_a_reservation_skips_committed_pages_and_keeps_their_bytes() {
    let mut h = Harness::new();
    let (base, size, info) = (DATA, DATA + 4, DATA + 0x40);
    let allocate = |h: &mut Harness, va: u32, len: u32, flags: u32, protect: u32| {
        h.set(base, va);
        h.set(size, len);
        h.success(184, &[base, 0, size, flags, protect])
    };
    let region = 0x1200_0000;
    assert_eq!(allocate(&mut h, region, 0x6000, MEM_RESERVE, PAGE_READWRITE), status::SUCCESS);
    assert_eq!(allocate(&mut h, region + 0x3000, 0x1000, MEM_COMMIT, PAGE_READWRITE), status::SUCCESS);
    h.set(region + 0x3000, 0xa5a5_5a5a);
    assert_eq!(allocate(&mut h, region, 0x6000, MEM_COMMIT, PAGE_READONLY), status::SUCCESS);
    assert_eq!((h.get(base), h.get(size)), (region, 0x6000));
    assert_eq!(h.get(region + 0x3000), 0xa5a5_5a5a);
    assert_eq!(h.success(179, &[region + 0x3000]), PAGE_READWRITE);
    assert_eq!(h.success(179, &[region + 0x2000]), PAGE_READONLY);
    assert_eq!(h.success(217, &[region, info]), status::SUCCESS);
    assert_eq!((h.get(info + 12), h.get(info + 16), h.get(info + 20)), (0x3000, MEM_COMMIT, PAGE_READONLY));
    assert_eq!(h.success(217, &[region + 0x3000, info]), status::SUCCESS);
    assert_eq!((h.get(info + 12), h.get(info + 20)), (0x1000, PAGE_READWRITE));
    assert_eq!(h.success(217, &[region + 0x4000, info]), status::SUCCESS);
    assert_eq!((h.get(info + 12), h.get(info + 20)), (0x2000, PAGE_READONLY));
    // A commit that is not wholly inside one reservation is refused.
    assert_eq!(
        allocate(&mut h, region + 0x5000, 0x2000, MEM_COMMIT, PAGE_READWRITE),
        status::CONFLICTING_ADDRESSES
    );
}

/// A foreign mapping in any run of the pages a commit would add refuses the
/// whole commit: no page of an earlier run stays mapped, no output changes.
#[test]
fn a_commit_conflicting_in_a_later_run_of_pages_changes_nothing() {
    let mut h = Harness::new();
    let (base, size) = (DATA, DATA + 4);
    let region = 0x1200_0000;
    h.set(base, region);
    h.set(size, 0x4000);
    assert_eq!(h.success(184, &[base, 0, size, MEM_RESERVE, PAGE_READWRITE]), 0);
    // Page 1 committed: the commit below adds the runs {0} and {2, 3}.
    h.set(base, region + 0x1000);
    h.set(size, 0x1000);
    assert_eq!(h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READWRITE]), 0);
    h.runtime
        .memory()
        .map(region + 0x3000, 0x1000, 0x0300_0000, Permissions::RW)
        .unwrap();
    let before = h.runtime.memory().mappings().to_vec();
    h.set(base, region);
    h.set(size, 0x4000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READWRITE]),
        status::CONFLICTING_ADDRESSES
    );
    assert_eq!(h.runtime.memory().mappings(), before);
    assert!(!readable(&h, region));
    assert!(!readable(&h, region + 0x2000));
    assert_eq!((h.get(base), h.get(size)), (region, 0x4000));
}

/// NtQueryVirtualMemory reports each run of equal state to the end of its
/// reservation, free space up to the next occupant, and writes its result
/// only when the whole structure is writable.
#[test]
fn virtual_query_runs_free_space_and_output_range() {
    let mut h = Harness::new();
    let (base, size, info) = (DATA, DATA + 4, DATA + 0x40);
    let region = 0x1200_0000;
    h.set(base, region);
    h.set(size, 0x4000);
    assert_eq!(h.success(184, &[base, 0, size, MEM_RESERVE, PAGE_READWRITE]), 0);
    h.set(base, region + 0x1000);
    h.set(size, 0x2000);
    assert_eq!(h.success(184, &[base, 0, size, MEM_COMMIT, PAGE_READONLY]), 0);

    // The last byte of a committed run, and the reserved pages around it.
    assert_eq!(h.success(217, &[region + 0x2fff, info]), 0);
    assert_eq!([h.get(info), h.get(info + 4), h.get(info + 12)], [region + 0x2000, region, 0x1000]);
    assert_eq!(h.get(info + 16), MEM_COMMIT);
    assert_eq!(h.success(217, &[region + 0x1000, info]), 0);
    assert_eq!([h.get(info), h.get(info + 12)], [region + 0x1000, 0x2000]);
    assert_eq!(h.success(217, &[region + 0xabc, info]), 0);
    assert_eq!([h.get(info), h.get(info + 12), h.get(info + 16), h.get(info + 20)], [region, 0x1000, MEM_RESERVE, 0]);
    assert_eq!(h.success(217, &[region + 0x3000, info]), 0);
    assert_eq!([h.get(info + 12), h.get(info + 16)], [0x1000, MEM_RESERVE]);
    // Free space ends at the next reservation.
    assert_eq!(h.success(217, &[region - 0x2000 + 0x10, info]), 0);
    assert_eq!(
        [h.get(info), h.get(info + 4), h.get(info + 12), h.get(info + 16)],
        [region - 0x2000, 0, 0x2000, MEM_FREE]
    );

    // A structure that runs off the mapping faults before any write.
    let out = DATA_END - 8;
    let fault = faulted(&mut h, 217, &[region, out]);
    assert_eq!((fault.addr, fault.access), (out, Access::Write));
    assert_eq!((h.get(out), h.get(out + 4)), (0, 0));
}

/// MmQueryStatistics stores its nine dwords one at a time: a structure that
/// runs off the mapping keeps the dwords before the fault and faults at the
/// first one outside.
#[test]
fn query_statistics_faults_at_the_first_unwritable_dword() {
    let mut h = Harness::new();
    let out = DATA_END - 12;
    h.set(out, MM_STATISTICS_SIZE);
    let fault = faulted(&mut h, 181, &[out]);
    assert_eq!((fault.addr, fault.len, fault.access), (DATA_END, 4, Access::Write));
    assert_eq!(h.get(out), MM_STATISTICS_SIZE);
    assert_eq!(h.get(out + 4) as usize, runtime::guest::RAM_SIZE / 4096);
    assert!(h.get(out + 8) > 0);
    // A bad Length is refused before any store.
    let out = DATA_END - 8;
    h.set(out, 0x20);
    h.set(out + 4, 0xfeed_f00d);
    assert_eq!(h.success(181, &[out]), status::INVALID_PARAMETER);
    assert_eq!((h.get(out), h.get(out + 4)), (0x20, 0xfeed_f00d));
}

/// Result pointers inside the pages being freed are written after the unmap,
/// so the call faults with the pages already decommitted: the reservation
/// stays, its pages are gone.
#[test]
fn free_virtual_with_its_results_inside_the_freed_pages_faults_after_the_unmap() {
    let mut h = Harness::new();
    let (base, size, info) = (DATA, DATA + 4, DATA + 0x40);
    let region = 0x1200_0000;
    h.set(base, region);
    h.set(size, 0x2000);
    assert_eq!(
        h.success(184, &[base, 0, size, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]),
        0
    );
    h.set(region, region);
    h.set(region + 4, 0);
    let fault = faulted(&mut h, 199, &[region, region + 4, MEM_DECOMMIT]);
    assert_eq!((fault.addr, fault.access), (region, Access::Write));
    assert!(!readable(&h, region));
    assert!(!readable(&h, region + 0x1000));
    assert_eq!(h.success(217, &[region, info]), 0);
    assert_eq!((h.get(info + 12), h.get(info + 16)), (0x2000, MEM_RESERVE));
}

/// Interior addresses resolve to the allocation that holds them, also with
/// two allocations side by side; the first byte past an allocation and the
/// byte before the first belong to none.
#[test]
fn contiguous_lookups_resolve_interior_addresses_of_adjacent_allocations() {
    let mut h = Harness::new();
    let a = h.success(165, &[0x2000]);
    let b = h.success(165, &[0x3000]);
    assert_ne!(a, 0);
    assert_ne!(b, 0);
    for (start, len) in [(a, 0x2000), (b, 0x3000)] {
        for offset in [0, 1, 0x1000, len - 1] {
            assert_eq!(h.success(180, &[start + offset]), len, "{start:#x}+{offset:#x}");
            assert_eq!(h.success(179, &[start + offset]), PAGE_READWRITE);
        }
    }
    let (low, high) = (a.min(b), a.max(b));
    h.stopped(180, &[low - 1]);
    h.stopped(179, &[low - 1]);
    let high_len = if high == a { 0x2000 } else { 0x3000 };
    h.stopped(180, &[high + high_len]);
}

/// Freeing a contiguous allocation drops the protections recorded for its
/// pages, and only its own: another allocation's stay, and the address
/// allocated again reads the default.
#[test]
fn freeing_contiguous_memory_forgets_only_its_own_page_protections() {
    let mut h = Harness::new();
    let a = h.success(165, &[0x3000]);
    let b = h.success(165, &[0x2000]);
    h.success(182, &[a + 0x1000, 0x1000, PAGE_READONLY]);
    h.success(182, &[b, 0x2000, PAGE_READONLY]);
    assert_eq!(h.success(179, &[a + 0x1000]), PAGE_READONLY);
    h.success(171, &[a]);
    h.stopped(179, &[a + 0x1000]);
    assert_eq!(h.success(179, &[b]), PAGE_READONLY);
    assert_eq!(h.success(179, &[b + 0x1fff]), PAGE_READONLY);
    let c = h.success(165, &[0x3000]);
    assert_ne!(c, 0);
    for page in 0..3 {
        assert_eq!(h.success(179, &[c + page * 0x1000]), PAGE_READWRITE, "page {page}");
    }
}

/// MmPersistContiguousMemory accepts whole pages of one allocation, from the
/// page holding the first byte to the page holding the last, and stops for a
/// range that leaves it, wraps the address space, or lies elsewhere; an empty
/// range is a no-op wherever it points.
#[test]
fn persist_contiguous_checks_the_pages_of_one_allocation() {
    let mut h = Harness::new();
    let p = h.success(165, &[0x2000]);
    assert_ne!(p, 0);
    h.success(178, &[p, 0x2000, 1]);
    h.success(178, &[p + 0x1ff0, 0x10, 1]);
    h.success(178, &[p + 0x10, 0x1000, 0]);
    h.success(178, &[0x1234, 0, 1]);
    h.stopped(178, &[p + 0x1000, 0x1001, 1]);
    h.stopped(178, &[p - 0x1000, 0x1000, 1]);
    h.stopped(178, &[DATA, 0x1000, 1]);
    h.stopped(178, &[0xffff_f000, 0x2000, 1]);
}

/// A pool request whose block cannot be sized in whole pages is refused as
/// 0 without leaving a block behind, and the pool keeps working.
#[test]
fn pool_requests_too_large_to_page_round_return_null() {
    let mut h = Harness::new();
    assert_eq!(h.success(14, &[0xffff_fff0]), 0);
    assert_eq!(h.success(14, &[0xffff_fff1]), 0);
    let p = h.success(14, &[16]);
    assert_ne!(p, 0);
    assert_eq!(h.success(23, &[p]), 16);
}

fn put_words(h: &Harness, address: u32, words: &[u16]) {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    h.bytes(address, &bytes);
}

fn get_words(h: &Harness, address: u32, count: u32) -> Vec<u16> {
    let memory = h.runtime.memory();
    (0..count).map(|i| memory.u16(address + 2 * i).unwrap()).collect()
}

/// RtlTimeFieldsToTime and RtlTimeToTimeFields convert through guest memory,
/// ignore the input weekday, leave the output alone for fields out of range
/// and for a negative time, and check the output range before anything else.
#[test]
fn rtl_time_conversions_round_trip_and_leave_outputs_alone_on_refusal() {
    let mut h = Harness::new();
    let (fields, time, out) = (DATA + 0x200, DATA + 0x230, DATA + 0x260);
    put_words(&h, fields, &[2000, 2, 29, 13, 5, 9, 250, 0x7777]);
    assert_eq!(h.success(304, &[fields, time]), 1);
    let expected = 125_911_584_000_000_000u64
        + 59 * 864_000_000_000
        + (13 * 3600 + 5 * 60 + 9) * 10_000_000
        + 250 * 10_000;
    assert_eq!(h.runtime.memory().u64(time).unwrap(), expected);
    h.success(305, &[time, out]);
    // 2000-02-29 was a Tuesday.
    assert_eq!(get_words(&h, out, 8), [2000, 2, 29, 13, 5, 9, 250, 2]);

    // Fields out of range, signed as CSHORTs, return FALSE and write nothing.
    h.runtime.memory().set_u64(time, 0x1122_3344_5566_7788).unwrap();
    for bad in [
        [2000u16, 13, 1, 0, 0, 0, 0, 0],
        [1600, 1, 1, 0, 0, 0, 0, 0],
        [0x8000, 1, 1, 0, 0, 0, 0, 0],
        [2100, 2, 29, 0, 0, 0, 0, 0],
        [2000, 1, 1, 0xffff, 0, 0, 0, 0],
        [2000, 1, 1, 0, 0, 0, 1000, 0],
    ] {
        put_words(&h, fields, &bad);
        assert_eq!(h.success(304, &[fields, time]), 0, "{bad:?}");
        assert_eq!(h.runtime.memory().u64(time).unwrap(), 0x1122_3344_5566_7788);
    }

    // A negative time is unverified and stops, writing nothing.
    put_words(&h, out, &[0xaaaa; 8]);
    h.runtime.memory().set_u64(time, u64::MAX).unwrap();
    h.stopped(305, &[time, out]);
    assert_eq!(get_words(&h, out, 8), [0xaaaa; 8]);

    // An output that is not wholly writable faults first.
    let fault = faulted(&mut h, 304, &[fields, DATA_END - 4]);
    assert_eq!((fault.addr, fault.len, fault.access), (DATA_END - 4, 8, Access::Write));
    let fault = faulted(&mut h, 305, &[time, DATA_END - 8]);
    assert_eq!((fault.addr, fault.len, fault.access), (DATA_END - 8, 16, Access::Write));
}

/// RtlCompareMemoryUlong counts leading whole ULONGs equal to the pattern,
/// ignores a trailing partial ULONG, stops on an unaligned source, and checks
/// the whole whole-ULONG range readable before it compares anything.
#[test]
fn rtl_compare_memory_ulong_counts_whole_leading_matches() {
    let mut h = Harness::new();
    let at = DATA + 0x300;
    for (i, w) in [7u32, 7, 9, 7].into_iter().enumerate() {
        h.set(at + 4 * i as u32, w);
    }
    assert_eq!(h.success(269, &[at, 16, 7]), 8);
    assert_eq!(h.success(269, &[at, 15, 7]), 8);
    assert_eq!(h.success(269, &[at, 7, 7]), 4);
    assert_eq!(h.success(269, &[at, 3, 7]), 0);
    assert_eq!(h.success(269, &[at, 0, 7]), 0);
    assert_eq!(h.success(269, &[at, 16, 9]), 0);
    assert_eq!(h.success(269, &[at + 8, 8, 9]), 4);
    h.stopped(269, &[at + 2, 8, 7]);
    // The whole range must be readable even when the first word differs.
    let tail = DATA_END - 8;
    h.set(tail, 1);
    let fault = faulted(&mut h, 269, &[tail, 16, 5]);
    assert_eq!((fault.addr, fault.len, fault.access), (tail, 16, Access::Read));
    assert_eq!(h.success(269, &[tail, 8, 0xdead]), 0);
}
