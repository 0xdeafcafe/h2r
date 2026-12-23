# Superbounce's Pogo Stick

Status: Partly built. The Elite has no pose set of its own.
Code: `crates/tools/content-kit` (the kit and the map rewrite),
`crates/extensions/game-core/src/pogo_loadout.rs` (the secondary weapon),
`pogo.rs` (the rider), `pogo_ride.rs`, `pogo_camera.rs`, `pogo_pose.rs`,
`pogo_pose_glue.rs`, `pogo_sound.rs`, `pogo_agent.rs`, `pogo_mode.rs` (the
features). Tests: `crates/tools/content-kit/src/tests.rs` and
`inject_tests.rs`, `pogo_tests.rs`, `pogo_pose_tests.rs`, and the `tests`
module of each other file.
Switch: the `pogo` and `pogo-view` features (on), listed in
[switches.md](../../runtime/switches.md).

A Superbounce player spawns with the magnum and a Pogo Stick as the
secondary weapon. The stick is a real weapon of our own in the map, in
one of three looks a script option picks, and it does nothing as a
weapon. Held, it puts the camera behind the player; on the ground it is
tucked under the arm, and in the air the player rides it, with a trick
selected by its battery on each confirmed launch.

The one rule: the stick changes the game only
through the weapon a spawn is given. The pose, the camera, the tricks and
the sounds are drawn over the game and never reach the simulation, the
netcode or a film.

## How it works

### The kit

`content/pogo/` is the `pogo` package (`package.toml`, baked into `h2`). It
holds each look as a parametric model source (`models/<look>.yaml`:
lathes, sweeps and boxes on two nodes) and a painted 512x256 atlas
(`models/<look>.png`), all original
([content/pogo/README.md](../../../content/pogo/README.md)).
The looks are `unsc` (a stamped olive field spring with a coil and a
chromed piston), `covenant` (a curved shell over a plasma column) and
`forerunner` (a six-sided alloy strut over a core of light and rings).
All three share one rig (`content_kit::RIG`): the grips, the foot pegs, the
foot and the piston's travel are in the same places, so a rider is posed
the same on each.

The package's `model` item per look and its `tag` item for the weapon build
a look into the tags a map carries it as (`workspace::PackageRewrite`,
below); `crates/tools/content-kit` holds the builder's code
(`kit::install_model`) and embeds the same sources for `inject::add_pogo`,
which the package's build is tested against. `content_kit::source::Files`
gives the package's files built in (`source::BAKED`) or read from a folder
such as the checkout's `content/pogo`; a project build's `pogo` kit
(`workspace::pogo_kit::PogoKit`, [tag-workspace.md](../../tools/workspace/tag-workspace.md),
"Kits are build steps") reads either:

| Tag | From |
|---|---|
| `bitm` | the atlas, as a compressed mip chain (`texture::bitmap`) |
| `shad` | written from a shader template's definition the map has, with the atlas as its base map (`h1_convert::shad::Library`, `kit::LAYOUTS`); no retail shader is copied |
| `mode` | the mesh (`mesh.rs`) through `h1_assets::models::mode::convert_model`: two nodes, `frame` and `piston`, and the five markers |
| `hlmt` | `h1_objects::rebuild::model`, with one of the map's global materials |
| `weap` | the `tag` item `tags/pogo_<look>.weap.yaml`: the definition's defaults with the model, an empty HUD, the weapon class and type, and the first-person block `borrow`ed from the map's own weapon of that class (`workspace`'s `tagitem`; `kit::weapon` is the same record in code) |

The three looks share one physics model and one empty weapon HUD
(`kit::install_shared_at`, added by the first `model` item). They also
share one `pgcm` chase camera (`tags/camera.pgcm.yaml`). Together the
three looks and shared items add 18 tags to a map.

The shared HUD identifies the stick in the local view record.
The game draws the map’s standard energy HUD for that slot.

The stick has no triggers, barrels, magazines, melee damage or zoom.
It is held as a weapon class both player animation graphs already have an
`idle` for, because a unit refuses a weapon whose class its graph lacks
([objects.md](../../games/h1/objects/objects.md)): the magnum's, `pistol` and `hp`
(`hold.class` in `content/pogo/kit.yaml`), named in each weapon's tag file. The package's
build does not read the player graphs; `inject::add_pogo` does
(`kit::player_class`), and the ignored disc test
`every_multiplayer_map_holds_the_class` says whether every map has the
magnum's class.

Held, the game reads a weapon's first-person block (its arms and weapon
model and their graph) by player character, for its first-person camera
and draw. The stick's block is a copy of the map's own weapon of the same
class (the tag file's `borrow`: the weapon of that class and type, else
the first of the class; `kit::first_person` is the same choice in code),
so the references are to tags the map already has and the stick is held
in that weapon's first-person view. A map with no weapon of the class is
refused by name, as one with no room is.

