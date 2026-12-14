# Halo 1 AI: the conversion

How Halo 1 actors, encounters, command lists and conversations become Halo 2 data. The source layouts are in [ai.md](ai.md).

## The conversion

`h1_campaign::ai::convert::convert(&H1Ai, &Options) -> Plan` makes the Halo 2 data as
the decoder's own types; `Plan::blocks(resolve)` writes them as
`map::build` blocks, resolving each character path to a datum in the map
being built; `ScenarioBlocks::apply(&mut scnr_root)` puts them on the
scenario's root block (character palette `178`, squad groups `158`, squads
`160`, zones `168`, orders `240`, scripting data `1d8`). The test builds
them into a map with `map::build::TagSet` and reads them back through
`h2::ScenarioAi::read`. The result matches the resolved palette and the
complete native order table returned by `Plan::orders()`.

The [Firefight kit](../../../formats/firefight/firefight.md) already has Halo 2 character
datums. It calls `h2::ScenarioAi::blocks()` directly and installs the
character palette, squads and zones from the returned fields.
`h2::ScenarioAi::read_map` follows their addresses throughout the map's
ordinary metadata, including new arrays outside a pinned scenario tag.

| Halo 1 | Halo 2 |
|---|---|
| encounter | a squad group and a zone of the same name; team carried over (S: both games number teams default, player, human, covenant, flood, sentinel) |
| firing positions | the zone's firing positions, grouped by area; one area per group letter used, named `a`..`z`, with the tools' mean, deviation, first and count filled in. Ground points name a generated sector in the encounter's assigned BSP. Airborne points retain their authored altitude and cluster |
| squad | squad `encounter/squad` (Halo 1 scripts' own spelling, cut to 31 characters), in the encounter's group and zone; counts, delay and major upgrade carried over |
| squad's attacking groups | an order of the squad's name over the areas of those letters (every area when none match), set as the squad's initial order |
| squad starting location | starting location: position, facing as yaw; a location's own actor becomes its own character |
| squad with no starting locations | A named migration destination has its own squad datum, zero initial occupants and an order. A direct script placement with an actor can use the squad's move positions or its assigned firing groups. |
| actor variant | One palette entry per distinct character. Crew and Sentinel variants are rebuilt from the source tags. Other types use the retail character table. |
| command list | Its own point set and Halo 2 command script. The authored list index selects both. A starting location with a command list carries the generated script name and index. |
| conversations | Built as Halo 2 scripts with converted `snd!` references (below) |
| move positions, respawn | not converted (noted) |

Values Halo 1 has no counterpart for come from the census (`Options`):
firing position flags `0x42`, zone flags 1, area type 0, order style `-1`.
Grenades by species: covenant plasma for elites and grunts, fragmentation
for marines and crew, none otherwise.

### Squad area sets

The mission owns the firing positions and their groups. Changing the cast
leaves those groups in place. `h1_campaign::ai::order_areas` resolves each
source mask against the letters present in the encounter's zone.

| Squad offsets | Primary | Search | Guard | Pursuit |
|---|---|---|---|---|
| Attack | `54` | `58` | `5c` | `6c` |
| Defend | `60` | `64` | `68` | `6c` |

When no primary letters match, the primary set covers the zone. An empty
task set or one identical to the primary set uses that primary set. Follow
orders inherit the source order's choices. Automatic migration uses the
union of primary, search and guard groups for destination scoring, then
keeps the individual choices on the destination order.

`Plan::blocks` appends the distinct sequences of task sets after every
squad and script order. Each set uses an ordinary order's primary area
block at `+0x54`. The referring order has `0x5a00` plus the present task
bits at `+0x22` and the first appended index at `+0x2a`. Rows are consecutive
in search (1), guard (2), pursuit (4) order, skipping absent tasks.

`tags::order_areas::alternate` checks the marker and range before selecting
a row. The squad keeps its assigned order and its native secondary area
set. Both padding words stay zero on orders without choices.

### Conversations

`h1_campaign::ai::conversations` reads retail participants and all six sound
references on every line. `h1_campaign::scripts` builds the worker and state into the
scenario's regular Halo 2 script tables. `h1-campaign` installs the referenced
Halo 1 sounds with the other script sounds and resolves their datums.

A participant, line and conversation take their offsets from the retail records, each checked against an XBE routine. Cast selection ranks living units by allegiance, shared vehicle, distance and view direction as Halo 1 does, using the BSP visibility rows copied into the v8 BSP at `+0x54/+0x58`.

Generic voices and unique leaders follow the unit through migration. Cast movement, facing and sound run on Halo 2's native `cs_*` commands and sound instances. The hook claims **builtin slot 845** only (`h1_tags::conversation::BUILTINS`). Offsets, addresses and flag meanings: [reference](notes/2026-12-05-ai-conversion-reference.md#conversation-evidence).

### Command scripts

The ten Halo 1 campaign scenarios contain 552 command lists.
`h1_campaign::scripts::compile::commands` appends a kind-5 definition for each, in
list order after the authored scripts. A list may have the same display
name as another list. The generated name `h1_cmd_<index>` keeps their
references distinct.

Halo 1 checks the resolved BSP at list offset
`+0x2e` (`0x16a808`). Each point keeps its position and collision surface.
Halo 2 addresses a point by set index in the high word and point index
in the low word.

The generator emits blocking Halo 2 command-script verbs for movement, look, animations, jumps and delays. Commands that need a runtime calculation (direction to a point, facing for a duration, the two vehicle atoms, the falling-damage exemption) go through the boot feature. Voice banks, explicit vocalisation and the automatic chatter routes (kill, flying death, search, friendly fire, damage) are hooks on named XBE addresses. Every address, condition and rule: [reference](notes/2026-12-05-ai-conversion-reference.md#command-script-and-speech-evidence).

Automatic stimuli without a verified route remain conversion errors
(see [role-audit.md](../objects/role-audit.md#retail-gaps-that-stop-conversion)).

#### Cinematic bindings (x50 and c40)

Use the command list index from the containing H1 scenario.
`h1_campaign::ai::h1::command_script_name(i)` returns `h1_cmd_<i>` with the
zero-based index in decimal. For example, source list 7 in a level with
40 authored scripts becomes `h1_cmd_7`, H2 script index 47. Resolve the
index independently for each level. Duplicate display names are legal.

| Caller | Binding |
|---|---|
| Converted H1 script | `ai_command_list(ai, list)` runs the generated script on the group. `ai_command_list_by_unit(unit, list)` resolves the unit with `object_get_ai`. Both emit `cs_run_command_script`. |
| Generated H2 cinematic code | Pass the actor and a type-21 `ai_command_script` literal to `cs_run_command_script`. Its data is the generated definition's index. Its token is the generated name. The none value is `0xffffffff`. |
| Scenario starting location | Set `h1_campaign::ai::convert::Options::first_command_script` to the number of authored scripts. Conversion binds `placement_script` to the generated name and `placement_script_index` to the first script plus the source list index. A location without a list keeps index `-1`. |
| Advance and poll | The H1 advance calls deliver one stimulus per addressed actor. Status of an object list is the highest member status: 0 inactive, 1 recently finished, 2 waiting for advance, 3 running. |

#### Command execution

Gaze strengths per modifier, go-to-and-face alignment, shoot acceptance, and the six animation modifiers (blend, root motion, completion) run on the executing command as Halo 1 does. Thresholds and addresses: [reference](notes/2026-12-05-ai-conversion-reference.md#command-execution).

### Character selection

The nearest retail Halo 2 `char` by type, refined by words in the variant's
path. Every target is on the Halo 2 disc with the same type (V: the census
test checks the table against the disc).

| Halo 1 type (variant words) | Halo 2 `char` | On |
|---|---|---|
| elite (stealth major / stealth / zealot / specops / major / other) | `elite_stealth_major` / `elite_stealth` / `elite_zealot` / `elite_specops` / `elite_major` / `elite` | 01b, 03a, 03b, ... |
| jackal (major / other) | `jackal_major` / `jackal` | 03a, 03b, 05a, ... |
| grunt (specops / major / other) | `grunt_specops` / `grunt_major` / `grunt` | 04a, 04b, 07a / 01b, 03a, ... |
| hunter | `hunter` | 03a, 05b, 07a, 08a, 08b |
| marine, crew (johnson / sergeant) | `marine_johnson` / `marine_sgt` | 01a, 01b, 03a, ... |
| marine | `marine` | 01a, 01b, 03a, ... |
| crew | Halo 1 actor variant, unit, colours and weapon | source level |
| combat form (human / other) | `flood_combat_human` / `floodcombat_elite` | 06a, 06b, 07b / 04b, ... |
| infection form | `flood_infection` | 04b, 06a, 06b, 07a, 07b |
| carrier form | `flood_carrier` | 04b, 06a, 06b, 07b |
| monitor | `monitor\ai\monitor` | 04b, 08b |
| sentinel | Halo 1 actor variant, unit, weapon and animation graph | source level |
| mounted weapon | `ai\generic_turret` | most levels |
| engineer, assassin, player, none | `ai\generic` | every level with AI |

A converted level needs each chosen `char` in the store. The sandbox
table's `characters` rows name the retail `char` and biped of each cast,
read from the store by key (`content/core/sandboxes/halo2.sandbox.yaml`,
[asset-store.md](../asset-store.md), "The sandbox table"); no retail map
is opened to borrow one.

The Halo 1 preset adapts the installed Halo 2 Brute and Drone for the
two roles absent from the campaign disc. The `brute` and `bugger` rows in
`content/halo1/sandboxes/halo1.sandbox.yaml` select the rebuilt bipeds
and preserve the mission's `char`. A partial store missing either optional
biped reports that row and keeps the mission's own unit.

The importer names a missing gameplay tag and skips that role before writing
any of its assets.
Malformed tags still fail conversion.

`crates/games/h1-assets/src/models/cast/` uses the Brute's middle hair
mesh and the next lower detail level for the body, shoulders and sensors.
The head and helmet stay paired at full detail because the head section
also carries hand geometry. The Drone uses the next lower detail level.

The CE Honor Guard wears the compact helmet with its own arm and leg plates.
A short, folded pennant marks the Captain and Honor Guard. It follows
the pole joint and uses eight triangles without cloth simulation.

Both retain the original UVs, markers, animation graph, collision, physics
and variant order.

Skinning uses the two strongest influences per vertex, normalized
to sum to one. Empty armour slots stay hidden.

`crates/apps/cmd-h1/src/h1_store_import/cast/surfaces.rs` feeds the
installed textures through the CE shader converter. Body textures use
the 256 × 256 mip level. The Drone's wings keep their 256 × 64 alpha
texture.

The Brute's diffuse mip chain uses warm midtones and cooler blue armour.
The importer edits the colour endpoints of each compressed block, preserving
the hair cutouts, texel selectors and separate rank masks. The plate shaders
use the CE Elite's dark grey reflection cube when installed. Partial imports
without that cube use the same matte finish as the fur.

The importer checks shader dependencies before publishing each biped.
Neither body requires a donor level.

The `character_roster` tests in `h1-convert` check role coverage and
match the native biped keys against the Halo 1 campaign disc.
`retained_brute_and_drone_have_their_own_ai_and_rigs` in
`crates/games/h1-campaign/tests/ai/disc.rs` follows both characters
through their unit and model tags on `07a_highcharity`.

- **Sentinel graph.** The Halo 1 variant points to its own rebuilt biped and animation graph.
- **Crew.** Each distinct `actv` gets a definition-built `char`.
- **Firing positions.** Halo 1 encounter flag `0x20` (a30's banshees) keeps altitude and a null sector; ground points take a generated sector in the encounter's assigned BSP.
- **Script-created and migration squads.** Halo 1 squad literals keep named targets; a squad with no start spawns nothing, as in the native selector.
- **Squad pool.** The campaign hook reserves 386 squad records.

Graph details, census, addresses and the disc tests: [reference](notes/2026-12-05-ai-conversion-reference.md#sentinel-crew-firing-positions-script-created-squads-squad-pool).

### a30 ground encounters

a30's later plateau encounters use the second structure's sector table; 1,635 of 1,656 ground positions in BSP 0 and 2,373 of 2,405 in BSP 1 are assigned, the rest keep their coordinates. Component checks and the readback test: [reference](notes/2026-12-05-ai-conversion-reference.md#a30-ground-encounters).

## What's left

| Item | State | Where |
|---|---|---|
| a30 soldier movement and combat | needs a live observation; the disc tests cover sector readback, scripted squad references and the a10/c40 animation chain, not gameplay or map size | `a30_converts_onto_its_base_and_reads_back` |
| Move positions, respawn | not converted | `h1_campaign::ai::convert` |
| Placement of squads with no start (b40 `a2_top_cov/grunt_sniper`) | spawns nothing, by the native selector | Halo 2 `0x002039d0` |
