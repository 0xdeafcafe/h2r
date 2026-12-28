# The fog document

Status: Built. Studio's [Fog tool](../../apps/studio/design/fog.md) writes, saves and opens them.
Code: `crates/formats/content/src/fog_doc.rs` (`FogDoc`, `LevelFog`), `fog_doc/level.rs` (`LevelMist`), `fog_doc/place.rs` (`Place`, `Body`), `fog_doc/hollow.rs` (`Place::filling`), `fog_doc/volumes.rs` (`Volumes`); `crates/tools/workspace/src/fog_item.rs` (the build); `crates/tools/starter-map/src/fog.rs` (a map made here); `crates/tools/scenario-core/src/scenario/fog.rs`. Tests: beside each.
Switch: none.

The air of a level and the mist over it, as a file of ours in a package. The
build writes what the game's own tags hold of it.

```text
 package                      build                            game's map
 -------                      -----                            ----------
 levels/<map>.fog.toml ──►  [air]   ──► the skies              sky  +0x48, +0x50
 (kind = "fog")             [mist]  ──► a fog and its plane    scnr +0x348, sbsp +0x64
                            [[place]] ► nothing
```

## The file

```toml
version = 1
map = "example"
scenario = 'scnr:scenarios\test\example'

[air]
shafts = true

[air.near]
colour = [0.35, 0.24, 0.22]
starts = 12.0
full = 190.0
thickest = 0.82

[mist]
height = 3.2
colour = [0.4, 0.58, 0.29]
thickest = 0.95
sight = 9.0
deep = 3.4

[mist.body]
glow = 0.6

[mist.amount]
keys = [{ at = 6.5, value = 1.0 }, { at = 11.0, value = 0.0 }]
```

| Part | Holds | Without it |
|---|---|---|
| `[air]` | `near` and `beyond`, a fog each; `takes`, how much of the light on them they give back, 0 to 1, which the build puts in their colours; `shafts`, for a volume | the level has its own. An `[air]` with neither is clear |
| `[mist]` | `height`, `colour`, `thickest`, `sight`, `amount` (0 to 1), `deep`; `hidden`; `sheets` {`like`, `amount`, `far`, `speed`}; `body` {`glow`, `takes`, `towards`, `shafts`, `patches`, `drift` (`towards`, `speed`, and `wind`, the share of the level's wind those two come from)} | none |
| `[[place]]` | mist that stands somewhere: its `shape` (rectangle, round, outline or painted), `floor`, `ceiling`, `ground`, `edge`, `soft`, `sight`, `amount`, `colour`, `body`, `brushed`, `keeps_out`, `hidden` | none; 32 at most |

Colours are 0 to 1, as a screen shows them. Lengths are in world units, kept
to a thousandth. A drift goes `towards` degrees counter-clockwise from the
world's x.

A body `takes` so much of the light that falls on it, and gives it back more
`towards` the light, 0 to 0.9. A place that `keeps_out` is no mist: the others
are not in it.

A place's `shape` is seen from above, with a turn in degrees. Its `floor` and
`ceiling` are heights of the world, or over its `ground` when it has one: a
sheet of heights over its shape (`Place::laid`). `brushed` is the brush's paint
over the shape, and `edge` is how far inside its sides it comes in.

A mist's `height`, `colour`, `sight` and `amount`, and a place's `floor`,
`ceiling`, `colour`, `sight` and `amount`, are one value for all day, or
`keys`, each `at` an hour from 0 to 24. After the last key of a day a value
goes on to the first of the next (`Keyed::at_round`). Less of an amount is mist
one sees further in.

## In the build

| Step | How |
|---|---|
| The air | goes in each of the scenario's skies that has a fog, and in every one when none has |
| The mist | a `fog ` tag beside the scenario, `…\level_mist` (`MIST_TAG`), in the scenario's list of planar fogs, and a plane at its height in each BSP |
| Clusters | each cluster in the mist or over it is told of the plane. One that has a planar fog of its own keeps it |
| The hour | the tags hold none, so mist with keys lies as it does at the hour there is most of it (`LevelMist::fullest`) |
| Built again | the tag of an earlier build is replaced, not added to. A document whose mist is gone or `hidden` leaves the tag, and no cluster names it |
| `body`, `shafts`, `[[place]]` | stay in the document, for a renderer that draws volumes (`Volumes::at`, [mist.md](../../engine/native-render/post/mist.md)) |

| Refused | What is said |
|---|---|
| a second fog document for the map | the package that has the first |
| a scenario or a drifting fog the map does not have | its name |
| a map with no sky, for an air | that there is none to give it to |
| a number out of its range | its name, its value and its ends (`LevelFog::problem`) |

A mist so low that no part of the level is in it is laid, and the build says
so.

A disc level's own sky (`skybox`, [skybox.md](../../apps/studio/design/skybox.md))
keeps the fog the level's sky tag has, so the two documents go together.

## On a map made here

```text
 sources/<map>/fog.toml ─► the mist at the hour the sky is built at ─► the built map
                       └─► Package::fog(), with every key, for a renderer
```

A map made by New map keeps its mist in `fog.toml` beside its `sky.json`
(`fog_doc::MADE_FILE`), in the same words but for `[air]`: its air is its
sky's. The build (`starter_map::fog`) lays the mist as the package item does,
at the hour the sky starts at, or at noon with no sky. It leaves out sheets,
which such a map has no drifting fog for, and says so in the map's report, as it
does when there is no mist at that hour. `fog-built.toml` is the mist it was
built with. The mist is part of what the build is known by, and of a
[shared recipe](../../apps/studio/shared-recipes.md).

## Not verified

- A map built with one, in the running game.
