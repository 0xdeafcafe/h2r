# Calls Studio needs from the game

Status: Design. Only calls marked existing are available.
Code: `crates/extensions/agent/src/sim/mod.rs` (simulation), `crates/extensions/game/src/agent_methods.rs` (frames). Tests: `crates/apps/studio/src/api/tests/bsp_mesh_tests.rs` covers local cuts and joins.
Switch: none.

Studio checks the paired game's advertised methods. A missing method
leaves the control disabled with a reason. The locations below point to
existing entry points. **Studio** paths start at `crates/apps/studio/src/`.
Other paths start at the repository root.

## How it works

The game owns ticks, frames, handles and map epochs. Studio owns document
revisions. Resource calls carry the epoch. Edits also carry the revision.
Echo both on success. Refuse stale epochs and lost handles by name. Late
replies cannot mark newer drafts applied. Prepare replacements before
retiring the last working state.

## Interfaces

### Geometry in the World

| Need | Studio can do | Missing work |
|---|---|---|
| Draw the complete Coagulation base | The [Geometry walk](proof-walks.md) opens the disc level. The World reports 26 omitted parts for a missing view vector, including model `0xe3dc0267`, section 2, part 1, pass 0, layer 8. | The object shader needs view vector 0 for that layer, in the coordinates the pass expects. Check both wall angles and verify the corresponding `level.status.gaps` entry clears. |
| Preview water on a material card | Geometry identifies water from the shader template and shows a water icon. | A faithful water preview needs a scene for the water pass to reflect and refract. A raw distortion texture gives a green noise pattern. |

### Sandbox HUDs

| Need | Studio can do | Missing work |
|---|---|---|
| Change HUD during play | Change the preview immediately and start a fresh trial | Boot needs to mount the replacement definitions, sprites and player references together. A style change alone leaves the old panel in memory. |
| Show what is live | Compare the draft with the ID of a connected Studio launch on this level | Game-core and boot need to report the active image, effective axes and the point at which each change applies, including respawn. |
| Preserve a modified map | Preview its exact local copy or play a clean store level with the selected sources | Boot needs a way to compose an edited level or package copy with the resolved graph before the level loads. |
| Match the held frame | Set the hand, ammo, grenade and shield inputs in Design | The game needs to expose the active widget pass, aim point, damage direction and effect clock for a reproducible hold. |
| Match shield layers and motion | Play examples through the converted gates, placement and base meter | The converter needs the missing authored curves and layer conditions. The renderer needs a way to consume those curves and extra layers where the widget format cannot express them. |

