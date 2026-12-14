use super::*;
use crate::entry::{self, Cx, EntryFuture, Regs, Ret};
use crate::testing::FakeGuest;

/// Each callee a port once called with a register unset, the call as the
/// port made it before the fix and as it makes it now, and the register.
fn fixtures() -> [(&'static str, GuestCall, GuestCall, u8); 4] {
    [
        (
            "mover apply 1cfb90 without esi (7b0643364)",
            GuestCall::new(0x001c_fb90).eax(0x100).ecx(0x200),
            GuestCall::new(0x001c_fb90).eax(0x100).ecx(0x200).esi(0x300),
            ESI,
        ),
        (
            "gather row prepare 1d0b20 without esi (09e9b06ef)",
            GuestCall::new(0x001d_0b20).eax(0).ecx(0x200),
            GuestCall::new(0x001d_0b20).eax(0).ecx(0x200).esi(0x33c),
            ESI,
        ),
        (
            "barrel fire markers b8d30 without ecx (121e49590)",
            GuestCall::new(0x000b_8d30).eax(0x100).ebx(0x400).args([0x100, 1, 2]),
            GuestCall::new(0x000b_8d30).eax(0x100).ecx(0).ebx(0x400).args([0x100, 1, 2]),
            ECX,
        ),
        (
            "damage report special 119280 without ebx (e21b9bc25)",
            GuestCall::new(0x0011_9280).eax(0x100).args([0]),
            GuestCall::new(0x0011_9280).eax(0x100).ebx(0x500).args([0]),
            EBX,
        ),
    ]
}

#[test]
fn the_four_fixtures_miss_the_register_their_fix_added() {
    for (what, broken, fixed, reg) in fixtures() {
        assert_eq!(live_in(broken.target).unwrap().own & reg, reg, "{what}: its own code reads {}", names(reg));
        assert_eq!(missing(broken.target, set_by(&broken)).own & reg, reg, "{what}: the broken call leaves it unset");
        assert_eq!(missing(fixed.target, set_by(&fixed)).own, 0, "{what}: the fixed call sets what its own code reads");
    }
}

fn run_one(call: GuestCall) -> entry::testing::Run {
    let f = move |cx: Cx| -> EntryFuture {
        let call = call.clone();
        Box::pin(async move {
            cx.call_as("fixture port", call).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let mut g = FakeGuest::new();
    g.map(0x8000, 0x1000);
    entry::testing::run(&f, g, Regs { esp: 0x8800, ..Default::default() }, |_, _| Regs::default())
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>().cloned().unwrap_or_default()
}

#[test]
fn a_reverted_fix_panics_at_the_call_with_the_callee_register_and_port() {
    for (what, broken, fixed, reg) in fixtures() {
        assert!(run_one(fixed).result.is_ok(), "{what}");
        let target = broken.target;
        let msg = panic_text(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_one(broken).result))
                .expect_err(&format!("{what}: the check must fail")),
        );
        assert!(msg.contains("fixture port"), "{what}: names the port: {msg}");
        assert!(msg.contains(&format!("{target:#010x}")), "{what}: names the callee: {msg}");
        assert!(msg.contains(&format!("{} (reads)", names(reg))), "{what}: names the register: {msg}");
    }
}

#[test]
fn an_unnamed_call_is_named_by_its_source_line() {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            cx.call(GuestCall::new(0x0011_9280).eax(1).args([0])).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let msg = panic_text(
        std::panic::catch_unwind(|| {
            entry::testing::run(&f, FakeGuest::new(), Regs::default(), |_, _| Regs::default()).result
        })
        .expect_err("ebx is unset"),
    );
    assert!(msg.contains("live_in/tests.rs:"), "{msg}");
    assert!(msg.contains("ebx (reads)"), "{msg}");
}

/// The matchmaking commit (0x63fb0) tail-jumps to the squad mode set with
/// ESI as it came, and that function's own code stores it: `deep` lists
/// it, `own` does not. The lobby port once left it unset.
#[test]
fn a_register_passed_through_to_a_callee_that_reads_it_is_deep() {
    let l = live_in(0x0006_3fb0).unwrap();
    assert_eq!(l.own & ESI, 0);
    assert_eq!(l.deep & ESI, ESI);
    // `deep` lists EBX and EDI too, through the mode set's callee 0x75e80,
    // which only saves them (the untriaged `deep` over-report, locate.md
    // "Not verified").
    assert_eq!(missing(0x0006_3fb0, ESI).deep & ESI, 0, "the port's call sets it");
}

#[test]
fn a_function_the_table_does_not_list_is_not_checked() {
    assert_eq!(live_in(0x1000), None);
    assert_eq!(missing(0x1000, 0), LiveIn::default());
}

#[test]
fn campaign_entry_checks_keep_inputs_and_exclude_saves_and_scratch_space() {
    let enter = GuestCall::new(0x000b_8600).args([0x10002, 0]);
    assert_eq!(missing(enter.target, set_by(&enter)).own, 0);
    for (target, required) in [
        (0x000b_8600, 0),
        (0x000c_cff0, 0),
        (0x0010_86e0, EAX),
        (0x0010_87c0, EAX),
        (0x0014_b360, ECX | EDX | EBX | EDI),
        (0x0014_f820, 0),
        (0x0018_8980, 0),
        (0x001c_7bb0, 0),
    ] {
        assert_eq!(missing(target, 0).own, required, "{target:#x}");
        assert_ne!(not_needed(target), 0, "{target:#x}");
    }
}

#[test]
fn animation_transition_requires_the_name_and_manager_but_not_saved_registers() {
    let target = 0x001c_d070;
    let call = GuestCall::new(target).eax(0x11).ecx(0x200).args([1, 2, 3, 4, 5]);
    assert_eq!(missing(target, set_by(&call)), LiveIn::default());
    assert_eq!(missing(target, ECX).own, EAX);
    assert_eq!(missing(target, EAX).own, ECX);
}

#[test]
fn the_table_is_sorted_and_its_masks_nest() {
    assert!(table::TABLE.windows(2).all(|w| w[0].0 < w[1].0), "the table is sorted by callee, once each");
    for &(f, own, deep, all) in table::TABLE {
        assert_eq!(own & !deep, 0, "{f:#x}: own is part of deep");
        assert_eq!(deep & !all, 0, "{f:#x}: deep is part of all");
    }
}

#[test]
fn allow_list_entries_say_why_once_per_function() {
    let mut seen = std::collections::BTreeSet::new();
    for n in allow_list() {
        assert!(seen.insert(n.callee), "{:#x}: one entry per function", n.callee);
        assert!(n.regs != 0 && !n.why.is_empty(), "{:#x}: names registers and says why", n.callee);
    }
}

#[test]
fn the_table_renders_as_the_generator_writes_it() {
    let l = LiveIn { own: EAX, deep: EAX | ESI, all: EAX | ESI | EBX };
    let s = render_table(&[(0x10, l, "a, b".into()), (0x20, LiveIn::default(), "c".into())]);
    assert!(s.contains("    (0x00000010, EAX, EAX | ESI, EAX | EBX | ESI), // a, b\n"), "{s}");
    assert!(s.contains("    (0x00000020, 0, 0, 0), // c\n"), "{s}");
}

#[test]
fn set_by_names_the_registers_a_call_sets() {
    let c = GuestCall::new(1).eax(0).edi(0).xmm0(5);
    assert_eq!(set_by(&c), EAX | EDI);
    assert_eq!(names(EAX | EDI), "eax edi");
}
