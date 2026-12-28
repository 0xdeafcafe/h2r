# Halo 1 and Halo 3 things on your level

Status: Partly built. Studio finds, pictures, converts, takes and places the things of all three games, and each Halo 1 vehicle has a choice of physics. A level cannot name the physics of its whole match, and no one has looked at the finished picture in the game.
Code: `crates/apps/studio/src/app/other_games.rs` (`Shelf`, `App::other_take`), `crates/tools/level-sources/src` (`Finder::things`), `crates/apps/studio/src/ui/screens/world/other_games.rs`, `crates/apps/studio/src/app/place_bring.rs`, `crates/apps/studio/src/app/place_bring/physics.rs`, `crates/apps/studio/src/api/other_games.rs`, `crates/tools/workspace/src/take.rs`, `crates/tools/workspace/src/sandbox_source/refit.rs`. Tests: `other_games_tests.rs` beside `app` and in `api/tests/`, `workspace::take`, `workspace::sandbox_vehicle_drive_tests`.
Switch: none.

A weapon, a vehicle, a character or a piece of scenery of Halo 1 or Halo 3
is placed on a level as one of Halo 2's is. It comes off the player's own
disc. The level keeps its name and where it is from, never its geometry.

```text
 your disc ─► the levels' own lists ─► the Library: name, kind, "on your disc"
                                             │ press
                                             ▼
                            its source converts, once ─► in hand ─► placed
                                                                      │ Save
                                                                      ▼
                              the package: take 'halo1_bloodgulch' (a reference)
                                                                      │ build
                                                                      ▼
                              the map on this machine, marked as built from your disc
```

## The Library

In **Pieces**, open **Library options** to choose the game under **Pieces of**. Halo 2's are the
[palettes](level-palettes.md). Halo 1's and Halo 3's are read on a thread
the first time, kept, and read again when the disc folder or a store
changes.

| A thing is | Because | A press |
|---|---|---|
| ready | the game's store holds it, and at least one level converted it cleanly | takes it in hand; a character goes into the level's package, for Squads |
| on your disc | a level's map on the disc names it and the store does not hold that level | converts that source, says how far it is, then takes it in hand |
| broken | it was converted and did not come out whole | nothing; the row says why |

- Kinds: characters, vehicles, weapons, equipment, scenery, crates,
  machines, controls, creatures and sounds (`other_games::Kind`).
- With no disc and nothing converted, the list says which folder was looked
  in and what to put there.
- A picture and a ghost need the model, so a thing on the disc has its
  kind's icon until it is converted. They are read from the converted level
  that has the most things, so few levels are opened.
- **Levels** lists the game's levels. A press opens one, converted first when
  it must be.
- A search in one game says how many the others have by that name.

## Physics

The game reads one thing for each vehicle: whether its definition has a
whole Halo 2 body (`sim_objects::steps::MovementSteps::vehicle_model`). A
Halo 1 vehicle has none as it converts, so it runs Halo 1's update on a
Halo 2 level. **Physics** gives it one.

| Choice | What the vehicle runs | What the package says |
|---|---|---|
| Halo 1's own | Halo 1's update, with its own movement record | `take: 'halo1_bloodgulch'` |
| Halo 2's | Halo 2's update: the drive of a Halo 2 vehicle, scaled to its own mass, on its own wheels and points | also `drive: 'vehi:objects\vehicles\warthog\warthog'` |

- The row is in Place for the vehicle in hand and in Properties for a
  selected one. `other_games.physics` reads and sets it.
- The Halo 2 vehicle is the one of its role in the sandboxes, else Halo 2's
  for its type (`take::halo2_physics`): a Halo 1 Warthog runs as the
  Warthog, a Banshee as the Banshee.
- A map holds one of each vehicle, so the choice is for all of that kind on
  the level. Before the first Save it is kept with the level; after, a
  change writes the package at once, as a change with its own name.
- There is no row where there is nothing to choose: a turret has no drive, a
  Halo 3 or Halo 2 vehicle runs Halo 2's update as it is, and what the open
  map holds itself is changed in its own tag.

The refit is the one a level of one game makes for another's vehicles
([cross-game-data.md](../../dev/cross-game-data.md#vehicledrive)).

## Water

Halo 3's water is a look of the [Water tool](water-and-sky.md): **Halo 3
water** in its looks. It is made in code and needs no disc.

## What stays on this machine

A package with these things in it holds names only and can be shared; a
player who gets it needs the same disc. A map built from it holds what was
converted, so it has the mark and every way out refuses it
([structure-pack.md](structure-pack.md#built-from-your-disc)).

## Not built

| Missing | What it needs |
|---|---|
| The physics of a level's whole match, kept with the level | A line in the package naming a gameplay sandbox, read where the game serves a level: `boot::store_status::serve_levels` records each level's `game::sandbox::Built`, whose `movement` starts the match's model (`game_core::loaded_map`). Play and Playtest have it for a run (`game.settings {sandbox}`), and a game type script can set it |
| The water of one Halo 3 level on another | The game reads a level's water pack by the checksum of its own BSP (`native_world_glue::halo3_water`), so another level cannot name it |
| Another game's level laid onto this one | The recipe of its structure ([shared-recipes.md](shared-recipes.md)); a press on a level opens it |
| Favourites among these things | The shelf keeps the palettes' ids only ([level-palettes.md](level-palettes.md)) |
| The words of a taken thing (`unic`) | The take names what is missing |

## Not verified

- A Halo 1 Warthog on a Halo 2 map, on either physics, driven in the game.
- What the game draws for a taken thing beside the ghost Studio shows.
