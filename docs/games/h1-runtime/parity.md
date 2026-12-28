# Behaviour parity on converted maps

Built. `h2 parity` reads Halo 1's Xbox executable and source cache from the
owner's disc and takes observations through the agent socket of a running
Halo 2 serve (`probe.*` methods). Each comparison prints a tab-separated
check name, Halo 1 value, observed value and PASS or FAIL. Missing data, a
refused give, an unresolved state, a missed target or a missing bot fails
the case; the command returns non-zero on any failure.

```text
 halo1.iso ─► h2 parity ─► reference values (weap/bipd/coll tags, XBE routines)
                 │ probe.* over the agent socket
                 ▼
 h2 serve (headless, game.sandbox=native, store level) ─► observed values ─► PASS / FAIL rows
```

## Run

Use the desktop `h2` on PATH, its matching prebuilt image and the data root
`h2 import halo1` wrote; the runner opens each level from the store
(`<data>/tags`) by stem, so a plain import is enough. From the repository
root:

```sh
H1_ISO="$PWD/disc/halo1.iso" H2_DISC="$PWD/disc/halo2.iso" \
H2_IMAGE="/path/to/prebuilt-image" H2_DATA="/path/to/installed-data" \
scripts/h1-parity.sh
```

The script runs three headless serves in sequence with `H2_OPT=2` and
`H2_DIFFICULTY=normal`, each booting the store level with
`--set game.sandbox=native` ([asset-store.md](../h1/asset-store.md),
"Settings"). It uses its own sockets, settings and snapshot directory,
prints its log directory, disables automatic disc imports, stops with a
named error when a level has no entry under `<data>/tags/halo1/levels/`, and
returns failure if any pass fails.

| Case | Store level | Phase | Measures |
|---|---|---|---|
| `bloodgulch-h1` | `bloodgulch` | `--round-only`, two-seat Slayer round (`H2_SIM` match file) | control timing |
| `bloodgulch-h1` | `bloodgulch` | `--objects-only`, solo | weapon, animation, hit probes, with no bot input or incoming fire |
| `a30` | `a30` | `--objects-only`, normal-difficulty campaign | the same probes on the source biped |

One solo pass by hand, in two terminals with the same environment:

```sh
H2_OPT=2 H2_LEVEL=bloodgulch \
h2 serve "$H2_DISC" --out "$H2_IMAGE" --data "$H2_DATA" --settings "$SETTINGS" \
  --no-halo1 --no-mappack --set game.sandbox=native --socket "$SOCKET"
h2 parity "$H1_ISO" "$H2_DATA" bloodgulch-h1 "$SOCKET" --objects-only
```

The second argument is the data root: the runner builds the case's level
(`parity::level`, `parity::open_level`,
`workspace::level_sandbox::build_file`) from the store for its sandbox, so
run it from the checkout. With no phase switch it runs every check the map
supports, after checking the cache name and type, live weapon datums and
names, and the multiplayer player's biped.

## What is measured

| Check | Halo 1 reference | Observation |
|---|---|---|
| Trigger and cadence | `weap` trigger array `+0x4fc` (flags, rates, acceleration and charge time, rounds per shot); XBE `0xbdd69` press-latch mask, `0xbdd14` tick-frequency float | sustained pull and separate presses (semi-auto also rapid alternating inputs); automatic shots against the source rate during spin-up and at speed; no trigger means zero shots |
| Shot count and spread | trigger `+0x6e` pellets, `+0x70` distribution angle, `+0x78..0x80` error and cone bounds, `+0x38` error acceleration time | projectiles per barrel event; applied cone, barrel fraction `+0x1c`, each launch direction; envelope, variation, fully bloomed cone |
| Ammo, reload, heat | `weap +0x4f0` magazines (capacity, reload duration, rounds per reload); trigger cost and heat per round; weapon cooling | fresh magazine, rounds after presses, first-shot heat; reload from known counts, first non-idle state to first loaded-count increase |
| Animation selection | `bipd` animation reference to `antr`: slot indices, each clip's name and frame count; a borrowed slot keeps the clip it names | the live biped's selector for stand, move, crouch, jump, aim, fire, reload, melee, throw, death: graph name, clip, index, frames (playback and blending are separate) |
| Collision and damage | the biped's `coll` and model: per node, a face of each material (edge ring, normal, region, node, material type); XBE `0x94f3f`, `0x94a37` multipliers, `0x956ab`, `0x9505c` coefficients | an assault-rifle projectile at the face centroid; victim, region, node, material; shielded and unshielded vitality loss against the source damage range, from one snapshot per trial |
| Round control | Halo 1 has no multiplayer bots: the first applied control packet of the participant in the same round | the other seat's first move or fire tick against seat zero's; an early action or missing participant fails; no fixed countdown |

