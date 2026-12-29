# Checking an importer without a build of ick

Status: Built. No run over the discs is recorded.
Code: `crates/tools/xtask/src/import_check.rs` (`run`), `crates/tools/import-check` (`run`, `Faults`, `Known`). Tests: `crates/games/h1-import/tests/`, `crates/games/h3-import/tests/`.
Switch: none.

A change to an importer, or to a converter it uses, is checked with `cargo
xtask import-check` before any ick build. It builds only the importer
crates' tests and runs them over every map of the discs in `disc/`.

The tests hold the converters, the tag store and the build of a level under a
sandbox. The game, Halo 2 Live, the network and the GPU are not in them: the
importers take the crate `workspace` without its feature `game`, which every
other program has. A package item that only the game's code can build (a
screen, a skin, a settings page, a menu link, a hopper image) is refused by
name there, and the level's build stops. The command asks `cargo tree` before
it builds, and stops if ick, `h2`, `game-core` or a Live crate is back.

```bash
cargo xtask import-check                                  # everything
cargo xtask import-check --game halo3 --parts             # the converters, nothing written
cargo xtask import-check --parts --part structure --map guardian
cargo xtask import-check --whole --map 010_jungle         # one map imported and read back
```

It exits 0 when every test passed, 1 when one failed or a disc is missing
and 2 when it could not run.

## The layers

| Layer | What runs | Writes |
|---|---|---|
| Unit tests (`cargo xtask test -p h3-convert -p h3-import`) | rules on made-up data | nothing |
| Parts (`crates/games/<game>-import/tests/parts/`) | one part of the converters over a whole map, one test for each part and map | nothing |
| Whole (`crates/games/<game>-import/tests/whole/`) | the import of one map as `h2 import` runs it, read back | a temporary store |
| ick | the level seen and played | the owner's data |

The parts of Halo 3:

| Part | What is converted |
|---|---|
| `structure` | every BSP with its collision, instances and navigation, the slots of a mission's zones, their light, the water surfaces, the scenario over them |
| `materials` | every shader and decal, the global materials sheet |
| `lightmaps` | every BSP's light bundle and texture pack |
| `bitmaps`, `sounds`, `models`, `animation` | every tag of the kind, whatever names it |
| `plants` | every plant set as a Halo 2 one, every structure's plants in its decorator cache or geometry |
| `objects` | scenery, machines, controls, crates, creatures, skies, sound and effect scenery, effects |
| `water`, `scripts` | water looks, volumes and ripples; the scenario's scripts |
| `maps` | that every map of the discs has a test |

Weapons, vehicles, characters, the HUD and the strings are written over Halo 2 tags from the store: the whole imports check them.

No part knows how long a level's map is: that takes a store, so only a whole
import checks it. Run `--whole --map <level>` after a change that adds to what
a level holds.

The parts of Halo 1 are `level` (the structures, lightmaps, scenario and
scripts of every map) and `maps`. Its single assets are walked over every map
by the disc tests of `h1-map`, `h1-assets`, `h1-objects`, `h1-convert` and
`h1-campaign`, which this command does not run; the whole import names every
asset that fails.

A test names every fault of its map. Halo 1's `level`
names one: its converter stops at the first. A count that Halo 2's format cannot
hold is a fault with both numbers (`cluster 7: materials: 300, and the most
is 256`).

## A whole import

Each level is imported by itself, so its faults are its own:

1. A temporary store links to the extracted Halo 2 and holds nothing of the
   game being imported. The owner's store is only read.
2. The level is imported. Every error the store lists is a fault, those of
   the characters Halo 3's missions share among them.
3. It is read back: the level's entry, every tag it reaches, its structures
   with their lightmaps and shaders, and Halo 3's texture packs, water packs
   and light bundles, each read whole.
4. Its map is laid out under each sandbox the store offers, as the build the
   game loads does (`workspace::level_sandbox::size::measure`). One longer than
   the engine takes is a fault with both sizes and the kinds of tag that take
   the most, and so is one with too much tag memory.
5. A second import must convert nothing and leave the store as it was.

A film level of Halo 3 is imported after `010_jungle`, whose Chief and
player globals it uses. The part `kept` breaks the file of one loose map
(`chillout` of Halo 3, `timberland` of Halo PC) and imports it again: the
level must stay as it was.

Each whole import is a process of its own and at most 6 run at once. `--jobs
3` halves the memory and disk they take.

## Known faults

`crates/games/<game>-import/tests/known.toml` lists the faults that stand,
each with its part, its maps and a reason. A fault that is not listed fails,
and so does a listed one that is gone. `*` in `fault` stands for any text.
After a run `target/import-check/new-faults.toml` holds the new ones as
entries, their reasons empty; the list refuses an entry with no reason.

## What it reads

| Variable | Unset |
|---|---|
| `H1_ISO` | `disc/halo1.iso` |
| `H1PC`, `H1PCCE` | `disc/h1pc`, `disc/h1pcce`: Halo PC's maps and the community's |
| `H2_DISC` | `disc/halo2.iso`, for the script tables of Halo 1's campaign |
| `H3_ISO` | `disc/halo3.iso` |
| `H3X` | `disc/h3x`, the map packs' loose maps |
| `H2_TAGS` | the game's own tag store, with Halo 2 extracted; it is only read |

`disc/` is the main checkout's, which its worktrees share. A disc that is
missing is named and the run fails.

Tests print into `target/import-check/<game>.<layer>.log`. Temporary stores
are made in `$TMPDIR/h2-import-check-<pid>` and removed at the end; a run
that was stopped has its own removed by the next one.

## Code

| Piece | Where |
|---|---|
| The command | `crates/tools/xtask/src/import_check.rs` |
| Faults, known faults, reports, temporary stores | `crates/tools/import-check` |
| The tests | `crates/games/h1-import/tests/`, `crates/games/h3-import/tests/` |

A new part is a module of `tests/parts/` that names its check with
`every_map!`; a new map is one line of that macro
(`tests/common/maps.rs`).
