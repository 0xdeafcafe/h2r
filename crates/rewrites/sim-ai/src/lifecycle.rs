//! The AI's map lifecycle slots (docs/rewrites/engine/world-teardown.md, lane L4): the new map `0x1c79e0` and
//! the dispose map `0x1c7b20` of row 58, and row 55's new map `0x1fb330` and dispose map `0x1fb350`
//! (the recorded animation's array, `[0x4f5724]`). The BSP slots of row 58 are lane L5.
//!
//! | Slot | Retail | Here |
//! |---|---|---|
//! | `1c79e0` | the engine mode word is 2 (multiplayer): the AI's enabled byte `+1` clear, nothing else; else `1c79f6` | [`f1c79e0`] |
//! | `1c7b20` | enabled: the valid byte of the eleven arrays clear, the swarms' disposal `28d9d0`, the vocalisations' valid byte, the flocks' disposal `292e00`, enabled clear | [`f1c7b20`] |
//! | `1fb330` | the recorded array valid, `datum_delete_all` (`16b7a0`) | [`f1fb330`] |
//! | `1fb350` | the recorded array's valid byte clear | [`f1fb350`] |
//!
//! `1c79e0` is an [`Entry`] but is not installed as a hook (`sim_bridge::sim_ai_entries`): the
//! Firefight feature jumps over its multiplayer return at `0x1c79e9`
//! (`guest_layout::points::ai_gates`), so the guest body stays the one the driver calls until that
//! gate is a Rust-side switch. The port is the contract for that day. The valid bytes are mirrored
//! through `guest::scatter` and read back by `import`, so a callout (`28d9d0`, `292e00`) and the
//! lifted readers see what the port wrote.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Ret, RetKind, Sig};

/// The guest functions the dispose map calls, which the entry host declares
/// (`sim_bridge::sim_ai_entries`).
pub const GUEST_CALLS: &[u32] = &[0x28d9d0, 0x292e00];

/// The engine mode word's value for multiplayer.
const MULTIPLAYER: u32 = 2;

/// A process running Studio's campaign walkthrough never enables or places AI.
static WALKTHROUGH: AtomicBool = AtomicBool::new(false);

/// Called once, before the editor-mode game starts its simulation.
pub fn set_walkthrough() {
    WALKTHROUGH.store(true, Ordering::Relaxed);
}

pub fn walkthrough() -> bool {
    WALKTHROUGH.load(Ordering::Relaxed)
}

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c79e0, "lifecycle::f1c79e0"),
    (0x1c7b20, "lifecycle::f1c7b20"),
    (0x1fb330, "lifecycle::f1fb330"),
    (0x1fb350, "lifecycle::f1fb350"),
];

/// Functions of this module the lifecycle drivers call (not `replaces_guest`: the lifted
/// functions stay for the table's other readers).
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1c79e0, Sig::new(&[], 0, RetKind::None), thunk_1c79e0),
    Entry::new(0x1c7b20, Sig::new(&[], 0, RetKind::None), thunk_1c7b20),
    Entry::new(0x1fb330, Sig::new(&[], 0, RetKind::None), thunk_1fb330),
    Entry::new(0x1fb350, Sig::new(&[], 0, RetKind::None), thunk_1fb350),
];

type Thunk<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

fn thunk_1c79e0<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Thunk<'a> {
    Box::pin(async move {
        f1c79e0(cx).await;
        Ret::none()
    })
}

fn thunk_1c7b20<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Thunk<'a> {
    Box::pin(async move {
        f1c7b20(cx).await;
        Ret::none()
    })
}

fn thunk_1fb330<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Thunk<'a> {
    Box::pin(async move {
        f1fb330(cx);
        Ret::none()
    })
}

fn thunk_1fb350<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Thunk<'a> {
    Box::pin(async move {
        f1fb350(cx);
        Ret::none()
    })
}

/// `1c79e0` (`ai_initialize_for_new_map`): in a multiplayer game (`[[0x4e6948]+8]` is 2) only the
/// enabled byte is cleared, so `ai_update` and the squad placement stay off; otherwise the level's
/// reset (`1c79f6`).
pub async fn f1c79e0(cx: &mut AiCx<'_>) {
    if walkthrough() || cx.engine_mode() == MULTIPLAYER {
        cx.ai.globals.set_enabled(0);
        return;
    }
    crate::notices::f1c79f6(cx).await;
}

/// `1c7b20` (`ai_dispose_from_old_map`): when the AI is enabled, every array it owns stops being
/// valid (retail clears the byte on the squads, squad groups, clumps, joints, command scripts,
/// command-script records, firing sets, props, prop references, tracks and actors, then calls the
/// swarms' disposal, clears the vocalisations and calls the flocks' disposal, which clear their own
/// arrays' bytes), and the enabled byte is cleared. The array's slots stay as they are.
pub async fn f1c7b20(cx: &mut AiCx<'_>) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    let ai = &mut *cx.ai;
    ai.squads.set_valid(false);
    ai.squad_groups.set_valid(false);
    ai.clumps.set_valid(false);
    ai.joints.set_valid(false);
    ai.command_scripts.set_valid(false);
    ai.cs_records.set_valid(false);
    ai.firing_sets.set_valid(false);
    ai.props.set_valid(false);
    ai.prop_refs.set_valid(false);
    ai.tracks.set_valid(false);
    ai.actors.set_valid(false);
    f28d9d0(cx).await;
    cx.ai.vocalisations.set_valid(false);
    f292e00(cx).await;
    cx.ai.globals.set_enabled(0);
}

/// `28d9d0` (no arguments): the swarms' disposal: every swarm object's links are let go and the swarm
/// array's valid byte is cleared. Declared for the entry host only (`GUEST_CALLS`), not a callee of
/// the AI row.
async fn f28d9d0(cx: &mut AiCx<'_>) {
    crate::x::call(cx, 0x28d9d0, &[], &[]).await;
}

/// `292e00` (no arguments): the flocks' disposal, which clears the flock array's valid byte.
async fn f292e00(cx: &mut AiCx<'_>) {
    crate::x::call(cx, 0x292e00, &[], &[]).await;
}

/// `1fb330` (row 55's new map): the recorded animation's array is made valid and emptied
/// (`16b7a0`).
pub fn f1fb330(cx: &mut AiCx) {
    cx.ai.recorded.set_valid(true);
    cx.ai.recorded.reset(crate::store::name::RECORDED);
}

/// `1fb350` (row 55's dispose map): the recorded animation's array stops being valid.
pub fn f1fb350(cx: &mut AiCx) {
    cx.ai.recorded.set_valid(false);
}
