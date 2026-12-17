# The editor's agent API: methods

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

The method reference: every namespace, its params and what it answers, for tags, scenarios, sounds, shaders, curves and placements. The index is [agent-api.md](agent-api.md).

## Methods

`h2 studio methods` is the full list with shapes and an example per
method. A shape is a JSON object whose keys are the params (a trailing
`?` marks an optional one) and whose values name their type; a call with
a param the shape does not name, or without a required one, is refused
before anything runs (`INVALID_PARAMS`). Indices are 0-based throughout
(placements, playlists 0..15, entries).

| Area | Methods |
|---|---|
| [Editor and World](agent-api-methods-editor.md) | Sessions, workspaces, documents, scenarios, viewport and game pairing |
| [Tags](agent-api-methods-tags.md) | Tag fields, editing, search and converted maps |
| [Scripts and game types](agent-api-methods-scripts.md) | Scenario scripts, recordings, rules and playlists |
| [Assets and media](agent-api-methods-assets.md) | Models, animation, geometry, sounds, shaders, effects, curves, UI and HUD |

## Where the owner looks

[Where the owner looks](agent-api-methods-editor.md#where-the-owner-looks).

## Finding content by name

[Finding content by name](agent-api-methods-tags.md#finding-content-by-name).

## Taking from a converted map

[Taking from a converted map](agent-api-methods-tags.md#taking-from-a-converted-map).
