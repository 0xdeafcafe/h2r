# Halo 1 AI data, and Halo 2's

`crates/games/h1-campaign` reads Halo 1's AI data from an Xbox cache file (through `h1-map`), decodes Halo 2's scenario AI blocks and `char` tags from a v8 map, and converts the first into the second as `map::build` blocks ([conversion](ai-conversion.md), [campaign.md](../campaign/campaign.md) step 5). Where the engines differ, Halo 2 wins.

Evidence labels, as in [map-format.md](../assets/map-format.md):

| Label | Meaning |
|---|---|
| V | checked by the `#[ignore]` tests in `crates/games/h1-campaign/tests/ai/disc.rs` on the owner's discs: strides from block spacing, then every element decoded with range checks |
| S | a field name or enum order the disc checks do not establish |
| R | value is there and in range; what the engine does with it is unproven |

No game data is in the crate, tests or this page. Unit tests use invented data and run with `cargo xtask test -p h1-campaign`. The disc tests run with `H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso` (`ai/disc.rs`, `ai/convert.rs`, `scripts/`).

## Halo 1: the scenario's AI blocks

Offsets in the Halo 1 `scnr` struct; blocks are 12 bytes (count, address,
unused), tag references 16.

| Offset | Block | Stride | Evidence |
|---|---|---|---|
| `420` | actor palette: an `actv` reference each | `10` | V: every entry names an `actv` on all 10 levels |
| `42c` | encounters | `b0` | V |
| `438` | command lists | `60` | V |
| `444` | AI animation references | `3c` | V (stride) |
| `450`, `45c` | AI script, recording references | `28` | S |
| `468` | AI conversations | `74` | V |

