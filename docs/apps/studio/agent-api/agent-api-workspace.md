# The editor's agent API: workspace, browser and packages

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

The tag workspace, projects, the Browser, Forge variants, packages, problems and the package-building methods. The index is [agent-api.md](agent-api.md).

## The tag workspace

The tags tree (docs/tools/workspace/tag-workspace.md): every tag of the disc as
loose files under the data root, what every map is built from.
`workspace.status` reports it: the root (the `tags_root` setting,
`<data>/tags/` unless set, saved with the window layout), the maps
extracted with their lossy and refused counts, the plan's stale parts,
an extraction in progress and what the last one did, the sizes of
everything the workspace holds (the tree, each layer under
`<data>/workspace/`, each project's build cache, each package under
`<data>/maps/`), and `start_page`, whether the first start's window is
showing. `workspace.extract {disc}` runs the plan: `disc` is an image, a
`.map` file or a folder of maps (the recorded disc, `H2_DISC` or
`disc/halo2.iso` when not given), `maps` limits it to those, `verify`
reads every stored file back, and `root` sets the tree's root - refused
inside a Git checkout, for the tree is game data and never sits in a
repository. It answers at once with the maps it will read; the progress
is in `workspace.status` and the window's status line, and work
continues while the tree fills. The Multiplayer Map Pack's maps are
extracted with the disc's when a pack is open, recorded, beside the disc or
installed (`tag-workspace.md`, "The Map Pack"): `workspace.status` gives its
`mappack` path, `tree.mappack_maps` and each planned map's `set`, and
`workspace.extract` answers with the `mappack` it reads. The `h2x/` folder
beside the disc is extracted too (`tag-workspace.md`, "The h2x maps"):
`tree.h2x_maps` counts its maps. An unchanged disc is a no-op, and a
later start of the editor runs the plan against the recorded disc in the
background. `workspace.prune {dry_run}` removes raw resources no tag
file or manifest names, generated layers no project asks for and build
caches unused for a week - with `dry_run`, what would go; the outputs of
deleted projects are the projects' and are not pruned. The tree itself
is never pruned in part: it is deleted whole and extracted again.
`workspace.import` (planned) stores a map as an import layer (W9).

The window's first start - no tree, no source open other than a disc
image - is one step: choose the disc (`H2_DISC` and `disc/halo2.iso`
offered), see the size and the time, extract every map with the status
line's progress bar. It makes the same calls.

```sh
h2 studio workspace
h2 studio workspace.extract '{"disc":"/Volumes/halo2.iso"}'
h2 studio workspace
h2 studio workspace.prune '{"dry_run": true}'
```

The first start and the plan run headless on an invented map
(`app::workspace::tests`: a root inside a Git checkout refused, the
background plan extracting a changed disc, the sizes walked, prune
keeping what a tag file or a manifest names); the API's tests
(`api/tests.rs`) do the same through the dispatcher, and every method's
example runs in `every_method_in_methods_has_a_test`.

`workspace.status` also carries `index`, the state of the graph's Index
("The graph"): `none` (no tree), `building` with `maps_done` of
`maps_total`, `ready` with its counts of `maps`, `tags`, `files` and
`problems`, or `failed` with the `error`. Status starts the Index when
there is a tree and none yet; a finished extraction starts it again.

## The graph

Everything that can be clicked is a node with one address
(`app/graph.rs`, `api/nodes.rs`):

