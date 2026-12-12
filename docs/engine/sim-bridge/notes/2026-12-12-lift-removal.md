# Which Rust replacements can lose their lifted bodies?

Evidence for [project architecture](../../../dev/project-architecture.md#replace-a-guest-subsystem)
and [lift pruning](../../../recompiler/emit/lift-pruning.md), 2026-12-12.

**First trial.** Start with the three object function readers in the first
row. Each has an existing Rust body, an empty return-site list, no direct
outgoing call in the image graph and a differential fixture. Check them
as one group. Leave the generated reference available in a separate build.

## What the audit establishes

Source at `a23668fb24`, arm64 macOS. The graph uses the owner's Halo 2
Xbox image and the available 2026-12-09 release CLI (SHA-256
`20409fa907d0872b5fb1c6baba3096f791ec2e46af30caa2b4d52a1b9422d2d2`).
Its registration snapshot predates this checkout.

For example, its graph
labels the two unit children below as dropped, yet the source explicitly
keeps them for hooks. Use the graph to find candidates. Rebuild the CLI
from the revision under test before deciding what actually drops.

The graph has 18,647 functions. Of these, 1,106 are marked Rust, 2,377
dropped and 15,164 lifted. The query below finds 109 lifted entries
with implementation hooks. Cross-checking three tables in source leaves
19 entries with explicit empty site slices.

These are candidates only.
The byte counts measure original function spans. Generated object size,
reachable descendants and performance require a separate measurement.

| Priority and source table | Entries | Bytes | Evidence and next check |
|---|---|---:|---|
| 1. Object function readers | `BIPED_FUNCTION_IMPORT`, `PROJECTILE_FUNCTION_IMPORT`, `DEVICE_FUNCTION_IMPORT` | 1,260 | Run `type_imports` in `crates/engine/engine/tests/sim_objects_differential.rs`. Include unknown inputs and retain any original instruction bytes the readers use as data. |
| 2. Object transforms | `OBJECT_WORLD_POSITION`, `OBJECT_WORLD_BASIS` | 688 | Run `object_transform_getters`. The graph records guest calls from Rust. Verify each dispatch reaches the Rust implementation. |
| 3. Wake and root | `OBJECT_WAKE`, `OBJECT_ROOT`, `OBJECT_WAKE_FOR_POST`, `OBJECT_WAKE_CHILDREN` | 304 | Run `wake_leaves` and `early_mover_wake`. Compare the whole parent and child chain, including shared hooks. |
| 4. Camera and look | `OBSERVER_RESULT`, `PLAYER_LOOK_CURVE`, `AIM_TARGET_COMPARE`, `GAME_EVENT_ROW` | 2,268 | Exercise `observer_camera` in `sim_physics_differential.rs`, `player_look_curve` and `aim_target_compare` in `sim_seats_differential.rs`. Cover event-row dispatch separately. The comparator is referenced by address. |
| 5. Cache and palette | `SCENE_PALETTES_RESET`, `PALETTE_BIND`, `CACHE_ENTRY_BLOCKED`, `RESOURCE_LIST_BUSY`, `RESOURCE_LIST_BLOCK` | 645 | Check the tests under `native_cache_flush/tests.rs`. Prove all entries use the Rust return path, including headless and film. Remove the shared installer's original-body branch for these entries only after proving interior PCs cannot reach it. |
| 6. Shared control hook | `UNIT_APPLY_CONTROL` | 258 | Keep until the agent probe, actor networking, imported recordings and the secondary executor all reach the right hook chain. |

The object table is `crates/engine/engine/src/sim_objects/mod.rs`.
Compare it with `sim_objects/native_walk.rs::REPLACES_GUEST` and
`crates/engine/sim-bridge/src/sim_objects.rs::CONTINUED_BODIES`.
The other tables are `sim_seats/mod.rs::SEATS` and
`native_cache_flush.rs::BODIES` in the engine crate. An empty slice
alone cannot prove replacement.

A caller can reach a different entry
inside the body, a hook may require a generated original, or an executor
can select a different dispatch table.

## Small ports beyond the installed hooks

These entries still have lifted callers. Counts below are distinct direct
callers including tails, with the lifted subset in parentheses. They measure
static reach, not runtime frequency.

Check the body as well as the graph.
For example, the graph omits the self-call inside the text lookup.

| First adapters | Bytes | Callers | Rust owner and proof to add |
|---|---:|---:|---|
| `PLAYER_OUT_OF_LIVES` | 65 | 7 (5) | Use `sim_seats::respawn::out_of_lives`. Cover unlimited lives, a held unit and the last life. |
| `GAME_ENGINE_AUTHORITATIVE` | 61 | 7 (3) | Use `respawn::user_ready`. Cover no mapped user, client and host. Preserve the rules gate in `game-rules/src/rules/guest.rs`. |
| Participation at `0x158a50` | 83 | 3 (2) | Name the point in `guest-layout` and use `respawn::takes_part` with the preceding lives check. Vary the incoming low byte of EBX beyond the fixture's zero. |
| Replication queue at `0xb58c0` | 83 | 78 (62) | One shared adapter for `respawn::entity_queue` covers calls from many subsystems. Compare the queued word on a host, including previously set bits, and no writes for other states and unreplicated rows. |
| `PLAYER_ENTITY_DIRTY` | 48 | 4 (3) | Follow the queue with `respawn::entity_mark`. Test the missing user and missing entity exits. On the tail path check the overwritten first stack argument as well as the queue write and stack cleanup. |

The first three are read-only and total 209 bytes. Bind their register-aware
helpers through `sim-bridge`. Keep the simpler boolean readers in
`game_shared::players` for native callers. The last two also need write-back.

Exercise all five in `crates/engine/engine/tests/sim_seats_differential.rs`
with `respawn_ready_and_its_callees_match_lifted`. Confirm the image loaded
because the fixture can return early.

Compare the new adapters themselves,
including EAX, ECX, EDX, flags used after return, memory and return stack.
Keep the parent respawn gate's event continuation intact.

| New entry implementation | Bytes | Callers | Smallest useful check |
|---|---:|---:|---|
| `LOBBY_ALL_READY` | 51 | 27 (27) | The predicate checks party leadership. Use `live/bots/src/lobby/tests.rs` and the call in `game-core/src/coop_live.rs`. Cover offline, states 2, 3, 8 and 9, and matching and different peers. |
| `GAME_EVENT_NEW` | 35 | 4 (3) | Compare the entire 34-byte initialized event, its sentinel fields and untouched guards. The rules test in `runtime/tests/script_index.rs` checks a call transcript only. |
| `QUICKMATCH_HOPPER` | 30 | 1 (1) | Cover no selection and a remembered selection. Keep the `clankermatch.rs` after-hook that filters it and check `lobby_tabs/switch/tests.rs`. |

Two larger opportunities need narrower boundaries first.

- `SCREEN_REQUEST` (83 callers, all lifted) has a specialized Rust builder
  in `ui_kit/dialog_tag.rs`. Its defaults cover only one case. Check the
  incoming AX, the non-null EDX copy direction, untouched fields, stack
  cleanup and the campaign picker before-hook before sharing a builder.
- `ITEM_TEXT` (119 callers, 118 lifted) can share a direct-child reader
  for calls with a zero third argument in `list_class.rs`, `tweakers.rs`
  and `game_setup_help.rs`. Test signed indices, multiple matches and a miss.
  Keep recursive lookup reachable until nested child order is covered.

## Larger cuts and blockers

| Area | What must move or stay |
|---|---|
| Object continuations | The graph lists 44 lifted implementations in the object installer, including the nine above. For bodies with nonempty sites, follow `OBJECT_NODE_MATRICES` and `OBJECT_FUNCTION_VALUE` in `sim_objects.rs`. Transfer one return site at a time into a Rust continuation and compare the call transcript, stack and snapshot after each return. |
| Dialogue and lighting | `sim_units.rs::keep_guest_body` routes two typed children back to guest code. Move search dialogue from `h1_conversation/search.rs` to a typed pre-update callback. Move the two light hooks in `h1_scope_zoom.rs` and `h1_script_builtins/flashlight.rs` together. Preserve ordering, state writes and early returns. Retire the two bits in `GUEST_BODIES` and the declarations only when no feature requests them. |
| Player control | The phantom executor can prefer generated code for a chain holding host state. See `sim_seats.rs::a_phantom_executor_keeps_the_target_seats_and_not_the_control_update`. Keep `PLAYER_CONTROL_UPDATE` until this caller has an equivalent route. |
| First-person refresh | `players_phases/slot.rs` has the Rust refresh. The graph still shows lifted callers at `0x152f80`, `0x16651c` and `0x1682bf`, and the register-level pose and selection ports retain calls. Cover those callers before removing the root for `0x167e86` from `tick.rs`. |
| Lightmap sampling and physics | `sim_lightmap.rs::install_sample` invokes the original on a failed lookup. `sim_physics.rs::replay` does so for unsupported states. Keep both until the refusal paths have complete, tested owners. |
| Scripts | `hs_update.rs` and `hs_guest.rs` still support guest evaluation and re-entry. A native scheduler alone cannot retire the evaluator. |

## Reproduce and decide

Run the graph command against a private database. The shared cache can
hold another title's graph. Check the image entry in `meta` first.

```sh
h2 graph build disc/default.xbe --db "$TMPDIR/rewrite.db"
```

```sql
SELECT * FROM meta WHERE key = 'image';
SELECT o.source, o.point, printf('%08x', f.addr), f.bytes
FROM owners AS o JOIN functions AS f USING (addr)
WHERE o.kind = 'implement' AND o.side = 'hook' AND f.side = 'lifted'
ORDER BY o.source, f.bytes DESC;

SELECT printf('%08x', f.addr), f.name, f.bytes, count(DISTINCT c.caller),
       count(DISTINCT CASE WHEN t.side = 'lifted' THEN c.caller END)
FROM functions AS f JOIN calls AS c ON c.callee = f.addr
JOIN functions AS t ON t.addr = c.caller
WHERE c.kind IN ('call', 'tail') AND c.caller <> f.addr
  AND f.addr IN (0x15db30, 0x15b2f0, 0x158a50, 0xb58c0, 0xa7840,
                 0x592f0, 0x19ebb0, 0x1902de, 0x149f49, 0x22edb8)
GROUP BY f.addr;
```

Inspect each span with `h2 disasm disc/default.xbe 0x15db30 45`, substituting
the address and limiting the review to the recorded function size.

1. Check the selected point in the three source tables and inspect all
   hooks, indirect references, guest call declarations and return sites.
   Examine `h2 graph callers`, `callees` and `cut` on the same database.
2. Run the differential fixtures against the owned reference. Check
   declined inputs, recorded sessions and restore in the middle of a call.
   Pass the comparison before marking each proven hook `replaces_guest()`.
3. Assert membership in `hooks::replaced_in_every` for window, Theater
   and host. Check that no resume or generated site requires the body.
   Rebuild and inspect the actual dropped set, including descendants.
4. Compare ticks and fixed-camera captures on the clang tier. Check
   that an unexpected entry raises the named stop. Restore the old
   registration and matching image together if any check fails.

This audit runs offline. No image was changed, no game was started and
no differential or profile test is claimed for these proposed cuts.
