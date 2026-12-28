# Halo 1 in the tag store: reference

Reference for [asset-store](../asset-store.md). Commit 6cfb99a77e.

## One store, several games

`h1_store::key::Game` names a game's prefix and folder; `Store::open` is
Halo 1's, `Store::open_game(game, root)` another's.

| | Halo 1 | Halo 3 |
|---|---|---|
| key prefix | `halo1\` | `halo3\` |
| files | `<store>/halo1/` (index, levels, `sources.txt`, `errors.txt`, `revision`, `converter`) | `<store>/halo3/`, the same |
| tags | `tags/halo1/...` | `tags/halo3/...` |
| `Store::put`, `put_built` | refuse a key not under the prefix (`Error::NotOwn`) | the same |
| `Built::new` / `new_in(game, ..)` | `new` is Halo 1's: references outside `halo1\` are Halo 2 templates | `halo3\` references are the game's own |
| import | `h2 import halo1` | `h2 import halo3` ([Halo 3 import](../../h3/import.md), "Import CLI") |

The games share one tag repository (`<store>/tags`), so a Halo 2 tag both
read is stored once. `LevelEntry::find`, `read` and `list` look in every
game's `levels/` (`Game::ALL`, Halo 1 first), so the map list and the build
on load find a Halo 3 level ([scenario.md](../../h3/scenario.md)) as they find
a Halo 1 one. A Halo 3 level's image records the Halo 3 store's revision
(`workspace::level_sandbox::revision_of`); the sandbox `Game` enum
(`workspace/src/sandbox.rs`) has `Halo3` for its health model and HUD.

## Sources and dedup

| Source | Read by | Gives |
|---|---|---|
| Xbox disc (`halo1.iso`, cache version 5) | `h1_map::disc::Disc`, `H1Map` | the campaign and the disc's multiplayer maps |
| Custom Edition maps (`0x261`), with `bitmaps.map`, `sounds.map`, `loc.map` beside them | `H1Map::open_ce` ([map-format.md](../assets/map-format.md#custom-edition)) | the six PC-only multiplayer maps |

The user supplies Custom Edition maps from their own copy; no code or doc
names or downloads an archive. Sources import in a fixed order: the disc's
maps (campaign in level order, then multiplayer by name), then Custom
Edition maps by name.

| Case | Result |
|---|---|
| a level on both the disc and a CE map | the disc's; the CE map is skipped and the report says so |
| a key seen before with the same inputs hash | not converted again |
| a key seen before in the same kind of source with other inputs | a variant file (`tags/<path>.<g>~<h>`), named in that level's entry, read only by that level |
| a key the disc holds, met again in a CE map | the disc's tag; the report counts the keys |
| a level's own scenario, BSP or lightmap (`LEVEL_OWN`), keyed by the base map's path, met in any source | that level's own: a variant for other inputs, never the disc's, in any source order |
| a key only CE holds | converted and stored as the key's main file |
| a key a CE map stored first, met in the disc or a PC level with other inputs | the official tag becomes the main file; the CE copy a variant, named in each listed level that read it |

The **inputs hash** of a key is the SHA-256 of the converter version and the
tag as converted: its tree (block addresses as offsets, references as keys)
and the hash of each raw resource (`Store::put_built`). A tag is converted
in every map that holds it and stored once. Xbox and CE bytes of one tag
differ by build, so their hashes never match; the "disc wins by key" row
dedups across the two. Sandbox lookups read main files only, so a Halo 1
weapon on a Halo 2 map is the disc's.

```text
<store>/tags/halo1/<path>.<g>      a converted tag (main file), variants beside it
<store>/halo1/sources.txt          each source file: kind, SHA-256, the levels it gave
<store>/halo1/index                per key: inputs hash, source, converter version
<store>/halo1/levels/<stem>.toml   scenario key, kind (campaign | multiplayer), native sandbox, variants by key
<store>/halo1/errors.txt           per level: its named conversion errors (each with the converters' version) and refusals
<store>/halo1/revision             SHA-256 over the index and the level entries
<store>/halo1/converter            the converters' versions the sources were imported under: assets.objects.level
<store>/halo1/recipes              per level: a hash of each thing it was made from
```

**Errors.** A Halo 1 tag no converter handles is an error naming the level,
group and path, recorded for the key. Every level whose closure reaches the
key has no entry in `levels/` and is listed in `errors.txt`; other levels
import. A source imported again drops its recorded errors
(`Store::clear_level_errors`) and records what still fails. A level is
refused before its conversion only for its own errors: another level's
error for a key it reaches is converted again, and a key stored (or held by
the disc) loses its error and refusal lines in every level.

```text
error	<level>	<group>	<path>	<why>	<converters' version>
refused	<level>	<group>	<path>
```

A line with no version (written before lines carried one) counts as an
older converter's: `--force`, or converters other than `halo1/converter`,
drops it.

## The sandbox table

```yaml
sandbox: halo1                # the file's name without .sandbox.yaml
name: Halo 1
prefix: 'halo1\'              # every path below starts with it; '' for Halo 2
health: halo1                 # halo1 | halo2 (docs/games/h1-runtime/health.md)
hud: halo1                    # halo1 | halo2: the HUD of a build for this sandbox
player:
  multiplayer: { group: bipd, path: 'halo1\characters\cyborg_mp\cyborg_mp' }
  campaign:    { group: bipd, path: 'halo1\characters\cyborg\cyborg' }
  arms:        { group: mode, path: 'halo1\characters\cyborg\fp\fp' }   # optional
  elite:                      # optional: representation element 3, a profile that picks the Elite
    hud: donor              # optional: the unit has no HUD, the kind donor's is its own
    unit: { group: bipd, path: 'halo1\characters\elite\elite' }   # may lie outside prefix
    arms: { group: mode, path: 'halo1\characters\elite\fp\fp' }
roles:
  weapon.rifle.automatic: { group: weap, path: 'halo1\weapons\assault rifle\assault rifle' }
  vehicle.warthog:        { group: vehi, path: 'halo1\vehicles\warthog\warthog', also: ['halo1\vehicles\warthog\mp_warthog'] }
characters:                   # campaign casts: the biped, and the char where the game has one
  elite:   { biped: 'halo1\characters\elite\elite' }
  bugger:  none               # this sandbox has no such cast: the spawn is dropped
aliases:
  weapon.rifle.battle: weapon.rifle.automatic   # a role this game lacks, filled by one of its own
starting: [weapon.rifle.automatic, weapon.pistol]
keep:
  - scripted                  # objects a script names stay the level's own
```

| Field | Meaning |
|---|---|
| `roles` | role name to the one tag that fills it: `group` and the full lower-case `path`, backslashes, no extension. A path outside `prefix` refuses the file |
| `precision` | Halo 2 only: the tag placed when the game variant starts players with a precision weapon (`boot::precision`) |
| `variant` | Halo 2 only: the variant the placed object takes (a vehicle's `gauss` or `multiplayer`) |
| `also` | other tags of this game that are this role when met as a source; never a replacement |
| `characters` | role name to the cast's `biped` and, where the game has one, `char`. A game with no `char` leaves the level's own, so AI behaviour stays Halo 2's in every sandbox |
| `none` | the role is known and has no item or cast here; its spawns are dropped |
| `aliases` | a role this game has no row for, sent to one of its own rows |
| `player`, `starting` | the globals' player units, their first-person `arms` (a `mode`; optional), the multiplayer `elite` (optional: the `unit`, a `bipd` that may lie outside `prefix`, and its `arms`, a `mode` under it, both for representation element 3), their HUD `alarms` (a `hudg` sheet per mode; optional) and the multiplayer item list |
| `globals` | optional: the `matg` sheet whose global sounds, grenade rows, falling damage and announcer lines a build takes ([global-sounds.md](../assets/global-sounds.md)) |
| `scoreboard` | optional: the `nhdt` a build names as the multiplayer globals' scoreboard (universal `+0x540`, `sandbox_globals::set_scoreboard`); Halo 3's names its converted `ui\chud\scoreboard` ([h3/hud.md](../../h3/hud.md#the-scoreboard)) |
| `materials` | optional: the `matg` sheet whose global materials a build appends to the globals' materials, ported (`sandbox_globals::append_materials`); Halo 3's names `halo3\globals\materials` ([h3/geometry.md](../../h3/geometry.md#global-materials)) |
| `damage` | optional: the `matg` sheet whose damage table a build merges into the globals' damage table, so Halo 2's own damage reads its armour modifiers (`sandbox_globals::merge_damage_table`); Halo 3's names `halo3\globals\globals` ([h3/bipeds.md](../../h3/bipeds.md#shields-and-damage)) |
| `health`, `hud` | the health model and HUD of a build for this sandbox; no player setting decides either |
| `keep` | what the swap leaves alone: `scripted`, the objects a script names. Placed casts are not kept: `characters` swaps them |

Rows are in file order; when two rows of one table name one tag the first is
that tag's role. A Halo 1 object kept as the level's own (a Pelican, a
cinematic prop) has no row, fills no role and is itself. The role names are
ours; each Halo 1 path is one `h2 h1 tags` lists on the disc (or the CE maps,
for the PC-only rocket Warthog and `_mp` vehicles), each Halo 2 path is in
the extracted store.

**Resolution (`workspace::sandbox::resolve`).**

- A sandbox whose `prefix` has no tag in the store is not offered.
- A `roles` or `characters` row whose tag the store lacks is dropped and named in `Resolved::unavailable`; a missing `precision` tag drops only the precision.
- A placed object of a dropped role takes its alias, `none`, or the build error below.
- A sandbox whose `player` unit or `player.arms` the store lacks is not offered; each such row is named in `Resolved::unavailable` and the other sandboxes resolve.
- A `player.elite` whose unit or arms the store lacks is dropped whole, each missing row named in `Resolved::unavailable`; the sandbox is still offered and element 3 takes the multiplayer unit and arms.
- A placed object's role is the role whose tag it is, in whichever file holds it; the target's row for that role gives the replacement.

| Placed object | In the build |
|---|---|
| has a role, target has a row | the target's tag (its `precision` tag in a precision variant) |
| has a role, target says `none` | dropped |
| has a role, target has no row, alias or `none` | a build error naming the role and the sandbox file |
| has no role in any file (scenery, devices, most of a level) | itself |
| sandbox is the object's own game | itself, the table is not consulted |

A placed biped or palette `char` takes the same path through `characters`.
`Resolved::complete` checks the whole set: each role and cast of one file has
a row, alias or `none` in every other.

## Build on load

The build reads a Halo 1 level through `h1_store::View` and a Halo 2 level
through `TagRepo::for_map`, wraps the source in `SandboxSource`, and builds
with `build::from_source`, which has no retail manifest and fails with the
missing keys and who names them. The Halo 2 tags a Halo 1 level reaches
(globals, multiplayer globals, what they name) are read from a shared map:

| Level | Read as |
|---|---|
| multiplayer | the `shared` map's copies (`level_sandbox::halo2_base`) |
| campaign | the `single_player_shared` map's copies |
| a key the level has a variant of | the level's variant, over the shared map's |
| no manifest for the shared map | `level_ref` fails naming it |

The main file of such a key is `mainmenu`'s, whose globals have no player
units and no weapon or vehicle lists, so a level built from main files
spawns no player.

**The swaps.**

- Each placement of a kind (`bipd`, `vehi`, `weap`, `eqip`, `scen`, `mach`, `ligh`, `ssce`, `bloc`, netgame equipment) takes its role's row in the target sandbox.
- A named placement stays when the target's `keep` has `scripted`.
- A `none` role drops its placements; empty palette entries are removed and indices renumbered.
- The character palette takes the target's `char`.
- The globals' player units take the target's `player` rows, and `first_person_hands` its `player.arms` when named (Halo 1's weapon graphs bind the arms' nodes by name, which Halo 2's arms lack: [multiplayer-sandbox.md](../multiplayer/multiplayer-sandbox.md), "First-person arms"). In multiplayer, element 3 takes `player.elite`'s unit and arms when the target names them ([multiplayer-sandbox.md](../multiplayer/multiplayer-sandbox.md), "The Elite").
- The multiplayer globals' weapon and vehicle lists take the role rows.
- Globals with no player unit for the scenario's mode fail the build naming the globals (`Applied::players`).

After the closure the build makes the per-build parts from the stored
payloads: the `ugh!` gestalt over the reached sounds, the locale rows and
each sky's model scale from its nearest payload and the level's size.
A bitmap's blocks are placed inside its own tag, as in a retail map
(`tag_repo_build::build::OWN_BLOCKS`): Halo 1's single-image bitmaps all hold the
same sequence block, and shared it would sit outside every other bitmap's
bytes, where `tags::DecodedTag` refuses it.

A Halo 1 level has no low-detail region, and each retail Halo 2 bitmap it
reaches indexes the region of the map its copy came from.
`h1_store::View` reports each copy's region (`TagRepo::low_detail_of`); the
build cuts the pictures out and lays the level's own region
([low-detail-region.md](../../../formats/tags/low-detail-region.md)). A picture
no region holds fails the build naming the bitmap.

| In the key (`content::LevelInputs`) | Changes when |
|---|---|
| scenario key | another level |
| sandbox id and the SHA-256 of every sandbox's resolved rows | another sandbox, an edited table, a changed sandbox tag |
| `<store>/halo1/revision` (Halo 1 levels and sandbox) | any import that changed a tag or a level entry |
| `extract.toml` identity and versions | Halo 2 extracted again |
| the package set | a package over the level |
| builder version and sandbox build version | the layout code |

## Assets into the store

| Halo 1 group | Entry | Key | Names |
|---|---|---|---|
| `bitm` | `h1_assets::bitmaps::store::to_store` | `.bitm` | itself |
| `snd!` | `h1_assets::sounds::store::to_store` | `.snd!` | a promotion's target `snd!` |
| `lsnd`, `snde` | `h1_assets::sounds::store` | `.lsnd`, `.snde` | its `snd!`s |
| `mode` | `h1_assets::models::store::model_to_store`, with the markers the map's vehicles add (`Env::model_markers`) and its counter digits (`h1_convert::shad::counter_to_store`, `Env::model_rounds`) | `.mode`, and `<schi path>_<place>.shad` per digit | one `.shad` per material: a counter digit's own key |
| `antr` | `h1_assets::models::store::graph_to_store` | `.jmad` | nothing |
| `sky ` | `h1_assets::sky::store::to_store` | `.sky ` | its `.mode`, each light's `.lens` |
| `ustr`, `hmt ` | `h1_assets::text::store` | `.unic` | nothing |
| `lens` | `h1_convert::lens::to_store` | `.lens` | its `.bitm` |
| shaders | `h1_convert::shad::to_store`, `sky_shaders::to_store` | `.shad` | its `.bitm`s; Halo 2 `stem` and default `bitm` templates |
| shaders of a group in `h1_shaders::NATIVE_GROUPS` (plasma) | `h1_convert::h1_shaders::to_store` | `.<h1 group>` | its `.bitm`s, `.lens` and extra layers' shaders; no Halo 2 key |

A shader of a native group is Halo 1's tag as it is, with the "multipurpose
map uses Xbox channel order" flag set on an Xbox `soso` and the type word
zeroed ([h1-shaders.md](../../../engine/native-render/h1-shaders.md), "Halo 1
shader tags in the store").

A vehicle's model is stored once as an asset, yet its friction and hover
points and suspension name markers the object converter adds: one per
powered mass point (`h1_objects::convert::vehicle_model_markers`). The import
fills `Env::model_markers` per model before the asset stage and
`model_to_store` adds each marker the model lacks. A vehicle whose points do
not convert is an import error naming it.

A weapon's models are stored once as assets too, yet a numeric `schi` entry
draws one digit of the weapon's rounds by its permutation. The import fills
`Env::model_rounds` (`h1_objects::convert::weapon_model_rounds`: each
counting weapon's render and first-person model, with its loaded maximum),
and the asset stage puts each digit as its own `shad` and names it from the
model, as the object converter does
([objects-build-weapons.md](../objects/objects-build-weapons.md), "Ammunition
counter"). The level countdown's digits need no weapon.

Halo 2 templates are the only Halo 2 keys a stored tag names: a shader's
`stem` (at the retail path of its layout), its default `bitm`s and the glass
`vrtx`. `Built::templates` lists them. A bitmap a shader derives is a part of
the source bitmap, put by the shader that needs it. Which role takes which is
`h1_convert::shad::bindings`, the rule the object converter follows too; the
part names are `h1_convert::textures::derived_part`:

| Derived bitmap | Key |
|---|---|
| a `soso` base on a reflection stem, half its multipurpose map's red as alpha | `halo1\<base>\reflection_<multipurpose leaf>.bitm` |
| a `soso`'s change-colour map, the multipurpose map's blue in the slot's channel | `halo1\<multipurpose>\change_color_<slot>.bitm` |
| a cut-out `soso`'s bump, flat and cut where the base's alpha is under a half | `halo1\<base>\alpha_test_bump.bitm` |
| a plasma's picture with its brightness as alpha | `halo1\<picture>\brightness_<gain × 1000>.bitm` |
| a sky picture forced opaque | `halo1\<picture>\opaque.bitm` |

**Per-map coupling.** What the per-map path built from the whole map is one
of these per asset:

| Coupled to the map | In the store |
|---|---|
| a `snd!`'s indices into the map's `ugh!` gestalt | the header with no indices, and the sound as a raw resource no field names (`ConvertedSound::to_payload`); the build makes the gestalt from each reached sound |
| a `unic`'s row range in the map's locale table | range `[0, n)` and its rows as such a resource (`text::store::rows_of`); the build mints string IDs and moves the range. A level's own `ustr` and `hmt ` lists convert with the scenario as `halo1\h1\<path>` and carry the same rows payload (`LevelText::unic_payloads`): the HUD messages with their controller substitutions, in source order |
| a sky's model scale from the level's size | scale 1 and the model's nearest surface as such a resource (`sky::store::nearest_of`); the build picks `sky::convert::model_scale` |
| an atlas of the level's lightmap pages | not an asset: converted with the level |
| a sky's model and shaders (strips, edge-on triangles, sky stems) | the model and shaders a sky names (`SkyUse`) take the sky route in every map |

The inputs hash covers a tag as converted, so a block kept sorted by string
ID at build (an animation graph's modes, classes, types, actions) is a line
in `Tree::losses` for the build to redo: `to_tag_set` lays every `jmad`'s
lookup tree out by the IDs it mints (`sort_graph_lookups`, in
[tag-repo.md](../../../formats/tags/tag-repo.md)). Without it the engine's
binary search misses a converted graph's actions and the first-person slot
never binds an animation (`render.scene` counts
`first_person_gather_pose_zero_no_slot_on` every frame).

**Named errors**, recorded for the key (`Store::record_error`) so every
level reaching it is refused, none replaced by a Halo 2 tag: no converter
handles `<group> <path>` (any group not in the table), and a `snd!` whose
uncompressed samples are not whole blocks (a few CE dialogue sounds).

**Not errors**, where a tag gives no tag of its own:

| Tag | What happens |
|---|---|
| a shader Halo 1 draws as nothing | `shad::to_store` makes no `shad`; the level drops the meshes that use it (`textures::drop_no_draw_meshes`) |
| a layout whose stem the build generates (terrain detail program, environment illumination pass, glass's clear stem) | the level's own conversion builds the `shad` and its `stem`/`spas` into its set; the import puts them with the level (`level_made`) |
| a graph with no node block of its own (`antr` of a vehicle or scenery) | the asset stage leaves it; `h1_objects::to_store` stores it with its object's model |

A graph's role (campaign player, player, sentinel, biped) is read from the
source map, so a path that differs between a campaign and a multiplayer map
is a variant by the dedup rules.

## Shader templates under a Halo 2 level

A retail Halo 2 level reads each shader template (`stem`) and pass (`spas`) from its own map's copy (`TagRepo::for_map`, the map's manifest); a native Halo 1 or Halo 3 level reads the store's main files. Some Halo 2 maps hold a newer copy. In the store dated 2026-12-14, `illum_detail.stem` and its pass `default_self_illumination_detail_single_pass.spas` have a second copy used by Backwash, Containment, Deltatap, Derelict, Dune, Elongation, Gemini, High Plains, Triplicate, Turf and Warlock (`<store>/maps/<map>.txt` lists the copy by hash). The second `illum_detail` binds a fourth bitmap and a fifth vector (two more binding rows: nine for seven); the ammunition counter's `shad` is built on the main copy (three bitmaps, four vectors), so on those maps its digits drew nothing while every other Halo 1 shader, none on a template with a copy, drew.

Reproduce: `cmp -l illum_detail.stem illum_detail.stem~bef82978ae82` under `<store>/tags/shaders/shader_templates/opaque/`, and `grep -l bef82978ae82 <store>/maps/*.txt`.

The build pins the template: `sandbox_source::templates::TemplatePins` reads the main file of each `stem` and `spas` a `halo1\` `shad` names, and where the level's copy (or a pass under it) is not equal it adds `halo1\<path>` as a copy of the main file and points the shader at it; `Applied::pinned_templates` lists the copies and `h1_templates` logs each once. Only `illum_detail` and its pass differ among the templates Halo 1 layouts use.
