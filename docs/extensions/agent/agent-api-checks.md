# Agent API: animation, collision, traces, checks, test maps and the tag store

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## `anim`: the animation graph walk

The animation graph's node walk `1dd1c0` is answered by the Rust body
([skeleton-walk.md](../../engine/engine/skeleton-walk.md#the-graph-walk-1dd1c0)).
The game method reads process counters at a tick boundary. Code:
`crates/extensions/agent/src/anim.rs`, wire types in
`crates/extensions/agent-proto/src/anim.rs`.

| Method | Access | Params and result |
|---|---|---|
| `anim.graph_walk` | read | No parameters. Returns `addr` (`001dd1c0`) and `body`. |
| `anim.manager` | read | No parameters. Returns `entries`, keyed by the eight-digit guest address of each observed manager or graph function. |

`body` counts calls the Rust body answered without the guest (`native`, `nodes`
posed); a declined plan panics in the hook with its reason. Sample before and after a scenario and
subtract to isolate that run.

```sh
h2 agent anim.graph_walk
```

`anim.manager` counts segments starting at a function entry or resuming
after a call. For each observed function, `matched` and `differed` count
completed comparisons. `interrupted` counts predictions for which the guest exited
before a comparison boundary. `answered` counts segments the Rust body
answered without the guest. The first difference for each function is
retained in `first`, with the starting selector (`pc`), differing field
(`what`), and both values (`plan` and `guest`). An entry with `first` set
to `null` has no recorded difference. Compare counts before and after
the scenario to establish coverage. See [animation-manager.md](../../engine/sim-anim/animation-manager.md).

```sh
h2 agent anim.manager
```

## `sim.arms`: the native-sim gate read

`sim.arms` reads every native-sim shadow and authority arm in one call:
the instrument that decides whether a sim phase may be on by default
([sim-rewrite.md](../../engine/sim-rewrite.md#3-determinism-and-exactness)).
It is a game method answered at a tick boundary from process counters, so
it needs no guest memory. Code: `crates/extensions/agent/src/sim_arms.rs`,
wire types in `crates/extensions/agent-proto/src/sim_arms.rs`.

| Method | Access | Params and result |
|---|---|---|
| `sim.arms` | read | No parameters. Returns `subsystems`: `physics`, `objects`, `anim`, `collision`, `seats`, `effects`, `sound`, `effects-parts`, `pools`, in that order. |

Each subsystem has `name`, `switch` (`impl.sim.native.<name>`, or `""`
for a subsystem with no switch),
`on` (the switch in this process; always true with no switch), `arms` and `clean`: `checked > 0 && mismatched
== 0`, summed over the arms. For `seats`, `clean` requires a nonzero
`answered` count and zero `declined` and `mismatched` counts.

Each arm has `name`, `checked`, `matched`,
`mismatched`, `answered` (calls Rust answered in the guest's place) and
`declined` (calls left to the guest unchecked, summed over reasons).

The physics arms end with two for the contact commit: `physics.contact.commit.guest_calls` (`answered`: the guest calls its arm made) and `physics.contact.commit.stranded` (`declined`: calls a kernel decline stopped after a guest call had run), from `sim_physics::parity::commit_counts`.

The sources are `sim_physics::parity::status`, `sim_objects::functions::parity::status`
(`objects.curve`),
the graph walk's `stats`, `sim_anim::manager::arm::stats`,
`sim_collision::WORLD.stats`, `sim_seats::stats` (each seat body's
segments answered), `sim_seats::aim::arm::status` (`seats.aim`, the
aim-assist cone's kernel arm) and `sim_seats::respawn::status`
(`seats.respawn`), whose unported paths panic, `sim_seats::leaf::status`
(`seats.leaf.<name>`, one arm per leaf callee, `answered` only: a call
its kernel cannot answer panics) and `sim_effects::outside` (calls made outside a port's
`supported` check, reported as `declined`).

A source without a counter reports 0 for that
field: physics and collision have no `checked` (it is `matched` plus
`mismatched`) and no `answered`; `anim.manager`'s `differed` is
`mismatched`; the `anim` arms have no `declined` (a decline panics).

`effects-parts` is the effects phase in Rust, always on
with no switch (its `switch` is empty): its
`effects.damage`, `effects.object`, `effects.sound`,
`effects.character`, `effects.coln`, `effects.decal` and `effects.light`
arms are `sim_effects_parts::status`'s part arms. `effects.decal.gated`,
`effects.decal.made` and `effects.decal.empty` split the decal arm's parts by
outcome: stopped by its own gate (`0x172750` far from every viewer and the
stream's draw above `[0x45dc20]`), `0x17e670` answered with `AL` set, and
answered with `AL` clear (the builder `0x17ee20` left no quad: no sprite,
bitmap not resident, overlap gate, or no surface that passed the angle and
distance tests). A map whose impacts leave `world.pools` `decals` at 0 reads
which of the three it is here. `effects.parts` counts
the parts returned from Rust as `answered` and the parts the guest's arm
ran unchecked as `declined`
([effects-parts.md](../../engine/sim-effects/effects-parts.md)). A subsystem with its
switch off reads zeros, so `clean` is false.

`pools` is the guest's effect, light and particle arrays, on with no
switch: one arm an array (`pools.effect`, `pools.effect_location`,
`pools.light`, `pools.particle`, `pools.particle_emitter`,
`pools.particle_system`, `pools.particle_location`), its `declined` the
allocations the full array refused since the map loaded
(`sim_effects::drops`). It is `clean` while nothing was refused
([effects-parts.md](../../engine/sim-effects/effects-parts.md#pool-limits)).

```sh
h2 agent sim.arms
```

Run the scenario, read `sim.arms`, and flip a phase on only when its
subsystem is `clean` with `checked` large enough for the scenario.

## `sim.lights`: the live dynamic lights

`sim.lights` (read, no parameters) lists the dynamic lights at the tick
boundary, from the guest's lights array (`[0x4e030c]`, `0x110` bytes an
element) beside the sim's light table (`sim_objects::store::LIGHTS`,
the world's lights store). Code: `crates/extensions/game-render/src/lights_agent.rs`.

| Field | Meaning |
|---|---|
| `tick` | the game tick (game time `+8`) |
| `count`, `lights` | the guest's live lights in slot order |
| `store_count` | the lights the sim's table holds |
| `store_only` | handles the table holds and the guest's array does not |
| `glow_count`, `glow` | the lights the renderer made in the last frames, each view's, under Lighting Dynamic; empty under Retail. First the glow lights of glowing objects ([glow-lights.md](../../engine/native-render/lighting/glow-lights.md); none with `glow.lights` 0), each: `source` (`glow`), `view`, `object` (its handle), `definition`, `model`, `region` (which of its model's glowing regions), `position` (the region's centre on its node's pose), `radius`, `area` (the region's glowing area, world units squared), `colour` (linear, full weight), `strength`, `weight` (its fade). Then the emitted lights ([emitted-lights.md](../../engine/native-render/lighting/emitted-lights.md); none with `emitted.lights` 0), each: `source` (`plasma` for a bolt in flight, `shield_hit`, `shield_pop`), `view`, `object` (the bolt or the shielded unit), `definition`, `position`, `radius`, `colour`, `weight` |

A glow row with `source: "structure"` identifies a compact emissive patch
by its `bsp` and `shader` tag handles and its BSP-local `region` index.
Its position, colour, radius, area, strength and fade weight use the same
units as object glow.

Each light: `handle`, `slot`, `flags` with `active` (bit 1), `linked`
(bit 3, in the cluster lists) and `timed` (bit 4, faded over the
definition's lifetime), `definition` (the `ligh` datum), `created_tick`,
`owner` (`+0x4c`) and `parent` (`+0x58`, the marker parent) with
`marker`, `position` (`+0x84`), `forward` (the world axis it points
along, `LightRecord::forward`), `bounds_centre` and `bounds_radius`,
`radius` (`+0xec`), `intensity` (`+0xc4`), `weight` (`+0xd0`), the two
colours, `shadow` (`+0xf8`), `visible_weight` (`+0x100`), `stamp`
(`+0x0c`, the gather pass that last listed it), `cluster` (`+0x48`, the
first cluster reference word), `listed` (whether that cluster's light
reference list, the list the gather walks, names the light),
`view_centre` and `view_radius` (`+0x28`, `+0x34`: the sphere the
frame's light fields `0x000c12d0` measure the camera's distance to),
`in_store`: whether the sim's table holds the handle, `candidate`,
`ranked`, `host` (below), and `source`: `placed` (index in `placement`), `object` (an
attachment) or `effect`; an unlit attachment keeps `position` 0, as in
retail ([native-lights.md](../../engine/native-render/lighting/native-lights.md),
"Which lights exist"). Free slots are left out.

`candidate` is the visible-light candidate test `0x00031590`'s verdict
on the light now (`light_gather::visible::candidate_verdict`):
`candidate`, or the first test that drops it: `owner` (definition bit
`0x20` and not the local first-person owner, or bit `0x40` and that
owner), `render_mode`, `unclustered`, `lights_off`, `engine`, `shape`
(`0x000c17f0`: a sphere whose scaled radius, definition `+0x18` times
`+0xc4`, is not above `[0x0045dbdc]`, or a volume too small). The `active`
test before them is left out: it reads the visible weight `+0x100`,
which the frame writes and a tick boundary reads as 0. A zero-radius
light such as 06b's plasma grenade stick light (`ligh` radius 0, its
lens flare its only picture) is `shape`, as in retail. `ranked` is the light's row of the main view's light
history (`0x005234e8`, as the last frame's ranking `0x0004ac30` left
it; `null` when the history holds none): `row` (the draw order),
`weight` (the faded weight), `priority`, `root_owner`, `keep`
(definition bit 20, which the one-light-per-owner cut spares) and
`drawn` (the weight is above the draw threshold `[0x0045dc58]`). The
ranking keeps three lights, the local owner's first, and of the rest one
light per root owner, so a light that is a candidate but ranked out
shows `ranked.drawn` false.

`host` is what the native light host made of the light the last frame
the ranking handed it over (`render_bridge::native_lights::outcome`,
written by `game_render::native_lights_glue::host`; `null` for a light
it was never handed). Code: `crates/engine/render-bridge/src/native_lights/outcome.rs`.

| Field | Meaning |
|---|---|
| `view` | the scene view it was drawn for |
| `branch` | `local_shadow` (Dynamic's shadowed light), `shadowed` (retail's shadow sequence), `spot` (the flashlight, [flashlight-spot.md](../../engine/native-render/lighting/flashlight-spot.md)), `headlight` ([headlights.md](../../engine/native-render/lighting/headlights.md)), `every` (retail's one stage) or `unlit` |
| `why` | for a light that drew nothing: `constants or animated gel`, `meets no lit part in the view` |
| `flags`, `definition_byte` | the pass flags and the definition's first byte the choice read |
| `vehicle` | whether its driving object (else its parent) is a vehicle; `null` when the branch did not ask (`headlights.beam` off, or not Dynamic) |
| `stages` | each stage tried, in order: `draws` (`every`, `replaced`, `spot`, `shadowed`, `local_shadow`), the sphere its parts were picked by (`origin`, `radius`), `implementation` (layer 12's for a plain part), `gel` (the datum bound, `0xfffefffe` the headlights' soft disc), `result` (`drawn`, `no_part`, `loading: <why>`, `gap: <why>`), `parts` (`met`: lit structure entries in the sphere; `planned`, `refused`, `pending`; `objects`: open-view object parts in the sphere), `passes` (how many times the stage draws: a headlight beam splits its colour over several, every other stage 1) and `record` (the GPU record of its last draw when it last ran: `drawn <packets>`, `pending: <why>`, `gap: <why>`; `null` when the frame graph skipped it, a `replaced` stage under Dynamic or a `spot` one under Retail) |

The names are the record
update's (`sim_objects::lights::record::at`); the frame's light pass
reads `+0xec` as the colour scale (`light_constants`, frame block
`+0x68`) and `+0xc4` as the scale on the definition's sphere radius
(`light_gather::volume::pose`). The visible-light test `0x000c3140`
needs `bounds_radius` and `visible_weight` above its epsilon. The
two copies agree at a tick boundary; a light in one and not the other is
a seam that lost a write ([object-update.md](../../engine/sim-objects/object-update.md),
"Slice 5 bodies").

```sh
h2 agent sim.lights | jq '.lights[] | {handle, created_tick, radius, intensity, in_store}'
```

## `collision`: the native collision world

The collision world counts native answers, declined queries and
floating-point environments. No entry runs the lifted function, so
nothing is compared at a return. The
game exposes these counters at a tick boundary. See the
[entry addresses and admission rules](../../engine/sim-collision/collision-queries.md).

| Method | Access | Params and result |
|---|---|---|
| `collision.stats` | read | No parameters. Returns `switch`, `entries`, `decodes`, `decode_failures`, `flushes`, `bsps`, `mopps`, `bytes`, `array_bytes`, `budget_bytes`, `ring_fallbacks`, `cluster_budget_reads`, `precision` (aggregate single, reserved, double and extended x87 calls at C and D), `convex_casts` (entry I's convex casts by shape: `polygon`, `vertices`, `sphere`, `capsule`, `box`, `triangle`, and `swept` for those reached through a sweep shape), `live` (entry I's live hull faces since boot: `casts`, `not_level`, `offered`, `children`, `stale`, `hits`, `bails`; [below](#live-hull-faces-collisionstatslive)), `vector` and `context` (C’s and D’s crossing exits under `answered`), and `instance`, `flood`, `visit`, `query` and `ray`, which stay zero in a running game: they hold the differential tests' comparisons. |
| `collision.trace` | read | `{start, delta, flags}` where `start` and `delta` are three finite binary32 world coordinates and `flags` is an unsigned 32-bit whole-query mask. |
| `collision.sources` | read | No parameters. Checks the source fingerprints of each resident native BSP and MOPP against guest RAM. |
| `collision.sources.clear` | claim | No parameters. Returns the same check and drops all resident entries from the collision world at that tick boundary. |

`collision.trace` evaluates entry J at a tick boundary on the active
structure. The segment ends at `start + delta`. Both ignore handles are
empty. The reply gives the tick stamp, numeric `hit_type` (zero for a
miss), `fraction`, world `position`, optional `material` and `plane`, and
the first and last `locations` as `{leaf, cluster, bsp}`. The arrays
`cluster_marks`, `instance_marks` and `object_marks` give the slots J
would mark in traversal order. The query leaves guest memory untouched.
A path outside the native kernel returns `UNAVAILABLE` with the bail
name in `error.data.reason`.

Combine the low mask bits to select terrain (`1`), water (`2`),
structure instances (`4`) or objects (`8`). For example, `5` includes
terrain and instanced scenery. A rock that blocks the ray before the
ground gives `hit_type: 3` and a shorter fraction than terrain alone.

```sh
h2 agent collision.trace '{"start":[0,0,1],"delta":[0,0,-2],"flags":1}'
```

### Live hull faces: `collision.stats.live`

`live` counts the steps that carry a live hull's face to a ray
([havok-structure.md](../../engine/sim-havok/havok-structure.md), "Live hull
faces"), since boot, each where it happens
(`sim_collision::LiveEvent`, `CollisionWorld::count_live`). A drop that sinks
shows which step was missing:

| Field | Counts |
|---|---|
| `casts` | collector casts that asked for live keys: the tree was spent, live bodies were registered and a face was held (`CollectorCast::gather_live`) |
| `not_level` | of those, casts whose collection was not the level's, so the live faces were skipped |
| `offered` | live keys handed to the walk's callbacks (`CollectorCast::live_key`) |
| `children` | live keys answered with the face's polygon (`callbacks::level_child_counted`) |
| `stale` | live keys answered with the empty shape: the face was no longer published |
| `hits` | child casts on a live face that shortened the ray's fraction (`Resume::Ray` in `CollectorCast::next`) |
| `bails` | bails in the live path: gathering the keys or writing a child |

A ray that never reaches a live face leaves `offered` unchanged; keys that
are offered and never answered show as `offered - children - stale`.

`live` counts rays only. A body's box query, and the contacts between shapes
that a vehicle's wheel collector `0x001822f0` takes, are counted by
`live_faces::stats`, the `body` block of `world.instances` and
`world.patches`: `keys` and `patch_keys` appended to the queries, `children`
answered with a polygon, `stale` and `declined`. A wheel's contact with a
live face moves `body.keys` and `body.children`, not `live`.

```sh
h2 agent collision.stats | jq .live
```

Each row in `entries` gives the `name` and eight-digit guest `addr`, the
count of `native` answers, and `bails` by reason. Two frequency maps count
the control words at entry, including calls that fall back at the first
environment check. Keys are lowercase hexadecimal strings with leading
zeros: eight digits for `mxcsr` and four for `x87_control`. Each value is
a call count. Each map counts its own register independently. `cluster_flood` includes recursive entries in
its environment census. The `mopp_ray` and `query` rows count the
environment while their comparison records report the lifted outcomes.
An image without an observed entry leaves its row empty. The `object_sphere` row counts native answers at the
whole query's object-reference pretest. `array_bytes` counts the decoded
BSP allocations, the packed cluster table, the portal graph and the decoded MOPP trees (`mopps`
of them; `decodes` and `decode_failures` include MOPP programs, a failure
being one left to the guest). `bytes` adds the reserved space for BSP owners and address-index
capacity. `budget_bytes` limits that total to 8 MiB per loaded map.
`ring_fallbacks` counts transitions to scalar ring reads, and
`cluster_budget_reads` counts lookups that need the live cluster word
because the packed table would exceed the budget. Sample before and after
a scenario and subtract the counters to isolate that run.

`vector` counts entry C’s `matched` and `mismatched` returns and
`unverified` queries by bail reason. `first_mismatch` identifies AL or the
first differing byte offset in the result record, with expected and guest values.
`context` uses the same counters for entry D. It compares AL, R and the
40-byte context, counting each outer walk once across its recursive calls.

`vector` and `context` also carry the crossing-exit gate
([collision-queries.md, "Crossing exits"](../../engine/sim-collision/collision-queries.md#crossing-exits)):

| Field | Meaning |
|---|---|
| `exits_matched` | matches that also covered every register and frame byte of a crossing exit |
| `answered` | crossing exits answered natively once the gate opened |
| `sampled` | crossing calls left to the guest for a comparison while answering |
| `fell_back` | a difference was seen; the lifted body answers from then on |

`instance`, `flood`, `visit` and `query` use the same comparison counters.
An admitted native answer counts under `entries[].native` and a decline
under `entries[].bails` by reason; a decline in a running game also
panics, naming the entry and the reason.

```sh
h2 agent collision.stats
```

The bail audit (under 0.1% of calls bailing) reads `bails` against
`native`. For `mopp_box`, `grow` counts answers that did not fit the
key array's room. A reason that appears on one architecture only is a determinism
bug.

### Checking a cold collision world

At a tick boundary, `collision.sources` returns `sources` sorted by
`kind` and guest `address`, with `cached` and `live` 64-bit hexadecimal
fingerprints. A BSP fingerprint covers the live header, all eight blocks,
the projection table and the zero used by the matcher. A MOPP fingerprint
covers origin, scale, program length and bytecode. A failed live read
returns `live: null` and the `bail` reason. The reply counts `mismatched`
and `unreadable` separately. An empty list means no BSP or MOPP is
resident. A debugger memory trap makes the method unavailable.

For the cache-cold parity arm, `collision.sources.clear` gives the
pre-clear readings and drops the BSPs, MOPPs, leaf table and portal graph.
The next queries repopulate the world from current guest sources. The
read-only form leaves the warm world's entries in place.

Start each arm from the same match state and input with
`impl.sim.native.collision` and `impl.sim.arena-hash` enabled.
Use one claimed connection per arm. This example captures 1,800 cold ticks.
Replace `collision.sources.clear` with `collision.sources` for the warm
run and save its JSON lines separately.

```sh
{
  echo claim
  echo pause
  echo collision.sources.clear
  for tick in $(seq 1 1800); do
    echo 'step 1'
    echo collision.sources.clear
  done
  echo sim.hashes
  echo release
} | h2 agent -
```

Compare tick stamps and the sampled gameplay and arena rows from
`sim.hashes`. At each tick, match the cold sources to warm sources of the
same kind and address, and compare fingerprints. A warm world may retain
entries from earlier ticks. Inspect unreadable sources, missing counterparts
and cached/live differences before treating a run as clean.

## Tick traces and the flight recorder

Polling `world.object` from outside (`h2 agent -`) drops ticks when the
game or the client is busy. `trace.*` and `flight.*` take the rows inside
the game, in the tick observer, before queued requests are served, so each
tick gives exactly one row. Code: `crates/extensions/agent/src/trace.rs` (tests in
`trace/tests.rs`), wire types and `show` in `crates/extensions/agent-proto/src/trace.rs`,
CLI in `crates/apps/cmd-dev/src/agent_flight.rs`. File readback lives in
`crates/extensions/agent/src/outputs.rs`.

The game puts `traces/`, `flights/` and `inputs/` under the
[agent output root](../../runtime/switches.md#tools), which defaults to its cache
directory. For a [lab job](../../apps/cli/lab.md#runs), that root is `runs/<id>` and
`h2 lab fetch` includes the files.

```sh
h2 agent trace start player.0 physics,pos          # rows to traces/trace-<ms>.jsonl
h2 agent trace stop                                # rows, bytes, first/last tick
h2 agent flight start player.0 physics,pos,velocity 20
h2 agent flight dump crouch-bug.jsonl              # flights/crouch-bug.jsonl
h2 agent trace.list                                # saved trace and flight file names
h2 agent flight show crouch-bug.jsonl --remote --field physics.crouch
h2 agent flight show ~/Library/Caches/h2recomp/flights/crouch-bug.jsonl \
    --from 4100 --to 4160 --field physics.crouch --field physics.airborne --field input
```

- **Rows.** One JSON line per tick: `{tick, ticks, map, objects: {id:
  Object}, gone, error}`. `tick` is the stamp's game tick, `ticks` the
  agent's count (never resets, one more each row). `objects` holds each
  asked-for id in the world, trimmed to `fields` (`world.query`'s names;
  `id` and `kind` always kept; all when absent). Ids not in the world that
  tick are in `gone`; a failed world read gives `error` and still a row.
  The world is read once a tick when either recorder runs, and not at all
  otherwise. A paused game writes no rows; each `session.step` tick does.
- **`trace.start {objects, fields?, path?}`.** 1 to 64 ids. Streams rows to
  a bare file name in `traces/` (default `trace-<ms>.jsonl`).
  An existing file is replaced. The writer flushes every 30 rows, at
  `trace.stop` and at exit. Memory use stays constant with file length.
  `trace.stop` and `trace.status` give `rows`, `bytes`, `first_tick`,
  `last_tick`, `path` and `error` (a write failure ends the trace there).
  One trace at a time; the last one's counts stay for `trace.status`.
- **`flight.start {objects, fields?, seconds?}`.** Keeps the last `seconds`
  (default 30, 1 to 600) x 30 rows in memory, at most 64 MiB of JSON (the
  oldest go first). Each row also has `input`: every `XInputGetState`
  result the game got since the last tick, taken at the agent's input tap
  after agent steps merge in (`{port, handle, status, packet, buttons,
  left, right, raw}`, `raw` the 18 pad bytes in hex), at most 64 a tick
  (`input_dropped` counts the rest, as during a load). Without XAPI input
  there is no tap and rows have no `input`. `flight.dump {path?}` writes
  the ring to a bare file name in `flights/` (default `flight-<ms>.jsonl`)
  and keeps recording. `flight.stop` drops the ring. `flight.status` gives
  `capacity`, `rows`, `bytes`, `ticks` seen and the ring's tick range.
- **`trace.list`** returns `{traces, flights}`, with sorted file names
  from each directory.
- **`trace.read {path, kind?, from_tick?, to_tick?, offset?, limit?}`**
  returns `{rows, next}`. Pass a bare file name. Set `kind` to `trace` or
  `flight` to select a directory, or search `traces/` first and
  `flights/` second by leaving it out. The tick bounds are inclusive.
  Each row is a complete JSON line without its newline. The limit is in
  rows (default 64, maximum 256), and file scanning is bounded per call.
  Start at offset 0, then pass the returned byte cursor as `offset` until
  `next` is `null`. Follow the cursor even after a short or empty page.
  Read a finished trace or flight dump to keep the file stable across pages.
- **Scrub.** `h2 agent flight show <file>` opens a local file when it exists.
  A missing file or `--remote` reads through the game socket with
  `trace.read`. Use `--kind trace|flight` to choose a socket directory.
  The command prints whole rows or selected fields such as
  `--field physics.crouch` and controller reads with `--field input`.
  Use `--from` and `--to` to select game ticks. To re-simulate a stretch,
  start from a [snapshot](agent-api-input.md#state-machine-snapshots).
- **Access.** These methods require no claim and are answered between
  slices as well as at tick boundaries.

## Guest call watch

`guest.watch` answers "which of these guest functions ran, in what order,
with what registers" (is `0x234ebc` entered before `0x2c52af`?). Once
armed, each entry the runner dispatches to a watched address appends a hit
to a bounded ring and counts it per address. Code: the hook in
`crates/runtime/runtime/src/runner.rs` (`step`, after `cpu.eip` is set),
the ring in `crates/runtime/runtime/src/guest_watch.rs`, the wire in
`crates/extensions/agent/src/guest_watch.rs`, types in
`crates/extensions/agent-proto/src/guest_watch.rs`.

| Method | Params | Result |
|---|---|---|
| `guest.watch` | `addresses` (1 to 64 numbers or `"0x..."`), `limit?` (ring size, default 4096), `words?` (up to 16 guest addresses) | `active`, `limit`, `total`, `counts` (per address), `dropped`, `held`, `hits` (empty) |
| `guest.watch.read` | `clear?` (empty the ring after; counts keep running) | the same, `hits` oldest first |
| `guest.watch.stop` | none | the same with `active: false`; `hits` is what the ring still held |

A hit is `{seq, tick, present, pc, eax, ecx, edx, ebx, esp, ebp, esi, edi,
ret, words}`: `ret` is the word at `esp` (the return address at a call's
entry), `words` the sampled addresses' 32-bit values (null where
unmapped), `tick` and `present` the agent's last game tick and present
count. `seq` counts every hit since arming, so a gap shows a dropped one;
a full ring drops the oldest and counts it in `dropped`.

- **Cost.** Unarmed, the runner pays one relaxed atomic load per dispatched
  entry. A hit only reads registers and guest memory, so the watched
  function behaves the same.
- **Scope.** Entries the runner dispatches: calls, jumps and returns into
  the address. A call between functions inside one generated body that
  never reaches the runner is not seen.
- **Errors.** `INVALID_PARAMS` for a bad list, a zero or oversize `limit`, or
  a watch already armed; `INVALID_REQUEST` for `read` and `stop` with none
  armed. `guest.watch` and `guest.watch.stop` are `act` (refused when
  another connection holds control); `read` answers any connection.

## Scripted scenarios with a verdict

```sh
cat > grenade.txt <<'X'
wait {"phase":"gameplay","map_ticks":30}
expect /at/phase == "gameplay"
claim
press rt 100
capture 90
expect /over_budget <= 2
expect /causes missing
release
X
h2 agent run grenade.txt          # one JSON verdict; exit 1 unless it passed
```

`h2 agent run <script|->` (`crates/apps/cmd-dev/src/agent_run.rs`) is the `h2
agent -` script on one connection, plus `expect <pointer> <op> [JSON]` on
the last answer (a JSON pointer; ops `==`, `!=`, `<`, `<=`, `>`, `>=` on
numbers, `contains` for a substring, an array element or an object key,
`exists`, `missing`, and `near {"to", "within"}`) and `keep` (put the last
answer in the verdict). The expectations are `agent_proto::expect`, which
`sim.expect` judges in the game too. The verdict is `{"pass", "failed",
"ms", "calls": [{line, call, ms, ok, error}], "expects": [{line, expect,
want, pass, got}], "kept", "stopped"}`. A failed expect is recorded and
the script goes on; a failed call stops it. Answers are not printed
except kept ones, so a long scenario costs a few lines of context.

## Test maps

Purpose-built test maps from recipes: a spawn grid, a weapon range, the
superbounce patch and more, built from the user's own disc while the game
runs and queued as the next game. Design, recipe format and the built-in
rigs: [test-maps.md](../../tools/scenario-edit/test-maps.md). Host methods registered by
`crates/extensions/game-core/src/test_maps.rs` (the `test-maps` cargo feature of
`boot`, which supplies the recipes in `crates/apps/boot/src/test_maps_recipes.rs`); wire types `agent_proto::test_maps`.

| Method | Access | Params and result |
|---|---|---|
| `maps.load` | act | `{map_id}` → `{name, map {id, path}, check, queued, expect}`. Queues a local Slayer game on the installed multiplayer package with this full hash. The VFS verifies the list slot's package identity. When the id is not found, the offers are installed again and the VFS's map packages reloaded before the id is refused, so a package written while the game runs is found ([the tag workspace](../../tools/workspace/tag-workspace.md)). Wait for gameplay on the basename of the returned path before driving the camera. |
| `maps.test.list` | read | `{name?}` → `{recipes, maps}`: the built-in recipes (`name`, `title`, `base`, `fidelity`, `purpose`, `note`) and each test map (`name`, `base`, `state` `building`/`ready`/`failed`, `dir`, `error`, `map_id`, `listed {id, path}` once it has a multiplayer slot, `built`: the build report with `anchor`, `placed`, `counts`, `notes`, `expect`) |
| `maps.test.create` | act | `{recipe: <built-in name> \| <recipe object>, base?, replace?}` → `{name, state: "building", dir}` at once; the build runs on its own thread, then the offers are installed again. `base` builds on another disc map (`<recipe>-<base>`) |
| `maps.test.load` | act | `{name}` → after the next tick, `{name, map {id, path}, check, queued, expect}`: a local Slayer game on the map is queued through the `agent-calls` feature (`Call::QueueGame`, the level boot's steps). Wait for it with `session.wait` or `h2 agent maps load` |
| `maps.test.remove` | act | `{name}` → `{name, removed}` |

`map.reload {}` queues the active campaign or multiplayer map again and
returns `{queued, map, activation}` with the map name, the activation
reserved for this request and the executor's tick stamp. It uses the
[object edit session rules and hooks](agent-api-sim.md#object-edits). Film and input
recording or playback refuse both forms of reload.
`Sim::reload_map` in `crates/extensions/agent/src/sim/edits.rs` copies the active options block into
`Call::QueueGame`'s scratch. This preserves the scenario path, players,
variant and difficulty. `OPTIONS_QUEUE` takes the scratch address in EAX
and copies the block to the pending transition. See
[level-boot.md](../../apps/app/level-boot.md#addresses) for the active flag, block and
entry. The answer confirms queueing. Pass its `activation` and `map` to
`session.wait` together with `phase: "gameplay"` and `map_ticks: 1`.
For a reply naming activation 4 on `lockout`, the wait is
`{"until":{"activation":4,"map":"lockout","phase":"gameplay","map_ticks":1}}`.
Use the returned value even when the file checksum stays the same.
A checkpoint revert cannot publish a queued reload's activation.

`map.reload {"file":"/absolute/path/<map>.map"}` loads a play copy for the
active DVD map. Both the filename and the map name in its Xbox cache header
must match the active name, ignoring ASCII case. A worker prepares a
private generation and checks its cache type, slot capacity, tag index
and retail payload checksum. A disconnect or timeout releases the preparation
and the worker checks for cancellation between chunks. At the tick boundary
the agent rechecks the session and active source, validates the pending
options storage, reserves the DVD file and retires the old cache keys
before calling the guest's options queue.
The VFS publishes the copy when the guest accepts the transition. If the
guest call is interrupted, the host checks the pending options before the
loader uses them. Matching options publish the copy. Otherwise the host
restores the retired keys. The result adds the requested `file` and the
header's numeric `checksum`.

Between the publish and the guest's game start on the copy, native jobs
open only the source the guest activated (`native_map::open`, which answers
`AwaitingActivation`). A native world load that meets it waits as one in
flight and starts again every 250 ms (`StageReady::Waiting`,
`native_world_setup`). `EditorSources::activated` then resets the native map
work, so every job loads the copy.

After the activation wait, check that `live.status.map.checksum` or
`edit.map.checksum` matches the returned checksum. Both reload forms accept `confirm_peers`
on a System Link host. This total includes the host. Each peer needs its
own matching file. A writable game with the agent enabled can accept a play
copy even if it started without an override directory.

Forge's **Rebuild map** and the reload after **Build AI ground** run the
same reload from the game thread (`agent::sim::MapReloader`, which calls
`Sim::start_reload` with the checks `map.reload {file}` makes), so the
rules and refusals above apply to them as well
([forge-design.md](../forge/forge-design.md), "Rebuild map").

A light host, a server-map mount, a scenario loaded from a content path,
or a host without the editor map mount returns `REFUSED` with `data.why`.
A film named with `--film`, film playback and external Live sign-in also
exclude file binding. A session's
[default recording](../../live/film/film-format.md#recording-every-game) allows
it: the first authorized editor write ends the film of the game in play at the tick before it and keeps it to there; films of games already ended stay. After a file binding succeeds, restart
the game before signing in to external Live. Machine snapshots and
snapshot-based rewind are unavailable while a play copy is bound.
See [Map overrides](../../runtime/vfs/storage.md#map-overrides) and [Changed maps](../../runtime/cache-slots.md#changed-maps).

```sh
h2 agent maps                          # recipes and test maps
h2 agent maps create superbounce       # waits for the build
h2 agent maps load superbounce         # waits until the new map is in gameplay
h2 agent sim expect '/player/0/pos near {"to":[-10.5,3.9,-3.15],"within":1.5}'
```

`h2 agent maps` (`crates/apps/cmd-dev/src/agent_maps.rs`) reads a recipe file
(`.toml` or `.json`) on the client and sends it as the recipe object; its
verbs work in `h2 agent -` and `h2 agent run` scripts.

### Test maps on disk

`h2 testmap <source.map> <script.json | -> --out <new.map> [--force]`
(`crates/apps/h2-tools/src/testmap_cmd.rs`) is a host-only tool for a repro that
needs one thing in an empty room. It runs a JSON edit script
(`scenario_edit::script`, `crates/tools/scenario-edit/src/script.rs`) over the
source's placement blocks through the editor's own `Session`, so every
edit is checked as the editor checks it, and saves a new map (the source
is never written). It prints what each operation did and the entries left
per block. Operations: `clear` (blocks, or `"all"`; a block the editor
will not empty is reported and left), `keep` (these entries of a block,
renumbered from 0), `add` (a copy of `like`, or a zeroed entry with the
palette's first item, then `set`), `set` (fields by the editor's names:
`position` `[x, y, z]`, `rotation`, `facing`, `team`, palette `type`, ...),
`remove`. `allow_growth` lets a block grow past its source size, as the
editor's switch. Blocks: `scenery`, `vehicles`, `equipment`, `weapons`,
`machines`, `sound_scenery`, `crates`, `starting_locations`,
`netgame_flags`, `netgame_equipment`, `starting_equipment`. AI (squads and
their spawn points) and tag references other than through a palette index
are not covered. The user or coordinator loads the result (`H2_MAP_DIR`);
agents do not.

## Content packages

The game's content packages: ours baked into `h2` from `content/<id>/`,
then the user's under `<data>/packages/<id>/`, ordered and switched by
`<data>/packages/set.toml` and the game's features, and what each map the
game read got from them ([studio-redesign.md](../../apps/studio/studio-redesign.md),
"How the game consumes packages"). Registered by
`crates/apps/boot/src/packages.rs`; the set and the rows are
`workspace::GameSet`, the maps `workspace::PackageRewrite`'s record.

| Method | Access | Params and result |
|---|---|---|
| `packages.list` | read | `{}` → `{packages, problems, content_hash, local_only, maps}` |

- `packages`: every package read, those on in load order, then those off
  by id. Each row has `id`, `name`, `package_id` (the `PackageId`),
  `origin` (`baked` or `local`), `dir` for a local one, `on`, `why` when
  off (switched off in `set.toml`, a feature that is off, a `requires`
  that is missing or off, a set that cannot be ordered), `always_on`
  (`core` and `ui`), `signed` (baked packages are; a local one is not and
  loads in local games only), `features`, `items` (a count by kind) and
  `scopes` (`sim`, `client`, `live`, `per-feature`).
- `problems`: the lines the boot printed: a package that did not read, a
  local package with a baked one's id, a `set.toml` that is not used (it
  does not parse, or it switches `core` or `ui` off), a cycle.
- `content_hash`: the SHA-256 of the content set (the `PackageId`s of the
  packages on with a `sim` item), or `null` when the set did not order.
- `local_only`: why a Live or System Link session would be refused with
  this set (an unsigned package with a `sim` item, named), or `null`.
- `maps`: by map name, each map the rewrite was asked for (or, with
  `store-maps`, each level opened from the store): `scope` (its
  header's class), `packages` applied in order, `held` (packages whose
  tags the map has already, left out), `refused` when packages are off
  for this map (each `package` and `why`: a `from`, `was` or `replaces`
  that does not match what the map holds, a clash with an earlier
  package, or a `requires` that is off), `key` (the cache key; with
  `store-maps`, the level's `LevelId`, empty for a level with nothing
  over it), `hits` and `builds`, `added` and `changed` tag counts, and
  `error` when the map was served without its packages.

```sh
h2 agent packages.list
```

## The tag store

The tag store at `<data>/tags` and the maps it can give back byte for
byte from their skeletons and extent tables
([asset-store.md](../../tools/workspace/asset-store.md)). With the `store-maps`
feature on, the game reads the disc's maps from it and never from the
disc. Registered by `crates/apps/boot/src/store_status.rs`; the maps are
`vfs::store_map::status`, read from the extent tables.

| Method | Access | Params and result |
|---|---|---|
| `store.status` | read | `{}` → `{root, exists, served, maps, stale, broken, images}` |
| `store.imports` | read | `{}` → `{levels, pending}` |

- `root`: the store's directory; `exists`: whether it is a tag
  repository.
- `served`: whether this boot serves the disc's maps from it
  (`store-maps`).
- `maps`: each map it can serve: `map`, `length`, `sha256` (the file it
  was extracted from), `skeleton_bytes` (the skeleton file, compressed),
  `extents` and `extent_bytes`.
- `stale`: maps `extract.toml` records with no skeleton or extent table
  (`h2 tags extract --update` takes them again).
- `broken`: maps whose extent table does not read, with `why`.
- `images`: the level images under `<data>/store/images`
  (`workspace::level`): `level_id`, `length` and `sha256` of the map file
  each gives, `disk_bytes` (the image and its table), `extents` and
  `extent_bytes`.

```sh
h2 agent store.status
```

`store.imports` lists the imported levels that convert after boot
([Halo 3, After boot](../../games/h3/import.md#after-boot)), in queue order;
`game_core::level_imports` holds them.

- `levels`: each `game` (`halo3`), `level` (the stem), `state`
  (`waiting`, `converting`, `done`, `failed` with `why`, or `kept` with
  `why`: the conversion failed and the level loads as it was imported
  before), `wanted` (a load waits for it, so it goes first)
  and `line` (its conversion's last line).
- `pending`: how many are waiting or converting. Empty `levels` when the
  start left nothing for later (always, unless `H2_IMPORT_LATER=1`).

```sh
h2 agent store.imports
```
