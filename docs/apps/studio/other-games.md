# Halo 1 and Halo 3 things on your level

Status: Partly built. Studio finds, pictures, converts, takes and places the things of all three games, and every one moves by the match's one physics. A level cannot name the physics of its match, and no one has looked at the finished picture in the game.
Code: `crates/apps/studio/src/app/other_games.rs` (`Shelf`, `App::other_take`), `crates/tools/level-sources/src` (`Finder::things`), `crates/apps/studio/src/ui/screens/world/other_games.rs`, `crates/apps/studio/src/app/place_bring.rs`, `crates/apps/studio/src/api/other_games.rs`, `crates/tools/workspace/src/take.rs`, `crates/tools/workspace/src/sandbox_source/refit.rs`. Tests: `other_games_tests.rs` beside `app` and in `api/tests/`, `workspace::take`, `workspace::sandbox_vehicle_drive_tests`.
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

A thing has no physics of its own to choose. One game's physics moves
everything in a match: players, AI, vehicles, grenades and loose objects
([physics.md](../../games/h1/physics.md#one-physics-for-the-match)). A Halo 1
Warthog on a Halo 2 level drives as Halo 2's does, and as Halo 1's does in a
match on Halo 1's physics, with the players and everything else.

| Where the Physics row is | What it sets |
|---|---|
| [Play setup](playtest.md#play-setup) | this run: Halo 1, Halo 2, Halo 3 or the level's own. `game.settings {physics}` |
| the sandbox design's mixer | the design's match, one value for campaign and multiplayer. The `physics` row of `sandbox.design` |
| the game's Sandbox pages | the player's own matches (`game.sandbox.physics`) |

- A Halo 1 vehicle is given a Halo 2 drive as it is taken, scaled to its own
  mass, on its own wheels and points. The Halo 2 vehicle it is fitted from is
  the one of its role in the sandboxes, else Halo 2's for its type
  (`sandbox_source::refit::Refit`). A sandbox on Halo 1's physics gives it
  Halo 1's movement record.
- A vehicle Halo 2 has none of the type of, a dropship, is refused by name.
- Halo 3's physics is Halo 3's own movement; its vehicles drive as Halo 2's for
  now, apart from the Hornet and the Chopper. The row's help says so.
- A package with a `drive:` line on a take is refused: `drive` is an unknown
  key, and the error names it.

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
| The physics of a level's match, kept with the level | A line in the package naming it, read where the game serves a level: `boot::store_status::serve_levels` records each level's `game::sandbox::Built`, whose `movement` is the match's physics (`game_core::loaded_map`) |
| A game type script that sets the physics | A capability that calls `sim_objects::movement::rules_override`, which changes everything at once and has no caller |
| The water of one Halo 3 level on another | The game reads a level's water pack by the checksum of its own BSP (`level_imported::Structure::water`), so another level cannot name it |
| Another game's level laid onto this one | The recipe of its structure ([shared-recipes.md](shared-recipes.md)); a press on a level opens it |
| Favourites among these things | The shelf keeps the palettes' ids only ([level-palettes.md](level-palettes.md)) |
| The words of a taken thing (`unic`) | The take names what is missing |

## Not verified

- A Halo 1 Warthog on a Halo 2 map, on either physics, driven in the game.
- The Physics row in Play setup and in the mixer.
- What the game draws for a taken thing beside the ghost Studio shows.