Use the [sandbox resolver](../../dev/cross-game-data.md#weapon-icons) for content.
Keep per-game mappings in the game crates. The engine interface takes resolved
widgets and state. No disc pixels belong in a package or in this repository.

#### Verification

The ignored disc test checks the images reached through weapon references.
It cannot verify final shader tint, clipping, timing, split screen or whether
a running game has installed a replacement. Check those in the game.

### Structure library

The [local pack](structure-pack.md) needs a placement check in tools.
The game only loads the built map. Keep **Built from your disc** on the
pack and derived maps. Refuse export and share before packaging or upload
at Studio `app/package_doc/archive.rs:31` and `app/package_share.rs:290`.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| Local placement check | Pack version, moving and fixed cut and joint IDs, transforms, floor and collision | Upright rigid transform, paired outlines, support and clearance | Identify the failing rim or obstruction. Retain the drag |
| Existing `map.reload` | Local built map `file`, optional `confirm_peers` | Queued, map, activation, file and checksum. Wait for activation | Missing map, invalid build, changed peers or no reload. Keep pending placement |

Start at `crates/tools/structure-pack/src/joint.rs:75` for the size filter.
Oppose outward directions and align feet before testing loops. Never
stretch. Studio `ui/screens/world/structures.rs:179` needs the result
before `app/standing.rs:420` can accept the transform in one undo step.
Reload at `crates/extensions/agent/src/sim/edits.rs:488`.

### Sky through the day

Studio `ui/screens/world/day.rs:160` samples ground light locally.
Register independent level pictures beside
`crates/extensions/game/src/agent_methods.rs:948`, evaluate parts at
`crates/extensions/level-objects/src/sky.rs:543` and carry the per-tag
document past `crates/tools/workspace/src/skybox_item.rs:264`.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| `sky.sample` | Sky tag, document, hour in [0,24), eye, lens, exposure, lighting mode and size | Frame reference, hour, sun or moon direction and power, ground RGB in linear light and bake state | Wrong sky, missing part, bad hour or unavailable renderer. Leave live clock and eye untouched |
| `sky.apply` | Tag, keyed parts, fog, cloud stack and wind, ground colour, light angles and power, clock mode, start and period | Effective tick, hour, parts and stale bake flag | Reject ambiguous tags, bad keys or unresolved textures as a unit |

Persist curves and clock across load. Evaluate follow, facing, transform,
tint, strength and lighting per part, including bright alpha. Drift painted
clouds by wind and suppress duplicates of depth clouds. Dynamic shadows
follow the light. Recolouring in `crates/tools/workspace/src/baked_light.rs:49`
leaves baked shadows fixed.

### Own material

Studio `ui/screens/material/sheet.rs:215` needs affected parts before
applying a replacement. Store target paths at
`crates/formats/content/src/package/manifest.rs:195`. Cook on load with
`crates/tools/shader-edit/src/graph/compile.rs:122`. Add methods beside
`crates/extensions/agent/src/hot.rs:632`. The current `render.reload`
only accepts translated programs.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| `material.uses` | Shader tag path | Matching models, parts and first-person uses | Unknown or ambiguous tag. Empty list disables Apply |
| `material.apply` | Resolved shader path, cooked program and images | Frame, bound parts, revision and whether only values changed | Compile, binding or resource error with offending path or slot. Keep previous binding on both passes |

Claim parts at `crates/extensions/level-objects/src/loading.rs:729` and
`crates/extensions/game-render/src/native_first_person_load.rs:826`.
Use the object layout, skin palette, camera clip, fog, material values,
eight images and samplers, object block and nearest reflection cube.
Supply time, colours, health, shields, functions and converted light.
Respect culling, depth, cut-outs and sorted blend or add. Draw glow into
the shared blur target at the same depth. Reuse unchanged code and keep
the editable graph in the package.

### Drive on the grid

Studio `play/try_it.rs:1065` reads velocity from the object stream.
`ui/screens/tag/try_it.rs:89` needs camera and contact controls. Extend
the sample beside `crates/extensions/agent/src/sim/mod.rs:262` and
`crates/extensions/agent-proto/src/live/mod.rs:110`. The jeep gathers
contacts at `crates/engine/sim-objects/src/vehicle_physics/human_jeep.rs:232`.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| `vehicle.sample` or equivalent stream record | Trial and salted vehicle handle | One tick, rate, subject, world units per second, gear, rpm, steering radians, damage by part and wheel records with grounded flag, point, normal, slip and event tick | Stale subject or changed trial clears history. Omit readings the simulation lacks |
| `vehicle.view` | Owned trial and vehicle, normal or front-left follow, contacts visible, reduced motion | Camera, first frame and overlay state | Lost seat, unsupported camera or foreign trial. Preserve the previous view |

Show driver and near wheels together. Use contact events for rolling and
skidding marks. Stop the marks at rest, suppress rings for reduced motion
and keep armour private to the trial. Studio installs the range effects
at `play/try_it/effects.rs:60` and acknowledges changes at
`play/try_it/live.rs:156`. Restore the level camera on exit.

### Effects in the game

Studio `ui/screens/tag/try_it.rs:422` casts into level triangles.
Extend `world.pick` at `crates/extensions/game/src/agent_methods.rs:331`.
Add simulation calls beside `crates/extensions/agent/src/sim/mod.rs:257`
using the deferred call pattern at line 775. Studio keeps the target at
`ui/screens/effect/game.rs:40`.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| Extend `world.pick` | Frame number and normalised picture coordinates | Depth hit, point, facing normal, optional object and epoch | Stale frame, sky or missing depth |
| `effect.play` | Resident effect, point and direction or object and named marker, loop, optional repeat interval and scales | Owned handle and next start tick | Name missing tags or lost marker. Refuse damage or object creation in synchronous sessions |
| `effect.stop` | Owned handle or all owned by this trial | Ended handles and tick | Foreign handle cannot stop another trial |
| `effect.state` | Handle and last seen revision | Tick, event, loop, counts, applied revision and effective tick or next event | Finished, stopped or lost target clears handle |
| `effect.replace` | Tag, validated event, marker, item and curve arrays, retained target | Swap tick, revision and replacement handle | Invalid counts, absent dependency or insufficient arena. Leave old arrays and instances intact |
| `effect.clock` | Private replay handle, pause, step or seek and target tick | Replayed tick and event | Refuse shared clocks or replay without reproducible initial state |

Trace the point start beneath the flag-only script call at `0x2a1120`.
Use the end at `0x177610` and the loop flag read by
`crates/engine/sim-effects/src/event.rs:80`. Restart finished one-shots
only at the requested interval. Rates and colours are read on the next
tick, lengths at the next event. Stage resized blocks before ending live
instances, swap counts and pointers together and replay at the retained
target. See [effect documents](../../tools/effect-edit/effect-documents.md#what-the-game-needs).

### Biped pose playback

The Pose shelf can save a working pose as a clip. Studio can preview saved
animation on spawnable objects with `game.preview`. A biped's animation
state can replace a channel started through `world.object.animate`.

| Need | Studio can do | Missing work |
|---|---|---|
| Verify a saved pose on a biped | Save the pose as a one-frame animation and play it from a cinematic | Give Studio an owned biped preview that holds the requested graph, clip and frame until release. Return the effective tick, object and clip, and restore the old animation state on release. |

Use the existing animation preview for the supported object groups.
See [`world.object.animate`](../../extensions/agent/agent-api-input.md#worldobjectanimate).

### Building cut and shared copies

Studio `ui/screens/world/geometry/form.rs:922` keeps shared copies off.
`crates/tools/geometry-edit/src/surgery.rs:228` sets placements into
their source room. Retain the save checks at Studio `app/bsp_edit.rs:438`.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| Shared instance writer | Source structure and room, sealed definition, generated caps, transforms, materials, collision and lightmap mapping | Reopened definition and placement IDs, room cost, collision and lighting tables | Refuse overflow, unsealed rims, cross-room edits or failed collision, portal or path rebuild before writing |
| Existing `map.reload` then proposed `geometry.inspect` | Local file, then activation, structure and placement IDs, seam probe points | Matching activation, depth-tested draw and lightmap group per placement, collision sample hits and normals | Missing or mismatched placement, collision or light binding leaves shared save unavailable |

Relocate nested blocks, grow sections, definition collision at `+0x70`
and physics at `+0xb0`. Rebuild level MOPP at `+0x1e0` and cluster
MOPPs and index lists at `+0xa8`. Supply per-placement lightmap group
tables at `+0x30`, `+0x48` and `+0x50`. Check placement order at
`crates/engine/level-geo/src/physics.rs:63` and sections at
`crates/engine/level-geo/src/entry.rs:91`. The writer belongs in shared
code. Keep the 65,535 corner limit. Samples cannot certify actor clearance.

### Model from words or a picture

Generation needs a Studio provider. Studio `app/asset_maker.rs:899`
reports the missing provider to `make.kinds`.
`ui/screens/model/blank.rs:87` disables the start row.

| Call | Inputs | Reply | Failure |
|---|---|---|---|
| Provider behind `ai.generate` | Model kind, user request or chosen picture, four independent job IDs, provider | Per-job cost when known, checked model source, atlas, units, bounds, parts, materials, UVs and provenance | Unavailable provider, cancelled job or invalid result identifies the choice. No automatic upload |
| Existing `import.model` | Chosen `model.yaml` with adjacent PNG atlas, destination tag and package | Created package item | Keep draft and identify invalid shape, texture or package |
| Existing `sim.spawn` after load | Resolved object tag, finite world position and optional yaw in degrees | Object handle, resolved tag, position and session | Refuse missing or unsupported tag, invalid coordinates or session without authority |

Studio `api/import.rs:75` is the source boundary. Require a render model,
shot collision and moving body, plus seats or clips as appropriate.
Changing size invalidates dependent checks. Spawn through
`crates/extensions/agent/src/sim/mod.rs:945`.

## Rules and limits

Keep local edits undoable while a game method is absent. A preview or
queued reload alone never proves that the game applied a change.

## Not verified

Check both directions through openings and seams, the same eye at four
hours, target alpha and glow, tyre contact at rest, effect replacement
during a map change, and scale, shots and pushes on a spawned object.

## Related

[Live editors](live-editors.md) · [Game preview](design/tags.md#trying-it-in-the-game) · [BSP surgery](bsp-surgery.md) · [Asset makers](asset-makers.md)