### The map rewrite

For ordinary play the stick reaches a map through the game's package rewrite,
`workspace::PackageRewrite` (`crates/apps/boot/src/packages.rs`, the last
rewrite in boot's chain), applying the `pogo` package's items to each
multiplayer map (`maps = "multiplayer"`, by the map's header) as
`workspace::build_map` does for `h2 package build`. The same map and
package give the same bytes on every machine, and the bytes equal
`inject::add_pogo`'s less the version string (`pogo_tests.rs` in
`crates/tools/workspace`).

- **Studio.** For `game.start {"script":"superbounce"}` and a fresh
  Superbounce playtest simulation, `write_launch_copy` in
  `crates/apps/studio/src/play/launch.rs` checks whether the launch
  script requires `hud.superbounce`. It applies only the baked
  `workspace::pogo_kit::PogoKit` package to the edited copy, including
  unsaved changes, and preserves the flag areas. A copy with all three
  looks stays byte-identical. If the kit cannot be installed, Studio
  reports the map and reason and stops the launch. The source stays
  untouched. Studio marks the finished copy exact so the game observes
  its tags without applying any more per-map packages.
- **Cache.** `<data>/packages/cache/<map sha>-<key>.splice` with a `.json`
  receipt ([studio-redesign.md](../../apps/studio/studio-redesign.md), "How the
  game consumes packages"). The key covers the package's id, so a changed
  source, atlas or tag file builds anew.
- **Refusal.** A map with no room, with no shader template the model can
  be written on, or with no weapon of the class to borrow from is served
  as it is and named once on stderr (`packages: <map> is served without its
  packages: <why>`). A map that already holds the stick's tags is left
  alone.
- **Off.** The package's `features = ["pogo"]` follows the `pogo`
  feature. With it off, the game's rewrite omits the package.
- **Placed.** The `PackageRewrite` hands each map it is asked for, as the
  game is given it, to `content_kit::served::publish`, which reads the three
  `weap` datums from the map and records them in `content_kit::placed`,
  under the map file's stem and the name in its header. A map without all
  three (not multiplayer, refused, off) has none, and then nothing below
  happens on it.
- **The kit's version.** `kit_version` in `content/pogo/kit.yaml` is 2
  and is the version of `inject::add_pogo`'s output, which interns
  `pogo_kit_v<n>` in the map it builds (Studio's `model.*` with `pogo:
  true` uses it). The package's build interns no string; a changed
  package is a changed `PackageId`.

### The loadout

The Superbounce script (`content/modes/rules/superbounce.rules`)
declares two options after the HUD's: `pogo` (a bool, on) and
`pogo_style` (`unsc`, `covenant` or `forerunner`; default `unsc`). Its
`secondary_weapon` stays `none`.

The spawn's weapon pass maps the variant's primary and secondary weapon
bytes to tags through one routine (`points::STARTING_WEAPON_PICK`), and a
byte can only name a slot of the multiplayer globals' list. The hook on
that routine (`pogo_loadout::install_hooks`) answers its calls for the
secondary, told apart by return address
(`pogo_loadout::SECONDARY_RETURNS`), with the stick's tag when the game's
script is Superbounce's, `pogo` is on and the map has the kit
(`pogo_loadout::secondary`). The pass then makes the object and adds it
to the unit as it does any weapon. Whatever the secondary byte says, the
stick takes the slot.

The pick is the simulation's, so it is read from guest memory (the
variant's extension block and the script's option bits, which a guest
takes from its host) and from the map's bytes, and from nothing else
(`pogo_loadout::decide`). The routine has no player argument: every spawn
of a game gets the same look.

### Phases and tricks

`pogo::Rider` is one player's state, stepped once a tick; `pogo::Riders`
keeps one per slot. `superbounce_mode::on_tick` steps them
(`pogo_ride::on_tick`) after the medal chain, with the players the chain
read and the awards it filed on the tick, plus one read more of each
player: the weapon held, and which of the map's sticks it is
(`pogo_loadout::held_style`). It runs for all sixteen players on every
machine, so everyone sees everyone's tricks.

| Phase | When | Next |
|---|---|---|
| `carried` | on the ground | `mount` after `AIR_TICKS` (3) ticks airborne in a row |
| `mount` | getting on, over `MOUNT_TICKS` (6) | `ride`; a touchdown or a set-down as below |
| `ride` | in the air, knees tucked | `compress` on a touchdown (`superbounce_charge::touchdown`); `dismount` when set down with no fall |
| `compress` | the piston in, the verdict not in yet | `spring` on the chain's bounce; after `VERDICT_TICKS` (4) with none, `dismount` on the ground or `ride` still in the air |
| `spring` | the piston out over `SPRING_TICKS` (3), the flare fading, the rider stretching out of it | `ride` |
| `dismount` | getting off, over `DISMOUNT_TICKS` (8) | `carried`; `mount` on a takeoff |

A player who puts the stick away, or dies, has no rider. The chain files
a bounce when its launch window closes, three ticks after the touchdown,
which is why the piston waits in.

The stick uses the map’s weapon panel, battery meter and
backpack widget. Halo 2 supplies the finite-energy sword layout.
Converted HUDs use the map’s energy weapon definitions when available
(`game-core/src/hud.rs`).

The stick hides the borrowed crosshair. With the approach guide on,
`sbr.focus` below the grenade row points to the nearest crouch spot, prompts
when to release crouch and walk out, then shows the run-up, chosen seam
or jump timing. The arrow follows the player’s aim.

In flight with alignment on, the arrow shows the correction from the
predicted landing. `On seam` means inside the catch. `Edge` alone gives
the distance to a floor edge without promising a bounce. The cue clears
for launches and tricks. Stowing the stick restores the held weapon’s
crosshair.

The Pogo silhouette comes from the UNSC stick mesh. All three styles
share the same grips, pegs and foot. The weapon glyph tool bakes
`content/pogo/hud-mask.txt` via the workspace example `pogo_icon`.
The [native overlay](../../engine/native-render/ui/native-hud-overlay.md)
substitutes the symbol only for the stick.

The battery has nine charge levels above empty. Each confirmed bounce
adds one level before selecting the trick (`pogo::trick_for`). A Monster
adds two and plays its own Front Flip.

The meter shows the fraction of the nine levels earned. One level reads
11 on the Halo 2 HUD.

The battery carries across separate runs, even
when the medal chain ends. Putting the stick away or replacing the rider
or stick clears it. A preview, ordinary jump or miss earns nothing.

A full battery stays lit through a Flair and empties at touchdown, before
the next launch. The lower-left charge ring tracks the current prime
independently. The battery changes presentation only.

| Charge level | Trick |
|---|---|
| 1 | No-Hander |
| 2 | Can-Can |
| 3 | Bar Spin |
| 4 | Superman |
| 5 | Backflip |
| 6 | Double Backflip |
| 7 | Heel Clicker |
| 8 | 360 |
| 9 | Flair (a backflip with a 360 spin) |
| Monster, any charge | Front Flip |

It is timed from the vertical speed (`pogo::trick_progress`): half way at
the apex, taking `TRICK_SHARE` (0.75) of the hang time up to the trick's
longest (`Trick::longest`, 1.2 to 2.0 s, since a high bounce hangs for
seconds). A flight under `MIN_HANG` (0.9 s) gets the tuck alone. There
are no points and no button for a trick.

The rider eases into the trick, holds the pose around the peak and
eases back into the landing stance.

### Impact and lean

On a confirmed launch, `pogo_impact.rs` supplies the contact under the
rider at touchdown and the posed piston at render time. The native
particle stage (`game-render/src/native_particle_systems/pogo.rs`) uses
the equipped stick’s style for the contact flash and trailing particles.
The floor stays fixed while the foot rises. The native picture feed and
Studio see the effect with the rendered world.

The rider's `Sample` carries two more numbers, both from the tick reads,
so they are the same on every machine.

- **`squash`**, the landing in the body. A touchdown's fall speed gives its
  strength (`pogo::impact_of`: `SOFT_IMPACT` at `TOUCHDOWN_VZ`, 1 at
  `HARD_VZ`), and the rider crouches to it while the piston waits. The
  bounce throws the rider into a stretch of that strength, or of
  `pogo::chain_snap` when the chain's count asks more, which rings out
  over `REBOUND`. With no bounce the rider stands back up as they get off.
- **`lean`**, the flight. It follows the vertical speed (full at
  `LEAN_VZ`, `LEAN_STEP` a tick at most): nose forward on the way up, the
  foot reaching forward on the way down, upright before it takes weight.

### The camera

With a local stick and clearance behind the rider, the game uses a
chase camera (`pogo_camera.rs`): the player's own first-person camera,
read from the view the game built, moved back along the aim by `boom`
and up by `rise`. The renderer gets a private copy of the
view (`spectator_view::draw_chase_view`). It keeps the player and HUD,
including the bounce readout and medals.

The native pose gather (`native_first_person::frame_prepare`) clears the
first-person owner and model count for this view. This leaves the rider
and attached stick visible in the world and hides the first-person arms.
The director stays in first person, so aiming, bots and netcode are unchanged. Putting the stick away restores the first-person
view on the next frame.

Tune the map’s `pgcm` in Studio or set individual fields under `fields`
in `content/pogo/tags/camera.pgcm.yaml`. The package puts the tag at
`objects\weapons\multiplayer\pogo\camera` unless one already exists.
A map without a valid camera starts with the defaults in `defs/pgcm.txt`.

The camera reads one set of settings per frame and applies it to the
last rider sample from `pogo_ride::on_tick`. A valid edit or undo takes
effect even when the simulation is paused.

| Field | Default | Effect |
|---|---|---|
| `boom` | 1.85 | Resting distance behind the eye in world units |
| `rise` | 0.13 | Height above the boom in world units |
| `ease_out` | 1.6 | Boom fractions recovered per second after a wall |
| `pull` | 0.45 | Extra fraction of boom length for flips, spins and Superman |
| `small_pull` | 0.4 | Multiplier on that pull for other tricks |
| `reach_rate` | 1.2 | Boom fractions per second entering or leaving a trick |
| `dip` | 0.09 | Maximum landing drop in world units, limited by height over the eye |
| `dip_recover` | 0.3 | World units recovered per second after landing |

The camera turns a full 360° around the rider over each trick, returning
behind them for landing. Trick progress sets the angle in both gameplay
and Studio previews. A paused tick holds the angle. The camera checks
wall clearance on each frame and lifts near obstructions.

The private view looks
0.24 units below the eye for a level aim, tilting down by at most 15°
when a wall shortens the boom. The tilt fades near vertical aim.
The player's actual aim and lens stay unchanged.

While the chase camera draws, the first-person arms and weapon are left
out. The pose gate reports `third_person`. The hook on
`points::FIRST_PERSON_RENDER` skips the draw. When the game's view does not read as a camera (no finite
position and aim, or no lens), the camera is placed from the body's eye
and aim of the last tick instead (`pogo_camera::body_eye`) and the frame
is counted in `pogo.state` (`camera.fallback_frames`), so a degenerate
first-person view is never what is drawn.

Each frame `pogo_camera::resolve` uses the player’s current eye, aim
and lens. The scan supplies structure and placed-instance collision
as soon as the grid is built, while it still ranks bounce spots.
`pogo_camera_collision.rs` checks the camera centre, the near-plane
corners and edges, and the path from the last view during interpolation.
The probes extend past both ends to catch contact at the lens.

The boom retracts immediately and eases out at `ease_out` per second.
If there is too little room, or the scan has no collision yet, the game
keeps its player view. The chase camera also yields in split screen and
under another host camera (Forge’s monitor, Theater, the agent’s spawn
view).

### The pose

`pogo_pose::pose` is a pure function from a biped's skeleton, its world
node rows, the stick's two rows and a rider's `Sample` to posed rows for
both. On foot, the carrying arm tucks the shaft under the shoulder.
The carry solver uses the right-hand knuckles to place the palm on the
grip and bends the finger bones around it where the skeleton has them.

The legs, torso and free arm keep the game's running animation.
The mount blends from this carry into the riding pose.

While mounted,

- the body frame is the biped's root row, upright, at its yaw;
- the stick stands under the rider on the body's centre line, its
  handlebar across the body;
- the pelvis sits over the pegs, and the spine, neck and head take keyed
  rotations over the rest pose;
- `squash` drops the pelvis toward the stick by up to `SQUASH_DROP` and
  hunches the back, or lifts it by up to `STRETCH_RISE` and arches it,
  with the feet and hands where they were;
- `lean` pitches the rider and the stick together about the pelvis, by up
  to `LEAN_PITCH`;
- each leg and each arm is a two-bone solve, so the feet are on the pegs
  and the hands on the grips whatever the skeleton's proportions;
- `compress` slides the piston into the frame by up to `RIG.travel`: the
  foot stays on the ground and the frame and the rider come down;
- `mounted` blends every row between the game's and the mounted one, so
  mounting and dismounting are transitions;
- a trick is drawn over the mounted pose by its progress, eased in and
  out so it leaves from and returns to the mounted pose. The flips turn
  the rider and the stick together about the pelvis by whole turns, and
  the 360 and the Flair about the upright through it.

The numbers (heights, lean angles, the hands-off and feet-off targets)
and the bone names with their aliases are in `content/pogo/data/poses.yaml`,
hand-keyed; those of the squash, the lean and the Heel Clicker are
constants in `pogo_pose.rs`. A biped's bone names are read from the map file once per map
and model, off the game thread (`pogo_skeleton.rs`); a skeleton missing a
bone the pose needs is left in the game's pose, and the reason is logged
once.

The renderer takes a private copy of the object bodies in `one_frame.rs`.
`pogo_pose_glue.rs` poses the rider and stick in that copy before native
scene extraction. Every view shares the pose. Simulation rows stay untouched.

### Sounds

`pogo_sound.rs` plays three clips of our own (`content/pogo/sounds/compress.wav`,
`spring.wav`, `settle.wav`, synthesised by `content-gen pogo-sounds`) as 2D
host buffers through the mixer, as the medals' announcer lines are: the
piston going in on a touchdown, springing out on a bounce, and easing out
when no bounce comes. They play for the local players only, up to three
at once.

- **Level.** A host buffer is mixed at its own volume alone: none of the
  sound class gain, mix-bin volumes and headroom the game's voices pass
  through. The clips peak at `PEAK` (0.7 of full scale, the script's), so
  each plays at `level_mb`: the spring -12 dB, the compress -14 dB and the
  settle -20 dB, all under the game's weapons.
- **Once.** A cue started less than `RETRIGGER_TICKS` (3) ago is dropped,
  so two local players landing on one tick give one clank.

## Interfaces

- **`h2 pogo kit MAP [--out FILE]`** builds one map's kit and prints the
  cost and the placed tags; **`h2 pogo models [--out DIR]`** writes the
  three meshes as OBJ files, with no disc (`crates/apps/cli/src/pogo_cmd.rs`).
- **`pogo.state`** and **`pogo.test`** on the agent API
  ([agent-api.md](../../extensions/agent/agent-api-world.md#pogo-superbounces-pogo-stick)):
  the options, the map's weapon tags, every rider's battery, phase and trick and
  the camera; and a trick shown on the local player's stick.
- **Guest boundary.** One hook changes the simulation:
  `points::STARTING_WEAPON_PICK` (the feature `pogo`). The feature
  `pogo-view` selects the camera and poses the riders through
  `hooks::render_rows`. Its first-person render hook suppresses the arms
  under the chase camera.
- **From the superbounce mode.** `superbounce_mode::on_tick` calls
  `pogo_ride::on_tick`, `pogo_sound::play` and `pogo_camera::on_tick`;
  its resets call `pogo_ride::reset`. With the `superbounce` feature off
  the stick is still given and carried, with no pose, camera or sound.

## Rules and limits

- **Every machine or none.** The rewritten map and the loadout hook are
  the simulation's. A machine running `-pogo` in a game whose host gives
  sticks does not hold the weapon's tag. Nothing checks this at join
  time.
- **A film** made with the stick plays back only with the `pogo` feature
  on and the same kit version: the stick's tag is in the rewritten map.
- **One look a game**, the script's; not per player, species or team.
- **Split screen** has no chase camera; the pose is still drawn.
- **Not in a snapshot.** After a state load or a Theater seek a rider
  starts from the next tick: a trick in flight is dropped.
- **The Elite** is posed with the Spartan's keys through the bone
  aliases; a skeleton they do not fit stays in the game's carry pose.
- **Camera clearance** uses the scan’s static collision. Moving objects
  and geometry without collision are outside that scan.

## Evidence

The image reads behind the loadout, and the code reads behind the camera
route and the row override, are in
[notes/2026-11-23-pogo-static-reads.md](notes/2026-11-23-pogo-static-reads.md).

- **Test.** The rider: `pogo_tests.rs` (the phases on lists of ticks, the
  trick of each charge level, the apex timing, the short bounce, the squash by
  fall speed and its rebound, the lean).
- **Test.** The pose: `pogo_pose_tests.rs` (feet on pegs and hands on
  grips, bone lengths kept, the piston's travel, each trick leaving from
  and returning to the mounted pose, the flips and spins rigid, the
  contacts through a squash and a stretch).
- **Test.** Native frame isolation and rejection of invalid objects in
  `pogo_pose_glue.rs`.
- **Test.** The sounds: the `tests` module of `pogo_sound.rs` (each
  clip's peak, the level each plays at, a cue sounding once in three
  ticks, the oldest voice giving way).
- **Test.** The kit: `content-kit`'s `tests.rs` (the rig's markers, the
  triangle budget, outward normals, the tags read back, the first-person
  block copied from the class's weapon and the refusal without one) and
  `inject_tests.rs` (the references resolve, the same bytes twice, the
  refusal). The package: `pogo_tests.rs` in `crates/tools/workspace`
  (on `content_kit::fixture`'s map the package builds the tags and the
  bytes `kit::install_all` builds; the weapon borrows the pistol's
  first-person block; the rewrite serves it, says which weapons it holds
  and leaves a map that has the stick alone; the `sound` and `model`
  builders' refusals).
- **Test.** The loadout's decision: the `tests` module of
  `pogo_loadout.rs`; the script's options: `superbounce_scores_bounces_only_by_their_chain`
  in `crates/formats/rules/tests/engines.rs`.
- **Test.** The camera: the `tests` module of `pogo_camera.rs` (the
  record matches a host camera's for the pose, the body's eye when the
  view is not a camera, the first-person draw left out only under the
  chase camera, the trick’s reach and the landing’s knock). Collision
  tests cover tight walls, the near plane at ceilings and ledges, and
  the interpolated path between two clear orbit positions.
- **V**, not yet run: `every_multiplayer_map_holds_the_class` (with the
  first-person graphs' idle) and
  `every_multiplayer_map_has_the_room` in `content-kit` (`#[ignore]`, read
  `$H2_DISC`).

## Not verified

- Peers accept each other’s rewritten maps.
- With `-pogo-view`, the borrowed first-person block shows the class
  weapon’s arms when the player switches to the stick.
- The hook fires on both secondary calls in the recompiled image.
- A guest and a film's playback make the same pick as the host.
- The stick dropped on death, and picked up.
- The carry pose with the chosen weapon class, and the stick's lighting.
- Reticle alignment with the aim at all chase distances.
- The real Spartan's and Elite's bone names resolve through the aliases.
- The riding pose on every biped and stick style.
  The squash, lean, pull-back and knock amounts are untuned, and the
  change between a landing's crouch and the bounce's stretch is one tick.
- The posed body is not culled by its bounding sphere, and nothing in
  render setup poses the body again after the hook.
- The sounds' level against the game's weapons and footsteps, by ear.
- Every multiplayer map has the tag memory and the shader template.

## Related

- [superbounce.md](superbounce.md): the game type, the medals that
  charge the stick, and the script's options.
- [rules-engine.md](../../formats/rules/rules-engine.md): how the host reads a script's
  options.
- [game-options.md](../../extensions/game/game-options.md): the starting weapon bytes.
- [forge-design.md](../../extensions/forge/forge-design.md): the host camera.
- [notes/2026-11-23-pogo-static-reads.md](notes/2026-11-23-pogo-static-reads.md).
