# Build a Custom Map from an imported level

Status: Built.
Code: `crates/apps/studio/src/api/new_map.rs` (`compose`), `crates/tools/workspace/src/level_sandbox.rs` (`build_custom_file`).
Tests: `crates/apps/studio/src/api/tests/new_map_tests.rs`, `crates/tools/workspace/src/level_sandbox_tests.rs`.
Switch: none.

Studio's `map.compose` builds an editable Custom Map over an imported level.
The source stays in the local tag store. The recipe contains edits and
tag names, so another machine needs the same level and referenced assets.

## How it works

The builder applies the scenario edits before it follows tag references.
A new palette entry brings the referenced model, its materials and its
collision into the build. The builder checks the tag memory limit and
writes a derived package with its own map name.

The header and root scenario tag share a path ending in the map name.
Live World and Play use that last part to open the map.

## Interface

`map.compose` accepts a JSON object.

| Field | Meaning |
|---|---|
| `name` | Title to display and the basis for the map's file name |
| `level` | Imported level, such as `halo1/a30` |
| `scenario` | The `block` and `set` lists of a [tag edit](../../../tools/workspace/tag-workspace.md#edits-are-data) |
| `sandbox` | Optional sandbox, defaults to the level's native one |
| `description` | Optional display text |
| `check` | With `true`, build in memory and leave the library alone |

The reply names the map, source level, sandbox, tag count, byte count,
map ID and directory. A check returns a null directory. A save creates
`maps/<name>/` with the map, manifest and initial recipe (`compose.json`).
Subsequent document edits save as package layers.

## Incursion Vale

[Vale's recipe](../../../../content/incursion/maps/vale.studio.json)
uses the Halo 1 valley, underground crossing and beam devices with
Halo 2's sandbox, Covenant watchtower and Delta temple masonry.
Four player starts face the first tower. The two campaign startup
scripts are dormant so the design can be inspected separately.

| Site | Scenario markers | Intended activity |
|---|---|---|
| Beam deck and lifepod | Flag spawn and return | Take the standard from the upper deck and carry it back to the pod |
| Underground control | Territory at the switch | Take the control platform and operate the bridge |

These markers define locations. Scoring, encounter logic and the Director
are separate from the layout. The map retains the source scenario's
device and AI data.

On a machine with the imports installed, build once from the checkout
and open the package in Studio.

```sh
h2 studio map.compose "$(cat content/incursion/maps/vale.studio.json)"
h2 studio doc.open '{"package":"incursion_vale"}'
```

## Rules and limits

An existing name, invalid edits or missing dependencies stop the build.
Use [map.fork](agent-api-extensions.md#new-maps) for a disc map.
Saving does not activate a package, start a game or check the source
campaign's scripts against the executable.
