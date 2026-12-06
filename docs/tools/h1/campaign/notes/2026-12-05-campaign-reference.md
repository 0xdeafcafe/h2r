# Halo 1 campaigns: reference

Reference for [campaign](../campaign.md). Commit 6cfb99a77e.

## Shaders

**Shaders.** No Halo 2 `shad` bytes are copied. Each Halo 1 type (and flags:
alpha-tested `senv`, additive `schi`/`sotr`) picks a stem in `shared.map`;
`h1convert::shad` fills its parameters from Halo 1's maps and tiling. The look is close, not exact.

| Halo 1 | Draws on | Rule |
|---|---|---|
| `smet` meter (plasma gauges, warthog speedometer) | a pass and stem of its own (`shad::program::meter`, [h1-shaders.md](../../../../rewrites/native-render/h1-shaders.md#smet-meter)) | no retail stem |
| `senv` with detail maps | `tex_bump_detail_blend_detail` where the base has it (Coagulation, Beaver Creek, five campaign maps); else `tex_bump` with the primary detail | base alpha blends secondary (0) and primary (1) details (XBE `0x77811`), then micro detail, each a biased multiply |
| normal `senv` with reflection cube (`+0x324`) | `tex_bump_env` | cube map; perpendicular/parallel colours (`+0x2a8`, `+0x2b4`) as facing/grazing tints, unscaled (XBE `0x75c10` never reads the specular brightness `+0x290`); brightnesses (`+0x2f4`, `+0x2f8`) as facing/grazing brightness; the base with half its alpha, the reflection mask the stem doubles (`shad::Derive::HalfAlpha`). A blended `senv` keeps its blend, no reflection. Other specular colours are black |
| `swat` with ripple map | `water_pool` where the base has it (Delta Approach, Beaver Creek, Coagulation); else `one_alpha_env` | ripple map (`+0xc8`) as bump, tiled by `+0xc4`, scrolling at `+0xc0` along `+0xbc`; reflection map (`+0x9c`); retail's fresnel ramp. The four extra ripple layers (`+0x124`), base map and tints have no place on `water_pool` |
| `schi`/`scex`/`sotr` with no stage or only null maps | nothing | the structure drops its parts (`textures::drop_no_draw_meshes`); the report's texture notes name it (`sky_shaders::draws_nothing`) |
| `soso` with no map, reflection or change colour (spray and waterfall `invisible`) | white lit surface on `tex_bump` (`shad::textureless_layout`) | any other shader with no usable map is the error `unsupported shader definition (group ..)` (`shad::unsupported_definition` names what a `soso` holds) |

Proof: `h1convert/tests/shad_rebuild.rs`. Not converted: model `soso` reflections (`+0x164`).

## Script sound capacity

A scripted conversion installs every distinct source sound named by a sound
atom or script reference, including generated conversation and command-script
references. 
The converter grows the destination sound list for the actual
references; there is no authoring budget. The gestalt and map writers still
check their encoded index, tag memory and file size limits. A missing or
ambiguous sound is a conversion error naming the source map and sound. The
Halo 1 XBE passes the sound datum from the evaluated arguments at
`0xf2e4a..0xf2e53`; playback looks it up at `0x2b9e5..0x2b9f6`.

The ten campaign script reference tables hold 570 distinct map/sound pairs;
a10 is busiest with 175. The thirteen multiplayer scenarios have none.

## Sandbox swaps

`content/core/sandboxes/halo2.sandbox.yaml` swaps:

| Halo 1 | Halo 2 | Why |
|---|---|---|
| Assault rifle | SMG | both automatic ([multiplayer.md](../../multiplayer/multiplayer.md)); a campaign has no variant to make it the battle rifle |
| Pistol | Magnum | same slot |
| Plasma pistol, plasma rifle, needler, sniper, rocket launcher, shotgun | same | |
| Fuel rod (`plasma_cannon`) | Fuel rod gun (`flak_cannon`) | |
| Flamethrower | Shotgun | close range; Halo 2 has none |
| Energy sword | Energy blade | |
| Grenades, overshield, active camo | Halo 2's | |
| Health pack, double speed, vision | `none` | no such item; health model is the sandbox's `health` field (§6) |
| Warthog, rocket warthog | Warthog | gauss warthog is a variant a placement doesn't name |
| Ghost, scorpion, banshee, wraith | same | |
| Shade (`c gun turret`) | `c_turret_ap` | |
| The cyborg | `masterchief` | `player.campaign` row; AI characters take the `characters` rows |

## Order of work

| Step | State | Where |
|---|---|---|
| 1 Import and read: recognise the disc (title ID `4D530004`), extract and decompress maps, list tags | Built | `crates/tools/h1map`, `h2 h1 info\|tags\|bitmap`, `h2 import halo1`; [map-format.md](../../assets/map-format.md); multiplayer maps convert in tests ([multiplayer.md](../../multiplayer/multiplayer.md)) |
| 2 Map builder: write a whole v8 map, proof by rebuilding a retail map tag by tag | Built; all 30 retail maps rebuild byte-identical, 18 also with every bitmap moved | `map::build`, `tags::rebuild` ([map-builder.md](../../../../formats/map/map-builder.md)) |
| 3 a30 walkable: geometry, collision, lightmaps, sky, shaders, one spawn | Built; a30 ran headless | `h2 import halo1 --only a30` (all ten levels, every BSP each) |
| 4 Objects: weapons, equipment, vehicles, scenery, placed bipeds, the cyborg, machines, controls, light fixtures | Built | [tag-definitions.md](../../../../formats/tags/tag-definitions.md) |
| 5 AI: characters, encounters to squads, generated pathfinding | Built | `h1campaign::ai`, `crates/formats/pathfind` |
| 6 Scripts | Built, stubbed | `h1campaign::scripts` with `Missing::Stub` |
| 7 Cutscenes, sound and dialogue, text and HUD, checkpoints | Built per level policy | [campaign-levels.md](../campaign-levels.md) "Cutscenes" |
| 8 Menus: picker, level list, per-campaign progress | Built, confirmed in game | [campaign-picker.md](../../../../extensions/h1-runtime/campaign-picker.md) |