The Blood Gulch shotgun has a clear press-latch bit and a fixed repeat rate,
so a held trigger expects shots spaced by it. a30 uses a live player or
actor of the source biped type, or instantiates that biped for a controlled
trial. Weapons or actors the engine refuses are reported by name. The probes
cover simulation only.

Tolerances: automatic fire and reload are measured at tick boundaries, so an
interval may land one tick either side (a semi-auto sweep presses every two
ticks: floor of the source interval to its ceiling plus one tick). First-shot
heat is sampled after the shot, so zero to one tick of cooling may have
occurred. Damage and spread compare in single precision against the disc's
bounds. Clip identity, frame counts, ammo, pellet counts, collision identity
and round ordering have no tolerance.

## Boot sweep

`scripts/h1-boot-sweep.sh` boots each installed CE level on the clang tier.
The default presets are `halo1` and `halo2` plus `halo3` when imported.
`SWEEP_SANDBOXES` selects a space-separated list.

Campaigns use `play --level halo1_<stem>`, a local player and
`game.sandbox.campaign`. Each category follows the campaign preset.
Multiplayer uses `serve` with `game.sandbox`.

Both use the existing imports. Campaigns pass per-run overrides to
`play` and use the test data root for settings and saves. Multiplayer
reads a separate settings directory.

Campaigns sample the player after another 240 ticks. A failed Pelican
landing can rewind to the opening checkpoint after gameplay begins.
An `interrupted` row means the wait timed out, the level changed,
the clock rewound or gameplay was no longer active at that sample.

On Halo and Truth and Reconciliation, `scripts/agent-drive h1-opening-contacts`
casts rays against the wreck and the landing rocks. Each must hit a
structure instance within 0.003 world units of the original surface.
On Halo, `sim.objects` also checks the three Marine bodies by the wreck.
A `contacts` failure writes the mismatch to the run's `.contacts` file.

| Column | Source |
|---|---|
| `stem` | the level's entry, `<data>/tags/halo1/levels/<stem>.toml` |
| `sandbox` | the requested preset |
| `state` | `ok` for an opening, `boot` if the requested map fails to reach gameplay at `SWEEP_TICKS` (600), `no-player` for a missing unit or position, `script` for a failed or nonempty fault check, `panic` for a logged panic |
| `ledger_loops` | `sim.ledger` `loops` |
| `arms` | `sim.arms` |
| `first_panic` | the first panic line of the game log |

```sh
H2_DISC="$PWD/disc/halo2.iso" H2_IMAGE="/path/to/prebuilt-image" \
H2_DATA="/path/to/installed-data" scripts/h1-boot-sweep.sh [stem...]
```

Any failed row returns a nonzero exit status. An opening check leaves player
movement, mission objectives and the transition to the next level untested.

## Campaign sweep

`CAMPAIGN_SET=halo1 scripts/campaign-sweep [out] [level ...]` plays each
converted level (a10 .. d40, or the stems named) on the clang module.
The sweep renders frames unpaced with audio off and god mode on.

