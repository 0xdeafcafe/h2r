# The fog document

Status: Built. Studio's [Fog tool](../../apps/studio/design/fog.md) writes, saves and opens them.
Code: `crates/formats/content/src/fog_doc.rs` (`FogDoc`, `LevelFog`), `fog_doc/place.rs` (`Place`, `Body`), `fog_doc/volumes.rs` (`Volumes`); `crates/tools/workspace/src/fog_item.rs` (the build); `crates/tools/scenario-core/src/scenario/fog.rs`. Tests: beside each.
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
```

| Part | Holds | Without it |
|---|---|---|
| `[air]` | `near` and `beyond`, a fog each; `shafts`, for a volume | the level has its own. An `[air]` with neither is clear |
| `[mist]` | `height`, `colour`, `thickest`, `sight`, `deep`; `sheets` {`like`, `amount`, `far`, `speed`}; `body` {`glow`, `shafts`, `patches`, `drift`} | none |
| `[[place]]` | mist that stands somewhere: its `shape` (rectangle, round, outline or painted), `floor`, `ceiling`, `ground`, `edge`, `soft`, `sight`, `amount`, `colour`, `body`, `brushed`. Numbers of it can have keys by the hour | none; 32 at most |

Colours are 0 to 1, as a screen shows them. Lengths are in world units, kept
to a thousandth. A drift goes `towards` degrees counter-clockwise from the
world's x.

## In the build

| Step | How |
|---|---|
| The air | goes in each of the scenario's skies that has a fog, and in every one when none has |
| The mist | a `fog ` tag beside the scenario, `…\level_mist` (`MIST_TAG`), in the scenario's list of planar fogs, and a plane at its height in each BSP |
| Clusters | each cluster in the mist or over it is told of the plane. One that has a planar fog of its own keeps it |
| Built again | the tag of an earlier build is replaced, not added to |
| `body`, `shafts`, `[[place]]` | stay in the document, for a renderer that draws volumes (`Volumes::at`) |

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

## Not verified

- A map built with one, in the running game.
