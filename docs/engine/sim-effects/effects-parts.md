# The effects phase in Rust: the effect walk and the part arms

Status: Partly built. The walk is World row 15 (E1): the effects table is `sim_effects::table::EffectTable` (`Effect` via `record!`), the walk and the alive, cull, end and delete kernels are Rust over it (with the unlink and the change colour), the restart `0x177260`, the stop `0x177310` and the release `0x1771a0` are Rust too (`sim_effects::bodies::restart`, `sim_effects::lifecycle`), the clear `0x177460` and its particle system teardown are Rust (`sim_effects::systems`), and the update `0x1792b0` and the guest functions it and the kernels still call (`bab40`, `3ddd0`) are F3 callouts. The update's tree (`0x179020`, `0x179fb0`, `0x17a380`, the part switch `0x17a8a0` and `DECAL_CREATE` `0x17e670`) is not ported as typed systems yet. An arm for every part class the switch handles (damage, object, sound, character, `coln`, decal, light), the returned arms and the scene events are written; the scene events are counted by the stage that owns each ([native-particles.md](../native-render/objects/native-particles.md) "Part events") and draw nothing yet.
Code: `crates/engine/sim-effects` (the table, the walk and the kernels), `crates/engine/sim-bridge/src/sim_pool_setup.rs` (the array initialisers), `crates/engine/engine/src/effects_seam` (row 15 and its host), `crates/engine/sim-bridge/src/sim_effects_parts.rs` (the part switch), `crates/engine/sim-bridge/src/sim_effect_bodies.rs` (the typed cull, end and delete entries for the guest's callers). Tests: `effects_phase_ledger_is_zero` (`engine::sim_tick`), `engine::effects_seam::tests`, `sim_effects::table::tests`, `sim_effects::bodies::tests`, `sim_bridge::sim_effect_bodies::tests` (the entries against row 15), `visual_events_leave_hash_unchanged`, `every_arm_answers_its_first_part` and the three `*_panics` tests (`sim_effects::dispatch`), `the_object_answer_calls_the_leaves_in_retails_order`, `the_sound_answer_makes_retails_call`, `the_character_answer_pushes_as_retail`, `the_decal_answer_draws_between_the_leaves` and `the_light_answer_makes_retails_call` (`sim_bridge::sim_effects_parts`), `a_draw_is_retails_lcg_and_scale` (`sim_effects::random`), `damage_parts_match_lifted`, `event_leaves_match_lifted`, `effect_end_matches_lifted`, `effect_unlink_matches_lifted` and `change_colour_matches_lifted` (`crates/engine/engine/tests/sim_effects_differential.rs`).
Switch: none. The effects phase always runs in Rust (`SimEffectsParts` is always on, `sim_bridge::tick::BODIES`); every part is Rust's from the first; a part Rust cannot answer panics with an `effects parts:` message, and nothing runs the guest's arm. The differential tests call the lifted phase directly as the reference.

The tick driver runs the effects phase (phase 15, `0x176e40`) as a Rust body, so `sim.ledger` counts no guest call for it and `tick-ledger.toml` allows 28 guest phases. Every part stays exact: each class's arm makes retail's leaf calls in retail's order, and the draws keep their order. Visual parts become events in Rust for the renderer's scene, outside the arena. No RNG draw changes place.

## How it works

```text
tick driver ── phase 15 ──> row 15 (World row, Rust)
                              │ per live effect, in index order
                              ├─ 0x1794e0  alive?        body ──> 0x1774f0 when the object is gone
                              ├─ 0x179730  culled?       body
                              ├─ 0x1774f0  delete        body    (flag bit 6, lifetime -1)
                              └─ 0x1792b0  events        body ──> part switch 0x17a8a0
                                 (Rust bodies)
                                                                    │
                    sim_effects_parts::enter (Rust) <───────────────┘
                     ├─ jpt!              damage arm
                     ├─ obje              object arm
                     ├─ snd!              sound arm
                     ├─ char, coln        character and coln arms
                     ├─ deca, ligh        decal and light arms + scene event
                     ├─ lens, MGS2, tdtl  return from Rust, flare event
                     └─ others            warning byte 0x55e756, return
```

1. **The walk** (`sim_effects::walk`, run by `engine::effects_seam::rows::EFFECTS_ROW`). It reads the tick length from the `Tick`, then visits the live slots of the effects store in index order. Each effect takes the alive test (`sim_effects::bodies::alive`), then the cull, then the delete when its flag bit 6 is set and its lifetime is -1, else the update `0x1792b0`. The update gets retail's registers: `EBX` = the handle, the handle and the tick length on the stack. The row declares 7 callees; each is a counted callout (`seam-ledger.toml`). The alive test reads the object's placement, the object leaves `badc0`, `baf80` and `1794a0` (which tests the `ACTIVE` header bit of `baf80`'s answer, the object's root, still in eax, and walks the marks with `b9ce0` from the object itself) and the change colour `bad50` from the objects store (`sim_effects::tree`), with no guest call.
2. **The part switch** (`sim_bridge::sim_effects_parts::enter`). An implementation of `EFFECT_PART_CREATE` decodes the effect, the part record and the three location words, and `sim_effects::dispatch::Parts::enter` decides.
3. **The answers.** Every arm answers from its first part, from the switch's depth (entry `ESP - 0x110`, the four saved registers written where the switch saves them). A group with no arm runs retail's `0x17adb3`: `AL` = `[0x55e756]`, set to 1 if it was 0, and return. A read retail's arm makes faulting raises that fault. Each arm runs under the guest's float state as it stands, so a mask matters only when its exception is raised: arithmetic that raises an unmasked exception (an object part's offset add, a sound's packing, a `coln` or decal draw) panics with its cause, as does a decal part with an x87 exception pending.
4. **The damage arm** (`sim_effects::damage`). `damage::record` builds the `0x88`-byte record the `jpt!` arm passes to the area damage `0xd6c80`: `0xd6660`'s clear and empty fields, then the effect's owner (`+0x4c..+0x58`), `+0x1c`, `+0x20`, the position twice, the direction twice and the scale. An answer writes the record where retail's frame holds it (entry `ESP - 0xdc`) and calls `0xd6c80(record, -1)`.
5. **The object arm** (`sim_effects::object`). Retail's arm calls seven leaves, and both of its random draws are inside two of them, so Rust's answer makes the same calls in the same order with retail's registers and arguments:

   | Step | Leaf | Rust's part |
   |---|---|---|
   | 1 | `0xb7930(tag, object, effect+0x4c)`, `ESI` = the placement at `S+0x34` | |
   | 2 | `0xa7640` (`EAX` = placement); `AL` 0 returns | |
   | 3 | | copies the position, direction and source vectors to `S+0x50` |
   | 4 | `0x177d10` (draws), 9 arguments, writes `S+0x74` | |
   | 5 | | `S+0x74..0x80` += the effect's `+0x30` vector, `addss` under the entry MXCSR |
   | 6 | `0x177f60` (draws), 4 arguments, `XMM0` the last sum | |
   | 7 | `0xb7b40(placement)`, `-1` returns; `0xbb950(1, 0)`; `0xa7870(object)` | |

   `S` is entry `ESP - 0x110`. The answer reads the vectors, the stream pointer `[0x4e7408]` and the part words after step 2, where retail reads them. A part under an MXCSR with an exception unmasked panics.
6. **The sound arm** (`sim_effects::sound`). One leaf call, no draw. With an object (`[effect+0x48]` not -1) and `DL` 0 it is `0x189060` with the location's `+0xc` and `+0x30`, the tag, the object, its node and the scale. Otherwise it is `0x1895f0` with a `0x24`-byte record at entry `ESP - 0x100`: the position, the direction packed by `0x188dd0` (ported exactly: the clamp, `subss` and `mulss` under the entry MXCSR, `fistp` under the x87 control word), the vector at `[0x4687a4]`, the effect's `+0x1c` and `+0x20`; the scale in `XMM0`. The observers on `SOUND_START_ON_OBJECT` (from `0x17ad29`) and `SOUND_START_AT_POINT` (from `0x17ad9f`) compare the call.
7. **The character arm** (`sim_effects::character`). The tag `-1`, or a node word with its top bit set other than `0xffff`, returns from Rust with retail's `EAX`. Otherwise `0x1469f0([effect+0x64])` (seconds to ticks), called with the other five arguments already pushed under it as retail pushes them, then `0x1ca290(ticks, [effect+0x48], node, [part+0x14], [part+0x18], location+8)` with `ESI` the tag. The observer on `EFFECT_PART_CHARACTER` (from `0x17a942`) compares the second call; the switch's return compares an early return's `EAX`.
8. **The `coln` arm** (`sim_effects::coln`). One draw from word `+4` (`0x259d0` with the part's `+0x28` and `+0x2c`), the value dropped. Rust makes it in the switch's entry on the guest's own x87 state (step 10), writes the seed and returns with retail's `EAX`, `ECX` and `EDX`.
9. **The decal arm** (`sim_effects::decal`). `S` is entry `ESP - 0x110`, `R` the stream pointer.

   | Step | Leaf | Rust's part |
   |---|---|---|
   | 1 | `0x172750` when the part's byte `+6` has bit 4 clear (`EAX` 1, `EDI` the position, `XMM0` `[0x45dc08]`) | `AL` 0: a draw from `R+4`; return unless `[0x45dc20]` is above it |
   | 2 | `0x177d10(R+4, direction, S+0xf8, S+0x104, five part words)`, which draws from `R+4` | |
   | 3 | | a draw from `R+4`, `[part+0x28]` to `[part+0x2c]`, stored as an `f32` |
   | 4 | `0x17e670(tag, S+0x104, the f32, 0, -1, 0)`, `ECX` `[0x510c78]` | |

   Rust's draws run on a copy of the entry's x87 state, and the arm answers only when no x87 exception is pending and all six are masked.
10. **The draws** (`sim_effects::random`). `0x259a0` and `0x259d0` are the LCG `seed * 0x19660d + 0x3c6ef35f` and `fild(seed >> 16) * [0x45dc50]`, scaled to the range. Rust runs them with the recompiler's x87 helpers (`x87::abi`), the same code the lifted functions call.
11. **The light arm** (`sim_effects::light`). One call to `0xc0350` with the scale in `XMM0`: on the object (the tag, the object, its node, location `+0x24`) or at a point (the tag, -1, -1, the source).
12. **The per-effect kernels** (`sim_effects::bodies`): see below.
13. **Scene events** (`sim_effects::scene`). Decal, light and flare parts are queued in a Rust queue (4096, oldest dropped and counted). The frame step drains it into `FrameScene::part_events` at each seal (`render_bridge::scene_step::seal`).

## The per-effect bodies

The alive test, the cull, the end and the delete are typed kernels (`sim_effects::bodies::{alive, culled, retire, delete}`, with the delete's unlink `unlink`) over host traits. Row 15's host (`engine::effects_seam::host`) reads the effect from the store and makes each guest call as a callout; the guest's own callers of the cull, the end and the delete reach the same kernels through the typed entries of `sim_bridge::sim_effect_bodies` (object-update.md "Typed guest callouts"), which `sim_bridge::sim_effect_bodies::tests` check against the row on one image.

| Kernel | Does | Its guest calls |
|---|---|---|
| `alive` | the effect's object (`+48`): gone, delete and return false; else its offset and marker, the function values `+6c`, `+70` and colour `+24`, the end, stop or restart by the definition's bit 0 and the effect's bits 2 and 4, and the light record | `sim_effects::tree` (`badc0`, `baf80`, `1794a0`, `bad50`), `bodies::retire`; `bodies::restart`, `lifecycle::stop`; callouts `bab40`, `3ddd0` |
| `culled` | the visibility bit 3 of `+2` from the cluster, split-screen and the definition's bit 2; turning visible may end the effect | `sim_effects::visibility`, `bodies::retire` |
| `retire` (`177610`) | the end: the salt check, the attachment's bit, then with no event systems (`+fc` of -1) the delete, else the second system list stops (bit 0 of each system's `+c`, chained by `+3c`) and bits 2 and 6 of `+2` are set; true when the effect is gone | none |
| `restart` (`177260`) | a live effect: the attachment's bit, the release; with bit 1 of `+2` the effect is marked stopped (bit 2) and ending (bit 4) or not, else the end | `lifecycle::release` (through the host), `bodies::retire` |
| `delete` | the salt check, the attachment's bit, the release, the unlink (`bodies::unlink`: each location chain of `[4ea938]` freed with `datum_delete`, its head set to -1), the clear, the free (the pool's delete) | `lifecycle::release`, `systems::clear` |

The update `0x1792b0` stays the guest's, called as a callout with the handle in `EBX`. Every callout is made below row 15's frame. The callout writes the effects, the objects, the RNG and the lights (`engine::effects_seam::rows::UPDATE`): a light part makes a new element of the guest's lights array (`0xc0350`), so its seam reads the array back into the sim's light table. The light walk (row 16) scatters every light of that table and rebuilds the array's bitmap from them, so a light the table did not hold is freed there before any frame draws it (`a_light_the_effect_update_makes_survives_the_light_walks_scatter`, `sim_bridge::world`).

**The lifecycle kernels** (`sim_effects::lifecycle`, over the effect store's `Effect` record; guest memory only for what no store holds). The stop `0x177310` clears bit 2 of `+2`, starts event 0 (`begin_event`, the body of `0x1782a0` over the record: the event clock `+5c`, `+60`, `+64` and the duration draw from the effect's stream, then the systems' clock `event::beams_with`) and, with the definition's looping source (`+0x20`) and chain (`+0x24`) and no attachment, takes the first location of that chain (`find_location`, `0x17ae50`) and attaches the source (`attach`, `0x18a750`: a record in `[4ed28c]`). The release `0x1771a0` walks the definition's events' parts for the group `tdtl` and sets the object's matching sound loops to gain 0 (`set_loop_gain`, `0x0c40f0`, over `[4e031c]`). The stream's word 0 is the world's (`sim_world::Rng`, carried in `Seeds::word0`), word 4 the guest's. `sim_bridge::sim_effect_bodies`' delete entry runs the same release over guest memory. `lifecycle_leaves_match_lifted`, `effect_stop_matches_lifted` and `effect_restart_matches_lifted` (`engine/tests/sim_effects_differential.rs`, `H2_XBE`) run each against the lifted function.

**The safety query** (`sim_effects::safety`, over the effects and objects stores, the players' units and guest memory for the tag data and the locations). The save policy's third safety query `0x1778d0` (`safe_effects`) answers "unsafe" when a live effect that is not stopped (bit 2 of `+2`) and whose definition's reach (`+8` of its tag data) is not 0.0 has a location whose point lies within the reach plus a player's unit's bounding radius of the unit's bounding centre (`ObjectCore::BOUND_CENTER`, `BOUND_RADIUS`). `effect_near_unit` takes the effects in slot order, the players' units in slot order and each effect's first location chain (`+7c`); a flagged location (node word not `ffff`, bit 15) is replaced by the next unflagged one after it (`find_location`, `0x17ae50`, mode 0), and none ends that unit. A location with no node (`ffff`) is its own `+30` offset; with a node the offset is scaled by the matrix's scale unless it is 1.0 and then rotated and moved by it (`through`, retail's operation order), the matrix being `node_matrix` (`0x17aec0`): 13 words at `sx16(body +0x116) + node * 0x34` of the effect's object's body. A flagged node of an effect with a view-model (`+0x58`) reads the local player's hand matrices in retail (`0x1664da`), which Rust does not: a logged gap, the object's own node matrix is taken. An effect's object or a unit missing from the store is a gap: the identity matrix is taken, and a missing unit is not covered. The distance test is `r*r >= d*d` in single floats, so a NaN is a no. The row `game_seam::policy` calls it in place of the guest call, so the policy makes three guest queries, four Rust ones over the objects and players (`game_seam::queries`) and this one. `effect_safety_matches_lifted` (`engine/tests/sim_effects_differential.rs`, `H2_XBE`) runs the lifted `0x1778d0` (with `0x17ae50` and `0x17aec0` lifted) against it over 256 seeded worlds.

**The particle system kernels** (`sim_effects::systems`, over guest memory for the particle arrays and `systems::Records` for the effect's own words: the store's record in the row, the guest's datum, `InGuest`, in the delete entry).

| Function | Kernel | What it does |
|---|---|---|
| `177460` | `clear` | from the effect's tail `+100` along each system's `+3c`: unlink from the effect's list, delete; then `+fc`, `+100` -1 and the 16 pairs `+110` (0, -1) |
| `174180` | `delete_system` | free the system's locations; unlink and delete each child (`+40`, along `+38`); with an owner `+18` and an `effe` tag `+10`, the owner forgets it; free the system |
| `175100` | `unlink` | the neighbours take each other's links, a head or tail naming the system moves on, its `+38`, `+3c` become -1; the handle is retail's `imul 0x30c30c31` division |
| `1753f0`, `2486e0`, `2483b0` | `free_locations`, `free_location`, `free_particles` | the locations `[51ec8c]` from `+30` along `+c`, their emitters `[51ec88]` along `+8`, their particles `[51ec84]` along `+4`; each next read before its free |
| `178b80` | `forget` | the owner's first pair naming the system becomes (0, -1) |
| `175180` | `stamp_location` | the system and its descendants take the pair's two words at `+1c`, `+20` |

`particle_teardown_matches_lifted` runs each against the lifted function over a seeded tree of systems, locations, emitters and particles; the clear runs over the guest's datum and over the effects store.

**The update's leaves** (typed, not yet called by a typed update; the update `0x1792b0` is still a callout):

| Function | Kernel | What it does | Float |
|---|---|---|---|
| `155760` | `view::camera_kind` | the user's director camera: 0 first person with `+4` 0, 1, 2, else 3 | `ucomiss` equal: -0 is 0, a NaN is not |
| `17b270` | `view::wants_system` | an event's particle system is for this view: its `+10` against flag bit 5, and with one local player its `+12` against first person | none |
| `175070` | `systems::append` | a system onto a list's tail; its previous is the tail system's handle from its salt and address | none |
| `11c120`, `178020` | `visibility::under_surface`, `surface_allows` | the point under its cluster's surface plane (`[4e0348]` `+a0` clusters, `+68` planes; bit 7 of the plane byte asks the plane's side); the mode 0 always, 1 above, 2 under, 3 never | SSE dot product, its sign only |
| `173fd0` | `systems::create` | a new particle system for an event's entry: the checks (entry bit 3, tag, interface, count, a free owner pair), the datum, its flags from the entry's bits, two phase draws from the stream's word 4, its fields and links; an `effe` owner pairs it with the entry | `fild`, `fmul`, `fstp`: exact before the store's one rounding |
| `137bd0` | `systems::interface` | the `prt3` or `PRTM` interface singleton (`0x479868`, `0x479874`) set to the tag by its vtable `+50`, checked to be `0x2243a0` | none |
| `178af0`, `178b30` | `systems::has_free_pair`, `add_pair` | a free pair (system -1, key 0) of the effect's 16; the first one taken | none |
| `146320` | `cone::random_in_cone` | the acceleration's direction turned about a random perpendicular (`axis x r`, `r` from the table at `0x4417f0`) by an angle drawn from `[lo, hi]` | x87 cross product, length, angle, `fsin`, `fcos` at the control word's 53 bits; SSE normalise and rotation under MXCSR `0x1f80`, retail's operand order |

`random_in_cone_matches_lifted`, `particle_append_and_views_match_lifted`, `surface_tests_match_lifted` and `particle_create_matches_lifted` run them against the lifted functions.

**The event clock.** The update's leaves are typed over guest memory (`sim_effects::event`, entries in `sim_bridge::sim_effect_events`): the next event `0x179190` (`EFFECT_NEXT_EVENT`, effect on the stack, `ret 4`), the event start `0x1782a0` (`EFFECT_START_EVENT`, handle in `edx`, event in `di`) with its stream chooser `0x177c20`, and the particle systems' clock `0x17add0` (`EFFECT_EVENT_BEAMS`, datum in `edx`). None calls the guest. `event_leaves_match_lifted` (`engine/tests/sim_effects_differential.rs`) runs each against the lifted original; `effect_end_matches_lifted`, `effect_unlink_matches_lifted` and `change_colour_matches_lifted` do the same for `0x177610`, `0x1773a0` and `0xbad50` (the end's cases never reach the delete).

**Reads after Rust writes.** A read of the effects array takes the guest's element as the truth (`EffectTable::resync_with`), so a table the row left dirty (a delete's grave, a cleared chain head) is scattered first: `sim_bridge::world::import_effects_scattered` runs before each of the world's effects reads. A delete the guest has not been handed would otherwise be undone by the next read, with the heads the delete cleared, and the row would delete and unlink the effect again every tick.

**The unlink at creation.** `0x178360` opens by unlinking its effect (`0x1773a0`, `EFFECT_UNLINK`, `sim_bridge::sim_effect_bodies::unlink_entry` over `sim_effects::bodies::unlink`). `datum_new` zero-fills a new effect, so its chain heads read 0, not -1. Retail's `16ba40` frees by index alone, so retail's unlink frees location element 0 and the chain its `+4` names for each zero head. The port clears a head whose salt half is 0 and frees nothing for it; a head with a salt frees its chain as retail does.

The delete's salt check `0x177590` is Rust (`sim_effects::attachment::forget_effect`, over the objects store's attachment table), and so are the cull's cluster test `0x3eb20` and seen tests `0x11c050`, `0x11c080` (`sim_effects::visibility`, over the render side's globals). The alive test reads the tag table, the default colour and the render-state cache with `Callouts::guest_read`, uncounted peeks of guest data that no store holds.