A Clanker brain in the player's seat walks the level's route. The sweep
passes the trigger volumes from `campaign.route` to `player.bot {on, route}`
in the order the converted scripts wait for them
([agent-api-sim.md](../../extensions/agent/agent-api-sim.md#campaignroute-the-levels-waypoints)).
It shows how far a level's scripts and AI carry a player that fights and
moves on, where the boot sweep shows only that it boots.

| Column | Source |
|---|---|
| `state` | `playing` through `CAMPAIGN_SECONDS` (240); `no-player`, `exited`, `crash`, `exited-in-play`, `crash-in-play` otherwise |
| `map_ticks`, `ticks_per_s`, `last_map` | `session.status` |
| `reached`, `total`, `skipped`, `replans`, `deaths` | `player.bot`'s `route` at the end |
| `bot` | `on`, or why the brain stopped (`off`) |
| `gaps`, `first_panic` | the level's log |

`<level>.progress.tsv` samples the route every `CAMPAIGN_SAMPLE` seconds
(10); `<level>.route.json` is the route it was given.

## Tests

```sh
cargo xtask test -p agent probe
cargo xtask test -p h1-objects --lib parity
cargo xtask test -p cmd-dev parity
H1_ISO="$PWD/disc/halo1.iso" H2_DISC="$PWD/disc/halo2.iso" \
  cargo xtask test -p h1-objects --disc -E 'test(parity_disc)'
```

## What's left

| Item | State | Where |
|---|---|---|
| Pickup-prompt display | not checked; needs a HUD check | `cmd-dev/src/parity` |
| Vehicle boarding: the Ghost seat has no entry marker, so entry is the vehicle origin with H2's 60 degree and 1.25 m limits; Halo 1 boards from the side | open gap found 2026-12-05; no parity check | `probe.*`, `cmd-dev/src/parity` |
| Weapons lie detached in the world while their unit is seated | open gap found 2026-12-05; no parity check | sim unit and weapon attach |
| Vehicles (Scorpion, Ghost) draw partly depending on view angle | being fixed; a render gap, see [h1-shaders.md](../../engine/native-render/h1-shaders.md) | native render |
| Campaign levels beyond a30 | no behaviour case; only the boot sweep covers them | `scripts/h1-parity.sh` |

## Movement curves

The runner places a stationary body on a clear test surface and claims
a local player. The capture command needs the controller connection free.
Use one fresh placement per case. Begin seated with full seat power for
a drive. For a flip, stand beside the overturned vehicle within reach and
supply its salted handle. For landing and fall damage start above the
ground. Keep files local as they contain measurements from the import.

```text
h2 parity curve capture SUBJECT CASE SOCKET PROBE [VEHICLE]
H1_ISO=ISO H1_CURVE_CAPTURE=PROBE H1_CURVE_EXPECTED=EXPECTED H1_CURVE_GROUND=Z cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_curves)'
h2 parity curve check EXPECTED PROBE
```

| Subject | Cases |
|---|---|
| `warthog`, `rocket-warthog`, `ghost`, `banshee`, `scorpion`, `wraith` | `rest`, `throttle` (150 ticks), `turn25`, `turn50`, `turn100` (stick percentages), `ramp`, `coast` (120 powered and 170 neutral ticks), `slope`, `landing`, `flip` |
| `player` | `rest`, `walk`, `run`, `crouch`, `jump`, `fall-damage` |

`H1_CURVE_GROUND` is the ground height at the start X. For ramp and
slope set `H1_CURVE_GRADE` in degrees uphill along +X. Ramp also takes
the lip X (`H1_CURVE_LIP`) and flat landing Z (`H1_CURVE_LANDING`).
The oracle changes plane when the centre of mass crosses the lip.
`H1_PC_MAPS` supplies Timberland for the Rocket Warthog. The Xbox
executable supplies the routines. The other vehicles use b40, the
player a10. The oracle uses the initial pose and recorded control words.
It never corrects the prediction towards a later observed pose.

`h1_contract::physics::curve::compare` returns JSON with method
`parity.curve`. Each `ticks[]` row carries the absolute `tick` and
`expected` and `observed` samples. Both have `position` at the object
origin, `forward`, `up`, yaw `turn` in radians and 3D `speed`. Use the
basis for each ghost and the tick for both plotted lines. A difference
at any tick fails. The maximum differences allowed are 1/64 world unit
in position, one degree on either axis, 0.05 world units per second,
0.02 crouch fraction and 0.01 landing damage scale. These are engineering
limits for the host hand-off. They have no live calibration yet.
Missing ticks, changed handles or missing Halo 1 state invalidate a run.

The interpreter runs the vehicle update, with tail services and thruster
effects stubbed as in the flying tests. For the player it runs orientation,
facing, the movement block and jump. The port builds the block and handles
landing and damage requests. The damage curve therefore checks integration
only. Pad processing before the captured control words, mouse and keyboard
curves, final loss of health, a full turning circle or stop beyond the
290-tick probe limit and the Studio renderer need separate evidence.
