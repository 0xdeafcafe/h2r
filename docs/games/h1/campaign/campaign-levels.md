# Halo 1 campaign: the ten levels

The ten levels on a pinned base, split from [campaign.md](campaign.md).

## 9. The ten levels on a pinned base (**Built**, tests only)

`h2 import halo1` converts each level (`h1_campaign::convert_set`, then
`h1_convert::level::to_loose`) into the tag store as loose tags plus a level
entry `<data>/tags/halo1/levels/<stem>.toml`
([asset-store-levels.md](../asset-store-levels.md)). The game opens it as
`maps\<game>_<stem>.map` (`maps\halo1_a30.map`, the basename of the start record's scenario path, `StoreLevel::open_scenario`); the vfs level backend builds the
map on open. The scenario path is `scenarios\solo\<level>\<level>`, as the
start record names it. The picker lists a level when the store has it
(`game_core::campaigns::installed`).

### Built from scratch

Nothing of the base's scenario is copied, and the map is assembled from an empty set, not pruned from 05a: `scenario::fresh_root` starts from an empty `0x3e0` root, tags are laid out by path (`h1_campaign::scratch`), and a level that can't build fails with its reason (`Error::Scratch`, `Error::TagMemory`, `Error::FileSize`), never falls back. Field-by-field scenario table, locale extents, sizes, starting profiles, the keep list and the sound gestalt cut: [reference](notes/2026-12-05-campaign-levels-reference.md#built-from-scratch).

### Base: `05a_deltaapproach` for all ten (`h1_campaign::base_for`)

05a is the only campaign map with every vehicle template Halo 1 uses and has Halo 2's marine, elite, grunt, jackal, drone and Chief bipeds. Tag memory is bounded by `map::writer::max_metadata_size`; the base scenario is relocated emptied and built tags go largest first, so all ten levels fit (b40 exactly). Survey evidence and the memory argument: [reference](notes/2026-12-05-campaign-levels-reference.md#base-05a_deltaapproach-for-all-ten-h1_campaignbase_for).

### What each layer writes

Structure, sky, scenario, player, objects, trigger volumes, characters, AI, scripts, sounds and text are each written by a named crate path; the base's own placements and palettes are removed. Layer table and the empty-placement sentinels (-1 palette index or null datum, XBE `0x90320` to `0x90f11`): [reference](notes/2026-12-05-campaign-levels-reference.md#what-each-layer-writes).

### Cutscenes on all ten levels

The default policy is `Cutscenes::Play`: the compiler keeps Halo 1's skip guards, a10 wakes its cryo tutorial, and look latches, controller layout and pitch come from the converted unit builtins. `Options::cutscenes` selects shorter diagnostic paths. Capacity, per-level cutscene notes and the proof tests: [reference](notes/2026-12-05-campaign-levels-reference.md#cutscenes-on-all-ten-levels).

### Waits on stubs

`waits_on_stubs` (h1-campaign disc test) counts per level the `sleep_until` and `if` conditions that read a stubbed builtin nothing handles; what is left sits in tutorials and two branch conditions. The stub-to-reading table and the lean ladder: [reference](notes/2026-12-05-campaign-levels-reference.md#waits-on-stubs).

### Engine caps and unchecked indices

The retail engine caps squads (335) and groups (100) and indexes flags, camera points, titles, device groups and `unit_open`/`unit_close` targets unchecked, so the converter omits or stubs calls that would fault, and `vehicle_new` needs a physics model. Each cap with its XBE address and test: [reference](notes/2026-12-05-campaign-levels-reference.md#engine-caps-and-unchecked-indices).

### Proof

The ignored disc tests in `crates/games/h1-campaign/tests/` read both discs:
set `H1_ISO=disc/halo1.iso` and `H2_DISC=disc/halo2.iso`, run them with
`--ignored --nocapture` (`H1_LEVELS=a30,b40` narrows).

| Test | Checks |
|---|---|
| `level_report::campaign_level_scripts_and_ai_resolve` (default b30) | converts the level as the import does (`h1_campaign::convert_set_reported`, scripts on) and prints its `Report`; no builtin or engine global compiled as missing, no call stubbed for unresolved level data, every script reference resolved, squads and zones written, and every Halo 2 builtin the compiled scripts call has a runtime body (a VM native, a Rust body in `sim_script::natives`, or a guest evaluator `engine::hs_runtime::runs_in_guest` allows), not a named gap |
| `ai_disc::campaign_ai_converts_reads_back_and_sits_on_generated_pathfinding` (a30, a10, b30) | the AI plan builds and reads back; a zone and squad group per encounter; ground firing positions on generated sectors; at most a tenth of starting locations off them; prints squads that spawn with no initial order |
| `object_sweep_is_clean_on_the_retail_base` (`tests/disc.rs`) | palette entries and AI characters resolve with data; each `hlmt` covers its render and physics model nodes; no root block retail always fills is empty |

Surveys: `tests/survey.rs`. Per-level counts: [notes/campaign.md](../notes/campaign.md).
The hunter is used on a50, b30, b40, c40, d20, d40; flood forms, carrier,
infection and monitor on c10, c20, c40, d20, d40.

## What's left

| Item | State | Where |
|---|---|---|
| Every level but a30 loading; a30 loading with relocated scenario, scenery, bipeds | unproven in game | disc tests only |
| The player as the cyborg with Halo 1 health | unproven | `h1-objects`, `game::health` |
| AI spawning (startup script, one-argument `ai_place`), actors on generated pathfinding | unproven | `h1_campaign::ai` |
| Scenery from the `scen` definition: draw at distance, lit, blocking via `coll` BSP physics | unproven | [tag-definitions.md](../../../formats/tags/tag-definitions.md) |
| Pelican, phantom-for-dropship, wraith, turret templates under Halo 1 models | unproven | `h1-objects` |
| BSPs past the third reached by `switch_bsp` and Halo 1's switch volumes | unproven | `h1_convert::structure` |
| Copied characters (hunter, flood, monitor), their sounds, lifepods flown by a30 recordings | unproven | `h1_campaign::ai` |
| Placement tail (`+0x34` on): zeros except the head | unproven | `h1_campaign::scenario` |
| Halo 2 decoders playing Halo 1 version-4 event streams; `custom_animation` binding a converted graph (node counts must match, E `0x001cb0d0`; [models-animation.md](../objects/models-animation.md), "Inheritance"); identified builtins' behaviour; dialogue sleeps lining up | unproven | cutscene disc tests |
| End-to-end sound disc audit and playback | pending | [sounds.md](../assets/sounds.md) |
| Waits left on stubs (tutorials, two branch conditions) | open | "Waits on stubs" |