## Interfaces

| Point | Address | Hook | Order |
|---|---|---|---|
| `GAME_TICK` | `0x137fe0` | the tick driver's implementation (`sim_tick::Bodies`) | unchanged |
| `EFFECT_PART_CREATE` | `0x17a8a0` | `implement` "effect part arm" | the only implementation; `host_audit`'s observers run outside it |
| `CACHE_TAGS_LOAD` | | `observe_before` "effect part arm: reset" | beside the other arms' resets; observers need no order |
| `datum_new` | `0x16b840` | `observe_after` "pool drops" ([Pool limits](#pool-limits)) | observers need no order |
| `EFFECT_ALIVE` | `0x1794e0` | none: the alive test is row 15's | |
| `EFFECT_CULLED`, `EFFECT_RETIRE`, `EFFECT_RESTART`, `EFFECT_DELETE` | `0x179730`, `0x177610`, `0x177260`, `0x1774f0` | `implement_async` "effect bodies: typed" | the only implementation |
| `EFFECT_UPDATE` | `0x1792b0` | the effect port (`engine::sim_effects::events`) | the only implementation |

`sim.arms` reports the subsystem `effects-parts`: `effects.damage`, `effects.object`, `effects.sound`, `effects.character`, `effects.coln`, `effects.decal` and `effects.light` (`answered`: the parts each arm answered), `effects.decal.gated`, `effects.decal.made` and `effects.decal.empty` (`answered`: the decal parts the arm's gate stopped, `0x17e670` answered with `AL` set, and answered with `AL` clear; `sim_effects::dispatch::Stats`, `Parts::decal_gated`, `Parts::decal_created`), `effects.parts` (`answered`: the parts returned with no leaf, unknown groups among them).

## Pool limits

Each effect, light and particle store has a `Limits` value. `RETAIL` is
the default; `RAISED` is the second named value. A table Rust makes is
sized from one of them. In the running game, the table that mirrors a
guest array takes its capacity from that array's header, and the array
is made by a Rust initialiser at the count `sim_bridge::sim_pool_setup::LIMITS`
gives it ([Pool setup](#pool-setup)). `LIMITS` is `RETAIL` for every store.

| Store | `Limits` | `RETAIL` | `RAISED` | Guest array, made by |
|---|---|---|---|---|
| effects | `sim_effects::table::EffectLimits::effects` | 256 | 4,096 | `[0x4ea93c]`, `0x175b50` (`mov ebx, 0x100` at `0x175b78`) |
| effect locations | `EffectLimits::locations` | 512 | 8,192 | `[0x4ea938]`, `0x175b50` (`mov ebx, 0x200` at `0x175bb1`) |
| lights | `sim_objects::lights::LightLimits::lights` | 350 | 5,600 | `[0x4e030c]`, `0xbffa0` (`mov ebx, 0x15e` at `0xbffc9`) |
| particles | `sim_effects::particle::table::ParticleLimits::particles` | 1,024 | 32,768 | `[0x51ec84]`, `0x173de0` (`0x173e47`) |
| particle emitters | `ParticleLimits::emitters` | 256 | 4,096 | `[0x51ec88]`, `0x173de0` (`0x173e80`) |
| particle systems | `ParticleLimits::systems` | 128 | 4,096 | `[0x510c74]`, `0x173de0` (`0x173e0e`) |
| particle locations | `ParticleLimits::locations` | 256 | 4,096 | `[0x51ec8c]`, `0x173de0` (`0x173eb9`) |

What still bounds a count in the running game:

| Pin | Where | What raising it takes |
|---|---|---|
| `LIMITS` | `sim_bridge::sim_pool_setup` | a larger value there; an array over retail's count moves out of the game-state block |
| The game-state arena | `0x3fe000` bytes behind `0x4e6080`, saved whole by checkpoints, co-op joins and film start points. Its allocator `0x124700` never checks the bound, and how much of it is free after start-up is not measured | the arrays over retail's count live outside it; a checkpoint section of their own would carry them |
| Room outside the block | the hooks arena (`hooks::arena`, 3,388 KiB shared by every feature): `RAISED` for every store needs about 6.3 MiB and does not fit | a moderate raise, or a larger reserved range |
| The header word `maximum_count` (`+0x20`) | `datum_new` `0x16b840`, which the lifted creators call: effect creation, the location maker `0x1785c0`, `LIGHT_CREATE` `0xc0350`, the system create `0x173fd0`, the particle birth `0x247950` and the emitter and location makers | nothing: the creators read the count from the header |
| The handle's slot | 16 bits (`sim_world::Handle`; every lifted reader masks `and reg, 0FFFFh`) | no count past `0xffff` (`sim_objects::pool_setup::MAX_COUNT`): index `0xffff` under salt `0xffff` is the handle -1 |
| The effect element's layout | 32 location heads at `+0x7c`, 16 owner pairs; read by offset in `0x178360`, `0x179fb0`, `0x178af0` | a wider element, with every lifted reader ported |
| The lights' cluster table | `0x1cabc0` (called by `0xbffa0`): `0x800` bytes of heads at `[0x4e0310]` (`0x200` words, set to -1 by `0xc0040`) and the two reference arrays at `[0x4e0314]`, `[0x4e0318]` made by `0x296270` at their own sizes | the lights' `cluster::Table::count` taken from the light count and its bytes planned like the arrays' (`partition_new` takes any count; the lights pass retail's `0x800`) |
| The render's light gather | `0x31910` stops at 128 lights a list (`cmp dword ptr [esp+10h], 80h` at `0x319a6`) | a render cap, not a pool count: more lights exist, at most 128 are gathered per list |

A scan of the 112 functions that name one of the seven globals found no
other immediate equal to a retail count (`h2 disasm` of each; readers
that reach an array through another pointer were not scanned).

Rust's readers are not pinned. The effects, lights and particle tables
take their capacity from the guest's header. The effects table's
quick-read bitmap buffer covers 2,048 slots; a larger array is read in
full instead. The native particle stage holds 65,536 particles per system
([native-particles.md](../native-render/objects/native-particles.md)).
Theater's stepper runs `ParticleLimits::RAISED`: it has no guest array to
match.

**Refusals.** A full array makes `datum_new` answer -1. The effect, light
or particle is not made, and the game carries on as retail does. Every
refusal is counted:

| Source | Counted in |
|---|---|
| a guest array's `datum_new` answering -1 | `sim_effects::drops`: an `observe_after` on `0x16b840` matches `edx` to the seven arrays' headers |
| the Rust system create `0x173fd0` (`sim_effects::systems::create`) | `sim_effects::drops` |
| a Rust table's `alloc` | the table's `dropped()` (`EffectTable`, `LightTable`, each particle `Slab`); the stepper's `dropped` and `unborn` too |

`sim_effects::drops` resets at each map load (`CACHE_TAGS_LOAD`). Each
array's first refusal in a process is logged once (target `pools`).
`sim.arms` reports the counts as the subsystem `pools`. Its arms are
`pools.effect`, `pools.effect_location`, `pools.light`, `pools.particle`,
`pools.particle_emitter`, `pools.particle_system` and
`pools.particle_location`, each with `declined` set to its refusals. The
subsystem is clean while nothing was refused.

### Pool setup

`0x175b50` (lifecycle slot 40), `0x173de0` (its tail jump) and `0xbffa0`
are typed entries marked `replaces_guest` (`sim_bridge::sim_pool_setup`,
points `EFFECTS_INITIALIZE`, `PARTICLES_INITIALIZE`, `LIGHTS_INITIALIZE`).
The kernels are `sim_effects::setup::{effects, particles}` and
`sim_objects::lights::setup::initialize`, each array made by
`sim_objects::pool_setup::make`:

```text
per array, in retail's order
  a = [[0x510c2c]](retail's bytes)        slot 0 read first: 0x124700 is
                                           guest_layout::game_state::allocate,
                                           any other slot a guest call
  at = outside slice, or a                 sim_objects::pool_setup::plan
  if at: header, data, bitmap at `count`   DatumArray::initialize_contiguous (0x16b5f0)
         [at+0x2a] |= 4                    the contiguous flag
  [global] = at
0xbffa0 then
  0xc arena bytes for [0x5107e8],          game_state::allocate_record: no
  their size at [esp-4], 0x163ba0 (CRC)    rounding, the word in the frame
  [0x5107e8] = them, byte +8 = 1
  0x1cabc0(0x4e0310, "light", 0)           game_state::cluster::partition_new, with
                                           an array: its 0x11c9c0 and 0x296270 are
                                           guest calls only for another allocator
                                           or an unmodelled format
```

The arena always gives each array retail's bytes, so the game-state
block's layout and its size checksum (`[0x4e608c]`) are retail's for any
limits. An array whose count is over retail's is laid out in one block of
host-owned guest memory taken at install (`Builder::guest_alloc`): the
effect arrays' share first, then the particles', then the lights'. Its
arena bytes stay unused. With no room for the block, every array stays at
retail's count and a `gap` is logged once. `sim_effects::drops::made`
records each array's count, which the refusal log names.

With `RETAIL` limits nothing moves: every byte the entries write is the
lifted functions'. With a larger count the arrays outside the block are
left out of what the block carries:

| Carried by the block | What an outside array does |
|---|---|
| a checkpoint and its revert | keeps the state it had before the revert; nothing in the save format changes |
| a co-op join (`SIM_STATE_RECEIVED`) | the joiner keeps its own array |
| a film start point | not captured |
| the lockstep arena hash | not hashed |

A machine snapshot holds guest RAM, the outside block with it; its world
sections decode only into tables of the capacity they were saved at.

## Rules and limits

- **RNG order.** Unchanged. The damage, sound, light, character and returned arms draw nothing in the switch. The object arm's draws (word 0) are inside `0x177d10` and `0x177f60`, which Rust's answer calls in retail's order. The `coln` and decal draws (word `+4`) are Rust's, made where retail makes them: the decal's gate draw before `0x177d10`, which draws from `+4` too, and its range draw after it.
- **Faults and panics.** A read the switch or the walk makes faulting raises that fault, as retail's would. Arithmetic Rust cannot run exactly panics with an `effects parts:` message.
- **What an answered part leaves different.** The return address under each leaf's frame is the driver's, not the switch's; it is dead stack below the caller's `ESP`, outside the arena. `0xd6660`'s hooks do not see effect parts once the damage arm answers (the one hook there, `h1-projectiles`, acts only on the projectile's call). The object and sound arms' Rust float operations leave MXCSR's sticky flags as they were, where retail's `addss`, `subss` and `mulss` may set them; nothing in the sim reads them. The point sound's answer does not call `0x188dd0`. A `coln` answer leaves the x87 state exactly as retail's; a decal answer's draws run on a copy, so the guest's x87 status word and freed registers stay as the leaves left them, where retail's draws set the precision flag and leave their values there. The return through the chain's shadow keeps the part switch off the pipelined render thread.
- **The per-effect kernels** answer with retail's call order and registers at each callout; the proof is `sim_effect_bodies::tests` (the typed entries against row 15 on one image) and `engine::effects_seam::tests`.
- **The walk** leaves the phase's own frame (saved registers, the tick length) unwritten below the driver's stack, and the callees' return addresses are the driver's.
- **Per map.** A map load resets the counters (the part arms' and the pools' refusals) and empties the scene queue.

## Evidence

- The switch's arms, the record layout and the frame offsets: disassembly of `0x17a8a0`, `0xd6660`, `0x188dd0`, `0x259a0`, `0x259d0`, `0x1ca290` and `0x176e40` (`h2 disasm`).
- The per-effect kernels: disassembly of `0x1794e0`, `0x179730`, `0x1774f0` and `0x1792b0` (`h2 disasm`).
- `damage_parts_match_lifted` runs the lifted `0x17a8a0` on the interpreter over 64 seeded parts and compares the record it passes to `0xd6c80`, its place in the frame and the call's depth.
- The initialisers: disassembly of `0x175b50`, `0x173de0`, `0xbffa0`, the allocator `0x124700` (vtable `0x453498`, set by `0x123b30`), `0x16b5f0` and `0x1cabc0` (`h2 disasm`). `sim_bridge::sim_pool_setup::tests` runs the lifted `0x175b50` (through its tail jump), `0x173de0` and `0xbffa0` against the typed entries over junk-filled arrays at retail's counts, with `0x124700`, `0x163ba0` and, in `the_light_cluster_table_is_what_the_lifted_one_makes`, `0x1cabc0` with `0x11c9c0` and `0x296270` running lifted against `guest_layout::game_state` over one block cursor, checksum register and CRC table, and an allocator of another vtable (a stub answering 0) called through its slot on both sides. On the typed side alone, `counts_over_retail_go_outside_and_the_arena_keeps_retail_bytes` checks the outside layout and the block's cursor and checksum, `another_allocator_is_called_through_its_slot` the dispatch, and `the_lights_take_the_block_and_its_checksum_in_rust` the lights' cursor, checksum and frame word.

## Not verified

- `effect_safety_matches_lifted` and the policy's effects query (`game_seam::policy`) have not been compiled or run, and the flagged-node view-model case of `node_matrix` (`0x1664da`) is a gap with no differential.
- The lifecycle and particle system kernels' differentials and the row's host have not been compiled or run: the lanes that wrote them could not run cargo or the image.
- `sim_bridge::sim_pool_setup` and its tests have not been compiled or run. No test boots a game with a count over retail's: the lifted readers on outside arrays, the hooks arena's room and the checkpoint behaviour above are unexercised.
- Not ported: the update `0x1792b0` with `0x179020` (`EFFECT_STEP_EMITTERS`: `0x155760`, `0x178eb0`, `0x178c80`), `0x179fb0` (`0x146320`, `0x17ae50` as its callee, `0x17aec0`, `0x0b7880`), `0x17a380`, the part switch `0x17a8a0` (a guest hook; `sim-bridge` is above `engine`) and `DECAL_CREATE` `0x17e670`, as typed systems over the store; the object function value `bab40` (its Rust evaluator, `sim_objects::functions::evaluator`, declines scripted overrides, imports a type level answers and curve kinds 9 and 10, and no fallback to the lifted code is allowed, so a total typed `bab40` with `0x10aac0`, `0x108d90` and `0x0ba8c0` is the work); the render-state record `0x3ddd0`, left a callout.

- The effects and lights share three port rows in `sim-bridge/seam-ledger.toml`. The type updates under `objects_after_physics` and the delete in `pool_walk_4f5724` reach attachments. Lifted HaloScript builtins under `script_scheduler` can create effects. The callout rows count store access around individual callbacks.

- Whole-run parity: `h2 sim diff` of `docs/runtime/sim-examples/lockout-2v2.toml` against the lifted build.
- The object, sound, character, decal and light answers run against the lifted leaves: the bridge tests drive them on a fake guest only. The `coln` answer's x87 state against the lifted `0x259d0`'s.

## Related

[sim-effects.md](sim-effects.md) (the exact ports under the phase), [sim-rewrite.md](../sim-rewrite.md), [engine-map.md](../../retail/engine-map/README.md).