Encounter, squad, firing position, command list, atom (types 0..27) and conversation layouts, and the stale indices retail records keep: [reference](notes/2026-12-05-ai-reference.md#halo-1-block-layouts).

### Spawn and control indices

The converter preserves the effective actor, starting weapon and command list of each authored location, and the conversation cast scope, generic voice bank, squad and platoon ordinals and maneuver targets. Which absent indices suppress an action in the retail Xbox executables, the 23-map census and the disc tests that check it: [reference](notes/2026-12-05-ai-reference.md#spawn-and-control-indices).

### `actr` and `actv`

`actr` and `actv` fields the converter reads, and the actor types: [reference](notes/2026-12-05-ai-reference.md#actr-and-actv-layouts).

The rest of `actv` is tuning a faithful conversion would carry into a
`char` instead of picking a retail one. Fields with a Halo 2 home (names S;
offsets not read):

| Halo 1 `actv` | Halo 2 `char` block |
|---|---|
| unit | the character's unit |
| major variant | major character |
| movement switching, crouch chance and time, run time | movement properties |
| weapon, maximum firing distance, rate of fire, projectile error, burst geometry, desired combat range, target tracking and leading, damage modifier | weapons properties (and firing patterns) |
| grenade type, stimulus, count, throw velocity | grenades properties |
| body and shield vitality, shield recharge | vitality properties |
| drop weapon and grenade chances, equipment | the unit's death drops |
| change colours | the unit's own variant colours |

`actr` perception, danger and cover rules and swarm behaviour also have Halo 2 homes: [reference](notes/2026-12-05-ai-reference.md#actr-fields-with-a-halo-2-home).

### Census (V)

Per-level counts of palette entries, actors, encounters, squads, starts, move positions, platoons, firing positions, command lists, atoms, points and conversations on all ten levels (`h1_campaign_ai_reads_on_every_level`): [reference](notes/2026-12-05-ai-reference.md#halo-1-census-v).

## Halo 2: the scenario's AI blocks and `char`

Offsets in the v8 `scnr` struct; blocks are 8 bytes (count, address), tag
references 8 (group, datum). Strides V (spacing, then every element
decoded on all 15 campaign levels with `check_indices` clean).

| Offset | Block | Stride |
|---|---|---|
| `158` | squad groups | `24` |
| `160` | squads | `74` |
| `168` | zones | `38` |
| `170` | mission scenes (not read) | |
| `178` | character palette: a `char` reference each | `8` |
| `1a0` | Legacy conversation field, unused by the converted scripts | |
| `1d8` | scripting data, one element: point sets at `00` | `80` |
| `240` | orders | `7c` |

These fit the field order of the scenario definition, anchored by the
structure BSP block at `210` ([pathfinding.md](../../../formats/tags/pathfinding.md)) and the
placement blocks in [scenario-editor.md](../../../tools/scenario-edit/scenario-editor.md).

Squad group, squad, starting location, zone, firing position, area, order, point set and `char` layouts: [reference](notes/2026-12-05-ai-reference.md#halo-2-block-layouts).

### Census (V)

Per-level counts for the 15 campaign levels (`h2_retail_census`): [reference](notes/2026-12-05-ai-reference.md#halo-2-census-v).

## Involuntary speech and body damage

Converted units queue Halo 1's involuntary speech (Flood revival, the airborne scream, the dormant stimulus 46 row) through hooks on Halo 2's reanimation, airborne and body-damage paths, and carry Halo 1's collision-region damage thresholds in the converted `hlmt`. Three slots the retail scheduler never selects keep their sounds for explicit lookup. XBE addresses and the hook conditions: [reference](notes/2026-12-05-ai-reference.md#involuntary-speech-and-body-damage).

## Spawning

Halo 1 creates an encounter at load unless its flag bit 0 ("not
initially created") is set; on the ten levels almost all are set (a30:
21 of 22, b40: 74 of 75), so Halo 1's scripts place them. Halo 2 has no
such default: no squad on any retail campaign map sets a placement flag
(survey `squad_flag_bits`: only bits 8, 9 and 13, on a few squads), and
retail scripts place every squad with `ai_place`. So `h1-campaign` adds a
helper, `h1_initial_encounters`, called first by the earliest authored
startup script (or registered as startup when there is none). It places the group of every
encounter with bit 0 clear (a30: `mid_cliff_1`), and Halo 1's own
`ai_place` calls keep one argument, as most retail calls do
(scripts.md). Squad flags stay 0.

Zone firing positions and areas are written as shared arrays keyed by
their bytes: Halo 1 encounters repeat firing positions (b40's 20,789 hold
8,335 distinct; survey `h1_ai_sizes`), and the builder places identical
arrays once. On b40 the scenario's tree is `0x14838f` bytes and lays
out in `0xfe618`.

## What's left

| Item | State | Where |
|---|---|---|
| Waves placed, firing-position movement, cover, targeting, weapon and grenade use | needs a live run; `world.ai` reports squad, sector, behaviour, focus and combat status ([agent API](../../../extensions/agent/agent-api-world.md#worldai)) | a30 soldier movement and combat |
| Chosen characters pulled in from other maps load with units, weapons, animations | unverified in play | [ai-conversion.md](ai-conversion.md#character-selection) |
| Orders with no endings; command-script movement and timing vs H1 | unverified in play | `h1_campaign::scripts` |
| Move positions, respawning, maneuvers into empty squads | dropped data | `h1_campaign::ai::convert` |
| Conversation audibility, speaker placement, transitions | unverified in play | `h1_conversation.rs` |
| Firing position flag bits (`0x1 0x2 0x4 0x8 0x40`), area set types 0..2 | meaning unknown | census |
| Extra cluster bits in retail area masks (05a: 666 area/cluster pairs, 1,528 extra bits) | converter writes only evidenced clusters | `h1_campaign::ai::convert` |
| Trailing `i16`s that are `-1` on retail (squad `70`, start `60`) | order fields found in [ai-control.md](../../h1-runtime/ai-control.md) | |
| Search, guard, pursue group masks | unused; the scripted defend order uses the defending mask | `h1_campaign::ai::convert` |
| Vehicle actor variants (warthog gunner, banshee pilot) | plain characters; H2 seats need the vehicle palette | `h1_campaign::ai::convert` |