| Address | Node |
|---|---|
| `map:lockout` | a level of the tree |
| `tag:weap:<path>` | a tag, in every map that holds it |
| `tag:weap:<path>@lockout` | one map's copy of the tag |
| `tag:bitm:<path>#image/0` | a part of a tag; named, not looked up (`part_checked: false`) |
| `raw:<sha256>` | a raw resource, once a tag holds it |
| `place:lockout/weapons/7` | a placement of the open level: its map, its list (the list's label as a word) and its index; read from the open map, not the Index (`indexed: false`) |
| `cine:lockout/c03_outro` | a cutscene of the open level (the Cinematics tool's rows) |
| `game:object/<handle>` | an object of the paired game's stream, as `mirror.objects` writes the handle |
| `script:`, `rules:`, `pkg:`, `patch:` | parse; not held yet (`indexed: false`) |

The Index is derived from the tags tree alone: each map's manifest says
which tag files the map reads, and each distinct tag file is read once for
the tags it references and the raw resources it holds. It is kept as
`<data>/workspace/index/index.txt`, stamped with the hash of the manifests
and `extract.toml`, and read again only when the tree changed; otherwise a
thread builds it (`workspace.status` `index`, per map). While it is not
ready the three methods answer `NOT_YET` with `data.index`. A tag file that
does not decode is a line in the Index's problems and a node with no edges.

The edges the Index holds, each walked both ways:

| Edge | From > to | Read from |
|---|---|---|
| `uses` | tag > tag | the tag file's references |
| `holds` | tag > raw | the tag file's raw resources |
| `in` | tag > map | the manifests |

`node.resolve {address}` answers `{address, kind, exists, indexed}` with
the canonical address, and by kind: a map's `tags`, `set` and `scenario`; a
tag's `group`, `path`, `reach` and `variants` (`[{variant, hash, count, maps}]`: one per content, so
`count` maps share each; `variant` is the first file's name or null for the
main file and `hash` the asset of the store's catalogue when it is current,
else each file is a variant); `map` and `in_map` for
`@map`; a raw's `held_by`. A well formed address that is not in the tree
answers `exists: false`; text that is no address is `INVALID_PARAMS`.

`node.links {address, direction?, edge?, limit?}` answers `uses` (out) and
`used_by` (in) as `{edge: {type: {count, items}}}`: grouped by edge, then
by the type of the other end (a tag's group, `raw`, `map`), with the first
`limit` (default 50) addresses of each and the full `count`. A `@map`
address is that map's copy: its own file's edges, and only the referrers
the map holds. A map's `used_by.in` is its tags; a raw's `used_by.holds` is
the tags holding it. A node not in the tree is `REFUSED`.

`node.reach {address}` answers `{exists, maps, count, total}` and, for a
tag, `variants`: which maps hold it, by variant with the `count` of maps
sharing each. A map reaches itself; a raw reaches
the maps of the tags holding it.

```sh
h2 studio node.resolve '{"address":"tag:weap:objects\\weapons\\battle_rifle\\battle_rifle"}'
h2 studio node.links '{"address":"map:lockout","limit":5}'
h2 studio node.reach '{"address":"tag:bitm:objects\\pixels"}'
```

`node.peek {address, from?}` reads what a click would open
([frame.md](../frame.md)): the chip, `opens_in`, `in` (maps and variants),
`here` (`{map, holds}` for the open level, else null), `changed_by`, `edit`,
`edit_strip` (`{package, maps, scope, level_scoped, applies, of, text}`),
`actions`. `from` is `level` or `repository`; without it the chain's scope
(else the open level's) applies. It does not move the chain.

`chain.get` answers `{here, links, cursor, bench, can_back, can_forward,
global, layout}`: `layout` includes the viewport share (`here`), its source
(`here_by`), the drawer, the remembered editor tab for the open level (`level_tab`),
the level sidebar (`sidebar`: `hierarchy` or `tags`) and the Tags list (`tags`).
With no level open, `level_tab` is null.

Each link has its `chip`, `lens`, `selection` and `scope`; chips
have no reach while the Index builds. `chain.open {address, follow?, lens?,
selection?, scope?}` opens the address on a fresh chain, and with `follow`
is one hop from the bench in front (`REFUSED` for an address not in the tree,
`INVALID_PARAMS` for a lens the node lacks); `chain.back {to?}` moves back
one link or to link `to` (`-1`: Here) and closes nothing, `REFUSED` at
Here; `chain.forward` returns along the links a hop has not dropped.

`chain.layout {here?, drawer?, level_tab?, sidebar?, tags?}` sets the viewport share (75, 50 or 20),
opens or closes the drawer, or opens an editor beside the level preview.
The tab labels are Scenario, Cinematics, Animations, HUD, Game types, Bitmaps,
Models and BSP. A tab requires an open level. An empty drawer string closes the drawer.

`sidebar` switches the Scenario editor's list between the placements
Hierarchy and the open map's Tags ([frame.md](../frame.md#level-sidebar)).
`tags` sets the Tags list's filters, applied whether or not the list is
shown:

| Field | Meaning |
|---|---|
| `types` | The type chips on, by id: `bitmap`, `model`, `shader`, `biped`, `weapon`, `vehicle`, `equipment`, `projectile`, `scenery`, `effect`, `particle`, `sound`, `animation`, `collision`, `structure`. `[]` is All. An unknown id is `INVALID_PARAMS` |
| `text` | Words that must all be in the tag's path |
| `uses` | Find uses: a tag of the open map (id or name, as `tag.*` takes them) whose referrers alone are listed; its placements are outlined, as `tag.uses {highlight}` does. `null` lists every tag again. `REFUSED` with no level open |

The answer's `tags` is `{types, text, uses, groups, shown, total}`. With a
level open, `groups` lists `{group, label, count, first}` in the sidebar's
order, `shown` counts the listed tags and `total` the map's.

```sh
h2 studio chain.open '{"address":"tag:bitm:objects\\pixels","lens":"bytes"}'
h2 studio chain.back '{}'
h2 studio chain.layout '{"level_tab":"Models","here":50}'
h2 studio chain.layout '{"level_tab":"Scenario","sidebar":"tags","tags":{"types":["bitmap","shader"],"text":"rifle"}}'
h2 studio node.peek '{"address":"tag:weap:objects\\weapons\\rifle","from":"repository"}'
```

`node.resolve` and `chain.open` read a `place:`, `cine:` or `game:` address
from the open level and the paired game (`app/places.rs`): well formed and
absent (another level, an index past the list, no game) answers
`exists: false`, and `chain.open` refuses it.

## The test, read-only

Four reads over the nodes above, none of which writes
([frame.md](../frame.md), "The test"). Each answers a node that is not there
with `exists: false`; the Index-backed ones answer `NOT_YET` while it builds.

| Method | Answers |
|---|---|
| `node.column {address, limit?}` | the Links column: `groups: [{edge, type?, count, items}]`, `items` being chips. Edges: `is a`, `uses`, `holds`, `used by`, `held by`, `in maps`, `placed as`, `live`, `seen in`, `names` |
| `library.list {text?, type?, map?, origin?, changed?, limit?, offset?}` | every tag path once (not a row per map), in key order: `address, mark, type, name, group, path, opens_in, maps, variants, copies, in_maps, origin, changed_by, here, actions, chip`; `total` counts the matches. `copies` is `[{label, variant, hash, count, maps}]`, each variant A, B, ... with the maps that share it; `type` is a mark letter or a group, `origin` is `disc` or `map pack`, `changed` is `none` or `any` |
| `bench.live {address, limit?}` | the Live lens: `paired`, `tick`, `epoch`, `stale`, `count`, `objects` |
| `bench.timeline {address, place?}` | one cutscene by `tracks` of calls with ticks, `camera_points`, `titles`, `places` it names, and with `place` the calls that name it in `lit` |
| `bench.stage {view, tool?, doc?, out?, preview?, draft?, compare?}` | the stage's Draft, Game and Diff switch ([benches.md](../benches.md), "One shape"). `view` is `draft`, `game` or `diff`; Game and Diff need `preview`, the `game.preview` params, and share one capture of it: the first press for a preview starts one `game.preview` job (`started`, `job`), later presses start none, other `preview` params start one again. `diff` with `draft` (a PNG) also answers `diff`, `bench.compare`'s result for `compare` (`out`, `noise`, `parts`). `tool` (`vr_grip`) draws that tool's Draft now (for the grip, `model.grip_draft` of its weapon: pass `map` and the model params it takes), from its open document (`doc`, a tab id; default the first open), edits not yet saved included, writes the PNG (`out`) and answers it as `draft` `{path, width, height, covered, tool, asset}`; with `diff` and no `draft` it is the Draft compared. NO_DOCUMENT when the tool has no open document. REFUSED with no game paired (Game and Diff only) |
| `bench.compare {draft, game, out?, noise?, parts?}` | two PNGs of one size compared pixel by pixel: `differing`, `share`, `max_channel`, `mean` and `differs` for the whole picture and for each of `parts` (`[{id, rect: [x, y, width, height]}]`); `noise` (default 8) is the largest channel difference that does not count. With `out`, the difference picture is written |

One World and the Engine bench ([frame.md](../frame.md), "One World"):

| Method | Does |
|---|---|
| `world.get {}` | `asked` and `source` (`game` or `draft`), `why` the Draft shows, `bring`, `here`, the game's `map` and `on_here` |
| `world.source {source}` | choose `game` or `draft` |
| `world.lighting {mode?}` | the lighting of Studio's own game: `retail`, `evolved` or `dynamic` (none reads `mode`, `paired` and the `modes`). Each choice sends `settings.set graphics.lighting` to the paired game, live. Kept for the session and applied to each game Studio starts; with no game it waits for the next start ([game view](../game-view.md), "Lighting") |
| `world.sun {time?, yaw?, pitch?, scale?, sweep?, reset?}` | the live sun of Studio's own game, the Sun strip shown under the Lighting menu's Dynamic: `time` a fraction of the day (0 to 1, 0.5 noon), sent as `render.sun`'s `time` in clock hours so the game moves the sun and the moon on the map's world ([day-night.md](../../../engine/native-render/lighting/day-night.md)); `yaw` and `pitch` in degrees (pitch -90 to 90; either stops the time), `scale` (0 to 2), `sweep` (seconds a day takes, `true` for the menu's speed, `false` to stop; the time of day advances each frame; a yaw or pitch stops it), `reset` (the tag's sun at scale 1, first). None reads `shown` (Dynamic is chosen), `paired`, `tag`, `time`, `hours`, `by_time`, `yaw`, `pitch`, `scale`, `sweeping`, `seconds`. Sent to the paired game as one `render.sun` a frame while the lighting is Dynamic; kept for the session and sent again to each game Studio starts ([game view](../game-view.md), "Sun") |
| `world.move {address, to, package?}` | a gizmo move of the placement `address` to `[x, y, z]`: a `set` patch of `<list>[<index>].position` over the level Here only, via `patches.add`; the answer is its `patch` and `receipt` with `scope`. REFUSED for another level's placement |
| `clouds.params {}` | the volumetric clouds panel ([benches.md](../benches.md), G5): the paired game's cloud parameters, the `clouds.*` its `render.param` lists and no others, each `{name, field, value, set, about}` (`value` the set one, else the layer in force's from `render.clouds`), with the `map`, the layer's `source` and the layer in force as `yaml`. Read about every two seconds while it is read; empty with no game (`paired` false) |
| `clouds.set {name, value}` | one cloud parameter for the paired game, sent as `render.param` on `clouds.<field>` once a frame: `name` a field (`coverage`, `wind.x`) or its `clouds.` name, `value` a number or null (the map's item's). The game holds it over the loaded layer across map loads until reset. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list ([clouds.md](../../../engine/native-render/post/clouds.md), "Tuning live") |
| `clouds.save {write?}` | **Save to map** of the Light lens: the cloud fields set this session, at their values in force (`render.clouds`), into the map's `sky-clouds` item of `content/sky` (the package the game read, else the checkout's). An item naming this map alone has its file edited in place, only the set fields' lines changing; a map that shares its item, or has none, gets `<map>.clouds.yaml` copied from the one in force and an item naming it alone added last to `package.toml`. Without `write` it answers the plan (`map`, `file`, `new_item`, `changes`, `files` with `before` and `after`); `write: true` writes it, refused when a file changed since. REFUSED with no game, before the game's layer has every set in it, with no field set or with no package ([light-lens.md](../light-lens.md)) |
| `sky_light.save {write?}` | **Save to map** for the sky light: the atmosphere dials set this session (`sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale`, `fog.aerial`), at their values in force (`render.clouds`' `sky_light`), into the map's `sky-light` item of `content/sky`, by the rules of `clouds.save`; a new file is `<map>.light.yaml`. Without `write` it answers the plan; `write: true` writes it, refused when a file changed since. REFUSED with no game, before the game's item has every set in it, with no dial set or with no package ([light-lens.md](../light-lens.md)) |
| `light.params {}` | the Light lens's dials: every parameter the paired game's `render.param` lists and no others, in `groups` (`sun`, drawn as the Sun strip; `lightmaps`, `bounce`, `clouds`, `other`), each `{name, label, value, set, about, control}` with `control` `{kind: slider, min, max}`, `switch` or `choice` (`choices`). Also `sun` (as `world.sun`), `lighting`, and `clouds` `{map, source, path, save}` (`save` why Save to map cannot run, null when it can). Read about every two seconds while it is read; empty with no game (`paired` false) |
| `light.set {name, value}` | any parameter the paired game lists (`lightmap.scale`, `gi.bounce`, `clouds.coverage`), as a dial sets it: `render.param` at the next frame, `value` a number or null (its default; a cloud field's is the map's item's). A second set before the frame replaces the first. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list |
| `lighting.bake {map?, bsp?, all?, tier?}` | the Light lens's **Bake**: `h2 lighting lightmaps <map> [--bsp N \| --all] --tier T --data <data root>` as the console job `bake-lightmaps`, answered at once with its `id`. `map` defaults to the open level's, else the paired game's; `bsp` (default 0) or `all`; `tier` `draft`, `standard` (default) or `final`. When it succeeds Studio sends `lighting.reload` to the paired game, if one is paired. REFUSED while another bake runs ([light-lens.md](../light-lens.md#bake)) |
| `lighting.bake.result {id?, wait_ms?}` | a bake read from its log: `state` (`running`, `success`, `failed`, `stopped`), `done`, `failed`, `error`, `seconds`, `outputs` (the `.h2lm` written) and `bsps`, each `{bsp, state, tier, seconds, bytes, memory, phases: [{name, seconds}], phases_line, transport_phases, bundle, live_bounce, error}` from its "baking at", "phases, memory" and "baked in" lines; `reload` is the paired game's (`idle`, `sending`, `done` with each BSP's `hash` and `bundle_hash`, `refused` with `why`). `id` defaults to the last bake; `wait_ms` (at most 60000) holds the call until it ends, and the window does not draw meanwhile |
| `lighting.bake.cancel {id?}` | stops the bake's process (`job.stop`); it reads `stopped`, and a BSP already written stays written |
| `lighting.bake.reload {}` | the lens's **Reload game**: `lighting.reload` on the paired game at the next frame (the active BSP's world reloads, the map stays); the answer is the reload's state. REFUSED with no game paired |
| `lighting.recipe {map?}` | the map's lightmap recipe as the bake resolves it: `values` (`sun_radius_deg`, `shade_density`, `sky_gain`, `fill`), every field in `recipe`, the `file` a save writes and its `package` (the last `lightmap` item that takes the map; `shared` when that item takes other maps too), `from`, and `rebake_needed` |
| `lighting.recipe.set {map?, values}` | writes the named fields into that file: only their lines change, comments stay, a field the file lacks is added; checked as the bake checks them. Answers as `lighting.recipe` with `written`, and `rebake_needed` until a bake started after it succeeds. INVALID_PARAMS for an unknown field, REFUSED for a value out of range or a file changed since it was read |
| `light.sets {action?, name?, lighting?, slot?}` | the Light lens's named dial sets and A\|B ([light-lens.md](../light-lens.md), "A/B"), kept per map (the paired game's, else the level Here) through one store (`place`). `action`: `list` (default), `save {name}` (every dial set now, the lighting and the Sun strip's pose), `apply {name \| lighting}` (the set's dials, every other set dial back to its default, its lighting and sun), `delete {name}`, `slot {slot: a\|b, name \| lighting}`, `flip` (the other slot on, applied). Answers `map`, `place`, `sets`, `ab {a, b, on}`, and `applied {params, missing, lighting, sun}` or `saved`. Dials match by name; `missing` names the set's dials the game no longer lists. REFUSED with no game for save, a set's apply and a flip onto a set |
| `light.view {term?}` | a term view ([light-lens.md](../light-lens.md), "Term views"): `dynamic`, `ambient` (`lightmap.view` 5), `sky` (`gi.view` 1) or `bounce` (`gi.view` 2), the other view dial back to its default and Lighting Dynamic chosen. None reads the `term` the dials show (null for another) and each term's `off`. REFUSED with no game or when the game lists no view dial for the term |
| `light.inspect {pick?, index?, frame?}` | the per-light inspector ([light-lens.md](../light-lens.md), "Per-light inspector"): `lights` (`sim.lights`' lights then its glow lights: `index`, `handle`, `source`, `definition`, `position`, `radius`, `intensity`, `colour`, `colour_b`, `forward`, `cone`, `drawn`) and the `light` shown. `pick [x, y]` (fractions) asks `render.pick {lights: true}` and shows the strongest light, matched to the list by position; `index` shows a row; `frame` brings the World's camera round to it. Calls go out at the next frame (`pending`). REFUSED with no game for a pick or an index |
| `bench.engine {pass?, reset?}` | the paired game's `passes` (id, label, on, scheduled), `overrides` and `perf.rows` (frame, busy, each phase: `mean_ms`, `p95_ms`, `max_ms`), the game's `render.passes` and `profile.capture` answers. `pass {id, mode: off\|solo\|on}` and `reset` are `render.pass.set` and `render.pass.reset`; REFUSED with no game paired |
| `inspect.pick {x, y, shift?}` | what an Inspect click does: `render.pick` at a point of the World's picture (fractions), sent to the paired game once a frame; its answer hops the chain to the nearest hit (`game:face/<bsp>/<c or i>/<part>/<triangle>`, `game:object/<handle>`; `shift` the pixel `game:pixel/<view>/<x>,<y>@<frame>`) and leaves the other hits as `rail`. The answer is the last pick's `landed`, `rail` and `note`; REFUSED with no game paired |
| `inspect.face {address \| bsp, cluster \| instance, part, triangle; vertices?}` | the Face lens's Draft: one triangle of the open level explained from its `sbsp` with no game: positions, normals, uvs, lightmap uvs, area, face normal, material, lightmap rect, the three `neighbours` (`shared`: welded, coincident, none; normal angle; uv and lightmap gaps) and the seam `findings` on it. `shader`, `lightmap.page` and `texels_per_unit` are null and named in `missing`. `vertices` (the pick's) finds the triangle whatever the index order |
| `inspect.time {speed?, step?}` | the strip: `speed` is `game_speed` (`cheat.set`; 1, 0.5, 0.25, 0.1) for Studio's own game only, `step` the size (1, 5, 30 ticks) the bar's Step takes; REFUSED when a speed is asked with no game paired |
| `inspect.mode {name?}` | the World's view mode: `mode`, its `projection` (`preview`, `lighting_art`, `full`) and the `modes`. `name` is `render.mode` on the paired game (`wireframe`, `normals`, `depth`, `overdraw`, `lightmap`, `lightmap_density`, `lightmap_seams`, `lights`; `lit` or null resets), sent once a frame; REFUSED with no game paired, the game's own refusal (`lights`) reads in `bench.engine`'s `note` |

