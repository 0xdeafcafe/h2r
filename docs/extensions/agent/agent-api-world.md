 and `commit`, the contact commit to its listener walk (`memory`, `full`, `first`, `grow`, `motion`, `island`, `float`, `unobserved`); and the commit arm's `commit_guest_calls` (guest calls it made: the listeners and removals no port answers) and `commit_stranded` (calls a kernel decline stopped after a guest call had run, counted as a gap and not given to the lifted body; `parity::commit_counts`) |# Agent API: the world, Havok and Superbounce views

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## `world`: what is in the level

Objects come from `live-telemetry::memory` and `live_telemetry::things`,
read at the tick boundary. Ids are `player.<index>` or `<kind>.<datum>`
with the datum handle as 8 hex digits, salt included, so a slot reused by
another object answers `GONE` and never another object's data.

| Method | Params | Result |
|---|---|---|
| `world.count` | `{group_by: "kind" \| "team"}` | `{at, total, groups}`: the cheap first call |
| `world.query` | `{kind?, near?, tag?, fields?, limit?, offset?}` | `{at, total, offset, objects, more}` |
| `world.object` | `{id}` | `{at, object}`: every field the reader has for one object; `id` is `kind.xxxxxxxx`, `player.N` or a bare handle (`0xe3d00161`) |

