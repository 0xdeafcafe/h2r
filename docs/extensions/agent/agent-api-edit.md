# Agent API: live tag edits, menu methods and the paired editor

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## `edit` and hot `render`: live tag and shader changes

Host methods answered where the game's host registers them
(`crates/extensions/agent/src/hot.rs`, names in `crates/extensions/agent-proto/src/hot.rs`).
The design, the override directory and the rules are in
[hot-iteration.md](../../platform/hot-render/hot-iteration.md). The override directory
is `$H2_RENDER_OVERRIDES`, else `render-overrides` in the cache directory.

| Method | Access | Params | Does |
|---|---|---|---|
| `edit.map` | read | `{known_epoch?}` | `{at,name,file,checksum,scenario,epoch,session,bsp}` for the loaded map. File and checksum can be null. `bsp` is the loaded structure BSP's index in the scenario's block (`-1` before one loads, null when unreadable): the one BSP whose region is in guest memory. Session includes `writes` and the refusal reason in `why`. A multiplayer host with an unknown peer count reports `writes:false` and `why:"multiplayer host peer count is unknown"`. |
| `edit.tags` | read | `{group?, name?, limit?}` | the loaded map's tags: `tag`, `group`, `name`, `address`, `size`, `defined` |
| `edit.get` | read | `{tag, group?, path?, epoch?}` | a field by path (`postprocess[0].colors[1].color`), or an element's fields; `tag` is a datum or a name |
| `edit.read` | read | `{epoch,at,len}` | Reads `len` bytes (1–524288) at numeric address `at` inside one loaded tag. Returns `{at,holds_bytes}` with lowercase hex bytes. |
| `edit.batch` | act | `{writes,label?,epoch?,confirm_peers?}` | `{id,applied,changes,unbacked?}` at one boundary. Each batch has one journal entry with its ID, optional label and changed `fields`. `unbacked` (a reason) when the loaded map has no bytes the VFS serves: the guest took the writes, the native world will not show tag or shader edits ([realtime-edits.md](../../apps/studio/realtime-edits.md), "The native refresh"). |
| `edit.set` | act | `{tag, group?, path, value, epoch?, confirm_peers?}` | writes the field now, journalled; returns the change |
| `edit.changes` | read | none | the current epoch’s journal, including original `was_bytes`, `new_bytes` and current `holds` as hex |
| `edit.paths` | read | none | `{in_place, refresh, reload, skipped}`: how the native copies took live edits since the game started, by path ([realtime-edits.md](../../apps/studio/realtime-edits.md), "Applied paths"). Each is logged at debug under `live_edits`. |
| `edit.revert` | act | `{id?,epoch?,confirm_peers?}` | restores a change or batch, or the whole journal in reverse order. `reverted[]` gives `id,at,tag,path,value,holds_bytes` for each restored field. `dropped[]` gives `id,at,tag,path,why,holds_bytes` for each field left alone. Addresses are numeric. Observed bytes are hex, or null when the field belongs to another map. |
| `render.settled` | read | `{since_tick}` | `{settled, tick, scene_tick, pending}`: whether an edit taken at `since_tick` (the `at.tick` of `edit.batch`'s answer) shows ([Settled](#settled)) |
| `render.overrides` | read | none | the override directory, what is loaded and how each fared |
| `render.reload` | act | `{dir?}` | reads the directory again (`dir` moves it) |
| `render.programs` | read | `{vertex?, limit?}` | the translated programs, by id |
| `render.dump` | act | `{program?, to?}` | writes translated WGSL, the start of an override |
| `render.param` | act | none, `{name}`, `{name, value}` | lists, reads, sets (`value: null` resets) a parameter: an override's, `sun.*` ([the live sun](agent-api-render-passes.md)), and `clouds.<field>`, one per field of the map's cloud layer (`clouds.coverage`, `clouds.wind.x`, `clouds.sun_tint.r`; NaN, the default, is the map's item's), set over the loaded layer live ([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live"; `render.clouds` dumps the layer in force as YAML) |
| `render.toggle` | act | none, `{name, on}` | lists, sets (`on: null` resets) a toggle: `overrides`, one `pass.*` per native pass ([Pass toggles](#pass-toggles)), `structure.*` for structure layers and parts ([Structure toggles](#structure-toggles)), `light.*` for light layers and single lights ([Light toggles](#light-toggles)), and `clouds.hide_painted` ([Cloud toggles](#cloud-toggles)) |

All three edit writes check the session at the game boundary. Co-op, clients,
matchmade or other-hosted Live games, film playback and unknown sessions
refuse writes. A System Link or Live custom game host with remote peers requires `confirm_peers` equal to the current total peer
count. A client can pass `known_epoch:null` to `edit.map` to include the loaded
tag datums in `loaded`, then send its cached epoch to receive the table only
after a cut. An epoch pins a write or field read to the map reported by `edit.map`.
A BSP switch revalidates the journal against surviving tag allocations.
A map load or state restore clears it. During reverse revert, a field changed
by the game protects its whole byte range. Older overlapping fields stay as
the game holds them and appear in `dropped`.

The edit queue compares the session's map name with the name telemetry
derives from the active slot and cache header. Before applying an edit
it rechecks both the qualified name and the original header bytes,
along with the checksum, scenario, simulation and squad.

`edit.map.file` and the telemetry map identity follow the **source path
recorded by the active cache slot**. The host resolves a direct `T:` or
`W:` path through the guest's mounted drive link. A DVD slot can carry a
map with a different header name. An installed package with that header
name cannot shadow the DVD source. For an editor copy, `file` names the
immutable host generation for the current activation. When the slot
cannot identify an ordinary map, the host looks up the cache name. Ask again after a
reload before opening a path from an earlier reply.
After the first successful file binding, external Live sign-in gives the
reason “An editor map was loaded. Restart the game to sign in to Xbox
Live.” This applies even after switching maps.

Each batch write takes either `{tag,group?,path,value,was?}` with typed values,
or `{at,value,was?}` with hex bytes. An address is a u32 or a `0x` string.
The entire address range must fit one loaded tag, or one block moved into
the edit arena ([Block moves](#block-moves)). Overlapping writes are
refused. If the game already holds the requested value the write succeeds.
If it holds neither value, error 8 (`MISMATCH`) returns `data.fields` with
`at`, `tag`, `path`, `was`, `holds` and `holds_bytes`. The entire batch and
journal stay untouched.

```sh
h2 agent edit tags weap
h2 agent edit get <tag name> <path>
h2 agent render toggle <name> off
```

Tag names come from the name table of the map the game loaded, read as the VFS
serves it (`map_override::active_map_bytes`, `hot_glue::map_tags`; the
simulation's `sim_bridge::tag_names`, which names `audio.requests` and
`audio.voices`, reads the same bytes at each start, so the two agree): a map file's
host region, a rewrite's bytes, or a store level's image
([asset-store.md](../../games/h1/asset-store.md), "Build on load"), which has no
host file and names every tag by its store path
(`halo1\weapons\assault rifle\assault rifle`). `edit.tags` answers
`names: true` when the table is read ([`world`](agent-api-world.md#world-what-is-in-the-level)).

### Settled

`render.settled {since_tick}` says whether the game has shown what it
took at tick `since_tick`: `settled` is true once a tick has ended past
it, no native consumer has a live-edit refresh queued
(`render_bridge::native_edits::pending`), and, where the native renderer
seals scenes, the last sealed scene's tick (`scene_tick`) is past it too.
`pending` names the consumers still queued: `world`, `objects`,
`first_person`, `lights`, `decorators`. With no renderer the tick alone
counts. A paused game does not settle until it steps.

The method is in
`crates/extensions/game-render/src/render_agent.rs`, the rule in
`agent_proto_render::SettledReply::of`. Studio's `tune.apply` polls it
([agent-api-live.md](../../apps/studio/agent-api/agent-api-live.md)).

```sh
h2 agent render.settled '{"since_tick":1200}'
```

### Pass toggles

Each native pass an object, a particle or the fog goes through is a `render.toggle` that skips
it live, for finding which pass draws a fault. All start on; nothing is
saved.

| Toggle | Off skips |
|---|---|
| `pass.objects` | layer 3's object run and the object items of layers 1, 5, 7, 8, 20 |
| `pass.transparent_objects` | object draws in the sorted transparents (layer 15, 17, holograms) |
| `pass.speaking_overlay` | the speaking-unit overlay pose (`setup/overlay.rs`): the sim's pose draws instead |
| `pass.first_person` | the first-person models and their layers |
| `pass.decorators` | decorators |
| `pass.sky` | the sky's model run and its reflection |
| `pass.water` | water and the ocean, including the BSP water stage (`h3 water`) |
| `pass.shadows` | object shadows, the shadow filter and the private casters |
| `pass.post` | the screen effects and the post glow |
| `pass.particles` | every particle system: the whole particle stage (`frame_graph/particles.rs`) |
| `pass.particles.distortion` | only the `Blend::Distortion` systems of the particle stage; the others draw |
| `pass.fog` | the fog: the screen quad or depth-ramp strip (`0x00025d50`), the layer-16 fog passes and the patchy fog's fans (`0x00025dc0`) |
| `pass.weather` | the weather plates of the ribbon stage (`frame_graph/ribbons.rs`): the sheets drawn over what lies beyond their depth; the stage's contrails, effect quads and billboards still draw |

A stage names its pass with `Stage::pass`
(`crates/engine/native-render/src/stage.rs`) and the frame graph skips
it (`frame_graph.rs`, `Walk::stage_with`). The switches are bits in
`crates/engine/native-render/src/passes.rs`; the game declares the
toggles with `Hub::declare_toggle_with` in
`crates/extensions/game-core/src/hot_glue.rs`. A layer stage that mixes
structure and object runs drops only the object runs.

```sh
h2 agent render toggle pass.speaking_overlay off
h2 agent render toggle pass.speaking_overlay reset
```

### Structure toggles

The structure's own parts (the BSP's clusters and instanced placements)
can be hidden by layer or one part at a time, to check which draw a
`render.pick` named. All start on; nothing is saved. Objects are not
touched: `pass.*` switches those.

| Toggle | Off hides |
|---|---|
| `structure.layer<N>` | the structure parts of layer `N`. Listed for layers 1, 3, 5, 7, 8, 15 and 20; any `N` below 32 is accepted. Layer 3 is the world pass, 15 the sorted transparents, the rest the layer passes. The fog (16) and water (6) edge passes are not switched. |
| `structure.cluster<C>.part<P>` | part `P` of cluster `C` in every layer it draws in |
| `structure.instance<I>.part<P>` | part `P` of instanced placement `I`, likewise |

The layers are declared up front. A cluster or placement part is made by
the first `render.toggle` that names it (`Hub::declare_toggle_family`,
`crates/platform/hot-render/src/lib.rs`), then listed like the rest;
`on: null` shows it again. A name that is none of these is refused with
why. The switches are in
`crates/engine/native-render/src/structure_toggles.rs`, read where the
layer-3 selection is made (`native_world_glue.rs`, `draw_scene`) and where
a layer pass records (`native_layers_glue.rs`, `LayerViewPass::record`).
A layer pass that hides some of its structure parts drops the position of
its structure-target copy, so a layer that samples that copy can look
different besides the missing part.

```sh
h2 agent render toggle structure.layer15 off
h2 agent render toggle structure.cluster7.part2 off
h2 agent render toggle structure.cluster7.part2 reset
```

### Light toggles

Light passes are switched live to find which light or layer draws a lit
fault. All draw at start; nothing is saved.

| Toggle | Off skips |
|---|---|
| `light.layer12` | every light's layer 12 passes (diffuse) |
| `light.layer13` | every light's layer 13 passes (specular, which reads the alpha layer 12 wrote) |
| `light.skip<N>` | every pass of light `N`: its shadow layers and layers 12 and 13 |

A light is numbered in the order its origin (the frame's first three
words) was first drawn; `render.lights` lists the numbers with their
positions, and with `H2_NATIVE_VERBOSE` set the game also logs `light N at
(x, y, z)` (target `native_lights`) on that first draw. An origin within
`light_toggles::TOLERANCE` (0.01 world units) on every axis of a
numbered one is that light, so a light the game recomputes each frame a
few low bits apart keeps its number. A moving light has a new origin
each frame, so the numbers stop at `light_toggles::NUMBERED` (4096)
origins: a light at a later new origin has no number, which a warning
names once. `light.skip<N>` is made by the first
`render.toggle` that names it (`Hub::declare_toggle_family`). The switches
are `crates/engine/native-render/src/light_toggles.rs`, read in
`RunPass::draws` (`native_lights_glue.rs`); the toggles are declared in
`crates/extensions/game-core/src/hot_glue.rs`.

```sh
h2 agent render toggle light.layer13 off
h2 agent render toggle light.skip3 off
```

### Cloud toggles

| Toggle | On (the default) | Off |
|---|---|---|
| `clouds.crossfade` | while the volumetric clouds draw, the sky's painted cloud layers the map's item lists are left out, or with its `keep_painted` fade out over its blend band (`blend_low_deg` to `blend_high_deg` of elevation) as the volume fades in, in the view, the clouds' sky cube and the live probe | both draw whole at every elevation, for an A/B; the painted shape has no painting to take its shape from, so the procedural weather draws ([clouds.md](../../engine/native-render/post/clouds.md#the-painted-shape)) |

The switch is `sky_clouds::set_crossfade`, read where the
sky records its draws (`level_objects::sky::faded_parts`); the
toggle is declared in `crates/extensions/game-core/src/hot_glue.rs`
([clouds.md](../../engine/native-render/post/clouds.md#the-painted-clouds)).
`render.clouds`'s `painted` says whether a layer is hidden or crossfades now, and over which band.

```sh
h2 agent render toggle clouds.crossfade off
h2 agent render toggle clouds.crossfade reset
```

### Raw edits

Section vertices and indices and bitmap pixels live in the map files' raw
blocks, not in the tags, and a structure BSP that is not loaded lives in
its region of the map file alone. These methods write them live, through the raw
overlay that both the guest's page-ins and the native loaders read. The
design is [realtime-edits.md](../../apps/studio/realtime-edits.md). The methods
are in `crates/extensions/agent/src/hot.rs`, the editor half in
`crates/extensions/hot-tags/src/raw.rs`, the overlay in
`crates/runtime/vfs/src/map_override/overlay.rs` and the game's glue in
`crates/extensions/game-core/src/hot_glue.rs`.

| Method | Access | Params | Result |
|---|---|---|---|
| `edit.batch` | act | adds `raw: [{owner, offset, bytes, was?}]` and `evict: [owner]`; `writes` may be left out when either is given | adds `raw: [{owner, offset, resident, refresh}]` and `evicted: [owner]` |
| `edit.raw.append` | act | `{file?, bytes, align?, epoch?, confirm_peers?}` | `{id, pointer, len}` |
| `edit.stage.put` | act | `{stage?, bytes}` | `{stage, len}` |
| `edit.overlay` | read | none | `{entries, bytes, appended, appended_bytes, metadata, metadata_bytes, files, owners}`: raw runs, appended extents and metadata runs (copies of tag writes; docs/apps/studio/realtime-edits.md, "The edit overlay") |

`owner` is `{section: {tag, kind, index}}`, with `kind` one of `cluster`,
`instance_def` and `mode`, `{pixels: {tag, image, lod}}`, with `lod`
0 to 2, `{far: {tag, image, size}}`, the small copy the game draws of an
image from far away, `size` bytes of the map's region of them, which the
game has in memory (`resident`) from the map's start,
`{sound: {tag, range, permutation, chunk}}`, one sample chunk
of a `snd!` permutation, each index counted within the sound
(docs/apps/studio/realtime-edits.md, "Sound samples"), or `{bsp: {index}}`, the
scenario's structure BSP `index`. `tag` is a datum or a name. `offset`
counts from the start of the owner's raw block, LOD chain, small copy, chunk or BSP
region (the region's virtual base, its file offset in the scenario's
descriptor), and the bytes must fit inside it. A `bsp` owner is refused
while it is the loaded BSP (`edit.map`'s `bsp`): its region is guest
memory then, written with `at`. `bytes`
is base64, or `{stage, at?, len?}` naming bytes `edit.stage.put` holds.
`was` is base64 bytes or `{hash}`, their FNV-1a 64 as a number or a hex
string.

A batch checks every field and raw `was` before its first write. A raw
write is checked against the file view (the map file through the overlay)
and, when the owner's section is paged in, against the resident copy. With
no `was`, the resident copy must equal the file view. A write the game
already holds succeeds. Otherwise error 8 (`MISMATCH`) returns
`data.fields` and `data.raw`, the second with `owner`, `offset`,
`holds_hash`, `resident_holds_hash` and `why`, and nothing is written.

At the boundary the batch writes the tag bytes, then each raw entry into
the overlay and into the resident copy when there is one, then the
evictions. `resident` says whether a resident copy was written; pixels,
sections not paged in and BSPs not loaded take the overlay alone, which
their next page-in or the switch to the BSP reads; sound chunks always take
the overlay alone. An eviction clears the section's loaded flag, cache
handle and runtime section block, or the sound chunk's runtime word, so the
guest's next lookup pages it in from the file view; pixels cannot be
evicted. `refresh` names the native refresh queued on
`render_bridge::native_edits`: `section` (with `grown` when the batch
evicts it), `model` or `image`, and is `null` for a sound chunk and for a
`bsp` owner, whose switch loads the world from the overlaid file.

`edit.raw.append` reserves an extent past the end of `file` (`local`,
`mainmenu`, `shared` or `single_player_shared`; `local` by default),
aligned to `align` (a power of two, 16 by default). It is invisible until
a tag points at it: `pointer` is the raw pointer to write into a block
info, with the file selector in its top two bits.

`edit.changes` lists raw acts under `raw`, by journal id. `edit.revert`
undoes them newest first: the overlay runs as they were before the write,
the resident bytes where they still hold the written ones, a second
eviction of an evicted section so the guest pages in the restored block,
and appended extents dropped. Reverted raw entries appear in `reverted[]`
with `raw`, `evict` or `append`.

A stage belongs to the connection that made it. `stage` in
`edit.stage.put` appends to an existing one. A request that names a stage
uses it up when it applies. At most 256 MiB is staged at once.

The overlay lives for one map. A map change drops it, the raw journal and
every stage at the first tick of the new map, and a play-copy reload drops
the overlay when it binds. The guest reads a map's raw data from the cache
slot file the map was copied into, so the overlay is served on those slot
files and never on the copy's source. A slot copy, a cache template and a
play copy never hold an overlay byte. Raw writes refuse with `UNAVAILABLE`
when the loaded map's cache slot is unknown or no VFS is mounted. The
session rules are those of the other edit writes.

```sh
h2 agent edit.batch '{"epoch":E,"raw":[{"owner":{"section":{"tag":"<sbsp>","kind":"cluster","index":0}},"offset":4096,"bytes":"AACAPw=="}]}'
h2 agent edit.overlay
h2 agent edit.revert '{"id":N}'
```

### Block moves

A tag block is a `(count, address)` pair and a run of elements with
nothing reserved after it. A block that must hold more elements than the
map gave it moves into the **edit arena**: guest memory the host maps in
the HLE reservation as the arena grows. The design is
[realtime-edits.md](../../apps/studio/realtime-edits.md), "Four write primitives". The
allocator is `crates/extensions/hot-tags/src/arena.rs`, the batch half
`crates/extensions/hot-tags/src/batch.rs`, the methods
`crates/extensions/agent/src/hot.rs` and the pages
`crates/extensions/game-core/src/hot_glue.rs`.

| Method | Access | Params | Result |
|---|---|---|---|
| `edit.batch` | act | adds `moves: [{root, stride, count, capacity?, bytes, was}]`; `writes` may be left out when it is given | adds `moves: [{root, tag, path, count, address, capacity}]` |
| `edit.arena` | read | none | `{base, len, mapped, used, largest_free, physical_free, physical_floor, moves: [{tag, name, root, address, capacity, stride, len}]}` |

`root` names the pair: `{tag, group?, path}` with a path that ends at a
block field (`postprocess[0].colors`) or at an 8-byte raw field
(`+0x20:u32[2]`), or `{at}`, the pair's address, inside a loaded tag or
inside a block an earlier move put in the arena. `stride` is the bytes of
one element and must equal a defined block's element size. `bytes` holds
the `count` new elements (base64 or `{stage, at?, len?}`), `capacity`
(default `count`) the elements of room. `was` is `{count, address}`, the
pair before the move; `address` is a number or a `0x` string.

The batch checks each move with its fields and raw entries: a root that
holds another pair than `was` answers error 8 (`MISMATCH`) with
`data.moves: [{root, tag, path, was, holds}]`. A write over a move's root
in the same batch is refused. Then it allocates every move's extent
before the first write. An arena without room answers `REFUSED` (11) with
`data.why`, `data.root`, `data.need` (bytes) and `data.largest_free`, and
nothing is written: the edit falls back to a reload. At the boundary the
block's bytes go into the extent, the room past `count` is zeroed, and
the root takes the new count and address, after the batch's field writes
and before its raw entries. Paths and addresses resolve against the
blocks as they are before the batch, so an edit inside a moved block goes
in its `bytes` or in a later batch.

A moved block belongs to its tag: an `{at}` write and `edit.read` inside
it are admitted as inside the tag, and a path through the pair reads and
writes it. `edit.changes` lists moves under `moves`. `edit.revert` puts
the old pair back and frees the extent, after reverting the batch's field
writes; a root pointed elsewhere since is left alone and its extent kept.
A field write inside a block that has moved back appears in `dropped`.

`edit.arena` reports the window (`base`, `len`, 4080 KiB), the bytes
mapped and held by extents, the largest extent a move could have now, the
free physical memory, and the floor the arena leaves free for the game
(`physical_floor`, 2 MiB). `world.placement.edit` grows placement blocks
into the same arena ([Placement edits](agent-api-sim.md#placement-edits)), and its extents
are listed too, booked to the scenario. The arena lives for one map: the
first tick of a new map frees every extent and unmaps its pages; a BSP
switch keeps it. While it holds an extent, machine snapshots, rewind and
film keyframes are refused, as for an unlinked placement preview.

```sh
h2 agent edit.arena
h2 agent edit.batch '{"epoch":E,"moves":[{"root":{"tag":"<shad>","path":"postprocess[0].colors"},"stride":S,"count":3,"capacity":8,"bytes":"<base64>","was":{"count":2,"address":"0x..."}}]}'
```

### Live instances

Convex solids put in the level without a map build, for an editor whose
brush has changed since the map was built (Studio's block-out,
[blockout.md](../../apps/studio/blockout.md), "Into the running game"). An
instance is a name, a light model and convex hulls; each hull has faces to
draw and planes to collide with. Code:
`crates/extensions/agent/src/hot/instances.rs` (the set, its checks and
the methods, tested there).

| Method | Access | Params | Result |
|---|---|---|---|
| `world.instance.set` | act | `{instances: [{id, light?, hulls: [{faces: [{ring, material}], planes?}]}], epoch?, confirm_peers?}` | `{set, live, drawn, collides, bodies}` |
| `world.instance.remove` | act | `{ids, epoch?, confirm_peers?}` | `{removed, live, drawn, collides, bodies}` |
| `world.instance.clear` | act | `{epoch?, confirm_peers?}` | `{cleared, live, drawn, collides, bodies}` |
| `world.instances` | read | none | `{rev, instances: [{id, light, hulls, faces, planes, lit}], drawn, collides, bodies, body: {faces, queries, keys, children, stale, dropped}}` |

`id` is 1 to 64 printable ASCII characters; the same id replaces. `light`
is `quick` (the sun and sky fill, the default) or `draft` (flat). A hull
has 1 to 64 faces, each a `ring` of 3 to 32 `[x, y, z]` corners wound
counter-clockwise seen from outside, in world units, and a `material` (a
starter material `starter/<name>`, `dev`, or `shad:<tag path>` for a shader of
the running map); its
`planes` (up to 64 `[nx, ny, nz, d]`, unit normal, outward, `n . p = d`)
are its collision. An instance has up to 16 hulls and the set up to 1024
instances. A bad request names the field (`instances[3].hulls[0].faces[2].ring[1]`)
and sets nothing. The set belongs to the map it was made on: a map change
drops it. Sessions are those of the other edit writes.

Waking. A sleeping Havok island skips collide, so a body resting on a hull
that went away would float and one resting under a hull that came would
ignore it. After each `world.instance.set`, `.remove` and `.clear`
publishes, the agent queues `Call::WakeNear` for the next tick
(`sim/calls/wake.rs`) with the boxes of the hulls the call changed, as they
were before and as they are after (`clear`: every hull before). It wakes
each live object whose bounding sphere, one world unit larger, touches a
box: `OBJECT_WAKE` on the object, and `HAVOK_COMPONENT_WAKE` on its
physics component when it has one. A call that changed no colliding hull
queues nothing, and a game without the agent's guest calls wakes nothing.
See [havok-structure.md](../../engine/sim-havok/havok-structure.md),
"Waking".

`drawn`, `collides` and `bodies` say whether the renderer, the collision
world and the level's Havok shape read the set. They are the truth, not a promise: an editor that sees
`false` has not shown the player anything and builds and reloads
instead.

| Consumer | Reads | Says so |
|---|---|---|
| The renderer | `instances::latest` once a frame (`game::instance_draw::frame`, from the native world's `begin_frame`): one model per light model, drawn by the bodies' stage over the world's colour and depth ([native-objects.md](../../engine/native-render/objects/native-objects.md), "Live instances") | `drawn: true` from the first frame the native renderer runs |
| The collision world | the hulls `instances.rs` publishes after every change (`sim_collision::hulls`), read by the whole query, entry J, after the structure and the objects ([collision-queries.md](../../engine/sim-collision/collision-queries.md), "Extra hulls") | `collides: true` once the native collision query is installed |
| The level's Havok shape | the faces `sim_collision::live_faces` holds for the hulls (keys of type 6 in the level's collection), so a body meets a live face as a contact with the level ([collision-queries.md](../../engine/sim-collision/collision-queries.md), "Extra hulls") | `bodies: true` once `sim_native::install_collision` calls `live_faces::register_bodies`; false on a game with no native collision install |

`world.instances` also gives `body`, from `live_faces::stats`: `faces` held,
`queries` (level box queries answered), `keys` handed out, `children`
(polygons built), `stale` (stale keys answered with the empty shape) and
`dropped` (faces past 262,144).

Instances use a small polygon offset toward the camera so a face coplanar
with structure wins its depth test. Incursion's quick-lit sand shelf keeps
its physical depth so it stays below the sea at grazing angles. The shader
uses the material's base map. Missing shaders and `dev` draw white.

Where no consumer runs (a headless
host with no renderer, a game with no native collision), the switch
stays `false`.

```sh
h2 agent world.instances
h2 agent world.instance.set '{"instances":[{"id":"blockout:ramp","hulls":[{"faces":[{"ring":[[0,0,0],[1,0,0],[1,1,0]],"material":"dev"}],"planes":[[0,0,-1,0]]}]}]}'
```

### Live terrain patches

Ground set, changed and removed in a running match without a build or a
load. A patch is one 32 wu lattice cell of 65 x 65 height samples, 0.5 wu
apart, with a hole bit a grid cell, up to four material names and an
optional weight a material a cell. The design is in the terrain patch
spec's stages 2 and 3; the grid, its queries and the keys are
`crates/engine/sim-collision/src/patches.rs`. Code:
`crates/extensions/agent/src/hot/patches.rs` (the set, its checks, strokes
and the methods, tested there). The methods follow
[Live instances](#live-instances): the same sessions, epoch and wake.

| Method | Access | Params | Result |
|---|---|---|---|
| `world.patch.set` | act | `{patches: [..1 to 16..], epoch?, confirm_peers?}` | `{set, live, drawn, collides, bodies, seams: [{a, b, samples, max}]}` |
| `world.patch.stroke` | act | `{tool: "raise" \| "flatten" \| "hole", at: [x, y], radius, amount?, z?, open?, epoch?, confirm_peers?}` | `{patches: [ids], samples, min, max, drawn, collides, bodies}` |
| `world.patch.state` | act | `{ids, solid?, reveal?, epoch?, confirm_peers?}` | `{changed, live, drawn, collides, bodies}` |
| `world.patch.remove` | act | `{ids, epoch?, confirm_peers?}` | `{removed, live, drawn, collides, bodies}` |
| `world.patch.clear` | act | `{epoch?, confirm_peers?}` | `{cleared, live, drawn, collides, bodies}` |
| `world.patches` | read | `{id?, data?}` | `{rev, patches: [{id, at, z0, min, max, holes, solid, reveal, materials, slot, light}], drawn, collides, bodies, body}` |
| `world.patch.at` | read | `{at: [x, y]}` | `{id, cell: [c, r], z, normal, hole, solid}`, or `{id: null}` |
| `world.ground` | read | `{at: [x, y], step, size: [nx, ny], top?, depth?, live?}` | `{at, step, size, z, material, hits, live}` |

One patch of a `set`:

| Field | Form | Default |
|---|---|---|
| `id` | 1 to 64 printable ASCII characters; the same id replaces | required |
| `at` | `[i, j]` integers, each within 3,125; the patch covers world x `32i` to `32i + 32` and y `32j` to `32j + 32`; a cell another id holds is refused | required |
| `z0` | world units, rounded to 1/512 | 0 |
| `heights` or `flat` | `heights`: base64 of 4,225 little-endian `u16`, index `r * 65 + c` (`c` along +x, `r` along +y), each 1/512 wu above `z0`. `flat`: one number of world units above `z0` (0 to 127.998) for every sample. Exactly one | required |
| `holes` | base64 of 512 bytes; bit `r * 64 + c`, bit 0 of byte 0 first; 1 is no ground in that cell | none |
| `materials` | 1 to 4 names: `ground/<name>` (a level's own ground, [ground.md](../../apps/studio/ground.md#what-it-is-made-of)), `starter/<name>`, `dev` or `shad:<tag path>` (a shader of the running map), 128 characters each | `["dev"]` |
| `weights` | base64 of 16,384 bytes, byte `(r * 64 + c) * 4 + k` for grid cell `(c, r)` and material `k`; weight on a material the patch does not name is refused | all on material 0 |
| `solid` | bool: published to collision and Havok | `true` |
| `reveal` | 0 to 1; below 1 with `solid` true is refused | 1 |

A patch is about 12 KiB on the wire without `weights` and 34 KiB with.

| Limit | Value |
|---|---|
| Patches live | 256 |
| Patches in one `set` | 16 |
| Stroke radius | above 0, up to 64 wu |
| A sample | 0 to 65,535 above its `z0` |

A bad request names its field (`patches[3].heights`, `radius`) and sets
nothing, answering `INVALID_PARAMS`: a wrong length, a cell out of range, a
list over its limit, both `heights` and `flat`, `reveal` under 1 with
`solid`, an id twice in one call, a lattice cell two patches would hold, or
more than 256 patches live. A call may move an id off a cell and another
onto it. The set belongs to the map it was made on: a map change drops it.
Sessions are those of the other edit writes.

Strokes. A stroke writes every sample within `radius` of `at` in every patch
it touches, from the sample's world position, so a shared edge gets the same
value on both sides (heights compare in absolute units, `z0` included). The
weight is `(1 + cos(pi * d / radius)) / 2` for distance `d`.

| Tool | Does |
|---|---|
| `raise` | adds `amount` world units (signed) times the weight; `amount` is required |
| `flatten` | moves each sample toward world `z` by the weight; `z` is required, `amount` is ignored |
| `hole` | sets the hole bit of every grid cell whose centre is within `radius`; `open: true` clears it instead |

`samples` counts the samples written (the cells, for `hole`); `min` and
`max` are the lowest and highest height written in world units, `null` for
`hole`. A stroke that would take a sample outside 0 to 65,535 above its
patch's `z0` is refused, naming the patch, and changes nothing: raise or
lower `z0` with a `set`. A stroke over no patch answers `patches: []`.
`seams` lists neighbours (to +x or +y, edge to edge) whose shared samples
differ, among the patches of the call and their neighbours: `a` is the
patch at the lower lattice cell, `samples` the number that differ, `max` the
largest difference in world units. It reports and refuses nothing.

`state` sets `solid` and `reveal` on the ids that are live and skips the
rest; `changed` counts the patches whose value moved. It refuses a patch
that would be solid and not fully revealed. `world.patches` with an `id`
lists that patch alone, and with `data: true` adds `heights`, `holes` (the
512 bytes, replacing the count) and `weights` (or `null`) in base64. `rev`
counts every change. `slot` is the patch's collision slot, `null` while it
is not solid. `world.patch.at` reads the patch's own grid even for a
non-solid patch. `z` and `normal` come from the triangle under the point.
An exact seam belongs to the positive side while it is present, including
holes. If that patch retires, the surviving edge owns the point.
`body` is as in
`world.instances`, with `patch_keys` (the keys of patch triangles among
`keys`) and `clipped` (patch keys a query left out at its cap).

`light` is the light the renderer draws the patch with
([terrain-patches.md](../../engine/sim-collision/terrain-patches.md),
"Draw"), `null` until the patch has been drawn. Built ground is lit by the
sun and the sky, each vertex at its baked share of them; `world.instances`
gives the same object as `lit` for each `quick` instance (its light
model's instances are baked as one), `null` for `draft`.

| Field | Holds |
|---|---|
| `source` | `rebake`: the shares are baked against the ground as it stands. `pending`: the first bake has not come back and the patch draws open to the whole sky and sun |
| `sun` | the unit vector towards the sun (the light that casts) the shares were baked for |
| `sun_colour` | the sun's colour times power, `[r, g, b]` in the lightmap page's units (0.5 draws the picture whole), before the live sun's tint and strength |
| `sky` | the open sky's upper colour, the same units |
| `vertices` | the vertices lit: 4,225 for a patch |
| `sky_seen`, `sun_seen` | the mean share of the sky and of the sun the vertices see, 0 to 1: 1 and 1 on open flat ground |
| `ms` | how long the last bake took, on its background thread |
| `relit` | how many patches and instance groups the change that last relit it relit |
| `live` | `true` under Lighting Dynamic while the sun's maps are drawn: the patch casts into them and reads them, so moving things shadow it |

The colours are in the units of an object's lighting record, so they
compare with `render.object`'s `lighting` stage
([agent-api-render-checks.md](agent-api-render-checks.md)) for an object
standing on the patch in the open: its `primary_colour` is `sun_colour`
and its `primary_direction` the negative of `sun`.

`world.ground` samples the level's ground on a grid, for a builder that
blends a patch into it. Sample `(c, r)` is at `(x + c * step, y + r * step)`;
a ray runs straight down from `top` (default 100) over `depth` (default 200)
with the ground flags of `collision.trace` `flags: 1`. `z` and `material`
are row-major (`r * nx + c`): the hit's height and material index, or `null`
where nothing was hit; `hits` counts the hits. `nx * ny` is 1 to 4,225,
`step` 0.25 to 16, `depth` above 0 and at most 2e5, and every coordinate, `top` and `top - depth` stay within
1e5 world units; anything else is refused with `INVALID_PARAMS` and the
reason. With `live: false` (the default) the rays meet the level's own
structure only, so the ground under a patch already placed reads as the level
has it; `live: true` also meets the live hulls (`world.instance.*`) and the
solid terrain patches, as `collision.trace` does, and its hits carry the
default material. It runs at a tick boundary, like `collision.trace`, and
answers `UNAVAILABLE` where the native query declines.

Waking works as for instances. After each change publishes, the agent
queues `Call::WakeNear` with the boxes of the solid patches the call changed,
before and after (a stroke clips them to its square), so a body resting on
ground that rose or went wakes. A change that touched no solid patch queues
nothing.

| Consumer | Reads | Says so |
|---|---|---|
| The renderer | `patches::latest() -> (mesh_rev, state_rev, Vec<Patch>)` once a frame | `Consumers::set_drawn` |
| The collision world | the grids of the solid patches, published after every change (`sim_collision::patches::publish`) | `collides: true` once the native collision query registers |
| The level's Havok shape | the same set, as computed live keys | `bodies`, as for instances |

`mesh_rev` moves when a patch is added, replaced, stroked or removed, so a
mesh is built again; `state_rev` moves for every change, `solid` and
`reveal` ones too. `Patch::cell_material(c, r)` is the material a grid cell
draws (the top weight, the lowest index on a tie), `Patch::weight(c, r, k)`
the weight, and `patch.grid` the heights and holes.

```sh
h2 agent world.patch.set '{"patches":[{"id":"hill","at":[2,-4],"z0":0.5,"flat":0,"materials":["starter/covenant_rock"]}]}'
h2 agent world.patch.stroke '{"tool":"raise","at":[76,-116],"radius":10,"amount":3}'
h2 agent world.patch.at '{"at":[76,-116]}'
h2 agent world.ground '{"at":[70,-120],"step":1,"size":[9,9]}'
h2 agent world.patch.remove '{"ids":["hill"]}'
```

### Incursion regions

`world.region.set` (act) changes [terrain](#live-terrain-patches) and
[instances](#live-instances) at one tick boundary. It requires the current
`edit.map` epoch and a writable local `incursion` game. The host must
be the only human. Phantom peers may join for [Incursion encounters](agent-api-sim.md#incursion-encounters).

`edit.map.incursion_local` reports this check. External Live sessions,
unclassified remote peers and requests during loading are refused.

| Params | Meaning |
|---|---|
| `{epoch, patches?, instances?, remove_patches?, remove_instances?, walk?}` | Inline region |
| `{epoch, stage}` | Staged region on the same connection |

Each omitted array is empty. The two removal arrays take IDs. Missing IDs
do nothing. Removals run before replacements, which take the same entries
as `world.patch.set` and `world.instance.set`.

At the commit tick, inline and staged edits check the local player's current
footprint, or the chassis footprint while seated. If an existing sampled
patch or hull floor disappears or drops more than 0.10 world units, the
entire edit is refused. Replacing the floor at the same height or removing
an unrelated shutter is allowed. Move clear before retiring occupied ground.

Each patch array and the resulting set may hold up to 256 entries.
The limit for instances is 1,024. Duplicate replacement IDs, two patches in one cell, a cell
held by an unrelated patch or any invalid entry leave both sets unchanged.

For a region over the 1 MiB request limit, send the arrays and optional `walk` together
as a UTF-8 JSON object without `epoch`. Split the bytes into 512 KiB
chunks, base64 each chunk and append them with [`edit.stage.put`](#raw-edits).
Pass the returned stage ID alongside `epoch`. A successful call consumes
the stage, publishes collision for both sets and queues a wake around the
old and new solids that changed.

For staged uploads a worker parses the bytes and builds terrain BSPs while
the game runs. The host checks the writer, map and edit epochs, terrain and
instance revisions and stage identity again at the committing tick.
A stale upload returns `MISMATCH` and leaves the live region untouched.
Generated ground tiles must agree on the heights along shared edges.

For [native encounters](agent-api-sim.md#incursion-encounters), supply
`walk: {index, y}` to bind the [front ramp](../../engine/sim-ai/actors-on-live-ground.md#binding-a-published-flight).
The result includes `commit` and, on a new binding, a `walk` receipt with
measured `crew` and `defender` posts.

A clear island switchback adds
`walk.lookout_cache`, the measured floor point in the rear bay. The host
checks headroom and support on the walk from the dismount to the bay.

When both island patrol sectors have continuous flat ground and clearance,
`walk.beach` reports their two `surfaces`, two `sectors` and four `posts`.
The rifle can appear without the patrol. A beach has no AI path to shore.
On a peninsula, where the region holds the destination's `causeway:0`,
`walk.beach.causeway` is true.

Beside a bound beach, a 96 or 128 wu island's camp binds on the same
checks and reports `walk.camp` in the same shape. A 64 wu island has no
ground there and never reports it.

Region edits recheck existing flight floors and open road joins.
Intact flights keep their generations.
Keep the original encounter commit for cleanup. A standalone instance
removal instead invalidates the live navigation binding.

The result gives counts in `patches`, `instances`, `removed_patches`,
`removed_instances`, `live_patches` and `live_instances`. The receipt includes
`mesh_rev`, plus `prepared_sections` for staged uploads and `joins` when
checking navigation. See `crates/extensions/agent/src/hot/region.rs`.

`world.region.status` (read) takes `{}` or an optional `id` to filter
only the `sections` array. An unknown ID gives an empty array.
Each section has `id`, tile coordinates `at`, `solid` and `reveal`.
When collision owns that grid, `bsp` gives its slot, generation, bounds
and counts of nodes, leaves and triangles.

On generated coasts the renderer closes exposed dry edges down past sea
level with rock faces. High western and eastern ends taper down from the
rim. A neighboring section replaces those faces while resident.
The extra faces affect draw bounds and rendered triangle counts while
the collision BSP keeps the original grid.

The reply includes `epoch`, `mesh_rev`, `state_rev`, `instance_rev` and
the open navigation `joins`. Check `frame` for the terrain revision drawn
and `gpu` for retained, uploaded, retired, resident and visible section counts.
Rendering can trail publication until the next draw. Reports without a sample are null.

### Collision edits

The lifted game reads a collision BSP in place through its eight
`(count, address)` pairs, so a live collision edit stages the new blocks
in the edit arena and then repoints the pairs at one tick boundary. The
design is [realtime-edits.md](../../apps/studio/realtime-edits.md), "Collision";
the methods are `crates/extensions/agent/src/hot/collision.rs`.

| Method | Access | Params | Result |
|---|---|---|---|
| `edit.collision.stage` | act | `{target, blocks: {name: {count, bytes}}, leaves?: {count, bytes}, mopp?, epoch, confirm_peers?}` | `{stage, bytes, blocks: {name: {count, address}}, arena: {used, largest_free}, activation}` |
| `edit.collision.commit` | act | `{stage, mode: "append" \| "rebuild", activate?, keep_pathfinding?, was: {name: {count, address}}, epoch, confirm_peers?}` | `{at, stage, mode, pairs: {name: {count, address}}, activated, freed: [address], pathfinding?}` |
| `edit.collision.pairs` | read | `{target}` (as `edit.collision.stage`) | `{pairs: {name: {count, address}}}`: the eight blocks, and for a structure `leaf_clusters` and `mopp`, as a commit names them in `was` |

`target` is `{structure: tag}` (the structure's level collision,
`sbsp+0x14`), `{instance_def: {tag, index}}` (an instanced geometry
definition's BSP, at the definition's `+0x70`) or `{coll: {tag, region,
permutation, bsp?}}` (`bsp` defaults to 0); `tag` is a datum or a name.
`blocks` holds all eight blocks by the field names of
`tags::collision::Bsp` (`nodes`, `planes`, `leaves`, `refs`, `nodes_2d`,
`surfaces`, `edges`, `vertices`), each `count` elements laid out as
`Bsp::encode_blocks` lays them (`collision_build::coll::stage_blocks`).
For a structure, `leaves` is the per-leaf block (`sbsp+0x2c`, 8 bytes a
leaf, one per BSP leaf) and `mopp` the bytes of the `sbsp+0x1e0` block;
either left out keeps the structure's own, and a structure whose per-leaf
block would no longer have one element per leaf is refused. Bytes are
base64 or `{stage, at?, len?}` naming `edit.stage.put` bytes. A stage of
`pathfinding` is refused: its blocks hold pointers the host would have to
relocate.

The stage decodes the blocks and runs `Bsp::validate` against the target's
collision material count, then writes each nonempty block into its own
arena extent. Nothing points at them, so the game reads nothing new. A
full arena answers `REFUSED` (11) with `data.block`, `data.need` and
`data.largest_free`, and holds nothing. A second stage of the same target
before a commit replaces the first and frees its extents. `activation`
says whether a commit of this stage can ask for the BSP activation: the
game has one and the target is the active structure (`[0x4e0348]`) or
one of its instanced definitions. A `coll` BSP and another structure's
BSP answer `false`. A
stage belongs to its connection and lives until a commit uses it or the
map changes.

The commit names in `was` every pair it repoints: the eight block names,
`leaf_clusters` for the per-leaf block and `mopp`, each `{count,
address}` before the commit (`address` a number or a `0x` string). A pair
that holds another answers error 8 (`MISMATCH`) with `data.pairs: [{name,
root, was, holds}]` and nothing is written. Every pair is checked before
the first write, and all are written at the same boundary. `append` is
the mode for added solids: every existing plane, leaf, surface, edge,
vertex and per-leaf element keeps its index, so a block with fewer
elements than the one it replaces is refused. `rebuild` changes indices:
it activates (except on a structure that is not active), and is refused
on a structure with pathfinding, which names surfaces by index, unless
`keep_pathfinding: true` says the game keeps the pathfinding it holds;
the answer then has `pathfinding: "kept"`. Studio says it for a sculpt,
whose save writes the pathfinding again, and for an undo back to the
file's collision.

`activate: true` on a structure that is not the active one, or on one of
its instanced definitions, is refused (`REFUSED`, nothing written): the
activation rebuilds the active structure only. Commit it without, and
the next BSP switch to it builds its bodies from the new pairs.

With `activate: true`, and for a `rebuild` of the active structure, the commit asks the game
to activate the loaded structure BSP again and answers after it has run,
with `activated: true`. The activation is the second half of a BSP
switch, which `BSP_SWITCH` itself skips for the BSP already loaded and
active: at the next tick, through the agent's guest calls
(`Call::ReactivateStructure`, `crates/extensions/agent/src/sim/calls.rs`),
`STRUCTURE_BSP_DEACTIVATE` (`0x137da0`) then `STRUCTURE_BSP_ACTIVATE`
(`0x137d40`), so every game system rebuilds its per-BSP state (physics
its Havok world over the structure, objects their locations) and the
BSP's tag data, with the new pairs, is not loaded again. A game with no
activation (no agent guest calls) refuses these commits (`REFUSED`,
nothing written); one whose activation does not start or fails (no
structure loaded and active) puts the old pairs back, frees the stage,
and answers `REFUSED` with the reason. The arena extents the old pairs named are freed after the next
activation, listed in `freed`; until then Havok's shape may still read
them. A `coll` BSP's old extents are kept until the map changes, since a
live body's shape points at them until the object is made again
(`world.object.respawn`).

The lifted BSP walks follow the pairs on every query, so rays, sweeps
and point location answer from the new blocks on the next tick, and
`sim_collision`'s page watches over the pairs start a new generation. A
structure commit hands the new BSP to `debug.view`'s `collision_geometry`
and `invisible_barriers`, which are built from the map file and would
otherwise show the old level. A commit on the active structure also
rebuilds the bots' line-of-sight walls from the new BSP on a thread of
their own (`bots::autonav::collision_edited`); their nav mesh keeps the
old shape until the map loads again. The journal does not hold a commit: `edit.revert` leaves it, and the
editor undoes it with the inverse stage and commit. Sessions are those
of the other edit writes; with `confirm_peers` on a host the change stays
local, as tag pokes do.

```sh
h2 agent edit.collision.stage '{"epoch":E,"target":{"structure":"<sbsp>"},"blocks":{"nodes":{"count":N,"bytes":"<base64>"},...},"leaves":{"count":L,"bytes":"<base64>"},"mopp":"<base64>"}'
h2 agent edit.collision.commit '{"epoch":E,"stage":1,"mode":"append","activate":true,"was":{"nodes":{"count":N0,"address":"0x..."},...}}'
```

## Menu methods: settings, perf overlay, cheats

The in-game debug menu is a client of this API ([debug-menu.md](../debug-menu/debug-menu.md));
the methods it added beside the agent's own are in
`crates/extensions/debug-menu/src/sources/mod.rs` (`method`).

| Method | Access | Params | Does |
|---|---|---|---|
| `settings.list` | read | `{prefix?, screen?}` | settings (`settings.toml`) and how each applies; `screen` (`"video"`) lists the rows of one Settings screen in its menu order, each with its `screen` and `order` (`crates/extensions/agent/src/menu.rs`) |
| `settings.set` | act | `{key, value}` | saves the value and applies it as the setting applies; `UNAVAILABLE` when something else set it for this run |
| `perf.overlay` | act | `{}` reads, `{on}` sets | the perf overlay (the watermark) |
| `cheat.list` | read | `{}` | `{refused, pending, cheats}`: each cheat's `name`, `label`, `about`, `reach` (`simulation`, `clock`, `command` or `local`: what it changes, so a client knows which refusals bind it; the five actions are `command`, which a networked host also refuses), `kind` (`bool`; `choice` with `choices`; or `action`, a command that runs once, whose `value` is true only while it waits for the next tick), `value`, `last` (an action only: `null` until it has run, then `{done: true}` or `{done: false, why}` when it could do nothing; cleared when it is asked again and on a map change), `refused` (why the session refuses it) and `pending` (why it does nothing yet: on while no campaign or multiplayer game runs; it takes hold when one starts); the top-level `pending` says the same with no game running (`crates/extensions/game-core/src/cheats.rs`) |
| `cheat.set` | act | `{name, value}` | sets one, for example `{"name":"hide_hud","value":true}` or `{"name":"game_speed","value":0.1}`; answers with `cheat.list`'s answer. Cheats: `god`, `infinite_ammo`, `bottomless_clip`, `game_speed` (0.1, 0.25, 0.5, 1, 1.5, 2, 4), `fly`, `noclip` (the unit itself through geometry), `hide_hud`, `ai_off`, `hidden` (the AI disregards the local players, as `ai_disregard` does), the classic switches `bump_possession`, `jetpack`, `medusa`, `reflexive_damage_effects`, `super_jump`, `valhalla`, `chevy` and `omnipotent` (booleans; each takes effect inside the game tick only while on, and only in a local, allowed, playing game: [what each does](../debug-menu/debug-menu.md#cheats)), and the classic commands `teleport_to_camera`, `active_camouflage`, `all_weapons`, `all_vehicles` and `all_powerups` (kind `action`: `{"name":"all_weapons","value":true}` runs it once at the next game tick; `active_camouflage` also takes `false`, which runs its off, the later of the two winning; any other value is `INVALID_PARAMS`, and with no campaign or multiplayer game running the call is refused as `UNAVAILABLE` rather than kept; the answer says only that it was queued, and `cheat.list`'s `last` says what it did once it ran). A name that is not listed, or a value of the wrong type (a number for a switch, a boolean or a speed outside the list for `game_speed`), is `INVALID_PARAMS`. A cheat the session refuses (cheats off, Live, lockstep, co-op, a guest, and for the five commands a networked host) is `UNAVAILABLE` with the reason ([debug-menu.md](../debug-menu/debug-menu.md#cheats)) |

### World debug views

| Method | Access | Params | Result |
|---|---|---|---|
| `debug.views` | read | none or `{}` | `{views, range, trace_ticks}` |
| `debug.view` | act | one of `{name, on}`, `{range}` or `{trace_ticks}` | the updated listing |

Each row has `name`, `label`, `on` and an optional `why`. The names are
`geometry_edges`, `trigger_volumes`, `kill_volumes`, `invisible_barriers`,
`collision_geometry`, `hitboxes`, `traces`, `spawn_points`, `netgame_flags`
and `nav`. For example,
`h2 agent debug.view '{"name":"hitboxes","on":true}'` enables the same
switch as the window's Debug views section. Range accepts whole world
units from 1 to 512 (default 48). Trace lifetime accepts 1 to 300 guest
ticks (default 30).

A host without a window lists the views with a reason. Enabling a refused
view returns `UNAVAILABLE`. An enabled row can report a cache loading or
decoding issue. The socketless debug menu refreshes the same map cache
between execution slices.

The window registers the debug views as a world-line source before boot.
Changing a switch, range or lifetime affects subsequent genuine images.
A captured image keeps its geometry, including the object poses and
traces sampled for it. The overlay projects the sample with the image's
split-screen cameras and draws hidden edges at full strength. The source
and capture code live in `crates/extensions/game-render/src/debug_views.rs` and
`crates/extensions/agent/src/debug_views/mod.rs`. See
[Drawing world-space lines over the frame](#drawing-world-space-lines-over-the-frame).

Traces observe the named `SIM_COLLISION_QUERY` entry and its return while
enabled. A true hit draws the world position from the result record. The
query's ABI and result layout are in [Collision rewrite, §5.4](../../engine/sim-collision/sim-rewrite-collision.md).
See [Debug views](../debug-menu/debug-menu.md#debug-views) for the data sources, draw caps
and limits. The wire types are in `crates/extensions/agent-proto/src/debug.rs`.

## `editor`: a paired editor

`h2 play` shows a plate in the top-right corner while an editor holds a
link lease. The first line is “Editor · viewing”, “Editor · editing live”
or “Editor · edits blocked”. Optional `text` appears on the second line.
The plate expires on the wall clock, including while the game is paused.
The shell draws it after the watermark and leaves room for the banner
(`crates/apps/cli/src/play_cmd.rs`, `crates/apps/app/src/shell.rs`).
While the debug menu is open, the plate's lines show inside the menu
instead ([debug-menu.md](../debug-menu/debug-menu.md#layout)).

| Method | Access | Params | Result |
|---|---|---|---|
| `editor.link` | read | `{editor, mode, text?, ttl_ms?}` or `{clear: true}` | `{shown, why?, expires_ms}` |
| `editor.focus` | act | none | `{focused, why?}` |
| `editor.pause_menu` | act | none | `{asked}` |
| `editor.controller` | act | `{editor: true}` or `{editor: false}` | `{editor}` |
| `editor.marks` | read | `{marks, ttl_ms?}` | `{held, drawn, why?, refused}` |

`editor` is a string. `mode` is `view`, `edit` or `blocked`. Each call
replaces the lease, with a `ttl_ms` of 500 to 10000 (default 3000).
`text` accepts up to 64 characters. Invalid arguments return
`INVALID_PARAMS`. `expires_ms` gives the milliseconds remaining when the
host accepts the lease, or zero when the plate is cleared or refused.
Clearing returns `shown: false`. The link is available in every session
kind (`crates/extensions/agent-proto/src/editor.rs`,
`crates/extensions/agent/src/editor.rs`).

`editor.focus` returns `focused: true` when it queues a request for the
window. The event loop restores a minimized window and asks the window
system to give it focus (`crates/apps/app/src/shell.rs`). On `h2 serve`,
both methods are listed and answer with `shown: false` or `focused: false`
and `why: "this host has no window"` (`crates/apps/boot/src/lib.rs`).

`editor.pause_menu` opens the game's own pause menu in an editor-mode game. The
editor's pad gate (`NoStart`) clears Start on every pad so the menu cannot open
by accident; this request holds Start down on the first pad for three polls
(`agent_proto::editor::pause_menu`, a request lapses after 2 s with no pad), so
the game sees one press. The answer is `{asked: true}` at once; the menu opens on
the next game tick. It does nothing in a game that is not editor-mode (its Start
already reaches the guest) and while the game is held at rest.

`editor.controller {editor: true}` takes this machine's controllers from an
editor-mode game, for the editor's camera to fly with: the pad gate
(`EditorFlies`, `crates/apps/cli/src/play_cmd/editor.rs`) gives the guest every
pad at rest, so a stick that was held is let go. It lapses after 3 s
(`agent_proto::editor::controller::LAPSE`) unless it is asked again, so an
editor that is gone leaves the game its controller. `{editor: false}` gives
them back, and a pad counts again once all of it was let go. `input.pad` is not
a pad of the machine and works all along.

`editor.marks` replaces the mark set for 500 to 10000 ms (default 3000).
An empty set clears it. Each of the up to 256 entries contains exactly
one geometry key: `{object: "<eight hex digits>"}`,
`{box: {origin, forward, up, size}}`, `{point: [x, y, z]}` or
`{gizmo: {...}}` ([The gizmo mark](#the-gizmo-mark)) or
`{placements: {rev, geometry?}}` ([The placements mark](#the-placements-mark)). Box size
gives the full lengths along forward, left and up from the origin.
An entry takes `color: [r, g, b]` with components from 0 to 1,
optional `style` (`selected` or `candidate`), optional `label`, and
optional reserved `xray`. An invalid entry leaves the previous set intact.
`held` counts accepted entries. Stale object handles and object entries
without the agent tick observer are refused by index in
`refused: [{index, why}]`. The tick observer retires handles when their
objects go away and invalidates older images' mark samples. A live
stream epoch change clears the entire set
(`crates/extensions/agent/src/editor/scene.rs`,
`crates/extensions/agent/src/exec.rs`).

#### The gizmo mark

`{gizmo: {origin, axes, tool, size, hot?, active?, handles?}, color}` is the
editor's transform gizmo, drawn by the game in world space. The editor keeps
the hit-testing and the drag and sends what it found; the game draws.

| Field | Meaning |
|---|---|
| `origin` | the gizmo's centre, a finite world position |
| `axes` | the gizmo's x, y and z: three finite, mutually perpendicular directions (unit length is not required), the world's or, in local mode, the selection's |
| `tool` | `translate` (axis arrows, the three plane squares, a free-move cross), `rotate` (a ring about each axis) or `scale` (a stalk and cube on each axis, the uniform cube at the centre) |
| `size` | the length of an axis (the ring's radius) in world units, above 0 and at most 1000: the editor sizes it from its camera so the gizmo keeps its size on screen |
| `hot` | the handle under the pointer: `x`, `y`, `z`, `xy`, `yz`, `zx` (the plane square across two axes) or `screen` (the free-move cross, the uniform cube; the rotate view ring is not drawn) |
| `active` | the handle a drag holds, drawn white; while one is set, `hot` is not drawn |
| `handles` | the handles drawn, when the operation has fewer than the tool (a facing-only placement turns about z alone: `["z"]`); absent draws all of the tool's |
| `color` | the free-move cross's colour; each axis handle takes its axis's colour (red, green, blue) and a plane the colour of its normal's axis |

A gizmo is one mark in `held` and one line group a handle in the frame: a
hot handle is lifted toward white and drawn heavier with a halo, an active
one heavier still (`crates/extensions/agent/src/editor/gizmo.rs`,
`Emphasis`; `crates/extensions/game-core/src/editor_glue.rs`). It is drawn
over the level with the rest of the marks: the window's line pass has no
depth test, so the level never hides a gizmo. A gizmo with a non-finite
origin, a size out of range or axes that are not perpendicular refuses the
whole set with `INVALID_PARAMS`, as any invalid entry does, and so does a game
that does not know the key (`crates/extensions/agent-proto/src/editor.rs`). A
set with a new hot or active handle is a new set, drawn in the next frame;
the same set sent again keeps its lease. Studio sends one while a drag runs,
a call at a time
([game-view.md](../../apps/studio/game-view.md#the-gizmo-is-the-games)).

#### The placements mark

`{placements: {rev, geometry?}, color}` is the editor's placement markers
(spawns, netgame flags, objects' glyphs, trigger and kill volumes), drawn by
the game in world space with the frame's camera. The geometry carries no
camera: it is what `scenario_edit::gameplay_view::pack_selection` packs, so
it changes when the placements, the layers, the selection or the palette do,
and not when the camera moves. `color` is required by the entry and unused.
The editor also puts its overlays' world marks (cinematic cameras, sound
scenery, decals, encounters and the rest: [game-view.md](../../apps/studio/game-view.md#the-overlays-marks-are-the-games))
in this geometry after the placements', so the game draws them with the same
stage and look; the entry has no field for them.

| Field | Meaning |
|---|---|
| `rev` | the editor's name for this geometry |
| `geometry` | present when the game may not hold `rev`: `{fills, wires, glyphs, strips?}` |
| `fills`, `glyphs` | triangle lists (whole triangles; at most 600000 vertices each); a vertex is ten numbers: position (3), centre (3), colour (3, 0 to 1) and alpha (0 to 1). A vertex is pushed out from its centre as the eye's distance passes 40 units, so a glyph keeps its size on screen; a vertex that keeps its size has its position as its centre. All of a triangle takes its first vertex's colour and alpha |
| `wires` | up to 4096 groups `{color, alpha, width, segments}` and 300000 segments in all: `width` is the core width in pixels at 1080p, a `segment` two world points |
| `strips` | the boundaries of the game type areas (hills, goals, territories, zones), left out when there are none: up to 4096 strips `{color, alpha, vertices}` and 200000 vertices in all. A strip is one triangle strip in one colour; a vertex is five numbers, position (3) and texture coordinate (2), the second 1 at the ground and 0 at the top. The game draws them with the hill shader of the map it runs (`markers_world::hill_look`), scrolling the first coordinate. On a map with no such shader, and in the window's own pass, each is an upright glow from its ground edge (`hill_strip::glow_colour`) |

The game keeps the last geometry it was sent, apart from any lease. A set
whose entry names `rev` alone draws that geometry; if the game holds another
revision (or none: it restarted) it refuses the entry by index with `placements
revision N is not held`, holds nothing of it, and the editor sends the set
again with the geometry. So a renewal, a gizmo drag and a camera move cost the
revision, and the geometry crosses the socket when the marks change. A set
with no placements entry draws none of them. More than one entry, a
triangle list that is not whole triangles, a number that is not finite or a
colour out of range refuses the whole set with `INVALID_PARAMS`, as does a
game that does not know the key
(`crates/extensions/agent-proto/src/editor.rs`, `PlacementGeometry::check`;
`crates/extensions/agent/src/editor/scene.rs`, `Placed`).

The frame carries the geometry (`MarkFrame::placed`). The render owner hands
it to the native renderer's frame graph as `native_render::markers::Editor`
for the lease (`editor_glue::capture`, converted once a revision), and the
marker stage draws it in each game view with the camera that view is drawn
with (a display frame's blended camera too), after the post passes and before
the HUD, against the scene's W-buffer
(`crates/engine/native-render/src/frame_graph/markers.rs`,
`crates/engine/native-render/src/markers.rs`). Faces and glyphs are hidden
behind the level; a wire behind it draws at a quarter of its alpha
(`markers::XRAY_ALPHA`, the marker X-ray look); all meet the depth
`EDITOR_DEPTH_BIAS` towards the eye, and a glyph grows with the eye's distance
as above. A wire group's `width` (pixels at 1080p) is each of its segments'
width: the vertex stage expands a segment into a screen-space quad from its
two ends and the viewport's size, at `width` times the view's height over 1080
(not below 1), with its edge and round ends falling off over one pixel
(`markers::expand_line`, `markers::coverage`).
The gizmo and the selection's marks stay over everything.

While the stage draws them (`editor_drawn_recently`) the window's pass leaves
them out, so none is drawn twice. With the native renderer off, or before the
stage has drawn, the window draws them instead: the wires are line groups and
the fills and glyphs `ImageMarks::tris`
([Drawing world-space lines](#drawing-world-space-lines-over-the-frame)), with
the view's camera and no depth test, so a marker behind the level shows.

Each genuine guest image captured while a mark lease is active carries
the bounds sampled from the guest state that renders it, along with
each view's camera and aspect factor.
This applies to serial rendering and repeated
scanout of the same image. The window projects marks over the finished
frame. Hidden edges show at full strength, with the same styling as
visible edges. The candidate style uses dashes. `xray` has no effect
(`crates/engine/render-bridge/src/scene_step.rs`,
`crates/platform/gfx/src/present_camera.rs`,
`crates/apps/app/src/frame.rs`, `crates/apps/app/src/overlay/marks.rs`).

`drawn: true` reports a current genuine projection. The window presents
a genuine image with at least one shape from the current set and a
usable camera. Individual edges still depend on clipping. `drawn: false`
gives a reason such as a headless host, native rendering or scene
capture being off, a loading picture, a raw submission, an unusable
world camera, or waiting for a render with the set. Marks are also
drawn on in-between frames (60 and 120 fps), from the source image's
samples if it carries the current lease's marks, with the camera the
frame drew each view with
([high-framerate.md](../game/high-framerate.md), "World marks on made frames";
`crates/platform/gfx/src/present_camera.rs`,
`crates/apps/cli/src/play_cmd.rs`, `crates/apps/app/src/shell.rs`).

A shell pause or paused Theater playback blocks the guest loop, so
editor methods wait to be serviced. An agent pause continues to service
them, and a newly sent mark appears only with the next genuine render.
The window still expires the plate and marks on wall time
(`crates/apps/app/src/lifecycle.rs`,
`crates/extensions/agent/src/exec/poll_theater.rs`,
`crates/extensions/agent/src/exec.rs`, `crates/apps/app/src/shell.rs`).

### Content previews from the editor

A paired editor's `game.preview` and `game.audio` are clients of this API
on a second connection to the paired game's socket
([editor agent API](../../apps/studio/agent-api/agent-api.md#previewing-in-the-session);
`crates/apps/studio/src/api/preview/run.rs`). They add no game method. A
preview calls `session.methods`, then `sim.give` or `sim.spawn` (or
`cheat.set hide_hud`), `session.wait`, `world.object`, `world.query`,
`pogo.state`, `render.scene`, `ui.audit`, `ui.stack`, `ui.screen`,
`render.capture` or `host.screenshot`, and `audio.voices` and
`audio.loops`, each where the game lists it. A game that leaves one of
these out answers a preview without that read. The host writes keep their
own rules: `sim.give` and `sim.spawn` are refused in a co-op session and
on a multiplayer client.

### Drawing world-space lines over the frame

A windowed host registers a `WorldLineSource` with
`Host::add_world_line_source` before boot. Each source provides an
immutable sample of world-space edges, with an anchor, colour, dash
flag, optional label and style for each group. A sample can live as long as
its image or carry its own lease. Only the editor sample contributes
to `editor.marks` status. The superbounce game type is another source, and
its bounce view a third; their samples stay image-lived (`crates/extensions/game-superbounce/src/superbounce_mode.rs`,
`crates/extensions/game-superbounce/src/superbounce_view.rs`;
`crates/extensions/game-core/src/run_opts.rs`,
`crates/extensions/game-core/src/world_lines.rs`,
`crates/platform/gfx/src/world_lines.rs`).

A group's `LineStyle` (`crates/platform/gfx/src/world_lines.rs`) sets
how it is drawn; the default is a thin opaque line. A style has:

- a core `width` in pixels at 1080p, scaled by the output height;
- an `alpha`;
- an optional `glow`, a wider low-opacity halo around the core;
- an optional `pulse`, a period and depth read from the present
  time, so brightness breathes between full and `1 - depth`;
- an optional distance `fade`, full opacity up to its start and none
  from its end, in world units from the camera;
- optional `chevrons`, small arrowheads lying flat in the world along
  each edge and pointing along a world direction. They flow along
  the direction when their speed is not zero, moved by the window's
  clock at each present;
- `stroke`, on by default: off leaves only the chevrons, ribbon and
  label along the edges, with no line;
- an optional floor `ribbon`, a translucent strip of a world width
  along each edge, clipped at the near plane;
- a `label_face`: the 8x8 debug font (`Debug`, the default), or the
  disc's HUD font with its button glyphs (`Hud`), once a source has
  published one with `gfx::world_lines::set_hud_font`. A `Hud` label is
  drawn in the 8x8 font while none is published.

A sample may also give marks in the image's HUD space
(`ImageMarks::hud`, `gfx::world_lines::HudMark`): paths, filled convex
polygons and text, in guest pixels of the 640 by 480 image with the
host's HUD fit already applied. The window scales them with the image,
as the guest's own HUD is scaled, after the world lines. The superbounce
bounce view draws its tracker blips and map this way
(`crates/extensions/game-superbounce/src/superbounce_view.rs`).

A sample may also give world-space triangles (`ImageMarks::tris`,
`gfx::world_lines::WorldTris`): a list of `WorldVertex` (position, centre,
colour, alpha), in the `Fill` layer, drawn before the lines, or the `Glyph`
layer, drawn after them. The window flat-fills each triangle with its first
vertex's colour and alpha, cut at the near plane, and pushes a vertex out from
its centre with the eye's distance as the placement glyphs do
(`GLYPH_NATIVE_DISTANCE`; the eye is read from the view's matrix). Only the
editor's placement markers use them
(`crates/apps/app/src/overlay/marks.rs`, `MarkRenderer::push_tris`).

The window draws every edge as an anti-aliased screen-space quad, with the
core, halo and dashes in the fragment shader, and the ribbons, arrowheads
and label pixels as triangles in the same vertex buffer. A HUD-font glyph
is a textured quad sampling the font's atlas, bound once per draw. All of
it is one pipeline and one draw per frame
(`crates/apps/app/src/overlay/marks.rs`). A label's opacity is the
style's `alpha` times its fade and pulse.

A sample is captured once a guest frame, so motion within it belongs
in the style (pulse, chevron speed), which the window runs at every
present; geometry built from a capture-time clock steps at the tick
rate at 60 and 120 fps.

Genuine guest images captured with samples carry their own per-view
cameras and aspect factors. Repeated scanout keeps the same samples
and cameras. An in-between frame draws the samples of the newest
genuine image, or of the one before while a blended replay is under
half way, with each view's camera moved onto the one the frame drew
the world with ([high-framerate.md](../game/high-framerate.md), "World
marks on made frames"). The window draws
all visible samples together in a 2D pass over the finished frame.
There is no depth test, so hidden edges draw at full strength
(`crates/platform/gfx/src/present_camera.rs`,
`crates/apps/app/src/overlay/marks.rs`, `crates/apps/app/src/shell.rs`).

An inactive producer costs an atomic poll. When all producers are
inactive, there is no capture, guest read for the overlay, or sample
allocation. The inline collection holds two additional samples
before growing. Active sources read only the supplied guest view
and shared host data
(`crates/extensions/game-core/src/world_lines.rs`,
`crates/engine/render-bridge/src/scene_step.rs`).