```sh
h2 studio world.move '{"address":"place:lockout/weapons/0","to":[12.4,-3.1,0.85]}'
h2 studio bench.engine '{"pass":{"id":"pass.post","mode":"off"}}'
```

What the Links column holds by node:

| Node | Edges |
|---|---|
| tag | the Index's `uses`, `holds`, `used by`, `in maps`; `placed as` (the open level's placements made of it); `live` (the paired game's objects of it) |
| map | `holds`: its tags, by group |
| placement | `is a` (its palette tag); `live` (its object in the stream); `seen in` (cutscenes whose calls name it by a scenario object name) |
| cutscene | `names`: the placements its calls name |
| live object | `is a`, `placed as`, `held by` (its parent) |

`bench.live` reads the sample the paired session's stream shows (the one
`mirror.objects` serves), never game memory. A placement answers its object
(`position`, `forward`, `up`, `velocity`, `speed`, `health: {body, shield}`,
`parent`, `held_by` the players holding it, `flags`); a tag, every live
object made from it; a level, `summary: {players, by_type}`; a cutscene,
whether Studio sent it (`playing`, `playhead`). With no game paired, or one
on another level (`on_other_level`), `objects` is empty and `note` says why.
The stream carries no AI state: each object has `ai: null` and
`missing: ["ai"]`. A node whose live side needs a game method the API lacks (a
bitmap or material's binding, a sound's instances, an animation's frame, a
package's patches) answers `supported: false` and `needs` names it. There are
no acts yet: the lens is read-only.

```sh
h2 studio node.column '{"address":"place:lockout/weapons/0"}'
h2 studio library.list '{"type":"B","map":"lockout","limit":20}'
h2 studio bench.live '{"address":"tag:weap:objects\\weapons\\rifle"}'
h2 studio bench.timeline '{"address":"cine:lockout/c_intro","place":"place:lockout/weapons/0"}'
```

Tests: `app::graph::tests` (addresses, resolve, links both ways, reach, the
Index kept and read again, an unreadable tag),
`api::tests::nodes_tests`, `chain_tests` and `bench_tests` over an invented
tree of three maps and of two maps with the invented map open (J1's hops as
calls, the Live lens over a stubbed stream and cutscene); each method's
example runs in `every_method_in_methods_has_a_test`.

## Patches

An edit is a patch in the write target's package, else `scratch`
(docs/tools/workspace/tag-workspace.md, "Patches"; code
`workspace::patches`, `api/patches.rs`). Nothing here builds.

| Method | Does | Answers |
|---|---|---|
| `patches.list {package?}` | the package's patches with where each stands over the maps | `{package, patches: [{id, tag, op, maps, maps_text, on, effect, resolution}], receipt}` |
| `patches.picker {tag, patch?, maps?}` | the scopes the maps picker offers for a tag (this level, every map that has it, multiplayer, campaign, a list), each with its count, before any is chosen | `{rows: [{key, label, maps, summary, applies, skipped, lacks, variants}], variants, chosen, patch}` |
| `patches.add {tag, path, value, from?, maps?, package?}` | writes a `set` patch, or updates the one for the same field and maps | `{package, patch, receipt}` |
| `patches.rescope {id, maps, package?}` | rewrites `maps` | `{package, patch, receipt}` |
| `patches.revert {id, package?}` | removes the patch | `{reverted, left, receipt}` |
| `patches.toggle {id, on, package?}` | turns the patch on or off | `{package, patch, receipt}` |
| `patches.receipt {package?}` | what a build gets, per map: applies, skips, lacks, and the patches that are off | `{receipt, counts}` |

A bad `maps`, a field the tag lacks or a missing param is `INVALID_PARAMS`;
a patch that is not in the package is `REFUSED`. `node.peek` and the
bench carry `changed_by` (`pkg (maps)`) and the edit strip's `edited`,
`live` and `reload`. Tests: `api::tests::patches_tests` over an invented
tree, and `workspace`'s `patches_tests.rs`.

```sh
h2 studio patches.add '{"tag":"jpt!:objects\\weapons\\rifle\\damage","path":"damage_lower_bound","value":12.5,"maps":"multiplayer"}'
h2 studio patches.picker '{"tag":"jpt!:objects\\weapons\\rifle\\damage"}'
h2 studio patches.rescope '{"id":"p-0001","maps":["lockout"]}'
```

### New and take

| Method | Does | Answers |
|---|---|---|
| `tag.new_from {tag, path, maps?, package?, label?, preflight?}` | copies `tag` as a new tag at `path` (same group), a `new` patch over `maps` (omitted: the open level; `INVALID_PARAMS` with none open) | `{package, patch, resolution, closure, ok, problems, text, wrote, receipt?}` |
| `tag.take {tag, from?, maps?, package?, label?, preflight?}` | takes `tag` from map `from` (omitted: the first map that holds it as its main content) into `maps`, a `take` patch | the same |

`closure` has a row per map the patch applies to: `added` and `held` (tags the
write adds, tags the map holds and reuses), `raw_bytes` copied, a `summary`
line, `blockers`, `notes` and every `tags` row with the tag that names it.
`preflight: true` writes nothing. Without it the patch is written when `ok`
is true; a blocker (a tag in no layer, one not held exactly, a `snd!`, a map
that holds the tag already or a donor that holds only a variant, with no map
left to apply to) is `REFUSED`, named, and nothing is written. Tests:
`api::tests::bring_tests` over the patch store's invented tree (a tag only
`05a` holds, taken into `lockout`; `check.run {asset: "item:br:0"}` finds
nothing on the written item), `workspace::project_tests` (a campaign-only tag
and what it reaches built into a multiplayer map) and `workspace::reach`.

