# Campaign Evolved in the tag store

Status: Partial. E10 imports as a collision-derived grey box with the source scenario, wide render geometry and instanced collision. The independent player-weapons import stages source geometry, textures, Blam animation graphs and compatible numbers in canonical tags, with explicit host approximations and unconverted features. The authored stand-in exercises the world store entry.
Code: `crates/games/campaign-evolved-import` (geometry input and store writer), `crates/apps/cli/src/campaign_evolved_import_cmd.rs` (`h2 import campaign-evolved`), `crates/tools/workspace/src/level_sandbox.rs` (build on load).
Switch: `--data DIR` selects the data root. `H2_LEVEL` selects the level in `h2 serve` or `h2 run` ([switches](../../runtime/switches.md)).

## Pipeline

```text
E10 container -> source scenario + ordered structure BSPs -> LevelGeometry
    -> scenario, retail BSP collision and wide render tags -> level entry
    -> store build on load -> Halo 2 campaign
```

`campaign_evolved_import::LevelGeometry` carries authored triangle soups or decoded
`campaign_evolved_convert::Bsp` values. Both use named BSPs and material groups in
Halo 2 world coordinates. The decoded BSPs also carry source instance
placements and definition-local collision.

The importer builds a [render-only wide twin](geometry.md) and extracts
its structure and `wgeo` tags into the store. The build-on-load path includes
the wide companion named alongside each BSP. The twin keeps retail collision
and MOPPs in the structure tags.