- **Handles.** `world.object` takes a bare `0x` handle as `sim.objects`
  and the log name one: it finds the listed object of that datum (a
  player by its unit's), whatever its kind, and answers `GONE` for a
  handle `world.query` does not list (a cinematic's actors, for one;
  `world.raw` and [`render.object`](agent-api-render-checks.md) reach
  those).
- **`pos` of a cinematic's objects.** `pos` is the body's origin (`+0x64`).
  A cinematic's scenery and actors are placed by their animated nodes, so
  the origin can stay `(0, 0, 0)` for an object that draws; the reader is
  not at fault. `render.object`'s `state` stage gives the bounding sphere
  the renderer culls by.
- **Kinds** (`agent_proto::Kind`): `player`, `actor` (AI biped), `vehicle`,
  `machine`, `body` (a dead biped), `scenery`, `weapon` and `equipment`
  (lying in the world; held ones are their unit's `weapon`), `control` (a
  device's switch or panel), `crate`, `creature`, `projectile` (type 5, in
  flight). The last seven come from a second pass over the object header
  table by the header's type byte (`Kind::of_object_type`). Effects,
  particles, garbage, light fixtures and sound scenery are not listed.
- **Query.** `near` is `{point | player, radius}` and sorts nearest first,
  adding `distance`. `fields` trims each object (`id` and `kind` stay).
  `tag` keeps one definition tag: a datum (8 hex digits, `0x` optional) or
  text its name contains (any case, `/` for `\`). Pages default to 50, at
  most 500.
- **Tag names.** An object with a `tag` also has `tag_name`, the
  definition's path from the loaded map's name table (as `edit.tags`
  reads them); it is absent when the names cannot be read. A name filter
  then matches nothing. `game_core::map_override::map_source` looks up
  the cache slot's file, the installed content's offer path, then the file
  name. A directly named store image or rewrite supplies its own bytes
  without opening the other levels.

  When those paths are missing, the reader searches for the cache header
  name at `+0x198` so a converted level can use a different disc filename.
  Store images use the tag store's paths. Each map activation refreshes
  the name table, including a reload of the same level with a different
  sandbox that reuses the same tag numbers.
- **Fields.** `pos`, `velocity`, `team`, `tag`, `tag_name`, `vehicle`,
  `weapon`, `name` and `local_user` and `unit` (players), `mounted_on` (a
  turret is a vehicle with `mounted_on` set; its `pos` and `forward` are
  relative to that vehicle), `occupied`, `placement` (the scenario
  placement that made it), `position` (a machine's device position, 0 to
  1), `physics` (units) and `drive` (vehicles).
- **`drive`** (vehicles): the drive words Halo 2's vehicle pose
  (`f0760`) and function exports (`f6d10`) read, as Halo 2's update or a
  registered step's `Pose` event left them
  (`agent::reader::vehicle_drive`). It is there for every listed vehicle
  whose body reads; poll `world.object` once per stamped tick to see a
  ramp (wheel spin, engine) rather than a still.

  | Field | Body or definition | Meaning |
  |---|---|---|
  | `speed` | `+354` | the speed |
  | `slide` | `+358` | the slide (export over def `+22c`, `+230`) |
  | `turn` | `+35c` | the turn |
  | `engine` | `+378` | the engine's angular velocity (`f1950`) |
  | `engine_ratio` | `+378` over def `+264` | the engine export, 0 to 1; absent without the definition |
  | `gear` | `+38b` | the gear; absent for `fe`, `ff` (none, which silences the engine) |
  | `hover` | `+370` | the hover word (`f4800`) |
  | `thrust` | `+374` | the flier's thrust word |
  | `tyres` | `+360` front, `+364` back | `[{travel, spin}]`: travel within the wheel, `spin` = travel over def `+20c` |
  | `treads` | `+368`, `+36c` | left and right tread travel |
  | `circumference` | def `+20c` | the wheel circumference the exports divide by |
  | `suspension` | `+398..+3a0` | eight levels, `255` full |
  | `moved_by`, `moved_tick` | | the engine that last ran its update and the tick: `halo2` for Halo 2's update, else the registered step's model word (`halo1`); `moved_tick` equal to the stamp's tick means it moved on the tick just run |
  | `body` | def `+2f0`, `+2e8`, `+2f8`, `+1b8` | what the definition holds of Halo 2's vehicle body: `friction_points`, `anti_gravity_points`, `phantom_spheres` (the wheel phantom's, sphere `i` for friction point `i`), `phantom_box` (the lift rays' box), `powered_seats`, and `complete`: Halo 2's update can drive it on them, and a Halo 1 vehicle with it is not pinned to Halo 1's step; absent without the definition |

  `moved_by` comes from `sim_objects::vehicle::mover`, which the vehicle
  update notes per object datum (`crates/engine/sim-objects/src/vehicle.rs`).
  `body` is `sim_objects::vehicle_body::Halo2Body`, the rule the vehicle
  update picks the step by
  ([object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md),
  "The vehicle body a definition needs").
- **Facing.** `forward` is where an object faces. For a unit it is the
  aiming vector (unit `+0x168`, the vector the held weapon's targeting ray
  follows, `0x000cf3d0`), which turns with the camera; a biped's body turns
  only as it moves, so its own forward (`+0x70`) is `body_forward`. `yaw`
  (degrees about +z from +x, 0 to 360) and `pitch` (degrees up) are
  `forward` as angles. A unit whose aim is not finite or not unit length
  falls back to the body's forward.
- **`physics`** (units): `crouch`, `crouch_request` (unit flags bit 23,
  which stays set after release until there is room to stand), `mode`,
  `airborne` (biped `+0x348` bit 0, likely) and `airborne_ticks`
  (`+0x399`), `hitbox_offset_ticks` and `hitbox_offset` (the offset a melee
  lunge leaves, `+0x3aa`; [superbounce.md](../../live/superbounce/superbounce.md)),
  `moved_by` and `moved_tick` (bipeds: as in `drive` below),
  `unit_flags`, `biped_flags`, `havok_pos` and `havok_velocity` (the first
  Havok body; [`havok`](#havok-the-physics-world) has every body and
  contact), and for bipeds `support`: what the biped physics update
  (`0x000dd990`) keeps of the ground (layout in `live-telemetry`'s
  `layout.rs`, `BIPED_SUPPORT_*` and `CHARACTER_CONTACT_*`). `support.flags`
  is biped `+0x349` (`copied`: its bit 4, set when this tick's update copied
  a support contact, `0x000ddeda`); `words` are `+0x354..+0x364` (all
  `ffffffff` for nothing); `point`, `normal`, `contact_point` are `+0x368`,
  `+0x374`, `+0x380`; `ground_state` is `+0x3ec`, the vector the ground
  test `0x001f19c0` measures first; `contacts` are the character contacts
  that test walks (physics component `+0x88`, count `+0x8c`, `0x48` each, at
  most 32): `key`, `other`, `point`, `normal`, `value` (the first pass
  wants at least 1e-4), `flags`. The airborne bit is decided from these,
  unlike `havok.contacts`, which lists the solver's contact constraints.
  Bipeds also get `standing_fits`: whether a standing capsule fits at the
  origin, the test that decides whether letting go of crouch clears
  `crouch_request`. It is the superbounce mode's capsule test against the
  loaded map's collision (`crates/extensions/game-superbounce/src/superbounce_capsule.rs`),
  so it is there only while that mode is on and its scan is ready
  ([superbounce.md](../../live/superbounce/superbounce-landings.md#charge)).
  Poll `object player.0` on one `h2 agent -` connection and keep one reply
  per stamped tick for a movement trace, or use [a trace](agent-api-checks.md#tick-traces-and-the-flight-recorder).

```sh
h2 agent count team
h2 agent query '{"kind":["scenery"],"tag":"<part of a tag name>","near":{"player":0,"radius":500},"fields":["pos","tag_name"]}'
h2 agent object player.0
```

## `world.breakable`: broken glass

`world.breakable` reads one structure BSP's breakable-surface state at the
tick boundary: which pieces of breakable glass are broken. The bots'
break step reads the same state (`bots::guest::breakable`;
[bots.md](../../live/bots/bots.md#breaking-the-glass)).

| Params | Result |
|---|---|
| `{bsp?}` (default 0) | `{bsp, enabled, broken, mask}` |

- `enabled` is the byte `breakable_surfaces_enable` writes, the first byte
  of the state at `[0x4ed280]`.
- `mask` is the BSP's 32 bytes from `[0x4ed280] + 1 + 32 * bsp`, lowest
  breakable index first, in hexadecimal. A set bit is a whole surface.
  The game fills the mask with ones at map reset and clears a bit when its
  surface breaks ([collision.md](../../formats/tags/collision.md#what-the-engine-does-with-a-bsp)).
- `broken` lists the indices whose bits are clear, ascending. A surface's
  index is its collision surface's `+5` byte, used when flag bit 3 is set.
- `UNAVAILABLE` while the state's pointer is null (no map) or the read
  faults. A stray parameter is `INVALID_PARAMS`.

```sh
h2 agent world.breakable '{}'
```

## `world.pools`

`h2 agent world.pools` returns `{at, actors, decals, particles, capacity}`: the live
count in each data array's header (`capacity` is `{decals, particles}`, each
array's maximum, so a pool at its cap reads as full) (`crates/extensions/agent/src/pools.rs`).
It takes no parameters and reads three headers, so it is cheap to poll. A
pool that is not allocated, or whose header fails its signature or capacity
check, is `null`. The watermark's `full` level reads it for its AI, decal and
particle counts ([app.md](../../apps/app/app.md#watermark)).

## `world.effect_parts`

`h2 agent world.effect_parts` returns `{at, parts: [{effect, tag_name, group, entered}]}` (`tag_name` is the map's path, `null` unnamed):
the effect parts that reached the part switch `0x17a8a0` since the map load,
per effect definition datum (hex) and part group (`deca`, `snd!`, `ligh`,
`obje`, `jpt!`), up to 1024 pairs (`sim_effects::dispatch::Parts::tally`,
`crates/extensions/agent/src/pools.rs`). It takes no parameters. A part the
event walk `0x17a380` skips (location out of range or unresolved, creation
medium, null reference) never enters, so an effect whose `snd!` count rises
and whose `deca` count does not lost its decal before the switch.

## `world.effect_systems`

`h2 agent world.effect_systems` returns `{at, effects: [{effect, tag, tag_name,
flags, event, object, view_model, locations, live_systems, entries}]}`: each
live effect (`crates/extensions/agent/src/effect_systems.rs`, read from guest
memory, no parameters). `locations` lists each location chain (`slot`, the
node words in hex; a node with bit 15 set is flagged, `ffff` has no node,
and `name_id`, the string ID of the location's name that `0x178360` looks up on the object),
`live_systems` the particle systems the effect holds (`system`, owning
`event`, flag byte), and `entries` the current event's particle system
entries: `particle_name`, `location` (the chain slot), `environment`
(`+0xe`), `not_for_view` (`+0x10`), `view_filter` (`+0x12`) and how the
location walk `0x178c80` filters that slot's chain (`locations`,
`flagged_locations`, `accepted_locations`, `refused_locations`).

`marker_lookups` is a ring (the last 96, oldest first) of the lookups effect
creation made, from `0x178360` and the first-person lookup `0x1662c1`
(`engine::sim_anim::markers::seen`): an `object` row is `b8d30` on `object`
with its `name_id`, `capacity`, record `count` and the first record's `node`;
a `first_person` row is `0x1662c1`'s call of the wrapper `1d90b0`, with
`raw_node` (the selected instance's node), the `remap` table's address, its
`remap_entry` for that node and `remap_head` (its first eight words). No
`first_person` row for an effect means that lookup returned before the
wrapper (not first person, no first-person data for the weapon). The ring is
filled by every effect created, so read it right after the burst.

`location_changes` is a ring (the last 128, oldest first) of what happened
to effect locations: `made` rows are `0x1785c0` (the record's `record_node`
word as the lookup wrote it, the `flag` argument that sets bit 15 of the
stored node, the `effect_element`, the `slot` and the `handle` returned),
`start` rows are `0x178360` beginning for an `effect` handle, with the first
four chain `heads` its element held then (before the unlink the function
opens with; a new effect should read `ffffffff`: a head of `00000000` or a
foreign handle makes that unlink free another effect's locations, a freed
chain walks at most 16 handles and stops at a repeat).
`unlink` and `delete` rows name the `effect` handle and the guest `caller`
(0 for the effects row), so a repeated unlink of one effect shows who asks.

A `freed` row whose `caller` has bit 31 set ends a chain walk at a handle
whose element was reused (its salt differs); the handle is not the freed
effect's. `freed` rows name the handle and who freed it: `caller` `001773a0` is the
effect's unlink (the effect ended or was deleted; every chain handle is
listed), `001776e0` the first-person slot standing down, any other a guest
`0x16ba40` call. Each location chain also lists `stale_handles`: handles
whose element's salt is 0 or differs from the handle's, so the `nodes` read
there are another location's (or a freed one's), not the effect's.
A flagged first-person record should be made with its remapped node and
flag true; a `freed` row names whoever removed a location afterwards.

Each effect also carries `creation_lookups`, the `object` rows whose
`effect_element` is that effect's element address (the `ebp` of `0x178360`),
so an effect's own lookups can be read beside its locations; each location
chain lists its `handles` (newest first, the order `0x1785c0` links them).
`never_ticks` is true when no location is accepted or the environment is 3:
the system exists but the walk never ticks it. Filter mode 1 takes the
flagged locations (a view-model's), 3 every one, any other the unflagged.

## `object.markers`

`h2 agent object.markers '{"object":"e28a001b","name":"primary trigger"}'`
reads what the marker lookup `0xb8d30` reads for an object
(`crates/extensions/agent/src/object_markers.rs`; guest memory only,
nothing is called or written). `object` is the full handle in hex, `name`
optional text looked up in the map's strings. It returns:

- `resolution`: each step of the owner resolver `b8ca0` (the object, its
  definition and name, kind byte, flags, `parent`, `attached_to`, and `next`:
  `parent` when the definition inherits, `attached_to` when an attached
  weapon, equipment or garbage object hands the lookup to the object at
  `+0x154`, else `self`), and `owner`, the object whose model is searched.
- `model` and `render_model`: the definition's model tag and its render
  model, with the map's paths.
- `node_array`: the address, `readable`, and `region_bytes` (the object's
  permutation byte for regions 0 to 7, the name filter's window).
- `groups`: each marker group's `name_id`, `instances` and whether it
  `matches` `name`; the matching ones carry `list` with each instance's
  `region`, `permutation`, `node`, the object's permutation for that region
  and `passes` (region `0xff`, or the permutation equal). No `name` lists
  the groups with no instances. A model of `ffffffff` or no render model
  carries a `note`: the lookup answers the object's root frame.

## `memory.state`

`h2 agent memory.state` returns the fixed game-state block: where it is, how
much of it is taken and how much is free
(`crates/extensions/agent/src/game_state.rs`). Run it after a level has
loaded; the AI arrays and every other system's state are made at map init.
It reads a few guest words, so it is cheap to poll.

```text
 base [0x4e6080]                                          base + 0x3fe000
 │ header 0x1288 │ allocator │ arrays ──▶ │   free   │ ◀── top │
                                cursor [0x4e6084]       [0x4e6088]
 the last 0x40000 bytes are write-combined (0x123c20)
```

`0x123b30` carves the block off the tag arena's high cursor (`0x214f10`) and
clears `0x3fe000` bytes. Every AI datum array comes from it: the makers
(`0x1dfae0` for the actors, and the rest of `0x1c7790`'s calls) allocate
through the allocator object at `[0x510c2c]`, whose vtable `0x453498` has
`0x124700` at `+0`, a bump of `[0x4e6084]` with each size fed to the CRC
`[0x4e608c]`. Neither it nor the inline bumps check the end. `[0x510800]`
is a separate arena (`0x11cc20`'s, which the sound system's create uses);
the method lists it as `side_arena`.

| Field | Meaning |
|---|---|
| `at`, `allocated` | The game boundary; whether `[0x4e6080]` is set |
| `base`, `size` | The block's virtual base and its bytes (`0x3fe000`) |
| `used`, `top` | Bytes taken from the bottom (`[0x4e6084]`) and from the top (`[0x4e6088]`, the decal stream's `0x14000`) |
| `free` | `size - used - top`: the room left between the two ends (negative when they cross) |
| `write_combined_from`, `free_below_write_combined` | `0x3be000`, where `0x123c20`'s write-combined top `0x40000` starts, and `0x3be000 - used` |
| `peak_taken`, `least_free` | The most bytes taken (`used + top`) this game, and `size` less it ([marks](#marks)) |
| `size_crc`, `header` | The CRC of every size handed out, and the block's `0x1288`-byte header (`[0x4e6094]`) |
| `allocator`, `allocator_alloc` | `[0x510c2c]` and its vtable's `+0` (`0x124700`) |
| `backing` | `{base, asked}`: the arena carve `0x214f10` made (`[0x5020dc]`) and the bytes it asked for (`[0x5020e0]`) |
| `side_arena` | `{base, used, size_crc}` of `0x11cc20`'s arena (`[0x510800]`, `+4`, `+8`) |

The block keeps no list of what it holds. Pass `{"arrays":true}` to scan it
(one `0x3fe000`-byte read) for datum-array headers (`d@t@` at `+0x2c`, a
name, counts within the capacity) and lruv caches (`eeew` at `+0x68`):
`arrays` lists each with `kind` (`datum_array` or `lruv`), `name`, `offset`
and `header`, and a datum array's `capacity`, `element_size`, `live`,
`high_water` and `bytes` (header, elements and bitmap); an lruv's `pages`.
`listed_bytes` sums the arrays' bytes. An unreadable block gives `arrays`
null and `arrays_error`.

```sh
h2 agent memory.state '{}'
h2 agent memory.state '{"arrays":true}'
```

### Marks

The guest keeps no high-water marks: a datum array's `+0x38` falls again
when its top slot is deleted (`0x16ba40`). `memory.state`, `memory.tags`,
`world.ai` and `sim.pools` note their figures at every game tick (`memory.tags`' pool once a
second) and at every call, and report the largest seen
(`crates/extensions/agent/src/peaks.rs`). A mark belongs to one game, the
map and the game start (`at.map`, `at.activation`): a checkpoint revert
keeps it, a new map or a new game clears it. Read a mark after playing the
level through its heaviest fight.

## `memory.tags`

`h2 agent memory.tags` returns where the loaded map's tag memory sits in the
physical arena and how much room lies after it
(`crates/extensions/agent/src/tag_memory.rs`). It takes no parameters and
reads a few guest words; run it after a level has loaded.

The loader
`0x1228f0` takes the header's `+0x1c`, rounded up to a page, at the arena's
low cursor; the game carves from the high cursor; `0x12c1e0` gives the pages
between them to one pool ([map-format.md](../../formats/map/map-format.md#growing-the-metadata)).
Cursors are physical (`0x80000000 + p` is virtual) and are read at the arena
depth `[0x4e6420]`. A word that cannot be read, and every figure built from
it, is `null`.

| Field | Meaning |
|---|---|
| `at`, `loaded` | The game boundary; whether the loader has a base (`[0x5476fc]`) |
| `base` | The map's tag base, virtual (`0x80061000`) |
| `header_total`, `header_index`, `header_index_size`, `header_metadata_size` | The header copy the loader read (`0x547700`: `+0x1c`, `+0x10`, `+0x14`, `+0x18`), the size the cache asks for |
| `pages_taken`, `loader_end` | `header_total` rounded up to a page; `base + pages_taken`, the end of the region the loader maps |
| `depth`, `low_bound`, `high_bound` | The arena's stack depth and its physical bounds (`0x61000`, `0x5145000`) |
| `low_cursor`, `high_cursor`, `low_cursor_virtual` | The cursors at that depth, physical, and the low one virtual |
| `next_allocation` | The high cursor, virtual: where the next allocation from the top of the arena starts |
| `gap_between_cursors` | `high_cursor - low_cursor`: the pages the pool takes |
| `room_after_tags` | `next_allocation - loader_end`: the free bytes after the tag region (negative when something lies inside it) |
| `largest_total_that_fits` | `next_allocation - base`: the largest `+0x1c` that would have loaded before the high cursor |

`largest_total_that_fits - header_total` is the room tag growth has; the
bound `map::writer::MULTIPLAYER_METADATA_BOUND` is set from it, less what the
pool needs to run.

After the load the cursors meet: `0x12c1e0` carves every whole page between
them off the high cursor for the pool (base `[0x4e6460]`) and resizes the
pool's lruv page cache (`[0x4e6464]`) to that many pages. Three more fields
read that pool and what lies above it:

| Field | Meaning |
|---|---|
| `pool` | The pool after the load, or null before it (an lruv cache read below) with its `base` |
| `carves` | The named carves off the high end: `game_state` (`[0x5020dc]`, its asked bytes rounded to a page) and `animation_cache` (`[0x4e3b50]`, its cache's pages times the page, with `mode_bytes` `[0x4e3b58]` and the `cache` itself). Each has `base`, `physical`, `bytes` and `high_side` (whether it lies between the pool's end and `high_bound`) |
| `high_side` | `{from, bytes, named_bytes, unnamed_bytes}`: from the pool's end (the high cursor before the pool, or the high cursor itself before the load) to `high_bound`, the named carves in it, and the rest (carves no field names) |

An lruv cache (`0x13d170`) is read as:

| Field | Meaning |
|---|---|
| `address`, `name` | The cache record and its name |
| `pages`, `page_bytes`, `bytes` | `+0x30`, `1 << +0x34`, their product |
| `entries` | `{capacity, live, high_water}` of its entry array (`+0x64`, `0x18` bytes an entry) |
| `resident_pages`, `resident_bytes`, `free_pages` | Pages the live entries hold (`+4` of each), their bytes, and `pages` less them |
| `end_page` | One past the highest page a live entry holds (`+8` first page plus `+4`) |
| `peak_resident_pages`, `peak_end_page` | The marks of the two this game ([marks](#marks)) |
| `refused` | `[{priority, pages}]`: for each priority whose word `+0x44 + 4p` is set, the smallest request the allocator `0x13d370` refused; it turns away any request that large at once (`0x13d3d6`). Empty when none was refused |

The pool is a cache: it fills and evicts, so a full pool is normal. An
empty `refused` over a play-through means every request found room; the
marks show the most of the pool in use at once. A `peak_resident_pages`
below `pages` means the pool never filled.

```sh
h2 agent memory.tags '{}'
```

## `sim.pools`

`h2 agent sim.pools` returns how full the object pool, the physics
components and the Havok heap run, with their marks and the counts of
the systems that free them (`crates/extensions/agent/src/sim_pools.rs`).

The same snapshot includes `ai` (the pool rows from `world.ai`),
`path_search` and `path_state` (process counters), plus `effects`
keyed by pool name. Each effect, light and particle row includes the
live header capacity, retail limit, occupancy, peaks and `declined`
allocations since map load. Compare refusals between samples taken on
the same map. A full pool alone does not establish a dropped effect.

It takes no parameters and reads a few headers and the body heap's block
chain (up to one read per object), so poll it about once a second, not
every frame. A word that cannot be read, and every figure built from it,
is `null`.

| Part | Read from | Answers |
|---|---|---|
| `sizes` | `pool_sizes::TABLE` and the pools outside the game-state block | what every pool can hold ([pool-sizes.md](../../engine/pool-sizes/pool-sizes.md)) |
| `objects` | the objects array `[0x4e0300]`; the body heap `[0x4de2ec]`; `sim_objects::limits::LIMITS`; `object_callouts::collect_counts` | fill, heap, limits, collector counts, room for 4,096 |
| `components` | the physics component array `[0x51e9b8]` (`0xa0` bytes, `0x1cec30`) | fill |
| `havok` | the class pool `[0x479898]`; `engine::havok_pressure` | pages, bytes, level, pressure counts |
| `cluster_lists` | `[0x4de2e0]`, `[0x4de2e4]`, `[0x4de2d4]`, `[0x4de2d8]` (`0x1cabc0`) | each list's fill, if it is a datum array |

`sizes` has `rows`, one per pool in the table's order: `name`, `what` (plain
words for the editor), `unit` (`things`, `bytes` or `pages`), `original`,
`here`, `running` (this game's), `drawn` (only the picture depends on it),
`held` (why it stays at the original's size, or `null`) and `outside`
(`{header, bytes}` for a pool made outside the block, else `null`). Beside
them are `original_sizes` (`H2_POOLS=original`), `fingerprint`, and
`last_copy`, `{bytes, room, in_block}` for the last checkpoint, join or start
point, `null` before one.

An array (`objects`, `components`, each `cluster_lists` row) has `header`,
`name`, `capacity`, `element_size`, `live`, `high_water`, `peak_live` and
`peak_high_water` ([marks](#marks)). The rest:

| Field | Meaning |
|---|---|
| `objects.slots_free` | `limits.slots` less `live`: what `bf380` holds against `collect_slots_free` |
| `objects.slots_above_high_water` | `capacity - high_water`: what `bf1c0` holds against `pass_slots_free` and `gated_slots_free` |
| `objects.heap` | `state`, `base`, `size`; `free` (`+30`) and `used` (`size - free`); `top`, the bytes from the base to the highest block's end, and `free_above_top` (`size - top`, what `bf380` and `bf1c0` call free); `blocks` and `largest_free_block` from a walk of the chain (null when it does not climb inside the region); `peak_used`, `peak_top`; `in_game_state` |
| `objects.limits` | `slots`, `heap_bytes` and the six thresholds ([object-update.md](../../engine/sim-objects/object-update.md#object-limits)) |
| `objects.collector` | Since the map load: `runs` by mode (`"0"` to `"3"`), mode 3 split as `mode_3_by_heap` and `mode_3_by_slots`, `idle` (no mode), `gate_no` (the gate ended the run), `passes` (`main` calls) |
| `objects.game_state` | `free` and `least_free` of the game-state block ([`memory.state`](#memorystate)) |
| `objects.raise` | `{slots: 4096, heap_bytes: 0x200000}`, `extra_bytes` (the added slots' elements and bitmap and the added heap; the cluster lists not counted), `fits_now` and `fits_at_peak` against `free` and `least_free` |
| `havok.pages_used`, `page_limit`, `pages_free`, `peak_pages` | The class pool's page count `+0xf0340` against the page limit the game runs with (`PhysicsLimits::heap_pages`, retail's `0x76`, where `22c830` stops; [havok-step.md](../../engine/sim-havok/havok-step.md), "Page limit"); `page_bytes` `0x2000` |
| `havok.bytes_used` | `0x22cb90`'s sum before its scale: bytes handed out over the 16 size classes |
| `havok.level`, `thresholds` | The pressure level `0x146fd0` (0 to 3) and its floats: `pages_scale`, `pages_limit`, `usage_scale`, `usage_limits` (levels 1, 2, 3) |
| `havok.overflow_entries`, `borrowed_entries` | The entry counts of `[0x4798a0]` and `[0x47989c]`; above 0 is level 3 |
| `havok.pressure` | Since the map load, from the Rust check (`engine::havok_pressure::counts`): `checks`, `at_level_2` (found the level at 2 or more), `evict_tries`, `evictions` (freed something), `teardowns` |

The counts are plain counters a map load clears (`sim_bridge::sim_objects`,
`CACHE_TAGS_LOAD`); a checkpoint revert keeps them, as it keeps the marks.

```sh
h2 agent sim.pools '{}'
```

```json
{
  "at": {"tick": 9000, "map": "...", "activation": 1},
  "objects": {
    "global": 5112576, "header": 2197815296, "name": "...", "capacity": 2048, "element_size": 12,
    "live": 0, "high_water": 0, "peak_live": 0, "peak_high_water": 0,
    "slots_free": 2048, "slots_above_high_water": 2048,
    "heap": {"size": 1048576, "free": 0, "used": 0, "top": 0, "free_above_top": 0,
             "blocks": 0, "largest_free_block": 0, "peak_used": 0, "peak_top": 0, "in_game_state": true},
    "limits": {"slots": 2048, "heap_bytes": 1048576, "collect_heap_free": 52428, "collect_slots_free": 102,
               "pass_heap_free": 104857, "pass_slots_free": 204, "gated_heap_free": 26214, "gated_slots_free": 51},
    "collector": {"runs": {"0": 0, "1": 0, "2": 0, "3": 0}, "mode_3_by_heap": 0, "mode_3_by_slots": 0,
                  "idle": 0, "gate_no": 0, "passes": 0},
    "game_state": {"free": 0, "least_free": 0},
    "raise": {"slots": 4096, "heap_bytes": 2097152, "extra_bytes": 0, "fits_now": false, "fits_at_peak": false}
  },
  "components": {"global": 5368248, "capacity": 512, "element_size": 160, "live": 0, "peak_live": 0},
  "havok": {"pages_used": 0, "page_limit": 118, "page_bytes": 8192, "pages_free": 118, "peak_pages": 0,
            "bytes_used": 0, "level": 0, "thresholds": {}, "overflow_entries": null, "borrowed_entries": null,
            "pressure": {"checks": 0, "at_level_2": 0, "evict_tries": 0, "evictions": 0, "teardowns": 0}},
  "cluster_lists": [{"list": "collideable_heads", "global": 5104352, "readable": false}]
}
```

The example shows the shape (abridged); its counts and sizes are
placeholders, not a measurement.

## `world.ai`

`h2 agent world.ai` returns `{at, globals, actors, pools, path_search, path_state}` at one game boundary
(`crates/extensions/agent/src/ai.rs`). `globals` is `{on, initialised}`,
the two bytes of the AI globals (`[0x4f55d0]`, `+0` and `+1`) that
`ai_update` (`0x1c83c0`) needs set before it runs any actor, or null
before the globals exist. Each allocated actor has its
salted AI `datum`, its `unit` ID (for `world.object`), character tag
datum, `active`, team, scenario squad index, current behaviour ID, its retail name
when available (`behavior_name`), and combat status.

`active` is a boolean:
the actor's byte at `+9` is non-zero, the byte the AI's actor iterator
(`0x1e46c0`) tests when it is asked for the active actors, and the one the
teardown clears. An actor that is allocated but not active takes no part in
the update, so a count of `active` rows is the AI load that tick. A missing
unit, squad or behaviour is JSON null. The actor datum and unit ID have separate
lifetimes: compare the same unit across ticks to measure movement, weapon
and vehicle changes.

`pools` lists the AI's 15 datum arrays in the store's order
(`sim_ai::guest::at`; [ai-port-plan.md](../../engine/sim-ai/ai-port-plan.md#the-store)),
read from each array's guest header, which the Rust store writes back at
every crossing:

| Field | Meaning |
|---|---|
| `name`, `global`, `header` | Our name (`actors`, `props`, `prop_refs`, `tracks`, `clumps`, `joints`, `firing_sets`, `squads`, `squad_groups`, `swarms`, `flocks`, `command_scripts`, `cs_records`, `vocalisations`, `recorded_animation`), the global holding the header, and the header (null while the array is not made) |
| `readable`, `retail_name` | Whether the header passes its check (signature, name, counts within the capacity), and the name the game gave it |
| `element_size`, `capacity`, `bytes` | Bytes per element, slots, and the header, elements and bitmap together |
| `live`, `high_water` | Live elements (`+0x3c`) and one past the highest slot in use (`+0x38`) now |
| `peak_live`, `peak_high_water` | The marks of the two this game ([marks](#marks)) |
| `in_game_state` | Whether the header lies in the game-state block ([`memory.state`](#memorystate)) |
| `store_limit`, `retail_limit` | The count `sim_ai::Limits::GAME` and `Limits::RETAIL` give the array (null for the recorded animation). The guest's `capacity` is what the store runs with: after an import the store's limits take the guest's counts |

A row whose header is unreadable has no figure fields; it never fails the
call.

`path_search` counts the actors' route searches since the process started
(`sim_ai::stats::path_search`): `searches` (one per try of a segment),
`full_nodes` and `full_open` (searches that filled the search block or its
open list at the limits they ran with), `past_retail_nodes` and
`past_retail_open` (searches that held more than retail's 64 of either, which
only the raised limits allow), and `limits`, the game's
`{nodes, open, waypoints, reach}` ([ai-port-plan.md](../../engine/sim-ai/ai-port-plan.md#fixed-counts)).
Read it twice and take the difference to see how often a map reaches
retail's numbers.

`path_state` counts the sector-graph searches over the path state
(`sim_ai::stats::path_state`, [path-state.md](../../engine/sim-ai/path-state.md)): `searches` (one per
`2715a0`), `full_records` and `full_open` (records refused, and open-list pushes dropped, at the state's record
limit), `cost_drops` (records dropped at the cost bound), `past_retail_records` and `past_retail_cost`
(searches past retail's `0x400` records, records kept at a cost of `0x7fff` or more), and `limits`, the game's
`{records, cost}`. A rising `cost_drops` on a large level is actors whose goal is past about 3000 units.

Pass `{"movement":true}` for a `movement` sample on each actor. It uses
the same biped fields as [`probe.move`](agent-api.md), including the
unit's throttle and aim under `control`, the playing animation channels,
position, velocity and ground support. The sample sends no input.

`requested_flags` is the actor's unsigned control word at `+0x810`,
copied into the unit packet by `sim_ai::actors::actor_unit_control`.
Compare it with `movement.control.flags` on the biped to distinguish
an actor that never requests an action from a change at the handoff.
Neither word alone confirms that a weapon discharged.

With `movement` enabled, `firing` describes the actor's current firing
pattern (`0x1fd406`). It has a numeric `state` and a `phase` of `idle`,
`delay`, `burst`, `pause`, `direct` or `unknown`. Delay, burst and pause
also report `ticks_left` and `pattern_blend`. The latter interpolates
between weapon patterns and does not give a chance to hit.

Only a live burst includes `firing.burst` (`0x1fd77d`, `0x1fddd0`).
During a burst, `firing.blocked_ticks` counts consecutive ticks held by
the friendly-fire check. The aim offset keeps moving while the countdown
is held. A clear shot resets the counter.

| Field | Meaning |
|---|---|
| `tracked`, `target` | Tracked point before the burst offset, then intended shot point in world units |
| `offset`, `step` | Current aim offset in world units and its change per tick |
| `direction` | Solved ballistic direction, null for a direct shot |
| `error_radians` | Pattern error in radians before barrel spread |

Use `world.query` with `{"kind":["projectile"]}` to compare actual
trajectories with the intended shots.

The same option includes `command` beside `movement`. It reports the live
command datum, script index, numeric kind, actor origin and facing vector.
Kind 1 includes the destination point reference and radius. Kind 4 includes
the direction operand.

An absent or stale command gives null.

A missing, stale or non-biped unit gives null. An unreadable sample gives
`{"unreadable":reason}`. The field is absent by default.

`sector` is the actor's cached sector index in the active BSP when in
range, otherwise null; `location_cached` distinguishes a pending refresh
from a completed lookup. The observer only reads this cache. Retail
`0x0026c180` refreshes it, and `0x00297e15` passes its sector to the mesh
walk at `0x0026c590`, which bounds it against the mesh's sector count.

The behaviour ID comes from the top of the four-frame stack used at
`0x001a813d`; its label from the loaded executable's parallel name table
at `0x0046f0c8`. Combat status is the signed value the `ai_combat_status`
builtin reads per actor (`0x00276070`). `focus_object` follows the
actor's selected perception record to the object datum used at
`0x001b368a`; the fight behaviour reads the same record at `0x001af0c2`.
Compare it with the player's `unit` in `world.query` to see attention on
the player. A remembered object can stay selected after contact is lost.

## `net.replication`

`h2 agent net.replication` takes no parameters and returns, at one game
boundary, what the distributed simulation is replicating
(`crates/extensions/agent/src/net.rs`). It is the measuring method for the
probes of [ai-networking.md](../../live/actor-net/ai-networking.md); the types and
fields it names are in that page's
[notes](../../live/actor-net/notes/ai-networking.md).

| Field | Meaning |
|---|---|
| `world_mode`, `mode` | the simulation world's mode (`[0x4cf77c]+8`) and its name: `none`, `local`, `sync-server`, `sync-client`, `dist-server`, `dist-client`; null before the simulation exists |
| `distributed` | true in modes 4 and 5 |
| `objects` | per object tag group (`bipd`, `vehi`, `proj`, ...; `other` for a type outside the table): `{objects, with_entity}`, the live objects and how many have a replication entity (object body `+0xd4` is not -1) |
| `entities` | the sum of `with_entity` |
| `creature_type` | the registered creature probe slot, 17, or null when the definition is absent |
| `creatures` | live bindings `[{entity, type, object, updates}]`. `entity` includes the generation, and `object` is the local salted handle in the format used by `sim.objects`. `updates` counts movement operations the host writes to peer replication batches or the client applies over this binding's lifetime |
| `events` | `{total, by_type: [{type, name, count}]}`: replication events queued since the process started, by the engine's event type; types never seen are left out, and a type outside the table is counted under `other` with a null `type` |
| `traffic` | `{sent, sent_bytes, received, received_bytes, largest}`: the title's datagrams since the process started (`live_hle::traffic`) |

Event and traffic counts accumulate over the process lifetime. Divide
the difference between two calls by the ticks between their `at` stamps
to get a rate:

```sh
h2 agent net.replication > before.json
h2 agent wait '{"map_ticks":900}' 60000
h2 agent net.replication > after.json
```

The event counts come from the `agent-net` feature, an observer on the
engine's event entry (`SIM_EVENT_GENERATE`, `0xb5a70`);
`H2_FEATURES=-agent-net` leaves them at zero and the rest of the answer
unchanged. The engine calls that entry only in a distributed game. On a
host and a client of one game, `objects` answers whether an object the
host made reached the client: the host's `with_entity` rises and so does
the client's `objects` for that group.

## `actors.net`

`h2 agent actors.net` takes no parameters and returns the actor channel
of [ai-networking.md](../../live/actor-net/ai-networking.md) as this machine ran it
on the last tick (`crates/extensions/agent/src/actors.rs`). The game
publishes the report once a tick (`game::actor_net::report`): a
distributed host after it schedules its peers, a distributed client
after it takes the tick's packets.

| Field | Meaning |
|---|---|
| `role` | `host` on a distributed server, `client` on a distributed client, `off` elsewhere or with `-actor-net` |
| `tick` | the simulation tick of the report; null when `role` is `off` |
| `peers` | on the host, each Live tunnel peer with the channel, in id order: `{peer, bytes_per_second, packets, bytes, keys, digests, records, dropped}`. `bytes_per_second` is the bytes charged in the last 30 host ticks, headers included; the rest count since the peer connected. `records` includes repeated copies of lines and cues; `dropped` counts offered records the budget left out. Empty on a client and on a System Link host |
| `client` | on a client, `{actors, puppets, waiting, lines_waiting, mode_state_bytes, digest_misses, key_requested, diverged, host_log_head}`; null elsewhere |

On a client, `actors` counts the actors in the replica and `puppets`
lists those whose body has arrived through retail replication as
`{entity, character, squad, team, posture, unit}`, with `unit` the local
salted handle. `waiting` is the actors whose body has not arrived and
`lines_waiting` the dialogue lines waiting for their speaker.
`digest_misses` is the current run of disagreeing digests,
`key_requested` a key wanted and not yet asked for, and `diverged` the
channel closed for the match (`actor_channel_diverged`).
`host_log_head` is the last digest's host log head in 64 hex digits,
null before the first digest.

To check that both ends of a Live Firefight agree, read the host's
`firefight.state` `log.hash` and the client's `client.host_log_head`
within 30 ticks of each other:

```sh
h2 agent --socket "$HOST" actors.net
h2 agent --socket "$CLIENT" actors.net
```

## `world.raw`: an object's bytes, before and after

A game method, read only, no claim (`agent::raw::install`; reader
`crates/live/live-telemetry/src/raw.rs`). It exists to look for state a forced
crouch leaves behind ([superbounce.md](../../live/superbounce/superbounce.md)).

`id` is a `world.query` id or a bare object handle (`0xe54d02cd`, as
`sim.objects` and the log name one), which also reaches objects
`world.query` does not list, such as a cinematic's actors
(`raw.rs::handle`).
`world.raw {id, parts?, len?}` returns `id`, `datum` and `parts`, each
`{part, base, hex}` or `{part, missing}` (why: an unset pointer, a fault).
Each part is found through the one before it ([havok-runtime.md](../../engine/sim-havok/havok-runtime.md)):

| Part | Where | Bytes |
|---|---|---|
| `object` | the object's body (`player.N`: its unit) | the header's size (`+0x06`), else `len` (default `0x400`), at most `0x2000` |
| `physics_component` | body `+0xb4` into the component array | `0xa0` |
| `entity` | the component's first rigid body (`+0x70`, `+0x40`) | `0x200` |
| `motion` | entity `+0x3c` | `0x140` |
| `shape` | entity `+0x0c` | `0x80` |

`h2 agent raw-diff a.json b.json` needs no game: per part it prints the
32-bit words that differ, with their offset from the part's base, and
both as floats where they read as ones. A part on one side only, or whose
base moved, is listed, not compared. It reads what `h2 agent raw` prints,
or a `-` script's last line (`crates/apps/cmd-dev/src/agent_raw.rs`).

```sh
h2 agent raw player.0 > before.json             # world.raw {"id":"player.0"}
# ... force a crouch, walk out, stand ...
h2 agent raw player.0 > after.json
h2 agent raw-diff before.json after.json
h2 agent raw player.0 entity,shape              # some parts
h2 agent world.raw '{"id":"player.0","parts":["object"],"len":2048}'
```

## `world.poke`: replace bytes in one object part

`world.poke {id, part?, offset, hex}` (access: claim) writes 1 to 64 bytes
at a tick boundary. `id` and `part` use `world.raw`'s names; `part`
defaults to `object`. `offset` is a nonnegative byte offset from the
part's base; `hex` is two hex digits per byte. The whole range must fit
in the part `world.raw` reads with its default lengths.

The connection must hold `session.claim`. `sim.session` reports whether
the session allows host writes; a session refusal is `INVALID_REQUEST`
with `data.session`, and a request served between slices is `UNAVAILABLE`
when the session allows writes. The result has `id`, `datum`, `part`,
`base` (the part's first address), `offset`, `at`, and `before` and
`after` (the bytes at the offset, lowercase hex).

```sh
h2 agent poke <id> <part> <offset> <hex>    # takes a claim for its connection; offset decimal or 0x
```

## `havok`: the physics world

Game methods (`agent::havok::install`), read only, answered at a tick
boundary. Layout and evidence: [havok-runtime.md](../../engine/sim-havok/havok-runtime.md).

| Method | Params | Result |
|---|---|---|
| `havok.bodies` | `{near?, radius?, limit?}` | rigid bodies: `entity` (address, the key contacts use), `state` (`active`, `inactive`, `fixed`), `object` and `datum`, `pos`, `velocity`, `angular_velocity`, `inv_mass`, `mass`, `friction`, `restitution`, and `shape` where it reads: `addr`, `vtable`, `kind` (`capsule`: `a`, `b`, `radius`, `height`; `sphere`: `radius`; `transform`: `translation`, `child`; else `other`). `near` (an object id) keeps bodies within `radius` (default 5) of its body, nearest first, with `distance`; `limit` defaults to 64 |
| `havok.agents` | `{object}` | collision pairs and cached state ([below](#havokagents)) |
| `havok.contacts` | `{object?}` | contact constraints: `a`, `b` (`entity`, `object`, `datum`, `fixed` for the level and static bodies) and `points`: `pos`, `normal` (from `b` toward `a`, **S**), `distance` (negative is penetration), `impulse` (what the solver applied on its last step), `friction`, `restitution`. With `object`, only its contacts, with it as `a`. `filter`: the game contact filters' counts since the process started (`asked`, `rejected`, `unread` when a body could not be read and the lifted listener ran); a rejected contact can still be listed |
| `havok.digest` | `{}` (any field is refused) | the ordered heap walk ([havok-step.md](../../engine/sim-havok/havok-step.md#the-digest) lists what it covers): `digest` (16 hex digits, FNV-1a over every live byte and address), `bodies`, `constraints`, `pairs`, and `heap_used` (bytes in occupied pool slots). The arena hash does not cover the Havok heap, so this digest is what proves a physics rewrite; the sim report carries the same walk as its `havok.world` component |
| `havok.islands` | `{}` (any field is refused) | the island solve's counters since the process started ([havok-step.md](../../engine/sim-havok/havok-step.md#the-island-solve)): `solved` (islands whose solve ran in Rust: in the step shell `engine::havok_shell`, at its entry or inside an answered integrate), `declined` (islands the model declined: sent to the lifted solve, or in the shell a named `physics.solve` gap with the island left unsolved) and `fallbacks`, every reason in order with its `count`: `memory`, `overflow`, `motion`, `constraint`, `tables`, `solver`, `float`; and six answering arms ([havok-integrate.md](../../engine/sim-havok/havok-integrate.md), [havok-convex.md](../../engine/sim-havok/havok-convex.md)), each with `answered` (every call its model captures, from the first; the step shell runs the island integrate and the deactivation test inline, so their arms read 0 while it owns the step), `declined` (calls that ran the lifted entry) and its `fallbacks` by reason: `integrate`, the island integrate (`memory`, `action`, `motion`, `float`, `solve`, `monitor`, `unobserved`); `deactivation`, the deactivation test (`memory`, `deactivator`, `object`, `float`, `monitor`, `unobserved`); `convex`, the convex agent's process call (`memory`, `closest`, `points`, `float`, `monitor`, `unobserved`); `query`, the closest-feature query (`memory`, `shape`, `float`, `monitor`, `unobserved`); `point`, the add-point call (`memory`, `commit`, `float`, `unobserved`); and `commit`, the contact commit to its listener walk (`memory`, `full`, `first`, `grow`, `motion`, `island`, `float`, `unobserved`) |

```sh
h2 agent havok.agents '{"object":"player.0"}'
h2 agent havok.contacts '{"object":"player.0"}'
h2 agent havok.bodies '{"near":"player.0","radius":3}'
```

For a superbounce, poll `havok.contacts {object: player.0}` once a tick on
one `h2 agent -` connection next to `object player.0`: the contact with
`b.fixed` is the level, and `impulse` over the body's `mass` is the
velocity it gave. A type-`0x17` wrapper reports `kind: "other"` in
`havok.bodies`; its current pill is the pointer at `shape+0x30`
([Shapes](../../engine/sim-havok/havok-runtime.md#shapes)). A direct biped capsule's
`shape.height` tells standing from crouching.

### `havok.agents`

`object` is required. The reply has `object`, a stamp (`at`) and `agents`.

Each entry is a pair with an allocated agent on any rigid body of that
object. A live object with no such pair returns an empty list. A
malformed selector is `INVALID_PARAMS`; an absent object or a player
between lives is `GONE`.

- `entry`, `island` and `collidables: [a,b]` are guest addresses in native
  pair order. `object_side` is `a` or `b`, and `entity` is the requested
  object's participating rigid body. `other` identifies the partner
  entity, with its `datum`, object ID and fixed-island flag where
  available; it is omitted for a partner without an entity. `pair_word`
  keeps the last four bytes of the pair record.
- `cache` has `base`, `vtable`, `manager`, `kind` and `hex`. Addresses,
  keys and raw words are eight lowercase hex digits. `hex` is two digits
  per guest byte from `base`, including the allocation header and padding.
- A `bv_tree` or `welded_bv_tree` also has `tree`: `min` and `max` (the
  cached query box in the tree's frame) and, per immediate child, `entry`,
  `key`, raw `word_04` and its own `cache`. A type-1 structure MOPP key
  also has `surface`, the numeric collision BSP surface index. A filtered
  child is `kind: "empty"` with its shared header.
- A `convex` or `swept_convex` cache has a `convex` block: `vertices_a`
  and `vertices_b` (active support vertex IDs in that agent's dispatch
  order; for convex against tree, A is the convex body and B the selected
  tree shape), `contact_ids` (the child manifold's IDs in the shared
  manager), `separating_axis` and `separating_distance` (the bound used to
  skip a closest-feature search while positive; non-finite values are
  null). `swept_sides` on the swept agent records A in bit 0 and B in
  bit 1.
- Unrecognised agents are `kind: "other"` with their inline bytes. The
  bounds are 32,768 scanned pairs, 512 children per tree, 4 KiB per
  allocation and 256 KiB of raw cache bytes per request; a failed read or
  an exceeded bound is `UNAVAILABLE`.

To compare ticks around a crouch, match a child by its partner and
complete `key`, and record both agent bases to see replacements.
Allocators can reuse an address between samples, and the raw dump
contains pointers, unused slots and padding. A cached surface with an
empty manifold is still a candidate in the query box.

### `havok.pair.set`

`havok.pair.set {object, entry, word}` (access: claim) overwrites one
pair's word (pair `+0x0c`, [havok-runtime.md](../../engine/sim-havok/havok-runtime.md))
at a tick boundary. `entry` is the pair's `entry` from `havok.agents` for
the same object; without it, the write goes to the object's one pair
against a fixed body (the level). `word` is eight hex digits, as
`pair_word` prints them.

It writes only a pair `havok.agents` would list
for that object at that tick; another `entry`, or no single level pair,
is `GONE`, and so is an absent object or a player between lives.

The reply has `object`, `entry`, `before` and `after`. It needs the same claim and host-write session as `world.poke`
(`agent::havok::install_writes`; writer `set_pair_word` in
`crates/live/live-telemetry/src/havok_agents.rs`). It exists to test
whether the word a forced crouch leaves behind is what makes a superbounce
([superbounce.md](../../live/superbounce/superbounce.md)).

```sh
printf '%s\n' claim 'havok.pair.set {"object":"player.0","word":"fffffffd"}' | h2 agent -
```

## `superbounce`: the superbounce game type

`superbounce.state` (access: read; it takes no parameters and refuses any
with `INVALID_PARAMS`) answers from the state the
`superbounce` feature publishes each tick
(`crates/extensions/game-superbounce/src/superbounce_mode.rs`; wire types in
`crates/extensions/agent-proto/src/superbounce.rs`; registered in
`crates/extensions/game/src/agent_methods.rs`). The mode is described in
[superbounce.md](../../live/superbounce/superbounce.md#the-superbounce-game-type).

| Field | Meaning |
|---|---|
| `active` | the mode is on: the game's script requires `hud.superbounce` (Superbounce, Bounce Practice) and `superbounce.set` has not forced it off, or an editor's game has it forced on. Everything below is empty or `idle` while it is off |
| `primed` | at least one fixed level pair exists and every such pair reads −3 |
| `word`, `word_signed` | first fixed-pair word other than −3, otherwise −3, in hex and signed form. Absent without a pair or on a read fault. Zero alone does not show that all pairs are clear |
| `position` | the local player's position, world units |
| `nearest` | the bounce spot nearest the player: `distance` to its edge, `launch` (units/s), `fall` (units) and its `edge` |
| `scan` | `status` (`idle`, `scanning`, `ready`, `failed`), `map`, `error`, and the `bounce` and `crouch` spot counts |
| `airborne` | the local player's biped is off the ground (biped flags bit 0, as `world.object`'s `physics.airborne`); absent without a player |
| `vz` | the local player's vertical velocity, world units a second, up positive |
| `yaw` | the way the local player's unit aims, radians from +X toward +Y: the first-person camera's yaw |
| `velocity` | the local player's velocity, world units a second; absent without a player |
| `options` | the HUD's pieces this game, the Superbounce script's options as the variant set them: `targets` (`common`, `likely`, `all`) and the bools `velocity`, `alignment`, `miss_info`, `medals`, `second_bounce`, `approach_guide`, `charge_segments` ([superbounce.md](../../live/superbounce/superbounce.md#the-huds-options)) |
| `targets` | the seam targets ([superbounce.md](../../live/superbounce/superbounce.md#targets)): `mode` (`common`, `likely` or `all`: the option's value, or the kinds the player switched to with a double tap of the flashlight), `count` (the seams `mode` shows on this map), `tag` (the tagged seam's point; absent with none) `marked` (the seams with a target navpoint, two at most: `second`'s in the flight after a bounce, none otherwise; the set's other seams are lines on the map) and `second` (absent when empty: in the flight after a bounce, the seams it can reach, the best first, each with `at`, `time`, `steer`, `reach`, `speed`, `need`, `cost` and `caught`; [superbounce.md](../../live/superbounce/superbounce-game-type.md#the-second-bounce)) |
| `charge` | the charge meter: `phase` (`near`, `under`, `held`, `primed`, `lost`), `fill` (0, 1/3, 2/3, then 1 less `still_ticks` over 38 while primed, 0 while lost) and `still_ticks`; absent while hidden ([superbounce.md](../../live/superbounce/superbounce-landings.md#charge)) |
| `verb` | the prompt line's verb: `let_go_of_crouch` while `under`, `walk_out_to_stand` while `held`, `keep_moving` while primed and still for 19 ticks or more, `charge_again` for 150 ticks after a loss while no crouch step has begun |
| `lost_reason` | why the charge went, while `lost` and while the verb is `charge_again`: `stood_still` (the word left −3 after 30 still ticks or more), `crouched` (a crouch while primed), `unknown` (the word left −3 for another reason); absent otherwise ([superbounce.md](../../live/superbounce/superbounce-landings.md#charge)) |
| `nav_target` | the navpoint's target: `at` (the spot's stand point), `kind` (`crouch` while not primed, `strip` while primed: the chosen strip, [superbounce.md](../../live/superbounce/superbounce.md#floor-marks)), `distance` (world units), `fall` (a strip's drop, world units; 0 for a crouch spot) |
| `takeoff` | while primed on the ground, where to leave from for the chosen strip, on its floor ([The takeoff](../../live/superbounce/superbounce.md#the-takeoff)); absent when none is found. The world's bar is drawn there |
| `guide` | the [approach guide](../../live/superbounce/superbounce.md#the-approach-guide) on the seam the player is going for, absent while it is not shown: `seam` (its landing point), `call` (`off_line`, `lined_up`, `too_shallow`, `too_high`, `off_edge`, `no_drift`, `crouching`, `will_bounce`), `jump` (the player is on the ground: the landing is the jump's from the takeoff's line), `impact` (the pipper), `row` (the last free row), `ticks` to it and `speed` on it (units/s down), `caught` (within the catch), `deep` with `depth` (the margin under the depth cut; negative is too shallow) and `past` (the row's place past the edge along the drift), `across` (the speed along the drift), `chance` (the bounce's predicted [chance](../../live/superbounce/superbounce-guide.md#the-chance) in a fall, 0 to 1: the call's confidence) and `chance_capped` (the seam has no measured landing and `chance` was cut to 0.6), on the ground the [jump cue](../../live/superbounce/superbounce.md#the-jump-cue): `jump_in` (game ticks until the box says `Jump now`, 0 on the line, while it counts), `cue` (the box's words, settled: `Climb up`, `Walk to line`, `Jump in 0.7 s`, `Jump now` or `Walk off`) and `takeoff` (the [takeoff](../../live/superbounce/superbounce.md#the-takeoff): `at`, the line's centre on its floor, `heading`, the way to run over it, `half`, half the band along it, `speed`, the ground speed it is for, and `walk`, the cue is not a count), and `strength` (the fade, 0 to 1). The fields from `impact` to `speed` are absent with no landing by the seam, `deep`, `depth`, `past` and `across` on a seam with no drift, `chance` on the ground, while not primed, on a seam with no drift, with no landing by the seam and in a fall slower than 5.2 units/s, `impact` to `speed` on the ground too unless the cue counts, `takeoff` and `cue` in the air, while not primed and where no takeoff is found for the seam, and `jump_in` too while the cue is not a count. The guide is absent while not primed |
| `landing` | while airborne and falling toward a strip, the landing the assist predicts: `at` (at the strip's floor height), `verdict` (`on_slot`, `fixable`, `miss`), `speed` (the touchdown speed, units/s), the strip's `need`, `miss` (world units outside the slot, 0 inside) and `locked` (in the slot at `need` or faster: the [lock-on](../../live/superbounce/superbounce.md#lock-on) is red) |
| `last_landing` | the last touchdown within 0.5 of a strip, or primed bounce anywhere, filed when its launch window (the touchdown tick and the 3 after) closes, or a primed fall through a strip's floor, filed on the tick it crosses: `result` (`bounce`, `not_primed`, `missed`, `too_slow`, `no_bounce`, `through`), the touchdown's game `tick` (for `through`, the touchdown's it followed, else the crossing's) and the origin `at` on the tick before ([superbounce.md](../../live/superbounce/superbounce-landings.md#landings)) |
| `off_spot` | the local player's last 16 bounces no marked strip accounts for (none within 0.5, or outside the catch of the one there is), oldest first; absent when none: the touchdown's `tick`, the origin `at`, the `edge` of the scanned bounce spot within 0.5 (absent with none), `speed_in` and `launch` ([superbounce.md](../../live/superbounce/superbounce-landings.md#landings)) |
| `standing_fits` | whether the standing capsule fits at the player's origin, as `world.object`'s `physics.standing_fits`; absent before the scan is ready |
| `medals` | every player's medals this game, bots included ([superbounce.md](../../live/superbounce/superbounce.md#medals)): `players`, a row for each slot that has a chain or a medal (`player` the slot, `chain` its last chain's count, `live` whether its next bounce adds to it, `counts` each medal id's total), and `recent`, the last 8 awards, oldest first (`player`, `tick`, `chain`, `medals`: the ids, lowest first; and for a bounce `strips`, how many bounce strips were within 0.5 of its touchdown). The ids are `superbounce`, `double-bounce`, `triple-bounce`, `quad-bounce`, `chain-bounce`, `bouncetacular`, `bounced` and `monster-bounce` |

For `last_landing`, `off_spot` and the medal's `strips`, the 0.5-unit
radius discounts up to one tick of downward travel above the edge.
The horizontal catch and reported origin stay unchanged.

```sh
printf '%s\n' 'superbounce.state' | h2 agent -
```

`superbounce.set {"on": false|null}` (access: act) forces the mode off in
any game (`false`), or follows the game again (`null` or `{}`: its
script). `true` forces it on in a game an editor holds (`h2 play
--editor`; Studio's Walk here with Superbounce asks for it) and is
refused with `invalid_params` elsewhere, where only a game whose script
requires `hud.superbounce` runs the mode. The answer is
`{"mode": "on"|"off"|"game"}`.
The tick's on/off check runs every 30 ticks, so `superbounce.state` shows
the change within a second.

```sh
h2 agent superbounce.set '{"on":false}'
```

`superbounce.medal_test {"chain": N}` or `{"bounced": true}` (access: act)
files a bounce at chain count `N` (1 and up), or a Bounced, for the first
local player with a unit, by the chain's rule
(`bounce_model::bounce_medals_with`); `"monster": true` with `chain`
files it as a Monster Bounce. The chain is left at `N` and live,
as after a real bounce; a Bounced ends it. The award reaches the HUD (its
medal line and notification) and `superbounce.state`'s `medals` as a real
one does.

The answer is `{"player", "chain", "medals", "line"}`: the slot,
the count, the ids filed and the HUD's line (the highest medal's glyph and
words). It refuses with the mode off, with no local player, with `chain`
0, with both or neither of `chain` and `bounced`, or with `monster` and
`bounced`.

```sh
h2 agent superbounce.medal_test '{"chain":6}'
# {"player":0,"chain":6,"medals":["superbounce","bouncetacular"],"line":"\ue2a5 Bouncetacular!"}
h2 agent superbounce.medal_test '{"chain":2,"monster":true}'
# {"player":0,"chain":2,"medals":["superbounce","double-bounce","monster-bounce"],"line":"\ue2a8 Monster bounce!"}
h2 agent superbounce.medal_test '{"bounced":true}'
```

`superbounce.assist` (access: read; no parameters) says what the hold-X fall
assist did at its last pad read
([superbounce.md](../../live/superbounce/superbounce.md#hold-x-the-fall-assist);
`crates/extensions/game-superbounce/src/superbounce_assist.rs`).

| Field | Meaning |
|---|---|
| `active` | the superbounce mode is on; the assist works only then |
| `enabled` | the player's `superbounce.fall_assist` setting is on; the assist is opt in and never steers while it is off |
| `test_hold` | `superbounce.assist_test` is holding the button |
| `engaged` | the assist steered the player at its last read |
| `reason` | why. Engaged, how the strip was chosen: `kept` (the strip the read before steered onto, still in reach), `marked` (the strip the HUD marks) or `nearest` (the strip the predicted landing misses by least, one the fall is fast enough for first). Held and not engaged: `not_falling`, `no_strip` (none within 6 units), `refused` (every strip near was) or `no_body`. Else `not_held`, `off` (the setting) or `inactive` (the mode) |
| `target` | the chosen strip's stand point, world units |
| `point` | the point of that strip being landed on: the stand point moved along the strip to where the fall comes down |
| `aim` | the point being aimed at, a little before `point` along the drift (X, Y) |
| `landing` | where the player lands if the stick is let go (X, Y) |
| `fall_time` | seconds until touchdown at the strip's height |
| `stick` | the left stick sent to the guest, `[x (right), y (forward)]`, -1 to 1 |
| `from`, `velocity` | the player's origin and velocity at the read; absent while the button is up |
| `candidates` | the strips judged at the read, while the button is held: the chosen one, the others in reach, then the refused, nearest first, at most 12 |
| `chose` | the read the assist last engaged on, the choice at the press: `target`, `point`, `reason`, `from`, `velocity` and `candidates`. Kept after the button is let go, until the next engagement |

`target` to `stick` are absent while not engaged. A candidate:

| Field | Meaning |
|---|---|
| `stand` | the strip's stand point, world units |
| `verdict` | `chosen`; `passed` (in reach, another was chosen); or why it was refused: `above` (not below the player), `long` (a fall over 3 s), `far` (over 3 units sideways), `out_of_reach` (the stick cannot bring the landing onto it in the time left), `covered` (a floor is between the player and it) or `walled` (something solid is between) |
| `distance` | from the player to the strip's edge, sideways, world units |
| `speed`, `need` | the touchdown speed the fall to it gives, and the speed it needs, units/s |
| `point`, `fall_time`, `miss` | in reach only: the point of the strip to land on, the seconds to it, and how far the coasting landing misses the aim |

A wrong pull shows in `chose`: the strip it took, why, and what it made
of the strip the player meant.

`superbounce.assist_test {"hold": true|false}` (access: act) holds the
assist's button as if it were pressed, so an agent can try the assist
without a pad: with the mode and the setting on, a player in the air above
a strip in reach is steered while it is `true`. The answer is
`{"hold": bool}`. It holds until set `false`. The setting is turned on and
off with `settings.set`, live.

```sh
h2 agent settings.set '{"key":"superbounce.fall_assist","value":true}'
h2 agent superbounce.assist_test '{"hold":true}'
h2 agent superbounce.assist
```

`superbounce.verify {kind, ...}` (act) returns a plan immediately. The
game runs one batch at a time, up to 32,768 trials. A scan needs the mode
on and `superbounce.state`'s `scan.status` ready. Explicit `points` skip
the scan.

Crouch and drop trials require `agent-calls` for teleports.
See [Verifying spots](../../live/superbounce/superbounce-landings.md#verifying-spots)
and the [Ascension test](../../live/superbounce/superbounce-landings.md#exploratory-ascension-test).
The implementation is `crates/extensions/game-superbounce/src/superbounce_verify.rs`
and the wire types are `agent_proto::superbounce::Verify*`.

| Param | Meaning |
|---|---|
| `kind` (required) | `crouch` tests a walking prime, `drop` tests a landing, `route` runs a bot's full `bots.bounce_to` route |
| `spots`, `max_spots` | Scan indices by descending score. Without indices, take the first 12 non-failed spots. An explicit limit includes failed spots |
| `near`, `nearest_only` | Select stands within 0.1 world units of any supplied `[x,y,z]`, in scan order. With `nearest_only:true`, take the closest unused match per point in input order. The request skips unmatched points and fails if none match |
| `points` | Explicit `{stand,out?,edge?,drift?,need?}` objects. Choose only one of `spots`, `near` and `points` |
| `seat` | Default `player.0` uses the first pad and needs `superbounce-assist`. Select a brain-driven bot by name, handle or `player.<n>`. Routes require one bot |
| `seats` | Instead of `seat`, request 1–15 bots for crouch or drop, capped at the number of distinct spots. Each spot stays on one bot. Existing bots come first. Adding temporary bots requires a local host. The batch removes those it added when it ends |
| `turns`, `distances`, `offsets` | Crouch approach in degrees `[0,25,-25]`, distances out `[0.3,0.6]`, XY offsets `[[0,0]]` |
| `across`, `along`, `heights` | Drop grid in world units from the edge midpoint toward the drift `[-0.1,-0.05,0,0.05,0.1]`, along the edge `[0]`, and above stand height `[3.40,3.45,3.50]` |
| `prime` | First fall only. `set` requests −3 (default), `none` requests 0 for a control, `keep` leaves the word alone |
| `carry`, `drift_stick` | First fall only. Signed speed along the drift (−3 to 3 units/s) or stick input along it (0 to 1). Default carry is 0.38. Specifying a stick disables the default carry. Use `carry: 0` for vertical drops |
| `follow_rise` | Include the final ascent in the measured path until the apex or 600 ticks. Defaults to false |
| `chain` | Drop only. Follow 1–6 consecutive launches on the same body, including the first (default 1) |
| `settle_ticks`, `hold_ticks`, `out_ticks`, `fall_ticks`, `route_ticks` | Defaults 20, 15, 30, 120 and 3600. For `chain` above 1 the fall budget defaults to 600 ticks per flight |
| `to`, `mode`, `repeat` | Route target (default 6 units above the stand), `help` or `fun` (default), attempts per spot (3) |
| `trace` | Trial index to record tick by tick (`t`, `phase`, `pos`, `vz`, `airborne`, `request`, `crouch_button`, `crouch`, `standing_fits`, `word`) |
| `save` | Write verdicts on completion (default true). Explicit points, routes and `prime:"none"` drops cannot save |
| `dry_run`, `brief` | Plan only (`job:0`, no bots added), or omit the start reply's `trials` list. Both default to false |

The reply gives `job`, `kind`, `map`, `seat`, `seats`, `spots`, `total`,
`estimated_ticks`, `dry_run` and, unless brief, `trials`. Each spot has
`kind`, `stand`, `status`, `score` and a scan `index` when applicable.
A trial's `spot` indexes the reply's `spots` array. It also gives
`start`, `offset` and, where applicable, `yaw`, `distance` and `height`.

`superbounce.verify_status {wait_ticks?, brief?}` (read) reports the
latest `job`. It waits up to 290 ticks or until the batch ends, default
zero. Check `state` (`none`, `running`, `done`, `failed`, `cancelled`),
`done` against `total`, `current`, `seats` (each seat's `name`, `trial`, `spot`, `phase`,
`done` and `queued` counts), `lines`,
`trace`, `saved` (file path) and `error`.

Set `brief` independently on start and status. Brief status omits
`trials` and retains the spot results and any highlight.

- `results` gives each spot's `planned`, `running`, `trials`, `ok`,
  `status` (`proven`, `failed`, `untried`), `best` and failure counts
  `why`. For successful drops, `best_chain` is the longest run, `chains`
  counts runs of two or more, `monsters` counts Monster launches, `peak`
  is the highest launch speed in units/s and `stops` groups endings.
- Optional `highlight` gives one completed drop's `trial`, `spot`,
  `positions` sampled each game tick from release, `launches` and `stop`.
  Longest chain wins, then highest peak, then lowest trial index.
  A path with no launches can show a miss.

Full `trials` include crouch evidence (`crouched_first`, `under`, `forced`,
`primed_tick`, `primed_at`, `closest`) or a bot's `route`, `steps` and
touchdown. A drop's `contact_tick`, `speed_in`, `vz_out`, `landed_at`,
`word_before`, `landing` and `ok` describe the first attempt.

Each confirmed launch in `launches` gives `tick` from release, `at`, `speed` in units/s
and `monster`. `stop` says how the run ended, for example `complete`,
`grounded`, `through` or `timeout`. A short chain can still have `ok:true`.

Both actions below accept an optional `job`. Pass the start reply's ID
to guard against acting on a replacement batch. A mismatch is refused.
Omitting it targets the latest batch.

- `superbounce.verify_cancel {job?, brief?}` releases the seats and
  returns the report. A cancelled batch writes nothing.
- `superbounce.verify_save {job?}` writes eligible verdicts after `done`,
  including a batch run with `save:false`, and returns a brief report.
  Check `saved` for a file path. A failed retest preserves prior proof.

```sh
h2 agent superbounce.verify '{"kind":"crouch","dry_run":true,"save":false}'
h2 agent superbounce.verify '{"kind":"drop","seats":3,"chain":2,"brief":true,"save":false}'
h2 agent superbounce.verify_status '{"wait_ticks":290,"brief":true}'
```

`superbounce.view` (access: read; no parameters) says what the bounce
view shows ([superbounce.md](../../live/superbounce/superbounce.md#the-bounce-view);
`crates/extensions/game-superbounce/src/superbounce_view.rs`; wire types in
`crates/extensions/agent-proto/src/superbounce_view.rs`), as of the last
tick, timed now:

| Field | Meaning |
|---|---|
| `active` | the superbounce mode is on; everything below is empty while off |
| `mode` | `none`, `pulse` (a tap's pulse still shows) or `hold` |
| `button` | the flashlight action at the last tick |
| `test_hold` | `superbounce.view_test` is holding |
| `pulse_age`, `pulse_front` | seconds since the pulse left, and its ring's distance from the player in world units; absent without a pulse |
| `grow` | the tracker's growth into the map, 0 to 1 |
| `spots`, `marks`, `hidden`, `tested` | the spots the view knows, those marked in the world now, of those the ones behind a wall, and those with a line-of-sight answer |
| `tracker` | `enabled` (the variant shows the tracker), `range` (world units) and `blips`, the next spot and then the one after it, at most two: each `kind` (`bounce` or `crouch`), `proven`, `x` and `y` (right and ahead over the range; on the unit circle when out of range), `level` (`same`, `above`, `below`), `rim` (out of range) and `nav` (the next spot) |
| `map` | while held or shrinking: `floors`, `edges` and `pairs` drawn, and its `blips` over the map's 50 m |

`superbounce.view_test {"mode": "pulse"|"hold"|"none"}` (access: act)
drives the view with no pad: `pulse` fires a pulse at the next tick,
`hold` holds until `none`, `none` lets go and stops the pulse. The answer
is `{mode, test_hold}`. Refused while the mode is off.

```sh
h2 agent superbounce.view_test '{"mode":"hold"}'
h2 agent superbounce.view
h2 agent superbounce.view_test '{"mode":"none"}'
```

`superbounce.ghosts` (access: read; no parameters) lists the loaded
map's ghost runs: recorded runs that bounced off a spot, the best of
each spot, kept in `<map>.ghosts` in the bots directory
([superbounce.md](../../live/superbounce/superbounce.md#ghost-runs)). Wire types in
`crates/extensions/agent-proto/src/superbounce.rs`; the game side is
`crates/extensions/game-superbounce/src/superbounce_ghost.rs`.

| Field | Meaning |
|---|---|
| `active` | the mode is on |
| `map` | the map the runs are for, once the mode has ticked on one |
| `file` | the ghosts file's path, once there is a bots directory |
| `error` | why the file could not be read (another version, a bad line); it is not written over then |
| `ghosts` | each run: `index` (what `superbounce.ghost_show` takes), `at` (the spot's stand point), `landing` (the touchdown origin), `source` (`bot`, `verify` or `player`), `ticks` (30 a second), `launch` (units/s up out of the bounce), `crouch_primed` (it primed itself with a crouch), `presses` (`frame` and `button`, `crouch` or `jump`) |
| `looked_at` | the run whose spot the first local player looks at |
| `prompt` | the prompt line's ghost verb, as the HUD writes it (X's glyph, U+E102; B's, U+E101, on the Bumper Jumper layout) |
| `playing` | the playback: `index`, `seconds` since it started by the clock, the run's `tick` then (with the fraction to the next), the figure's `at`, and `done` once it holds on its last frame; absent when none plays |
| `recorded` | runs kept (a new best for their spot) since the game started |

`superbounce.ghost_show {spot?, stop?}` (access: act) plays run `spot`
once from its start, or the run looked at without `spot`; `{"stop":
true}` stops the playback. It answers `playing`, the `index` and the
run's length in `ticks`. Refused while the mode is off, with no map, for
an index the map has no run at, or (to play one) without the
`superbounce-ghost` feature, which is off by default.

```sh
h2 agent superbounce.ghosts
h2 agent superbounce.ghost_show '{"spot":0}'
h2 agent superbounce.ghost_show '{"stop":true}'
```

`superbounce.reload {map?}` (access: act) re-reads a map's `<map>.spots`,
`.learned`, `.verified` and `.ghosts` from the bots directory, for the
loaded map without `map`, and republishes them the way a map load does,
with no restart: the bots' spot table and its generation (the brains read
their spots again), and the mode's own copy of the loaded map's spots,
which its marks, HUD, assist and tracker read. The `.spots` file is taken
when it is the current scanner's (its map fingerprint is not checked); a
missing, damaged or other-version one leaves the scan as it was, and
`spots_file` says so. The mode keeps its own scan of the loaded BSP, so a
changed `.spots` reaches the bots and a changed `.verified` or `.learned`
reaches everything. The call runs on the game thread at a tick boundary.

The answer is `map`, `dir`, `spots_file` (`read`, `absent` or
`unread: <why>`), `before` and `after` (the scan as the bots keep it with
the files applied: `total`, `crouch`, `slot`, `crease`, `vee`, `busy`,
`likely`, `proven`, `failed` and `marked`), `verified_entries`,
`learned_entries`, `ghosts_before`, `ghosts_after` and `mode_updated`.
Refused with no map and no `map`, or with no bots directory. Game side:
`crates/extensions/game-superbounce/src/superbounce_reload.rs`,
`bots::spots::reload_in`.

`superbounce.tune {bounce_speed?, catch?, launch_gain?}` (access: act)
sets live overrides of the model's constants: the touchdown speed every
seam needs (`superbounce::speed::BOUNCE_SPEED`, above 0), the catch
(`superbounce::CATCH`, world units, 0 up to but not including 1) and the
launch gained per unit/s over the threshold (`speed::EXCESS_GAIN`, 0 or
more). A key left out stays as it is and `null` clears its override. Every
key is checked before any is applied, and an unknown key is refused.

The model reads each constant through one accessor
(`superbounce::speed::bounce_speed`, `excess_gain` and
`superbounce::catch`, over `superbounce::tune`), so an override reaches
the scan's `need`, the launch, the landing verdict, the assist and the
bots at once. Overrides live in memory only and are gone with the
process. The answer is `bounce_speed`, `catch` and `launch_gain`, each
`{value, source}` with `source` `default` or `override`.

```sh
h2 agent superbounce.reload
h2 agent superbounce.reload '{"map":"zanzibar"}'
h2 agent superbounce.tune '{"bounce_speed":5.0,"catch":0.15}'
h2 agent superbounce.tune '{"bounce_speed":null,"catch":null,"launch_gain":null}'
```

## `pogo`: Superbounce's Pogo Stick

`pogo.state` (access: read; no parameters) says what the Pogo Stick is
doing ([pogo-stick.md](../../live/superbounce/pogo-stick.md);
`crates/extensions/game-superbounce/src/pogo_agent.rs`; wire types in
`crates/extensions/agent-proto/src/pogo.rs`), as of the last tick:

| Field | Meaning |
|---|---|
| `active` | the superbounce mode is on; `riders` is empty while off |
| `option`, `style` | the script's `pogo` and `pogo_style` options as the variant set them: whether a spawn is given a stick, and which look (`unsc`, `covenant`, `forerunner`) |
| `map` | the loaded map's name; absent without one |
| `weapons` | the three sticks' weapon tags in the loaded map, in the order `unsc`, `covenant`, `forerunner`; empty when the map does not carry the kit (the `pogo` feature off, or the map refused), and then no stick is given |
| `riders` | Stick holders, local first. Each has `player` (slot), `local`, `unit` and `weapon` (object handles), `style`, `phase` (`carried`, `mount`, `ride`, `compress`, `spring`, `dismount`) and `posed` (carry or riding pose requested) |
| Rider `charge` | Pogo charge level (0–9). The weapon HUD reads this as a fraction of nine. A confirmed launch adds one, a Monster adds two. The pack empties on landing after a Flair or on unequip. Independent of the crouch meter in `superbounce.state` |
| Rider pose | `mounted` (hands to stick), `compress` (piston travel), `flare` (fades from 1 on a bounce) and `tuck` (legs out to knees tucked) range from 0 to 1. `squash` is positive on impact and negative on rebound. `lean` runs from −1 (foot forward on descent) to 1 (nose forward on ascent) |
| Rider `trick` | Absent between tricks. Gives `id`, `name` and `progress` from 0 to 1 |
| `camera` | `on` means a local player holds a stick. `drawn` describes the last frame and stays false headless, in split screen, under another host camera or without clearance. `fallback_frames` counts frames using the body's eye and aim |
| Camera motion | `room` gives clearance up to one normal boom. `share` gives the eased fraction of the requested reach. `reach` is the eased trick multiplier (1–1.45), limited by clearance when drawn. `dip` is the landing kick down in world units (0–0.09) |
| `tricks` | IDs accepted by `pogo.test` include `no_hander`, `can_can`, `bar_spin`, `superman`, `backflip`, `double_backflip`, `front_flip`, `heel_clicker`, `three_sixty` and `flair` |

`pogo.test {"trick": "<id>"}` (access: act) shows a trick from its start
on the first local player's stick, whatever that player is doing: on the
ground the player is shown on the stick for the trick's length. It is
presentation only: no bounce is filed, and nothing is sent or recorded.
The answer is `{player, trick, name}`. Refused while the superbounce mode
is off, for an id that is no trick, and when no local player holds a
stick.

```sh
h2 agent pogo.state
h2 agent pogo.test '{"trick":"backflip"}'
```