```sh
h2 studio tag.take '{"tag":"jpt!:invented\\camp\\only","from":"05a","maps":["lockout"],"preflight":true}'
h2 studio tag.new_from '{"tag":"jpt!:invented\\dmg\\a","path":"invented\\dmg\\a_copy","maps":["lockout"]}'
```

## Projects and edit files

A project is a package's `map` item: one map to build from the tree, its
import layers, the authored layer (the `tag` items the map takes), its
edit files, its kits and the other items it takes
(docs/tools/workspace/tag-workspace.md, "Projects"; code
`workspace::project`, `workspace::project_build`, `api/projects.rs`).
Each call reads the files again. The roots are the `tags_root` setting,
the data root and the checkout Studio was built from.

| Method | Does | Answers |
|---|---|---|
| `project.list` | every `map` item of the packages `content/*/` in the checkout, then `<data>/packages/*/` | `{projects: [{name, path, origin, package, item, level, mode, base, error}], packages: [{package, path, origin, levels, shared_edits, shared_imports, error}]}` |
| `project.read {project, closure?}` | resolves a project (a map's name, or a package directory with one map item) without building it or writing anything | `{project, file, package, item, origin, layers, authored, edit_files, edited, kits, scenario_from, lossy, problems}` |
| `project.build {project}` | builds and writes the map package `<data>/maps/<name>/` with `receipt.json`; the authored layer is kept under `<data>/workspace/generated/` | `{dir, map_id, file, unchanged, took_ms, receipt, cache}`; `cache` is the build cache's `{reused, rebuilt, dropped, changed, laid_out, laid_reused, output_reused}` ([tag-workspace.md](../../../tools/workspace/tag-workspace.md#build-speed)) |
| `project.play {project}` | refused (`REFUSED`) with no paired game, before anything is built; builds and writes as `project.build`, then calls the paired game's `maps.load {map_id}` | `{dir, map_id, file, unchanged, took_ms, game}` (`game`: `maps.load`'s answer) |
| `edits.list` | every `assets/tag-edits/*.yaml`, then `<data>/workspace/edits/*.yaml` | `{files: [{name, origin, path, entries, tags, problems}]}` |
| `edits.check {project}` | applies every edit of the project once over its layers | `{project, files, edited, problems: [{file, line, tag, why}], overrides}` |
| `edits.set {file, tag, path, value, project?}` | writes one `set` line into local file `file`; `project` records the tag's hash as `was` | `{file, path, line, replaced, was}` |

`problems` in `project.read` are what would stop the build: a missing
tree, base map, import layer or edit file, an authored tag a lower layer
holds or two items add, an edit that does not apply, a kit this build
lacks, a `ground` file. A package that does not load stops every call
that loads a project, named. `lossy` (with `closure`, a fresh project whose
scenario is in the layers) lists the closure's tags the tree does not
hold exactly. `project.build` fails (`FAILED`) with the same words; an
unknown project is `INVALID_PARAMS`; `edits.set` refuses (`REFUSED`) a
dead path, a value the field does not take and an entry made on another
hash.

```sh
h2 studio project.list
h2 studio project.read '{"project":"stage","closure":true}'
h2 studio edits.set '{"file":"tuning","tag":"jpt!:objects\\weapons\\rifle\\damage","path":"damage_lower_bound","value":12.5,"project":"stage"}'
h2 studio edits.check '{"project":"stage"}'
h2 studio project.build '{"project":"stage"}'
h2 studio project.play '{"project":"stage"}'
```

The same calls are `h2 tags project list|show|build` and `h2 tags edits
list|check|set`. `h2 tags import FILE --into PACKAGE [--tag PATH]
[--class CLASS] [--json]` is `import.sound` or `import.bitmap` by the
file's extension (`workspace::importer`, the one importer signature): a
package directory or the id of one under `<data>/packages/`; a tag
repository is refused by name. Tests: `workspace`'s `edits_tests.rs` and
`project_tests.rs` (invented trees), and
`projects_and_edit_files_resolve_over_an_invented_tree`,
`project_play_needs_a_game_and_loads_the_build_by_its_map_id` in
`api/tests.rs`; every example runs in
`every_method_in_methods_has_a_test`, where `project.build` and
`edits.check` answer that there is no tree and `project.play` that
there is no game.

## The content stage

