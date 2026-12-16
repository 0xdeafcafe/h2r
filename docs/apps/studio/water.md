# Water: a placement tool for any level

Status: Built (the tool, the package item, the loader and the agent methods); the live check in a running game is not run.
Code: `crates/apps/studio/src/app/water.rs` (state, edits, Undo), `crates/apps/studio/src/viewport/water_tool.rs` (the pointer, outlines, handles, the look dialog), `crates/apps/studio/src/api/water.rs` (`water.*`), `crates/apps/studio/src/play/water.rs` (the game calls), `crates/formats/level-packs/src/water_authored.rs` (the document and its loader half), `crates/tools/workspace/src/water.rs` (the builder), `crates/extensions/game-render/src/native_water_authored.rs` (the game's side). Tests: `api/tests/water_tests.rs`, `app::water::tests`, `water_authored::tests`, `game_render::native_water_authored::tests`.
Switch: none.

**Place water**, in the Environment tool's **World** section, puts a World tool in hand on any open level: a converted Halo 1 map, a retail Halo 2 map, a Halo 3 map or a block-out map. The author drags a rectangle on the ground, drags its height by a handle, picks a look, and the water is in the game's picture at once. The rule that must hold: the water is a package item the game's loader reads, so what Studio shows is what the game draws, and the package carries it.

```mermaid
flowchart LR
  P["pointer / water.* call"] --> A["app::water: edit one step"]
  A --> F["package file water/&lt;map&gt;.water.yaml (kind water)"]
  A --> R["water.reload on the game"]
  R --> L["BSP load: native_water_authored::lay"]
  F --> L
  L --> W["the level's water pack: Halo 3 pack or Halo 2 lift"]
  W --> D["native_render::water draws it"]
```

## The tool

| Gesture | Result |
|---|---|
| Environment > World > **Place water** | the World (the game's picture) comes forward and the tool is in hand; a palette named Water shows Look and Delete, and the water panel lists the level's surfaces |
| `water.tool {on: true}` | the tool is in hand (the World is not moved; `shell.panel {id: "viewport"}` does that) |
| a row of the water panel, `water.tool {select}` | picks that surface |
| Height in the water panel, `water.set {id, height}` | the picked surface's height, written when the entry is left or Enter is pressed |
| Look... in the water panel | the look dialog, as the palette's Look does |
| Remove in the water panel, `water.remove` | removes the picked surface |
| drag on the ground | a rectangle at the height of the ground where the drag began, snapped to a sixteenth of a world unit |
| drag the ring over the picked surface's centre | its height; the stem under the ring reaches down to the ground |
| Shift and the wheel over the World | the picked surface's height, an eighth of a world unit a notch |
| drag a corner square | resizes it, the opposite corner kept |
| drag the body | moves it over its plane |
| click a surface | picks it (the nearest along the pointer's ray) |
| Look in the palette, `water.tool {picker: true}` | the look dialog; a pick sets the look new water takes and the picked surface's |
| Delete, the palette's Delete, `water.remove` | removes the picked surface |
| Esc | lets go of a gesture, closes the dialog, un-picks, then puts the tool away |
| Cmd+Z, Cmd+Shift+Z | one edit back or forward while the tool is in hand |

A gesture changes the document only when it lets go, as one undo step. The outline and the handles are Studio's; the water is the game's.

The water panel (`water_tool::panel`) is a card at the World's top right, as tall as what it holds and never past the day bar; the pointer over it starts no gesture. The hint line runs along the top between the palette and the panel, so it covers neither the day bar nor the water. The panel lists the looks the dialog offers: the game's own looks first, then `plain`. `water.tool` and `water.list` answer the same state; `water.list` is the read that needs no tool in hand, and `water.tool` answers the same object so a caller that switched the tool does not need a second call.

The row is off with a reason when no level is open (`Open a level first: water is placed on it`) or the level has no name to keep its water under. Any level that is open can take water.

## Styles

To use Halo 3 water on a Halo 1 or Halo 2 map, press **Place water** in the Environment tool's **World** section and choose **Halo 3** for the desired scope. The preset generates its own wave, foam and reflection maps. It needs no donor map.

| Scope | Control | Studio API |
|---|---|---|
| A single surface | Click a surface or its row, then pick **Halo 3** under **Selected** | `water.tool {"select":"water-1","style":"halo3"}` |
| Every built-in part in the loaded area, including a lake split into many parts | **All built-in water (N) > Halo 3** | `water.tool {"built_in_style":"halo3"}` |
| Future rectangles | **New water > Halo 3**, then drag | `water.tool {"new_style":"halo3"}` |
| A single new rectangle | Set the style directly in the add call | `water.add {"rect":[0,0,8,6],"height":1.5,"style":"halo3"}` |

The choices are Original, Halo 1, Halo 2 and Halo 3. Original removes the override in this package and keeps the underlying look. A repeated choice writes nothing. Removing a placed surface removes its style.

**All built-in water** uses the surfaces listed by the game for the current area. It preserves placed surfaces and other areas and takes one undo step. **New water** is a preference for the open water document. It resets to Original on a document change. Each drag saves the new surface and its style in one undo step. An explicit `water.add` style applies to that rectangle alone.

The API also accepts `water.tool {"built_in_style":"freshwater"}` for the loaded area. This retains each part’s own ripple and reflection images. The bed stays visible in shallow water and fades into blue-green with depth. Use Original to clear the treatment.

The panel lists the package style beside each surface. A built-in row's tooltip reports the style the game last loaded, which can differ while the world reloads or when another package sets a style. Studio reads these rows from `water.state` and drops answers for other maps.

A built-in water can be picked and styled, not moved, resized or removed. One water is picked at a time (`selected` or `builtin_selected`). A click that hits no placed surface and draws none leaves its ray in `Water::pick_ray`, for the game to say which built-in water it meets.

## Looks

A look is a water look of the level, by name, or `plain`.

| Look | From | On |
|---|---|---|
| a water shader of the level | each material whose shader's template is a water one (Studio reads them from the open level's materials; the game reports its pack's looks in `water.state`, which names a Halo 3 level's) | the level's own looks come first |
| `plain` | `native_water_h2::plain_look`: a flat, clear water with no bump or reflection map | every level |

A surface whose look the loaded level lacks is left out of the load and named in `water.state`'s `skipped`; the document keeps it.

## The package item

`content::package::Kind::Water` (`kind = "water"`, client scope, changes no map): one `water/<map>.water.yaml` per map in the package edits go to (the write target, else `scratch`), scoped to the map by its `maps`.

```yaml
surfaces:
  - {id: water-1, rect: [0.0, 0.0, 8.0, 6.0], height: 1.5, look: plain}
styles:
  placed:water-1: halo3
  bsp:000000af:3: halo1
```

`rect` is `[x0, y0, x1, y1]` in world units with `x0 < x1` and `y0 < y1`, at least 0.05 a side; `height` and the corners are within 4096 world units of the origin; a document holds at most 64 surfaces with unique ids of letters, digits, `-` and `_`. `level_packs::water_authored::Doc::parse` refuses anything else by surface, and the `water` builder (`workspace::water`) runs the same check. `styles` maps `placed:<id>` or a built-in water's id (`bsp:<checksum, 8 lower-case hex>:<index>`) to `halo1`, `halo2` or `halo3`. Built-in parts also support `freshwater`. Every edit writes the file first, through `package_doc::put_item_file`; an edit that cannot be written is not made.

## In the game

The BSP load reads the package stack for its map (`water_authored::resolve_under`) and lays each surface into the level's water pack before it is bound (`game_render::native_water_authored::lay`, called from `native_world_glue`): into the Halo 3 pack read from the data root, or into the pack lifted from a Halo 2 BSP's water shaders (an empty pack when the level has none). The renderer draws them as the level's own water ([water.md](../../engine/native-render/water.md), "Placed water"). Nothing in the simulation reads them.

Each edit sets Studio's reload outbox; the pump sends `water.reload` to the paired game (`play::water`), which asks for a swap reload of the active BSP's world (`native_map_work::reload_bsp_swap`): the old world keeps drawing until the new one is ready. With no game paired nothing is sent and the game's next load reads the package. The tool's `reload` says `idle`, `sending`, `done` or `refused`, with why.

## Interfaces

| Method | Does |
|---|---|
| `water.tool {on?, picker?, look?, select?, style?, new_style?, built_in_style?}` | the tool in hand or away, the look dialog open or closed, the look new water takes, the picked water (placed or built-in), its style; answers the state |
| `water.list {}` | the placement preference, the surfaces and built-in waters with their package and last loaded styles, the picked one and its source, the looks, the package and file, the reload line |
| `water.add {rect, height, look?, id?, style?}` | places a surface; the pointer's drag is this |
| `water.set {id, rect?, height?, look?}` | moves, resizes, raises or re-looks a surface |
| `water.remove {id}` | deletes a surface |
| `water.looks {}` | the looks the level offers and the one new water takes |
| `water.apply {}` | asks the game to load the world again now |

On the game, `water.state` (read) answers the looks its level has and what the last load laid, left out and could not read; `water.reload` (act) is the swap reload ([agent-api.md](../../extensions/agent/agent-api.md), "water"). Studio's methods are in [agent-api-extensions.md](agent-api/agent-api-extensions.md).

## Rules and limits

- Water is flat and axis-aligned: a rectangle at one height. A river's run downhill or a shaped lake is several rectangles.
- It adds no collision and no swim volume: the simulation's water is the level's own (`sim-core::water`). Placed water draws, refracts and reflects; a player does not swim in it.
- The renderer lights it with the level's mean light (Halo 3) or white (Halo 2), as a surface with no lightmap page.
- Studio reads the level's own looks from its materials; a Halo 3 level's come from the game once it has loaded the BSP.

## Not verified

The look of placed water in a running game on a converted Halo 1 level, a retail Halo 2 level, a Halo 3 level and a block-out map; the reload under a drag's release on a large level.