The level record at `<data>/tags/campaign-evolved/levels/e10.toml` selects
the Halo 2 sandbox. The entry uses the store's official-source classification.
The [store game registry](../../dev/multi-game.md#level-sources)
associates the folder and map name with the host's Halo 2 tag format.

## Import and open E10

Extract the Halo 2 store into the selected data root first. The importer
uses its campaign globals, player and placeholder materials.

```sh
h2 import campaign-evolved e10 --data "$H2_DATA"
h2 play --level campaign-evolved/e10 --data "$H2_DATA"
```

Studio's source picker recognizes the Campaign Evolved Paks folder.
E10's source container is `pakchunk510-Windows.utoc`. The stand-in
import needs only the Halo 2 store. [Campaign Evolved containers](containers.md)

## Source scenario

Pass the container and the runtime definitions directory to import the
source scenario and collision-derived geometry in source coordinates. Extract
Halo 1 into the same store with `h2 import halo1` to supply object
counterparts. To populate the object tags for a10, a50 and b30 from the
original Xbox disc, run the targeted campaign import against the same
extracted Halo 2 store.

The E10 crate,
corridor-door and terminal paths are absent from their Xbox tag indexes.
[Halo 1 campaign conversion](../h1/campaign/campaign-levels.md)

```sh
h2 import halo1 "$HALO1_ISO" --disc "$HALO2_ISO" --data "$H2_DATA" --only a10 --only a50 --only b30 --no-cards
```

```sh
h2 import campaign-evolved e10 --container "$CAMPAIGN_EVOLVED_UTOC" --definitions "$CAMPAIGN_EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

`campaign_evolved_import::source` uses the [typed decoder](tags.md) to file
`<data>/tags/campaign-evolved/levels/e10/source-scenario.json`. It carries source BSP
order and bounds, zone masks, starts, placements and trigger volumes. The
writer opens the BSP containing insertion zero's first player at Halo 2
BSP slot zero and keeps the remaining BSPs in source order. It writes the
source start positions, yaw and BSP indices.

The writer binds placement palette paths to the installed `halo1\` tag
namespace. It tries the source path, its CE spelling, and specific path
aliases for renamed CE objects.

When a match is missing, a curated stand-in
can supply a stored Halo 1 object for known E10 palette paths. The command
reports placed, substituted and omitted counts by source class and names
each substitution and missing path.
[Scenario preview evidence](notes/2026-12-15-e10-scenario-preview.md)
Boxes with valid attachments become Halo 2 trigger volumes. The writer
links immediate kill triggers to their converted boxes and uses generated
labels for numeric source object and trigger names.

The report names sector volumes, missing attachments, delayed kill
triggers, safe zones and unsupported start metadata. It also names each
zone set. Zone sets describe resident BSP masks, while Halo 2 transitions
need a volume with explicit source and destination BSP indices.

The source scenario's `structure bsps` block orders the structure
references. `player starting locations` provides position, facing and
insertion point. `trigger volumes` carries a transform, extents and
optional sector points. Object placement blocks such as `scenery` and
`vehicles` use their corresponding palettes. [Public scenario definition](https://github.com/camden-smallwood/definitions/blob/main/haloce_evolved/scenario.json)

## Weapons and players

The central repository at `<data>/tags` is the asset authority shared by
Studio, level builds, sandboxes and the game. Game prefixes are namespaces in
its one tag tree; game folders hold indexes and level records. They are not
separate extracted asset repositories.

Levels reference the shared tag keys. Built maps and inspection snapshots
are derived views of that repository, not another extraction or asset owner.

`h2 import campaign-evolved player-weapons` imports compatible assault-rifle,
magnum, shotgun and sniper, player biped and hands from the shared
`pakchunk0-Windows.utoc`. It uses the extracted Halo 2 store and the same
external tag definitions as the world importer. It does not rebuild E10.

```sh
h2 import campaign-evolved player-weapons --container "$PAKS/pakchunk0-Windows.utoc" --definitions "$CAMPAIGN_EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

The converters in `campaign-evolved-convert/src/weapon.rs` and `player.rs`
fill canonical host fields. The installer in `campaign-evolved-import/src/objects.rs`
keeps gameplay objects under `campaign-evolved\objects\` and graphics under
`campaign-evolved\ue\`, separately from their donors. Graphics keys follow
normalized source package identities; maps reference these central keys.

It decodes and converts the complete set before publishing tags under the
shared store lock. Every report names source fields applied, donor identity,
behaviour home, unresolved fields and any store variant.

A variant must be
selected explicitly; a report does not imply it replaced the default copy.

Each normalized source tag identity is read once. Byte-identical tag payloads
with the same group share a decoded value across package names; their wrapper
bindings retain separate identities.

Repeated projectile
references reuse the imported tag without another decode or conversion, and
shared HUD references reuse their decoded layout. Identical package aliases
or bulk copies are checked and skipped. Conflicting payloads under one tag
identity, or incompatible donor requirements for one shared projectile, fail
with the identity named.

Borrowed pickups alias their existing stored host
tags instead of copying tag trees or raw resources. Store input hashes reuse
unchanged converted outputs on subsequent imports.

Weapon magazines, firing rates, compatible trigger modes, heat and zoom use
source numbers. Their referenced projectiles use source velocity, gravity,
range and timer values on host flight. Player camera, aiming, jump, landing and slope fields use
source numbers. Canonical flags map by meaning.

An incompatible barrel or
magazine topology fails conversion rather than pairing source triggers with
unrelated donor barrels.

The visual planner follows typed object/model references, authored variants,
actor classes and mesh synchronisation components. Loader identities come from
`global.utoc`; class schemas come from the matching installed executable.
The shipped project configuration supplies the pawn class. Asset basenames
and import-list positions do not select meshes or assign texture roles.

First-person component selection excludes a mesh only when its declared
component class CDO explicitly sets `bOwnerNoSee=true`. The report records
the asset, class and property owner. Unresolved native defaults retain the
component with a gap; world and hands selections use their own contexts.

Nanite resources supply full-detail leaf clusters, including inline root
pages. Skeletal meshes retain their verified source rig bindings. Static
sections reuse exact source cluster vertices while preserving UV seams and
material ownership. Four-influence pruning and UV-derived tangents are
explicit conversion policies with reported losses.

The material profile binds exact source parameter identities to host recipes.
BC1, BC2 and BC3 bitmaps preserve their original GPU mip blocks and UDIM atlas.
The host profile selects an original mip fitting its 8192 texture-edge budget,
without resampling or changing the UDIM grid.

Unsupported normal/ORM formats and Unreal shader layers remain named gaps;
host-neutral inputs do not replace the source base picture. Typed translucent
effect sections can be omitted with their source material and triangle counts.

An explicitly enabled source emissive switch, colour and intensity can supply
a uniform material without a texture. Its derived colour bitmap and host ILLUM
shader retain source HDR values in emission metadata. The report names hue
normalisation and the unconverted UE exposure and physical gain.

Canonical geometry packs source material parts into batches of at
most 65,535 vertices and triangle-list indices, preserving triangle order,
material selection, UVs and skin influences without welding source vertices.
Each batch has one region; conversion refuses models needing more than the
native 16-region state budget. The report names part and region counts and
the maximum per-batch vertex/index use. Cosmetic selections are baked before
batching, and selected canonical marker region/permutation bindings stay 0/0.

Source Blam graphs provide clips and action routes, with explicit 60-to-30 Hz
resampling. The pawn's appearance component supplies hands meshes while
globals supply the hands rig. First-person weapon geometry uses its own
source rig, then attaches in its rest pose using the authored handle or
player gun marker and pawn socket.

Native first-person slots hold at most 64 nodes. The importer computes the
positive-weight, marker and declared graph node-usage dependencies of the
selected source hands and armor, includes every ancestor, then shares that closure with all selected
first-person weapon models and graphs. Only unreferenced nodes outside this
closure are removed.

A deterministic source-order map remaps model palettes,
marker indices, graph hierarchy and every clip channel without recomposing
retained local transforms. Source triangles, UVs and positive skin influences
remain intact. A closure larger than 64 fails explicitly.

The source player body retains its complete rig; its node matrices use
dynamic allocation.
The staging report lists source/retained counts, removed names and the final
first-person node orders. Object converter version 8 invalidates cached rigs.

Declared semantic nodes remain available with their original channels. Source
node-usage role metadata has no canonical native adapter; camera and aim role
routing remain host/owed without inferred aliases from source node names.

The unit's preferred gun marker takes
precedence when present and unique; the weapon handle node is the fallback
when that marker is absent. Ambiguous markers fail instead of selecting the
fallback.

The explicit host frozen-pose policy uses
a marker's declared node-relative direction as forward and its quaternion's
projected up for roll, refusing degenerate frames. This approximation affects
only attachment frames; raw marker semantics and hands/body poses remain
unchanged. The assembly report records each selected direction and the owed
UE equivalence. Independent weapon mechanics and UE
weapon animation sequences remain unconverted.

Both host player profiles select the imported Spartan and common source
hands. Their weapon first-person entries 0 and 1 therefore share the source
Spartan entry 0 model and graph references. This explicit representation
adapter adds no duplicate model, animation or raw payload.

Canonical reserved numeric IDs retain numeric zero without string relocations;
the visual assembler uses source attachment anchors separately. Every staged
tag tree is decoded against its canonical definition before the importer
publishes the shared tag set.

Player vitality retains whitelisted host scalar meanings on a fresh model
damage profile. Donor hit indices, ragdoll references and attachments are
cleared where their rigs do not apply. Host movement, inline capsule,
projectile damage, audio, effects and HUD retain explicit routes. Source
accuracy curves, movement functions and section-based health remain gaps.

The capability manifest declares weapon dual wield off. The source graphs
supply single-weapon modes; the sandbox resolver clears dual-wield flags on
the selected set. Unit dual animation remains required/owed for mixes whose
Weapons axis supports it; an incompatible retarget fails the build explicitly.

No Evolved simulation step is registered. The
[capability manifest](../../dev/game-capabilities.md) marks incomplete behaviour
owed and routes compatible canonical data through host steps. E10's existing
Halo 1 placement substitutions keep their Halo 1 identities.

The `campaign-evolved` content package offers the partial weapon/player set
after its player tags are installed. For a mixed sandbox select Campaign
Evolved for Weapons and Bipeds, and Halo 2 for Gameplay, HUD and Vehicles.
Other weapons and pickups are explicitly borrowed from Halo 2, and campaign
enemies remain the level's cast. This does not port vehicles or enemies.

Studio exposes the same installer through `campaign-evolved.content.import`.
Poll `campaign-evolved.import.progress` for its `content` report, then open the
reported tags through the content browser. **Weapons and player**, in the details
of Campaign Evolved on the [Games](../../apps/studio/design/games.md#campaign-evolved)
page, uses the folder's shared container or a file picker.

`sandbox.preview` builds a source-weapon/player mix on an
existing store level through the regular facet resolver for Studio rendering
and checks without changing saved game choices. Source HUD layout and meter data
can be decoded, but the source artwork resides in Unreal widgets, materials
and textures. The HUD remains host/owed until a reconstruction is installed
and checked.

## Automatic content refresh

An explicit player/weapons import in Studio or `h2 import campaign-evolved
player-weapons` records its source in
`<data>/tags/campaign-evolved/content-source.json`. The record contains the
container and definitions paths, converter version, input fingerprints and
central output keys. It contains no extracted asset copies and does not
activate a package or change a sandbox choice.

At the start of `h2 play`, `run` and `serve`, the importer checks that
registered source after preparing the Halo 2 store. An unchanged converter,
TOC, UCAS metadata, definition JSON, metadata companions and set of central
outputs skips conversion.
The TOC is hashed; its chunk hashes identify the cooked payloads without
reading the entire UCAS at every start. Definition paths and contents are
hashed in sorted order.

The companion fingerprints cover the loader-global files and installed
reflection executable when present, so class/schema changes invalidate the
registered conversion too.

The game calls the same content converter as Studio and the explicit CLI
import. A changed input, changed converter or missing output converts again
and refreshes the central levels index. `--no-import` and `H2_IMPORT=0`
suppress this startup work with the other imports.

The registration lock serializes the freshness check, conversion and success
stamp across processes; the converter retains its central store lock.
A failed conversion or a source changed during conversion keeps the previous
success stamp. Startup logs the failure, uses installed content and retries
on the next start. No source registration means no automatic Evolved import.

Code: `crates/games/campaign-evolved-import/src/automatic.rs` and
`crates/apps/cli/src/import_cmd.rs`.

## Slices

| Slice | State |
|---|---|
| Container and tag framing | [IoStore reader](containers.md) and [level survey](notes/2026-12-15-level-survey.md) |
| E10 store route | Stand-in floor and walls with collision, a generated spawn and placeholder materials |
| Source scenario | Source starts, matching CE placements and named stand-ins, and converted box volumes |
| Source structure | Collision-derived wide render, placeholder materials and retail instanced collision |
| Weapons and players | Source tuning fills for four guns and two player tags, declared host routes and donor dependencies, scoped Weapons and Player choices |
| HUD | Source layout plans and conservative text-placement converter; Unreal artwork and activated source HUD remain owed |
| Studio | Route the installed store entry through Studio's level opener |
| Campaign content | Decode textures, lighting, scripting, encounters, audio and mission progression |

## What is left

The source scenario has insertion points, zone transitions, scripts and
script string data, mission dialogue, cinematics and squads. The campaign
script and transition port covers checkpoints and insertion selection.
Dialogue and cinematics need their referenced assets, and squads need
the AI and object ports.

The [geometry converter](geometry.md) derives render triangles from collision
polygons. Source render meshes, materials, lighting, portals and pathfinding
are outstanding. The importer prints each BSP's named losses and counts each
scenario omission by source class and path.

## Stand-in game proof

The clang stand-in reached campaign gameplay and the controller probe walked
three world units with an upward ground normal on all 60 sampled ticks.

The debug live-in checker stopped the placement-respawn call to the object
collector (`bf380`) because it marks EBX live when the collector saves it on
entry. The collector initializes BL before the loop reads it, and the
diagnostic applies regardless of the spawn or placements. The proof ran with
`H2_GUEST_LIVE_IN=warn`, which logs the diagnostic and continues. Release
builds omit the checker. [Runtime switches](../../runtime/switches.md)

## Studio import

On the [Games](../../apps/studio/design/games.md#campaign-evolved) page, pick
Campaign Evolved. **Bring e10 in** uses the discovered source `.utoc` or asks for it, and asks for the
definitions directory on first use. The path is remembered in the selected
data root. The status bar shows how far it is, and the level's details show what
was left out and why it failed.

**Open** opens a completed level from the store
over Halo 2 shared maps. The socket methods and their responses are in the
[Studio agent API](../../apps/studio/agent-api/agent-api.md#campaign-evolved-imports).
After the level entry is committed, Studio sweeps superseded store files
under the shared store lock, using the store's grace period. A stopped run
keeps any level entry already committed; a cleanup failure is reported in
the import's progress.

## Grey-box game check

The clang game built and opened the store campaign image. The agent's
last responsive status reported BSP 0 at the sets loading stage and map
tick 0. Gameplay, a source spawn, walking and a spawn screenshot remain
unverified. [Import and game evidence](notes/2026-12-15-geometry-evidence.md#2026-12-15-e10-store-import-and-game-check)
