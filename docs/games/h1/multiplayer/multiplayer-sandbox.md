# Halo 1 multiplayer: sandbox and converted structure

The Halo 1 sandbox of the multiplayer maps. Part of [multiplayer.md](multiplayer.md).

## The converted structure BSP (**Built** as `h1_convert::structure`)

Moved to [Halo 1 multiplayer: the converted structure BSP](multiplayer-structure.md#the-converted-structure-bsp-built-as-h1_convertstructure).

## Halo 1 sandbox (**Built**: `convert::halo1`, `h1_objects::sandbox`)

`h2 import halo1` converts the structure, spawns and flags, and places every Halo 1 item and vehicle spawn as
the Halo 1 object itself: `h1-objects` converts each `weap`, `eqip` and
`vehi` (and what they reference: `proj`, models, collision, animations)
using the exported Halo 2 templates ([objects.md](../objects/objects.md)).

The level writer reserves the exported keys, then its own scenario and
structure slots. It can calculate the datums of the objects and collections
before adding them (`convert::halo1::added_datum`). It checks them on
installation, then stores references by key. Race flags are race checkpoints
([race.md](race.md)).

**Each netgame equipment spawn names a collection built from Halo 1's.** The spawner (`0x0015aad0`) places only an `itmc` or `vehc`, so `convert::halo1` builds one `itmc` per Halo 1 item collection a spawn uses and one `vehc` per Halo 1 vehicle, added right after the objects so the spawns name their datums. Spawner reads, item types and the Blood Gulch disc check (68 tags added): [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#netgame-equipment-spawns-name-collections).

**The Chief is the cyborg (Built, `h1_convert::globals`).** A profile's species byte picks multiplayer representation element 2 (the Chief) or 3 (the Elite) of `matg +0x138`. The sandbox's `player.multiplayer` row makes element 2 the converted cyborg (`globals::set_player_unit` with `Players::MultiplayerChief` in a converter build); `Players::Campaign` does elements 0 and 1. Engine read and disc survey: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#the-player-is-the-cyborg).

**The Elite (Built: `workspace::sandbox`, the `player.elite` row).** A profile that picks the Elite spawns as Halo 1's campaign Elite (element 3), the AI biped `halo1\characters\elite\elite`, and draws Elite first-person arms skinned to Halo 1's node names. Halo 1 has no player Elite; the sandbox's row names the campaign one, with Halo 1's render model, collision, animation graph and movement: its `h1mv` entry (named by the biped, `h1_objects::to_store`) runs under `movement: halo1`, and the weapons it holds play Halo 1's elite animations.

**Multiplayer-only imports.** With the Halo 1 Xbox disc supplied, even
`--only bloodgulch` takes the biped and arms from the first campaign map
in disc order that contains the Elite. `h1_import::import::elite_hands`
converts the biped through `h1_objects::to_store` and follows its loose
references to convert the assets it needs. This includes the shield's
generated `shad` alongside its `stem` and `spas`. The importer fits the
arms to each map's cyborg skeleton and keeps the multiplayer map's own
copies of shared objects and effects. The donor contributes no level
entry, scenario, BSP or lightmap.

A later PC or Custom Edition import without the disc can reuse a stored
Elite from the same level converter when both the body and arms resolve
and the cyborg bind pose matches. A missing donor or incomplete dependency
set fails the multiplayer import with a named error.

What an AI biped needs to be a player's:

- **HUD.** It carries none, so the row says `hud: donor`: the role ladder gives it the multiplayer cyborg's unit HUD (below).
- **Movement.** Halo 1 moves a player at the globals' run and sneak speeds only for a biped whose tag has the player-physics bit, which only the cyborg has; the AI Elite moves by its animations' root motion. A biped a player drives takes the player's speeds whether or not it has the bit (`h1_sim::biped::drive`, `block`); the cyborg is the only biped Halo 1 lets a player drive, so retail is unchanged.
- **Hands.** The Elite's model names its hand markers `right hand elite` and `left hand elite`, not the cyborg's `right hand` and `left hand`; the converter writes them in the unit's marker fields when the plain ones are absent (`h1_objects::rebuild::ELITE_HAND_MARKERS`), so the weapon is held in the hand. This applies to every converted Halo 1 Elite.
- **Camera.** The biped's own eye heights and `head` marker, as Halo 1 wrote them.
- **Vitality.** `player.elite.vitality` writes 90 body and 60 shield into the Elite model's damage info in a multiplayer build, so an AI Elite placed in the same level has them too.

Gaps (a unit whose graph lacks a mode holds or enters nothing and the lookup misses; not yet checked in a run, see the checks in the report of the change):

| Gap | Why | Where |
|---|---|---|
| Rocket launcher | Halo 1's Elite graph has the classes `pistol`, `rifle`, `sword` and `unarmed`, no `missile` | the `halo1\characters\elite\elite` graph |
| Warthog passenger, Scorpion driver and riders, `c_turret_ap_d` | the graph names `warthog_d`, `warthog_g`, `ghost_d`, `banshee_d`, `guntower_d`, `wraith_driver`, `s_driver`, `s_gunner`, `s_rider`, `w_rider` only; no `warthog_p`, `scorpion_d`, `scorpion_p_*` | the same graph, [note](notes/2026-12-06-elite-player.md#seats) |
| Left-hand grip | Halo 1 graphs do not pin the left hand to the weapon; the `left_hand_elite` copy of each weapon's grip (`h1_assets::models::mode::GRIP_MARKERS`) serves Halo 2's Elite and the Halo 2 sandbox | none |
| Hit areas | the Elite keeps the damage sections its Halo 2 counterpart gave it, not the cyborg's player sections (`biped_hits`) | `h1_objects::convert` |

Halo 2's own `elite_mp` is the Elite of a standalone converter build (below); its graph holds every Halo 1 weapon and seat.

The arms row names `halo1\characters\elite\fp\fp`, built from the
highest-detail arms of Halo 1's campaign Elite. See the [mesh and rig
mapping](../objects/models.md#first-person-graphs). A store without the
arms or the unit drops the Elite by name and element 3 is the cyborg
([asset-store reference](../notes/2026-12-05-asset-store-reference.md#the-sandbox-table)).

**The Elite's HUD (Built: the role ladder's `unit.hud`).** The campaign Elite
biped names no HUD (`unit +0x1a0`), though it is at home under Halo 1's
model, so the ladder would call its empty HUD its own. The row's
`hud: donor` (`workspace::sandbox::Elite::hud_donor`) skips that rung: the
ladder takes the sandbox's kind donor, `donors: { unit: player.multiplayer }`:
a multiplayer build writes the multiplayer cyborg's HUD interfaces into the
Elite biped (`workspace::facets`, `SandboxSource::fill`;
[cross-game-data.md](../../../dev/cross-game-data.md)), so both species draw
Halo 1's unit HUD. Weapon HUDs belong to the weapon, so the Elite draws the
cyborg's weapon panels.

Halo 2 draws a sequence's second sprite or image for an Elite player
(`hud_kit_core::walk::pick`, the player state `0x0022acb4`). Each static
and meter widget of the converted unit and weapon HUDs draws a sequence
of one sprite or one image (V: the owner's store), so the Elite draws
what the cyborg does. A sandbox with no kind donor fails the build, naming
the Elite, `unit.hud` and the `hud` axis.
`level_sandbox_the_elite_draws_the_sandboxs_unit_hud`
(`crates/tools/workspace/src/level_sandbox_tests.rs`) checks a built map.

A standalone converter build (`convert::halo1`, no store) uses the cyborg in element 2 and the base map’s `elite_mp` in element 3. Both draw the cyborg’s arms because a Halo 1 map carries no Elite arms. Lookups and figures: [note](notes/2026-12-06-elite-player.md).

That cyborg is the unit the Halo 1 globals' multiplayer information names (`matg +0x164`, element 0's reference at `+0x10`; `convert::halo1::player_biped`), found by datum: Halo 1's spawn (`0x000f6b20`) creates that unit in a multiplayer game, with no fallback to the player information's (`matg +0x170`), so a map whose globals name none is refused (`the globals' multiplayer information names no unit`). On Halo PC's `dangercanyon` and `infinity` it is `characters\cyborg_mp\cyborg_mp` (`globals::h1_multiplayer_unit`).

The Halo 1 sandbox gives its multiplayer Elite **90 body and 60 shield** points in `player.elite.vitality`. This matches the cyborg’s 150 total points at 75/75. The map build follows the Elite biped’s model reference and writes the two maxima in its first damage-info record. Campaign reads the original model.

The Halo 1 sandbox's Elite keeps its biped's own eye heights. A standalone converter build keeps Halo 2's `elite_mp` in element 3 and sets its standing eye to **0.697611** and its crouched eye to **0.419055** world units (`h1_convert::vitality`, `STANDALONE_CAMERA`; the `player.elite.camera` row sets the same for a sandbox that names it). The cyborg’s eyes sit at 0.62 and 0.35. Each height preserves the cyborg’s vertical eye-to-head offset for that stance. [Pose measurements and camera routine](notes/2026-12-06-elite-player.md#first-person-eye-height).

**First-person arms.** The Weapons axis supplies the first-person models for both player types through `player.arms` and `player.elite.arms`. The engine matches each arm joint to the held item’s graph by name. The Halo 1 cyborg and Elite share the same joint names. [Binding calls and tag layouts](notes/2026-12-05-multiplayer-sandbox-reference.md#first-person-arms).

For an installed [external weapon port](../asset-store.md), `workspace::sandbox_source::first_person` keeps the item’s own model and clips. It creates a private `jmad` for each distinct graph in `weap.first_person`, updates resource owners and links between those graphs, and fills an absent character slot with the available model and graph together. A partial pair is a build error.

`h1_convert::first_person::bind_hands` checks the primary model’s joint names and parents against the cyborg rig. It maps `base` to `frame bone24`, the hands to the corresponding `wriste` nodes, and finger joints by name. When the Elite graph omits the middle fingers, both CE hand models use the complete pair. A port with no complete graph reports the item and hand model.

The item and camera nodes retain their names. The shared graphs and native Halo 1 items remain unchanged. `crates/tools/workspace/tests/elite_arms_store.rs` checks both arm models against the installed graphs.

**The player's camera and hands.** A rebuilt biped names its model's Halo 1 markers in the unit's marker fields (`h1_objects::rebuild::UNIT_MARKERS`): `head` for the camera, `right hand` and `left hand` for the weapons. Offsets and the disc check: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#the-players-camera-and-hands).

**The health model per variant (Built, `boot::health`).** At each game
start the model follows the entry of the image the loaded level was
served from (`health::model_for_map`, `game_core::sandbox::loaded`): the
sandbox's `health` field, Halo 1's in the Halo 1 sandbox and Halo 2's in
the Halo 2 one; a level served from its own file keeps Halo 2's, except
Halo 1's campaign level names (`a10` to `d40`). `H2_HEALTH_MODEL` overrides. The HUD meter is in the converted HUD
([health.md](../../h1-runtime/health.md), "The health meter in the HUD").
**Halo 1's scenery, in both sandboxes (Built: `convert::halo1::plan_scenery`, `fresh::put_scenery`).** The scenario takes Halo 1's own trees, rocks and shrubs as a palette and placement block. Block layouts and the disc check: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#halo-1s-scenery-in-both-sandboxes).

**Placed scenery is solid as structure (Built:
`h1_convert::scenery_collision`, `convert::halo1::merge_scenery_collision`).**
The engine gives scenery no Havok body, so a placed rock or tree drawn as
scenery is walked through ([objects.md](../objects/objects.md), "Collision for
Havok"). Retail Halo 2 builds its rocks into the structure, and so does the
conversion: in both sandboxes, every scenery placement there from the
start whose object has a collision model (decided by the `coll`, not the
name: Blood Gulch's boulders and trees among them) has that collision
merged into the level's collision BSP, and the object still draws as
scenery. "Collision" (above) has how.

**Object and scenery textures (Built, `textures::ModelTemplate`).** Each Halo 1 model shader gets a Halo 2 `shad` copy on `tex_bump` with Halo 1's base and detail maps. A `soso` with a reflection is rebuilt on `tex_bump_env` with half its multipurpose map's red as the reflection mask, since the stem's lighting pass doubles it (`h1bitmaps::mask::red_into_alpha`, `halo2_reflection_mask`); detail maps tile by the shader's own scale; a base with alpha is alpha-tested (`tex_bump_alpha_test_single_pass`) with a flat bump cut out where the base is, since the stem's depth and shadow passes kill by the bump's alpha. The object converter and the tag store bind these derived maps by one rule (`h1_convert::shad::bindings`), so a level built from the store draws them too. A glass (`sgla`) draws on `one_alpha_env` with its diffuse map (`+0x158`) as the picture and its reflection map (`+0xac`) as the cube. Map offsets, the mask evidence and the tests: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#object-and-scenery-textures).

**Flowing water.** Timberland's stream (`schi`) multiplies a stationary
colour mask by a tile that scrolls once every six seconds. Its two-sided
waterfall (`scex`) uses the mask's alpha for all four channels and samples
the same tile twice, with four- and eight-second periods. The second
multiply doubles both colour and alpha. `shad::program::waves` recognises
these operations from the maps and builds a sorted layer-15 pass with
source-alpha blending, depth testing and no depth writes.

**Additive chicago chains and plasma `sotr`.** An additive `schi` or `scex` whose maps multiply is rebuilt on `two_add_clouds`, a plasma `sotr` (seven stages over four maps) on `plasma_alpha`, and every additive transparent shader fades as Halo 1's fade mode says (`shad::Tint`). Stage programs, the disc inventory, brightness maths and tests: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#additive-chicago-chains-the-view-angle-fade-and-plasma-sotr).

An additive `sotr` whose only stage multiplies two 2D textures also uses
`two_add_clouds` (`shad::generic_product`). On a10's command display the
atlas shapes the indicators and trajectories, and `static blue-v` supplies
the noise. Its object-driven slide stays still. Without that template,
`one_add_illum` draws the atlas tinted by the noise texture's mean colour.

A model material with a null base uses the matching H1 shader rebuild ([role-audit.md](../objects/role-audit.md)); an unsupported material fails conversion with the map and source shader name. A material never names no shader (NONE): the draw reads past the tag table. Evidence: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#materials-with-no-base-and-the-none-shader).

### Starting weapons (**Built**)

The variant's primary and secondary bytes (`+0xd6` and `+0xd7`) select
entries in the multiplayer globals' weapon list (`mulg +0x8[0].+0x68`).
See the [byte table and XBE jump table](notes/2026-12-05-multiplayer-sandbox-reference.md#starting-weapon-bytes).
When building the level, `workspace::sandbox_source::SandboxSource::swap_lists`
resolves each entry through `sandbox::Resolved::list_entry`.

The optional `weapon_list` table applies to the installed role, following
an alias only when the direct role is absent. Both roles must name `weap`
tags in this sandbox and the destination must be a direct choice.
Scenario placements, character loadouts and item collections keep their
original role mappings.

A list entry for an installed Gravity Hammer keeps the Hammer. Its CE alias,
the AI-only energy sword, lacks a player HUD, so its player alternative
supplies the plasma rifle panel. The private first-person graph copies bind
to CE hands. The Hammer keeps its Halo 3 format and [smash and lunge
effects](../../h3/weapon-sim.md#melee).

Halo 1's `weapon_list` in `content/halo1/sandboxes/halo1.sandbox.yaml`
maps the energy sword role to the plasma rifle for variant starts. The
sword stays available to AI. If the store lacks the rifle, the corresponding
list entry stays empty. The [sandbox build](../asset-store.md#build-on-load)
uses the resolved table in its image key, so reopening the level with the
updated package reuses the converted tags.

| Halo 2 weapon | Halo 1 weapon | Why |
|---|---|---|
| magnum | pistol | the sandbox table reversed |
| SMG | assault rifle | reversed |
| battle rifle | assault rifle | the precision row reversed |
| shotgun, sniper rifle, rocket launcher, plasma pistol, plasma rifle, needler | the same | reversed |
| carbine | pistol | **D**: Halo 1's mid-range precision weapon |
| beam rifle | sniper rifle | **D**: long-range precision |
| brute shot | rocket launcher | **D**: explosive launcher |
| brute plasma rifle | plasma rifle | **D**: automatic Covenant plasma |
| energy sword | plasma rifle | Halo 1's AI sword lacks first-person assets |
| sentinel beam | plasma rifle | **D**: continuous Covenant beam |

**Byte 0, the map's default** takes the first scenario starting-equipment row whose game type matches (`0x0019ef40`); with no matching row the player spawns unarmed. Halo 1 arms a player the same way (the first matching `scnr +0x390` row replaces the biped's own weapons unless the variant's "generic" bit is set). The XBE chain, flag bits and the built-in variant table: [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#byte-0-and-how-halo-1-arms-a-player).

**The conversion.** Halo 2's "map default" is Halo 1's custom starting
equipment: the Halo 1 sandbox copies each original row (`+0x390`) with
its flags, four game-type selectors (both matchers read 12 as all
games and 13 as all but CTF; Halo 2's also leaves Assault out of 13 and
14), collection order and permutation weights.

After them it adds one **generic row**: flags 0, game type 12 (all
games), and the multiplayer biped's own weapons in order, each in a
one-weapon collection
`item collections\generic starting equipment\<weapon path>`
(`convert::halo1::plan_generic_equipment`). Halo 2 stops at the first
matching row, so the generic row arms the player only where Halo 1
would keep the biped's weapons: a game type none of the map's rows names
(Rat Race has no rows; Wizard's name no Juggernaut or Territories).

Halo 2 variants have no generic option. A Halo 1 generic variant (Slayer
Pro) is a Halo 2 variant whose starting weapons are the assault rifle
and pistol bytes. The grenade counts are Halo 2's (2 frags), not Halo
1's 4 in a game of fewer than 5 players.

| Map | Rows (flags; game types; weapons) |
|---|---|
| Blood Gulch | 0; CTF; assault rifle, pistol · 1; all but CTF; plasma pistol |
| Rat Race | none: generic row only |

Proof (`convert::halo1` and `tests/sandbox_disc.rs`): [reference](notes/2026-12-05-multiplayer-sandbox-reference.md#starting-weapons-proof).

### Design notes

The Halo 1 sandbox's `weap`, `proj`, `bipd`, `vehi`, `eqip` and their
`mod2`/`coll`/`phys`, `antr` and effects are converted per
[campaign.md](../campaign/campaign.md) §2, with Halo 2's physics. The health subsystem of campaign.md §6 is shared with
the campaign: no body regeneration, health packs refill on pickup, a
health meter under the shield meter, on for Halo 1 maps. Health packs
are placed in both asset settings.

Hooks (docs/games/h1-runtime/health.md): the game start sets the model from the map's
name; the converted cyborg's HUD (`nhdt`) has a widget on the body
(input 17), built by `h1_objects::health_hud`. A health pack
is an `eqip` with `+0x12c` = 5 (i16) and `+0x130` > 0; retail Halo 2
already handles that powerup type, so no hook is needed.

### Pickup HUD text (**Built**)

The Halo 1 sandbox's weapons show their source name and silhouette in
the pickup and swap prompts. Halo 2 sandbox weapons use the retail
HUD strings.

In both sandboxes, automatic Halo 1 power-up pickups show
their source pickup notification. The scenario's `hmt ` ties the
rebuilt items to the existing HUD lookup. See [the disc and XBE
evidence](../campaign/text.md#multiplayer-pickup-text).

## What's left

| Item | State | Where |
|---|---|---|
| Detached weapons | Weapons lie in the world while their unit is seated | sim unit weapons |
| Scorpion/Ghost draw | Partly view-angle dependent; fix in progress | native render |
| Island solve | "LIFO block does not fit" | sim-havok |
| First-person body | Stays Halo 2's; binds to no Halo 1 graph node | `globals::set_player_hands` |
| Elite's first-person arms | Reported broken in play: the Elite's weapon draws with no arms. A store build names `halo1\characters\elite\fp\fp` in element 3, and the stored model matches the cyborg's arms in node names, section layout, raws and shader template. The cause is not found in the code. To see the arms posed without a run, `model.render {view: first_person, character: 3, hands: true}` on a converted weapon draws the Elite's arms with the weapon's entry 1 (Studio maps representations 2 and 3 to entries 0 and 1 as the engine does). `render.first_person` names it in a run: an instance whose `model_path` is the arms with `load.failed` or `load.loaded` false (never loaded), no such instance (the pose gather read other arms: compare `definition_path` and element 3's hands), or its `parts` all `drawn` false with each `why` (a pipeline or a plan). With `outcome` `no_pose`, read `detail` (`first_person_gather_<why>`) | `render.first_person`, `native_first_person`, the pose gather `0x00165f16` |
| Elite's motion sensor tint | the sensor's wash takes Halo 2's Elite colour (`HUD_COLOUR[1]`, `0x0022acb4`) under Halo 1's widgets | `render_bridge::native_hud::sensor` |
| Elite's third-person melee and stun | Halo 1's Elite graph may lack the cyborg's weapon-specific melee overlays and stuns: not checked in a run | the `halo1\characters\elite\elite` graph |
| Object reflection in shade | `tex_bump_env` weighs the reflection by the light (`r1.b`), so it fades in shadow where Halo 1's does not | converted `soso` on `tex_bump_env` |
| Glass background tint and lit diffuse | `one_alpha_env` draws the diffuse map unlit over the cube; Halo 1's background tint (multiply) and `sat(2 × diffuse × detail) × light` pass are not drawn | `h1_convert::shad::read_h1` `sgla` |
| Powerup plasma colour | the overshield's and active camouflage's `sotr` differ only in colour 0 of their first and last stages (the overshield's first runs blue from 0.35 to 1 by the A output); `plasma_alpha` takes its colour from the picture's hue and the last stage, so both draw alike | `h1_convert::shad::plasma_shader` |
| Reflection tint and brightness | **S**: vertex program `0x0a` assumed to lerp the tints and brightnesses by the view angle, as `tex_bump_env` does; not read | `h1_convert::shad::soso_reflection` |