`stage.*` drives the content stage (docs/apps/studio/content-stage.md, "The
agent flow") on Studio's own game; code `api/stage.rs`, `play/stage.rs`
and the checks in `api/stage_checks.rs`.
The game is a separate process: Studio starts `h2 play --editor` on the
stage's package when it has none (a request the window or `h2-editor
--serve` takes once a frame, as `game.start` is, but it needs no open map)
and talks to it over its agent socket.

| Method | Does | Answers |
|---|---|---|
| `stage.status` | whether the package is built, the own game, whether the stage is the map it has loaded, and what refuses the stage here | `{built, package: {state, key, dir}, game: {state, socket}, loaded, map, refusal, disc, image}` |
| `stage.open {content?, bay?}` | builds the stage project (`project.build`, kit `StageKit` and the content's kits), starts the own game when absent, loads the package with `maps.load {map_id}`, waits for gameplay on it, and stands the content on the subject pad of `bay` (`flat` by default) where the editor's subject stands (a weapon is also given to the player). `content` is a list of `{kit}` (the `pogo` kit places its first look) and `{tag, group}` (an object tag by path, group `weapon`, `vehicle`, `scenery` or `biped`). A tag the stage's map does not hold is `REFUSED` by name, before anything is spawned | `{opened, starting, map_id, unchanged, map, activation, bay, subject: {pad, yaw}, placed: [{item, group, tag, object, point, in_world, held}], took_ms}` |
| `stage.shoot {shots?, bay?, out?, frames?, every?, camera?, object?, node?}` | runs the game to map tick 90 and pauses; from each camera of the bay (all and `first`, or the named shots) places `render.view` and captures that tick in `retail` and in `vibey` lighting; `first` is the player's own view with the HUD, the view released (`camera` null); copies the PNGs to `out` (default `<cache>/studio/stage/runs/<run>/`) as `<bay>-<shot>-<lighting>.png`; releases the view and resumes the game. With `frames` (1 to 64) it films the standing object instead: pauses, puts `camera` (`{preset}` or `{at, look?, fov?}`, default the `front` preset), captures `retail` frame 0, then `session.step`s `every` ticks (1 to 600, default 10) and captures again, reading `world.object` each frame (`object`, default the subject's; `node` picks one of its pose nodes), and writes `<bay>-film-sheet.png`, a contact sheet of the frames | `{bay, tick, dir, shots: [{name, lighting, path, size, tick, camera}]}`; with `frames`: `{bay, object, camera, every, dir, sheet, frames: [{frame, tick, path, state: {pos, velocity, functions, animation, node, missing}}]}` |
| `stage.listen {cue}` | starts one of our host cues (`pogo/spring`) and meters it through the mixer (`audio.meter {play}`), with `loud` against the reference | `{levels: [{cue, at, peak_db, rms_db, lufs, clipped}], reference: {lufs, above, below, source}, loud}` |
| `stage.run {content?, bays?, golden?}` | `stage.open`, then shoots each bay (`flat` by default; `first` in the first), meters each host cue under the content's kit names, and runs the checks; a run with no content keeps its shots as the empty stage's; the report is kept as the last run | `{ok, checks: [{name, ok, value, bar, shot?, over, failed, advisory?}], shots, levels, reference, fits, skipped: [{check, why}], dir, content, key, tier, map_id, took_ms}` |
| `stage.golden {accept \| clear, content}` | keeps the last run's shots as the content's references for its stage key and tier (`<data>/stage/goldens/<content>/<key>/<tier>/`), or drops every reference of the content | `{accepted, content, key, tier, dir}` or `{cleared, content, dir}` |
| `stage.act {action, object?, ...}` | acts on the object `tag.open` stood on the stage (or `object`, an id as `world.object` spells it): `animation {name, loop?}` is `world.object.animate`, `fire {trigger}` holds the held weapon's trigger that many ticks (`probe.weapon`), `time {scale}` is `inspect.time`'s speed; `device {position}`, `function {name, value}`, `seat {seat}` and `drive {throttle, steer, ticks}` are validated, then `REFUSED` naming the game method each waits for | `{action, object, clip, found, graph, index, frames, loop}`, `{action, held_ticks, probe}` or `{action, scale, speed}` |
| `stage.camera {preset \| at, look?, fov?, bay?}` | puts the own game's private view (`render.view`) on one of the bay's cameras or on an eye looking at `look` (default the subject's pad); it stays until a shot, a film or `render.view {reset}` | `{bay, camera: {name, eye, yaw, pitch, fov}}` |

A call that had to start the game answers `opened: false, starting:
true`; call `stage.open` again once `stage.status` says `game.state` is
`running`. Refusals are `REFUSED` and named: the data root inside a Git
checkout (`git-data-root`), no disc (`no-disc`) and no `h2` image
(`no-image`; Studio never builds one), all in `stage.status`'s
`refusal`; `stage.shoot` also refuses with no own game, with a game
whose loaded map is not the stage, and an `out` inside a Git checkout. An unknown bay or
shot is `INVALID_PARAMS` and lists the ones the layout has.

`stage.run`'s checks are `visible`, `lit`, `not-clipped`, `first-person`,
`loud`, `fits` (one row per multiplayer map on the disc) and `golden`
(advisory unless `golden: "strict"`); `ok` is every check that ran
passing. A check that cannot run is under `skipped` with why: `visible`
with no empty-stage shots for the stage version and tier (run
`stage.run` with no content once), `fits` with no content or no empty
build, `golden` with no references or only another key's or tier's, and
`scale` and `agrees` (the world has no bounds field, and `model.render` is not set beside the game's shots yet; with no content given they say `no content given`). `spawned` runs over what `stage.open` placed, and says `no content given` with none.

Content is named by its kits sorted and joined by `+` (`pogo`, `empty`
for none). `stage.listen` refuses `tag` and `at`: the game plays host
cues only, unplaced. `stage.golden` refuses with no last run or one of
other content. `check.run`'s `stage` source reports the last run's
failed checks and is skipped with no disc, image or own game.

```sh
h2 studio stage.open '{"bay":"flat"}'
h2 studio stage.status
h2 studio stage.shoot '{"shots":["ground","front"]}'
h2 studio stage.run '{"content":[{"kit":"pogo"}]}'
h2 studio stage.golden '{"accept":true,"content":"pogo"}'
```

Tests: `play::stage::tests` (the calls in order and both lightings over
the invented game `play::testing::StageGame`, `first`, `listen`, each
refusal), `api::stage_checks::tests` (each check passing and failing on
invented pictures and levels; `stage.run` over the invented game failing
`lit` and `first-person` on a black capture and `loud` on a clip raised
12 dB), `content_kit::stage::fits::tests`, `api::checks::tests` (the
stage skipped with no game) and `api::tests::stage_tests`; every example runs in
`every_method_in_methods_has_a_test`.

## The browser

`asset.*` is the browser's data (docs/apps/studio/studio-redesign.md, "The
browser"; `app/assets.rs`). An asset is named by an id: `tag:<group>:<path>`
(a tag of the tree, or one a package adds), `package:<id>` or
`item:<package>:<n>` (the n-th item of a package's manifest), `voice:<id>`
or `forge:<map>:<file>` (a Forge map variant).

`asset.list {root?, package?, kind?, map?, query?, limit?}` answers
`{rows, total, limit, truncated, maps, kinds, problems}`. With `root`
`tags` (the default) a row is one tag path of the tags tree. A tag every
map holds alike is one row with `variants: []`; where maps hold different
contents the row's `variants` lists each with its `maps`. While the
store's catalogue (`assets.idx`) is current, a content is an asset by
asset hash (`hash` on a row with one; `hash`, `files`, `variant` and
`maps` on each entry of `variants`), so two files that differ only in
what ties them to their map are one content, and `used` names the keys
whose tags reference the tag. A tag the catalogue could not hash has no
asset and its files are its contents. Without a catalogue, or with a
stale one (a line in `problems`), a content is a file and an entry of
`variants` is
(`variant`, null for the main file, and its `maps`). A tag a package
adds is in the same list
(`new: true`, `origin: "package"`, badge `new in <package>`); a tag an
edit line of a package on touches has badge `edited by <package>` and
the packages in `packages`. `kind` is one of `kinds` (Maps, Objects,
Models, Animations, Bitmaps, Shaders, Effects, Sounds, Screens, HUDs,
Strings, Other, Voices) or a tag group; the kind `Voices` lists a
`voice:<id>` row for each character and the announcer, with `state` (`no
dataset`, `dataset`, `fine-tuned` or `announcer`), `minutes`,
`pending_asr` and `tuned`; `map` keeps what that map's manifest
holds, with the tags a package adds for it; every word of `query` must
match the path, group, kind or a package id; `package` keeps what that
package adds or edits. `root` `packages` lists the set (baked, then
`<data>/packages/`) with on or off and why; with `package` it lists that
package's items. On item rows, `kind` is the Browser kind of what the
item builds (including **Game types** and **Playlists**), and `item_kind`
is its manifest kind. Use `kind` to filter those rows. `root` `live` answers `offline: true`: the server's
offer is not held. A missing tree is refused with the way to make it
(`workspace.extract`).

`asset.thumb {asset, out?}` writes a PNG and answers its path: the
picture a Browser row draws (`app/assets/thumbs.rs`).

| Asset | PNG | Answer |
|---|---|---|
| a package's `bitmap` item with a PNG source | the source as it is | `{asset, path, bytes, source}` |
| a bitmap tag (`tag:bitm:<path>`) the open map holds | image 0 at its base level, 64 pixels on its longer side | `{asset, path, bytes, width, height, source}`, `source` the map |
| a bitmap no open map holds; any other tag (a model through `model.render`, a waveform, a screen) | none | `not-yet` |

`asset.drop {file, package?}` is a source file dropped on the window
(`app/assets/drop.rs`). It answers `{file, kind, tag, package, front, log}`.

| File | `kind` | `tag` | As |
|---|---|---|---|
| `.wav` | `sound` | `sounds\<name>` | `import.sound`; opens the source tab |
| `.png` | `bitmap` | `bitmaps\<name>` | `import.bitmap` |
| `.yaml`, `.yml` | `model` | `models\<name>\model` | `import.model`; opens the source tab |

`<name>` is the file's name in lower case with `-` for every run of other
characters. With no `package`, the method uses the edit target or returns
`NO_TARGET`. Any other file is `INVALID_PARAMS` (`source.open` opens a
map); a file the import refuses is refused the same way.

`asset.copy {asset, package?, to?}` is **New from this...**. It writes
`tags/<path>.<group>.yaml` holding only `like: '<group>:<path>'`, adds a
`tag` item to the package's `package.toml` and rewrites its
`package.lock`. The package is one under `<data>/packages/` (a baked one
is refused); the new path is `to`, or the source's with `_copy`; a path
the tree or the package already has is refused. The reply gives the
new source tab's `item:` id as `doc`. With no `package`, the method uses
the edit target or returns `NO_TARGET`.

`asset.links {asset}` answers what the asset uses, what uses it and which
editors open it (docs/apps/studio/studio-flow.md, "Links"; `app/links.rs`):
`{asset, uses, used_by, changed_by, editors, problems}`. A link is `{asset, role, via}`;
`role` groups it (Model, Animations, Sounds, HUD, Projectile, Variant,
Voice, Package, or the target's kind). A tag's `uses` are the tags its file
references (`via` is `node <n> +<offset>`) and, for a dialogue sound, the
voice that says it (`voice:<character>`); its `used_by` are the tags that
reference it and the packages that add or edit it; its `changed_by` is every
package with a patch on it in load order, each `{package, item, asset, change,
maps, forked, blocks, fields: [{path, value, from?, wins}]}` (`change` is
`edit`, `patch` for a `tag-delta` or `replaces`; `wins` is false for a field
a later package sets or an asset a later package overrides whole;
`app/mods.rs`). A `variant` item uses the
`rules` item of its script key, which lists the variant under `used_by`.
An item lists the tag it adds or edits and its package; a package lists its
items and `requires`. `editors` is `[{id, label, why_not}]`. A tag file that
does not decode, or a missing tree, is named in `problems`. A bad id is
`INVALID_PARAMS`; an unknown package or item number is `REFUSED`.

`asset.where_used {asset}` and `asset.edits {asset}` are the Browser's link
views (`app/assets/browse.rs`): the rows replace the Browser's list, as the
menu entries **Where used** and **Show edits** leave them, and the call
answers `{asset, view, rows: [{asset, role, via}], total, problems}`.

| Method | `view` | Rows |
|---|---|---|
| `asset.where_used` | `where_used` | `used_by` of `asset.links`, for any asset id |
| `asset.edits` on a tag | `edits` | each item with a patch on it in load order: `role` is `edit`, `patch` or `replaces`, `via` is where the item reaches then its lines (`x = 1`, `(overridden)` for a line a later package takes) |
| `asset.edits` on a package | `edits` | its `edits` and `tag-delta` items and the items that replace an asset, `via` the source |

`asset.edits` on an item or a voice is `REFUSED`; a bad id is
`INVALID_PARAMS`. A refused call leaves the view as it was.

```sh
h2 studio asset.list '{"kind":"Objects","query":"rifle"}'
h2 studio asset.list '{"root":"packages","package":"pogo"}'
h2 studio asset.drop '{"file":"/tmp/boing.wav","package":"my-pack"}'
h2 studio asset.copy '{"asset":"tag:weap:objects\\weapons\\rifle","package":"my-pack"}'
h2 studio asset.links '{"asset":"tag:weap:objects\\weapons\\rifle"}'
h2 studio asset.where_used '{"asset":"tag:hlmt:objects\\weapons\\rifle_model"}'
h2 studio asset.edits '{"asset":"package:pogo"}'
```

## Forge variants and items

`forge.*` is the Forge map variants and the Forge palette
(docs/apps/studio/studio-flow.md, "Forge variants and items";
`app/forge_variants.rs`, `app/assets/forge.rs`, `api/forge_variants.rs`).

| A variant | Asset id | `source` |
|---|---|---|
| a `map-variant` item of a package that is on | `item:<package>:<n>` | `package` |
| a file saved in the game, `<data>/map-variants/<map>/<file>.h2mapvariant` | `forge:<map>:<file>` | `saved` |
| a file fetched from Live; listed, does not open | `forge:<map>:<file>` | `live` |

`shell.open {asset}` opens either as a tab.

| Method | Does |
|---|---|
| `forge.variant.list {query?, limit?}` | the variants of every map, the items first: the rows of `asset.list {kind: "Forge variants"}`, `{asset, name, map, file, source, package, editable, things, id, base}` |
| `forge.variant.read {asset?}` | the variant's things: `{target, block, added, removed, item, piece, notes, fields: [{field, type, value}]}`, with `package`. With no `asset`, the open one, with its unsaved edits (`dirty`) |
| `forge.variant.set {asset?, target, field, value}` | sets a field the variant writes; one undo step of the document. `asset` opens that variant first |
| `forge.variant.save {package?}` | writes the open variant as a `map-variant` item of `package`, else of the edit target: `{asset, saved, dirty, edit_target, path, log}` |
| `forge.variant.place {block, item, at}` | adds an add op: `item` (`<group>:<path>`) in `block` at `at` |
| `forge.palette {category?, query?}` | lists matching `rows`, their `total` and any library `problems`. Categories are `weapons`, `vehicles`, `scenery`, `blockout` and `prefabs` |
| `forge.prefab.save {name}` | writes the selected added objects to a prefab in the Forge data directory, relative to the first selected object |
| `forge.prefab.place {name, at}` | places the saved prefab with its pivot at world coordinates `[x,y,z]`. All parts share one undo step and one proposal to the own game in Forge |
| `forge.variant.move {target, at}` | adds an entry op setting `target`'s position |
| `forge.variant.delete {target}` | adds an entry op removing `target` |
| `forge.items {query?, map?, custom?, limit?}` | the Forge palette, the rows of `asset.list {kind: "Forge items"}`: tag rows with `forge: {menu, custom, source}` |

`forge.variant.save` writes the item the variant was opened from when it
is the package's. A variant of another package, or one saved in the game,
becomes a new item at `map-variants/<map>/<name>.h2mapvariant`, and
`asset` is that item's id from then on. No file under
`<data>/map-variants/` is written.

A thing's `target` is `added:<op>` for an entry the variant adds and
`base:<block>:<index>` for an entry of the base map it edits or removes.
`type` is `bool`, `int`, `float`, `vec2`, `vec3`, `vec4`, `text` or `tag`; a
tag's value is `<group>:<path>`, or null for none. `forge.variant.set`
replaces the value of the write that gives the field its value, so it adds
no op; the value keeps the field's type and the document must still pass
`forge_doc::validate`.

Place, move and delete each add one op and are one undo step. With the
own game in Forge (`game.start {forge: true}`) each op also goes to it as
`forge.propose`, and the answer carries `live: {things, changed, error}`,
the game's `forge.things` as last read
([game-view.md](../game-view.md#forge-in-the-own-game)). A base entry is
named with its print, from the document's own entry ops or the game's
list; with neither the edit is `REFUSED`.

| Refusal | Code |
|---|---|
| no variant is open; a field the variant does not write; an entry it does not have; a variant from Live | `REFUSED` |
| `forge.variant.save` with no `package` and no edit target | `NO_TARGET` |
| a value of another type; a `target` that is not `added:<op>` or `base:<block>:<index>` | `INVALID_PARAMS` |

A variant with unsaved edits does not close, and another does not open over
it: save it or undo the edits.

`forge.items` rows by `forge.source`:

| `source` | Rows | `custom` |
|---|---|---|
| `disc` | every tag of the tree in a group Forge places: `weap`, `vehi`, `eqip`, `scen`, `bloc`, `mach`, `ctrl`, and the spawner collections `itmc` and `vehc` | false |
| `package` | the tags the packages that are on add in those groups | true |
| `blockout` | the kit's block-out set (`forge_shapes::starter`), `bloc` under `forge\blockout\` | true |

`asset.where_used` and `asset.links` on an item's `tag:` id list the
variants that place it (`role` `Forge variant`, `via` `<n> placed in <name>`);
`asset.links` on a variant lists the tags it places under `uses`.

```sh
h2 studio forge.variant.list '{}'
h2 studio shell.open '{"asset":"item:my-pack:0"}'
h2 studio forge.variant.set '{"target":"added:1","field":"position","value":[1.5,0,2]}'
h2 studio forge.variant.save '{}'
h2 studio forge.items '{"custom":true}'
h2 studio asset.where_used '{"asset":"tag:weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle"}'
```

`asset.fork {tag, map, package?, set?}` is Fork for this map
(docs/tools/workspace/asset-store.md, "In Studio"; `app/mods.rs`). `tag` is
`<group>:<path>` or `tag:<group>:<path>`; `package` is a local package, else
the edit target (`NO_TARGET`). The tag's lines go into `edits/<map>.yaml` of
the package, an `edits` item whose `maps` names `map` alone, so every other
level reads the asset as it was. Without `set` the lines are the ones the
package's other `edits` items that reach `map` have for the tag (the last to
set a path wins); with `set`, a list of `{path, value, from?}`, those lines are
put in by path. The answer is `{package, tag, map, file, item, lines,
from_items, created}`. A tag with no line to fork, a tag forked for the map
already (without `set`) and a built-in package are `REFUSED`; a map that cannot
name a file (letters, digits, `_` and `-`) or a tag that is not one is
`INVALID_PARAMS`. The lock is rewritten.

`asset.revert {tag, map?, package?}` takes the tag's lines out of the
package's `edits` items: with `map` only the item that names that map alone,
without every `edits` item with an entry for the tag. An item left with no
entry goes with its file. The answer is `{package, tag, map, removed: [{item,
file, maps, lines, item_removed}]}`; a tag with no line is `REFUSED`.

The tests (`api/tests/assets_tests.rs`, `api/tests/links_tests.rs`,
`api/tests/mods_tests.rs`) run over an invented tree and local packages.

## Packages

`package.*` is the package document (docs/apps/studio/studio-redesign.md,
"Packages"; `app/package_doc.rs`, `api/packages.rs`). A package is a folder
under `<data>/packages/<id>/` with `package.toml`, its files and
`package.lock`; the built-in packages are listed and read but never written
(`REFUSED`, "built in"). The load order and what is off are
`<data>/packages/set.toml`; the edit target is `<data>/packages/target.txt`.

| Method | Answers |
|---|---|
| `package.list` | the set in load order, then the packages that are off, each `{id, name, package_id, origin, dir?, on, why?, always_on, signed, features, items, scopes, target, editable}`, with `problems`, `content_hash` and `target` |
| `package.read {id}` | the manifest as `package` and `credit`, each item with `index`, `asset`, `builder`, `builds`, `scope` and `changes_map`, the lock, and `problems`. Scoped edits items include parsed `edits` with the saved tag, field paths and values, or `edits_error` if the source cannot be read |
| `package.new {id, name}` | an empty package with its manifest and lock; a taken, malformed or always-on id is refused |
| `package.set {id, path, value?}` | a `[package]` field (`name`, `description`, `image`, `requires`, `after`, `features`) or `credit.<field>`; no value removes an optional one; `id` and `format` are not edited |
| `package.patch.add {id, name?, tag, path, maps}` | saves the changed field from the open tag document as a single `edits` item. Use `group:path` for the tag and its named field path. Pass `"all"` or a nonempty list of map names. A map must contain the tag. Supplying `name` creates a new package containing the patch. Repeating the field and map selection in that package updates its source. Returns `{id, item, source, tag, path, maps}`. |
| `package.item.add {id?, item, at?}` | an item in its manifest form; its files are in the folder already, with no `..` or absolute path |
| `package.item.set {id?, index, path, value?}` | one field of an item (`kind`, `source`, `inputs`, `tag`, `maps`) |
| `package.item.remove {id?, index}` | the item leaves the manifest; its files stay |
| `package.target {id?, clear?}` | the edit target, read, set to a local package, or cleared |
| `package.enable {id, on}` | `set.toml`'s `off`; `left_out` lists the packages that `require` the one switched off; `effect: {live, reload, maps}` is what the package's patches do on the maps they reach, each of which then waits on a reload of the map |
| `package.order {ids}` | `set.toml`'s `order`; `loaded` is the resulting load order |
| `package.move {id, by}` | moves one package `by` places in the order (later wins); answers `package.order`'s with `effect` |
| `package.stack` | the global bar's stack: `{write_target, packages: [{id, name, on, why, builtin, always_on, target, patches: {on, total}}], overrides: [{tag, path, winner, loser}], waiting: [{package, patch, effect}], waiting_count}`; `waiting` clears when the map is reloaded (`edit.apply reload`, **Reload map**) |
| `package.import.check {path}` | reads a `.h2pkg` and answers its preflight, writing nothing: `{package, summary, tree, patches, maps_applied, skipped: [{map, patch, why}], lacking, requires_missing, replaces}`. `REFUSED` for a file that is not an archive, fails a hash, holds an unsafe or forbidden path, has a lock that is not for its files, a patch list that does not read, or a built-in id |
| `package.import {path?, replace?}` | writes the archive `package.import.check` read (or `path`, read first) as a local package that is off in the set; a package of that id is replaced only with `replace` (`REFUSED` otherwise). `relower` says when its patches could not be built over this tree |
| `package.check {id?}` | `{ok, count, findings: [{kind, message, item?, file?, line?}]}`: `lock` (missing or stale), `files` (a cache map, a `.h2tag` bundle, a `.h2lm` lightmap bundle or `.h2gi` transport cache, disc files, model weights or a dataset folder), `store` (a file that is a raw resource or a tag file of the user's tag store, by SHA-256; `package.read`'s `problems` and Problems list it too), `item` (no builder, a missing or oversize source, a source its builder refuses), `set` (a requirement missing or off), `conflict` (a tag path another package adds) |
| `package.build {id?, map?, out?}` | for each map of the open source the package has an item for (or `map`), `{map, scope, touched, took_ms, tags, added, changed, overrides, bytes, problems}`; with `out`, each built map is written to `<out>/<map>.map` |
| `package.play {id, map}` | the build for `map` and `game: {requested: true}` when Studio launches its own game with that map as the override. Read `game.status` for the launched map. With an external pairing, `game` holds the reply to `game.load`. |
| `package.export {id, out}` | `{id, out, files}`; creates a new folder outside Git with the local package manifest, generated lock and named sources; refuses an existing destination, forbidden package files and tag-store bytes. An `out` ending in `.h2pkg` is one archive file instead (manifest, lock, `patches.yaml` and sources; replaced if there) and answers `bytes` too |
| `package.diff {id?, map?}` | `{id, map, assets, counts, levels, built, conflicts, problems}`: `assets` is one row per asset the package changes or adds, `{asset, item, item_asset, change, maps, forked, ...}` where `change` is `edit` (with `fields: [{path, to, from?}]`, `blocks: [{path, op}]` and `was?`), `patch` (a `tag-delta`, with `was`), `override` (a `replaces`, with its hash) or `added`; `counts` counts them and the forks; a scoped field row includes its own matching `levels` when a source is open, including tags added by required packages; `levels` are the maps the package changes (the open source’s maps by scope and matching tag, or the explicit names of unmarked items without an open source). With `map` (of the open source) the whole set is built over it and `conflicts` is the conflict table's rows `{map, kind: refused \| override, package, why, involves, other?, tag?, path?}`; `built` is false, with the reason in `problems`, when the build did not run. A read that built keeps its rows as that level's in Problems |

Each write puts the new manifest through the set before it keeps it: a
manifest that does not read, a source that is not in the folder, a
`requires` cycle or a set `content::package::Set` refuses leaves the old
manifest in place and answers `REFUSED` with the reason. `package.enable`
and `package.order` refuse by name: `core` and `ui` cannot be switched off
(`SetError::AlwaysOn`), and an order that puts a package before one it
`requires` or follows names both. A `set.toml` written by hand that turns
`core` off is named in `package.list`'s `problems` and stops every write to
the set file. The edit calls that default `id` to the edit target answer
`NO_TARGET` when none is set. `package.build` needs a source (`NO_DOCUMENT`) and
refuses a package that is off; `package.diff` needs one only for a `map`. When Studio is paired to an external game, `package.play` compares the two package sets when both sides provide a content hash and refuses a mismatch before loading the level.

```sh
h2 studio package.new '{"id":"my-pack","name":"My pack"}'
h2 studio package.target '{"id":"my-pack"}'
h2 studio package.order '{"ids":["my-pack","pogo"]}'
h2 studio package.check '{"id":"my-pack"}'
h2 studio package.build '{"map":"lockout"}'
```

The tests (`api/tests/packages_tests.rs`) run over invented packages under
a temporary data root.

## Problems

`problems.list {source?, asset?}` is the Problems panel's list
(docs/apps/studio/studio-redesign.md, "The shell"; `app/problems.rs`,
`api/problems.rs`), read again on every call. A row is
`{source, area, code, severity, message, target, path?, asset?, field?,
tool?, line?, col?}`, worst first. The sources:

| `source` | Rows from |
|---|---|
| `check` | `check.run`'s `models` and `sounds` checks, and the diagnostics of the script open in the script editor (area `scripts`, code `script.<code>`, target `<title>:<line>`, with `line` and `col`; the row opens the editor with the cursor there) |
| `ui` | `ui.check` |
| `hud` | `hud.check` and the HUD kit's check |
| `package` | the manifest checks `h2 package check` runs over the packages under `<data>/packages/`: an item with no builder, a missing or oversize source, a source its builder refuses, two items that add one tag path, a file that is a raw resource or a tag file of the user's tag store (`workspace::store_findings`), and the conflict rows of the last `package.diff` with a `map` for each level (`package.refused`, a warning: the package is off for that level, with the reason; `package.override`, a note: a later package's value for a field or an asset wins; target `<map>: <package>`, asset `package:<id>`). A refresh keeps those rows; the next diff of the level replaces them |
| `build` | what the game's package set refuses to load, as the boot log says it: an unreadable package, a refused id, a `requires` that is missing, a set that cannot be ordered |
| `ground` | the last AI ground build of the open map: a label it could not honour (`ground.label`, a warning, target `<label>[<index>]`) or why it failed (`ground.build`, an error); the tool is the scenario ([AI ground](agent-api-extensions.md#ai-ground)) |

Each row names what opens it: `asset` (`tag:<group>:<path>` for a tag of
the open map, `package:<id>` or `item:<package>:<n>`), `field` (the field
of the tag the finding names, from a model finding's `tag.set path`), or
`tool` (`ui-screens` or `hud` for a screen or a HUD, which are not
assets). The answer is `{problems, counts: {error, warning, note, total,
by_source}, ran: [{source, check, findings}], skipped: [{source, check,
why}]}`; a check that cannot run is under `skipped`. With `source` only
that source is read and the panel's other rows stay. The panel's
double-click on a row is `Action::OpenProblem`: a tag opens in its editor
with the field shown, a package or item shows in the browser, a screen or
a HUD shows its tool.

`asset` (an asset id) keeps the rows about that asset: those whose
`asset` is it, and for the HUD, a screen at its state and the open script
the rows their tool holds (`App::asset_problems`, `App::doc_problems`). The
number on the header's **Check** is the same rows' count
(`App::doc_problem_count`), so it equals this call's `counts.total` for
the document's asset. A HUD document has no asset id of its own when it
was opened from a map; its count is the `hud` rows.

```sh
h2 studio problems.list '{"source":"package"}'
```

The tests are `app/problems_tests.rs` (findings of two invented sources
list together, a row opens its document and field), `api/tests/problems_tests.rs`
and `headless::tests::the_problems_panel_lists_rows_and_a_double_click_opens_them`.

## Sounds into a package

`import.sound {file, package?, tag, class?}` (`api/import.rs`,
`app/sound_import.rs`) adds a WAV to a local package as a `sound` item that
writes the `snd!` `tag`. The WAV (16-bit PCM, mono or stereo, any rate) is
copied unchanged to `sounds/<last segment of tag>.wav`, the item is added to
`package.toml` and `package.lock` is rewritten. `class` is a sound class by
name (`weapon_fire`, `ui`) or number; the default is `ui` (51), and any
other is written to `sounds/<name>.sound.yaml`, a `data` item beside the
WAV. The answer is what the build will write: `rate` (22,050, 32,000 or
44,100 Hz, the nearest not below the clip's), `frames` at that rate,
`duration_ms` and the `bytes` of Xbox ADPCM, with `from` the clip's own
rate, channels and frames. The sound source tab shows the waveform and
plays the WAV. Its `item:` id is `doc` in the reply. With no `package`,
the method uses the edit target or returns `NO_TARGET`. A package that is baked, a tag the package adds
already or a file that is not a 16-bit PCM WAV is refused; a class that is
not one is `invalid params`.

```sh
h2 studio import.sound '{"file":"/tmp/boing.wav","package":"my-pack","tag":"sounds\\boing"}'
```

The build is `workspace::build` (`h2 package build`); the tests
(`api/tests/import_tests.rs`, `workspace/src/import_tests.rs`) run over
invented tones and an invented map.

## Models into a package

`import.model {file, package?, tag}` adds a primitive model YAML and the
sibling atlas PNG it names to a local package as `model` and `data`
items. The model builder checks both files before Studio writes them.
The destination tag is a path such as `models/invented/box`. The
result includes the package, the `tag:hlmt:` asset id, the YAML's
relative `source`, the model item's index and the package directory.
The model source tab shows the mesh as a wireframe and the result
includes its `item:` id as `doc`. With no `package`, the method uses
the edit target or returns `NO_TARGET`.

## Sound edits

`sound.edit`, `sound.render` and `sound.permutation` (`api/sound_edit.rs`,
`app/sound_edit.rs`, the `sound-edit` crate) change what a package's `sound`
item sounds like without touching its WAV. A sound is named by `package`
(a local package's id) and `source` (the item's WAV, e.g.
`sounds/boing.wav`, as `import.sound` answers it); a package that is built
in is refused, and so is a `source` that is not a `sound` item of it.

`sound.edit {package, source, op, ...}` changes the list of edits kept in
`<source>.sound.yaml` (a `data` item of the package, added with the first
edit, the lock rewritten). `op` is an edit to add (at `at`, the end by
default): `trim {start_ms, end_ms?}`, `fade_in {ms}`, `fade_out {ms}`,
`gain {db}`, `normalise {lufs, ceiling_dbfs?}` (the default ceiling is -1
dBFS) or `silence {start_ms, end_ms}`; or `remove {index}`,
`move {from, to}`, `undo` (drops the last edit and answers it as
`removed`), `clear` or `list`. Times are milliseconds into what the edits
before left. The list is rendered before it is written: an edit that does
not apply (a trim that leaves nothing, normalising silence, a gain past 60
dB) is refused by its place (`edit 1: ...`) and the package is left as it
was; a param the edit does not take is `invalid params`. With
`permutation: n` the edits are that permutation's. The answer is the list,
`changed` and the levels of the render (as `sound.measure`'s).

`sound.render {package, source, permutation?, upto?, out?, bins?}` renders
the WAV through the first `upto` edits (all by default) and answers the
levels `before` and in `render`, and the waveform `peaks`; with `out` it
writes a 16-bit PCM WAV there. `out` is refused inside the package, whose
WAVs are the sources, and nothing in the package is written.

`sound.permutation {package, source, op}` keeps the sound's other
permutations, `permutations:` of the same file: `add {file, weight?,
gain_db?, skip_fraction?}` (the file must be a WAV of the package, and
becomes a `sound` item of it), `remove {index}`, `set {index, weight?,
gain_db?, skip_fraction?}`, `move {from, to}` or `list`. Each row carries
the loudness of its file after its edits, or why it does not render, with
`source_row` for the source's own. The build writes the source's own
permutation; encoding the listed files into the `snd!` is not built.

```sh
h2 studio sound.edit '{"package":"my-pack","source":"sounds/boing.wav","op":"fade_out","ms":40}'
h2 studio sound.render '{"package":"my-pack","source":"sounds/boing.wav","out":"/tmp/boing.wav"}'
```

The tests are `api/tests/sound_edit_tests.rs` (each op over an invented
ramp, the source's bytes unchanged, undo and reorder, the refusals),
`workspace/src/import_tests.rs` (the build renders the list) and the
`sound-edit` crate's own.

## Pixels

`pixels.import`, `pixels.stroke`, `pixels.mips` and `pixels.save`
(`api/pixels.rs`, `app/pixels.rs`, `workspace::pixels`; the bench is
[pixels.md](../pixels.md)) are the Pixels bench's document. One bitmap tag is
open at a time, named `bitm:<path>`.

| Method | Does |
|---|---|
| `pixels.import {tag, file?, layer?, package?}` | opens the tag (the package's saved layers, else the open map's image 0), or puts the PNG `file` in as the image or, with `layer`, a new paint layer; answers the shape (`width`, `height`, `format`, `layers`, `history`, `live`); NO_DOCUMENT when there is nothing to open and no `file` |
| `pixels.stroke {op, tag?, layer?, points?, at?, color?, size?, hardness?, tolerance?, name?, read?}` | `op` brush, erase, fill, pick, undo, redo, layer.add, layer.remove, layer.show or layer.hide; answers `changed`, the history, `live` and `read` as the composite's texels (`#rrggbbaa`) |
| `pixels.mips {size?, format?, level?}` | resizes or gives the format first, then regenerates the chain of the composite and answers each level (`first` texel, and with `level` all its texels up to 16,384); `effect` is `reload` when the size or format changed |
| `pixels.save {package?, maps?}` | writes the PNG, the layers and the `raw` patch (see [pixels.md](../pixels.md)); answers the `patch` id, `source`, `effect` and the `sha` of the PNG |

`live` is true when a stroke goes to the paired game on the next frame:
the tag is in the open map at the document's size (`app::pixels::pixels_send`).
Errors: INVALID_PARAMS for a bad op, colour, point or format; NO_DOCUMENT
with no document; REFUSED when the package cannot take the save.

## Pictures into a package

`import.bitmap {file, package, tag}` (`api/import.rs`,
`app/bitmap_import.rs`) adds a PNG to a local package as a `bitmap` item
that writes the new `bitm` `tag`. The PNG (any bit depth and colour type) is
copied unchanged to `bitmaps/<last segment of tag>.png`, the item is added
to `package.toml` and `package.lock` is rewritten. The answer is what the
`bitmap` builder writes (`workspace::bitmap`): one linear `argb8888` image
of the PNG's `width` and `height` with one mip, `bytes` of pixels, and
`class: "shape"`, because a new tag reaches a game by a build and a load,
never by a push ([live-editors.md](../live-editors.md)). A package that is
baked, a tag the package adds already or a file that is not a PNG is
refused; a tag that is not a path is `invalid params`. A bitmap with mips or
another format is made by `bitmap.reshape` on the built tag.

```sh
h2 studio import.bitmap '{"file":"/tmp/icon.png","package":"my-pack","tag":"ui\\icon"}'
```

The tests are in `api/tests/import_tests.rs`, over an invented PNG.

## Art into a material slot

`import.slot {file, tag, slot, package?, id?}` and `slot.preview {file, tag,
slot, on_screen?, mip?, out?}` (`api/slot_art.rs`, `app/slot_art.rs`,
`workspace::slot_art`) put one owned PNG into one bitmap slot of a shader
(`tag` and `slot` as `shader.read` lists them), and show it first. A slot
is supported when its bitmap is a retail one the shader already names and
the image it draws is 2D, in a format Studio writes, with its pixels in this
map. The picker refuses any other by name:

| Refusal | Says |
|---|---|
| a slot the shader lacks | `<shader> has N bitmap slots: there is no slot K` |
| a slot that names no bitmap | `names no bitmap, so there is no image to shape the art like` |
| a cube or volume image | `image I of <bitmap> is a Cube image: art goes into a 2D one` |
| a format Studio does not write | `image I of <bitmap> is P8, not a picture format Studio writes` |
| a lower mip only | `stores only a lower mip in this map` |
| images added in Studio, not saved | `save the map first` |
| a bitmap the package adds images to already | `adds images to <bitmap> already` |

`import.slot` writes two items to the package (default the edit target):
a `bitmap-images` item that appends the PNG to the slot's bitmap, shaped
like the image the slot draws now (`like`), and an `edits` item that sets
`postprocess[0].bitmaps[slot].image` to the new image's index, with `from`
the index it had. The PNG is copied to `art/<id>.png` and the edit to
`edits/<id>.yaml`. Another shader that draws the bitmap's retail images
draws them still. The answer names the `target`: the bitmap, `like`,
`index`, the size, the format and the mips.

`slot.preview` writes `before.png` (the image the slot draws now) and
`after.png` (the PNG fitted as the build fits it, `workspace::fit`) to
`out` (a directory outside Git, default `<cache>/studio/slot`), both at one
mip. For a material, `on_screen` is the width in pixels the material draws
the bitmap at and picks the mip, or `mip` asks for one. For a HUD or
interface bitmap, `{file, bitmap, image}` draws both at native size. It
writes nothing to a map or package.

```sh
h2 studio slot.preview '{"file":"/tmp/floor.png","tag":"shad:levels\\test\\shaders\\floor","slot":0,"on_screen":64}'
h2 studio import.slot '{"file":"/tmp/floor.png","tag":"shad:levels\\test\\shaders\\floor","slot":0,"package":"my-pack"}'
h2 studio package.check '{"id":"my-pack"}'
h2 studio package.export '{"id":"my-pack","out":"/tmp/my-pack"}'
```

The tests are `workspace/src/slot_art_tests.rs`, over an invented map and
a generated PNG: import, package, export and a rebuild from the exported
copy equal byte for byte; the picker's refusals by name; both preview
images at native size and at a lower mip.


## Project history

`history.*` (`api/history.rs`, over `workspace::history`) keeps a project's
files in a Git repository of the user's own; the design is
[project-history.md](../project-history.md). The History window
(`ui/history.rs`) sends the same calls, and its state is `app.history`.

| Method | Params | Answers |
|---|---|---|
| `history.new` | `{root, id, name, git?}` | a package folder with its `package.toml`; with `git`, the history started and open. `{root, package, git}` |
| `history.start` | `{root}` | `git init` at the folder with the ignore and attribute rules. `{root, branch}` |
| `history.open` | `{root}` | the repository `root` is in. `{root, branch}` |
| `history.status` | `{}` | `{open, root, branch, has_commits, entries: [{path, from?, staged?, unstaged?}]}`; a change is added, modified, deleted, renamed, untracked or conflicted |
| `history.diff` | `{path, staged?}` | `{path, staged, binary, text, added, removed}`; a binary file has no text |
| `history.stage`, `history.unstage` | `{paths?}` (all when none) | `{staged}`: the paths staged in all |
| `history.commit` | `{message}` | `{commit, short}` |
| `history.restore` | `{paths}` | `{restored}`: the paths as the last commit has them |
| `history.log` | `{path, limit?}` | `{path, commits: [{id, short, author, date, subject}]}`, newest first |

`REFUSED`: a root that is, holds or lies inside the data root or tag tree;
a root inside another checkout (no nested repository) or one that already
is a repository; no open history; an empty message, nothing staged, a
conflicted path or no author identity on a commit; a restore of a new
file that is not staged. `FAILED` is a `git` error with its stderr. Tests:
`api/tests/history_tests.rs`.

```sh
h2 studio history.new '{"root":"/Users/me/Projects/grip","id":"grip","name":"Grip","git":true}'
h2 studio history.status
h2 studio history.diff '{"path":"grip.yaml"}'
```

## Errors

The JSON-RPC codes (`-32700` parse, `-32601` no such method, `-32602`
bad params), and ours (`studio_proto::code`):

| Code | Name | Meaning |
|---|---|---|
| 10 | `NO_DOCUMENT` | the call needs a document that isn't open |
| 11 | `REFUSED` | checked and refused, with the reason: growth, a built-in variant, a Git checkout, the map's source |
| 12 | `UNSAVED` | it would drop unsaved edits; save, or pass `"discard": true` |
| 13 | `NOT_YET` | a planned method; `data.lane` says who builds it |
| 14 | `FAILED` | it ran and failed (I/O, a map that doesn't read) |
| 15 | `NO_GPU` | nothing renders here |
| 16 | `NO_TARGET` | the call writes to the edit target and none is set (`package.target`) |
