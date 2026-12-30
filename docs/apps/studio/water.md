# Water: a placement tool for any level

Status: Built (the tool, the package item, the loader and the agent methods); the live check in a running game is not run.
Code: `crates/apps/studio/src/app/water.rs` (state, edits, Undo), `crates/apps/studio/src/app/water/own.rs` (the level's own water, read from its tags or an imported level's packs), `crates/apps/studio/src/viewport/water_tool.rs` (the pointer, outlines, handles), `crates/apps/studio/src/ui/screens/world/water.rs` (the options and the pane), `crates/apps/studio/src/api/water.rs` (`water.*`), `crates/apps/studio/src/play/water.rs` (the game calls), `crates/formats/level-packs/src/water_authored.rs` (the document and its loader half), `crates/tools/workspace/src/water.rs` (the builder), `crates/extensions/game-render/src/native_water_authored.rs` (the game's side). `crates/apps/studio/src/viewport/water_picture.rs` makes it pools for the browser's picture. Tests: `api/tests/water_tests.rs`, `app::water::tests`, `water_authored::tests`, `game_render::native_water_authored::tests`.
Switch: none.

**Water**, in the World's strip, is in hand on any open level: a converted Halo 1 map, a retail Halo 2 map, a Halo 3 map or a block-out map. `water.add` places a rectangle, the author drags its height by a handle and picks a look, and the water is in the game's picture at once. What the pointer draws with the same tool is the level's own water ([water-and-sky.md](water-and-sky.md#the-water-tool)), which a map made here carries in its build. The rule that must hold: the water is a package item the game's loader reads, so what Studio shows is what the game draws, and the package carries it.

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
| **Water** in the strip, or Level > **Water** | the tool is in hand, its options are in the bar over the picture and the **Water** pane is in front at the right |
| `water.tool {on: true}` | the tool is in hand (the World is not moved; `shell.panel {id: "viewport"}` does that) |
| `water.add` | places a surface and picks it |
| a row of **In this level** in the pane, `water.tool {select}` | picks that surface |
| Height in the pane, `water.set {id, height}` | the picked surface's height, written when the entry is left or Enter is pressed |
| Look in the pane | the look of the picked surface |
| drag the ring over the picked surface's centre | its height; the stem under the ring reaches down to the ground |
| Shift and the wheel over the World | the picked surface's height, an eighth of a world unit a notch |
| drag a corner square | resizes it, the opposite corner kept |
| drag the body | moves it over its plane |
| click a surface | picks it (the nearest along the pointer's ray) |
| `water.tool {picker: true}` | the pane opens its list of looks |
| Delete, **Remove** in the pane or the bar, `water.remove` | removes the picked surface |
| Esc | lets go of a gesture, un-picks, then puts the tool away |
| Cmd+Z, Cmd+Shift+Z | one edit back or forward while the tool is in hand |

A gesture changes the document only when it lets go, as one undo step. The outline and the handles are Studio's; the water is the game's.

The pane has the picked water over the list of them all. Nothing of the tool stands over the picture but its outlines and handles. Its looks are the level's own first, then `plain`. The level's own water is listed when the level opens (`App::water_keep_up`), whatever tool is in hand and with no game running ([The level's own water](#the-levels-own-water)), so the Level pane's Water row has its count. `water.tool` and `water.list` answer the same state; `water.list` is the read that needs no tool in hand, and `water.tool` answers the same object so a caller that switched the tool does not need a second call.

The tool is off with a reason when no level is open (`Open a level first: water is placed on it`) or the level has no name to keep its water under. Any level that is open can take water.

## Styles

To use Halo 3 water on a Halo 1 or Halo 2 map, take **Water** and choose **Halo 3** for the desired scope. It has the settings of Last Resort's water. Its waves, foam and reflection come from the Halo 3 levels you imported; with none, Studio makes stand-ins and the level's gaps say which ([water.md](../../engine/native-render/water.md#halo-3s-water-elsewhere)).

| Scope | Control | Studio API |
|---|---|---|
| A single surface | Click a surface or its row, then pick **Halo 3** at **Water of** | `water.tool {"select":"water-1","style":"halo3"}` |
| Every built-in part that is listed, including a lake split into many parts | **The level's own > Halo 3** in the bar | `water.tool {"built_in_style":"halo3"}` |
| Rectangles placed after it | **Water of** in the bar | `water.tool {"new_style":"halo3"}` |
| A single new rectangle | Set the style directly in the add call | `water.add {"rect":[0,0,8,6],"height":1.5,"style":"halo3"}` |

The choices are Original, Halo 1, Halo 2 and Halo 3. A new rectangle has the Halo picked last, on any level; with none picked it has Halo 3's, or Halo 1's on a level from Halo 1. The list marks that one **(default)**. A repeated choice writes nothing. Removing a placed surface removes its style.

Halo 3's water is a choice of the map ([water.md](../../engine/native-render/water.md#presets)): it is saved with it and drawn under every lighting, and no setting of the game picks it. The level's own water has the same four choices, and reads **Original** until somebody picks. **Original** draws it as it was made. A pick of it is saved too, so that it goes over a style from another package.

**The level's own** uses the surfaces that are listed: the whole level's, or those of the area a running game is in. It preserves placed surfaces and what is not listed, and takes one undo step. `new_style` holds for the open level; another level goes back to what **Water of** remembers. Each `water.add` saves the new surface and its style in one undo step. An explicit `water.add` style applies to that rectangle alone.

The API also accepts `water.tool {"built_in_style":"freshwater"}` for what is listed. This retains each part’s own ripple and reflection images. The bed stays visible in shallow water and fades into blue-green with depth. Use `original` to clear the treatment.

The pane has each surface's package style. With a game running, a water of the level's own says the style the game last loaded, which can differ while the world reloads or when another package sets a style.

## The shore

Water drawn as Halo 3's meets its bank as Halo 3's own levels have it: waves calm in the shallows, foam along the beach, and clear at the edge ([water.md](../../engine/native-render/water.md#the-shore)). The pane has four rows for the picked water, off with the reason where it is not Halo 3's:

| Row | Does |
|---|---|
| **Shore** | **From the ground** (measured there), **As made** or **None**. Water a Halo 3 level came with has the last two: its shore is painted |
| **Foam at edges** | how much lies along the shore. For a measured one |
| **Foam reaches** | how far out it lies. For a measured one |
| **Clear to** | how far down one sees into it |

With **All water in this level** ticked a change is for every placed and built-in Halo 3 water, in one undo step. Lakes, sheets and streams made here have the same rows on their look ([water-and-sky.md](water-and-sky.md#looks)).

`water.tool {"select":"water-1","shore":{"kind":"measured","foam":0.5,"clear":3}}` does the same, and `level_shore` in place of `shore` for all of it. `water.list` answers each water's `shore`, with `off` for why it has none.

On an original Xbox there is none: the original has only the water that is part of a level's own surfaces ([xbox-export.md](xbox-export.md)).

## The level's own water

Water the level came with can be picked and styled, not moved, resized or removed. One water is picked at a time (`selected` or `builtin_selected`).

| | No game | A running game |
|---|---|---|
| Listed from | the level's tags, every structure (`scenario_core::water::Body`). A Halo 3 level's structure, known by its tag's name, has none: its import puts the water in a pack in the data folder (`level_packs::imported_structure`), and writes no water pack where there is no water | `water.state`: the structure the game is in. Answers for other maps are dropped |
| A click that hits no placed surface | meets the nearest body that the level does not hide (`LevelWater::hit`) | goes to the game as a ray (`Water::pick_ray`) |
| Its style shows | in the World, drawn by the level view ([level-view.md](level-view.md#the-levels-own-water)) | in the game too, once it has loaded the world again |

Both name a water `bsp:<structure checksum>:<index>`, eight hexadecimal digits and its place among the structure's see-through water parts, or `sea` for its open sea, so a style set with no game is the one the game reads. When the game goes, the list is the tags' again and the pick stays.

**Open sea** in the list is the water round the level, out to the horizon, with the foam along its beach. A click on it picks it wherever nothing solid is over it, and it takes a style and a shore as a pool does ([The open sea](../../engine/native-render/water.md#the-open-sea)). A level of many structures has one for each that has open water.

`water.list` answers `loaded_style` as null for what no game has listed. The row **Water** and the pane say why a list is short: the tags do not read, or the packs of a Halo 3 level are not in the data folder. A style chosen for a Halo 3 level's own water shows in the game; the level view draws that water as it was made and says so.

## Looks

A look is a water look of the level, by name, or `plain`.

| Look | From | On |
|---|---|---|
| a water shader of the level | each material whose shader's template is a water one (Studio reads them from the open level's materials; the game reports its pack's looks in `water.state`, which names a Halo 3 level's) | the level's own looks come first |
| `plain` | `level_water::h2::plain_look`: a flat, clear water with no bump or reflection map | every level |

A surface whose look the loaded level lacks is left out of the load and named in `water.state`'s `skipped`; the document keeps it.

## The package item

`content::package::Kind::Water` (`kind = "water"`, client scope, changes no map): one `water/<map>.water.yaml` per map in the package edits go to (the write target, else `scratch`), scoped to the map by its `maps`.

```yaml
surfaces:
  - {id: water-1, rect: [0.0, 0.0, 8.0, 6.0], height: 1.5, look: plain}
styles:
  placed:water-1: halo3
  bsp:000000af:3: halo1
shores:
  placed:water-1: {kind: measured, foam: 0.5, reach: 1.5, clear: 3.0}
```

`rect` is `[x0, y0, x1, y1]` in world units with `x0 < x1` and `y0 < y1`, at least 0.05 a side; `height` and the corners are within 4096 world units of the origin; a document holds at most 64 surfaces with unique ids of letters, digits, `-` and `_`. `level_packs::water_authored::Doc::parse` refuses anything else by surface, and the `water` builder (`workspace::water`) runs the same check. `styles` maps `placed:<id>` or a built-in water's id (`bsp:<checksum, 8 lower-case hex>:<index>`) to `halo1`, `halo2` or `halo3`. Built-in parts also support `freshwater`. Every edit writes the file first, through `package_doc::put_item_file`; an edit that cannot be written is not made.

## In the game

The BSP load reads the package stack for its map (`water_authored::resolve_under`) and lays each surface into the level's water pack before it is bound (`game_render::native_water_authored::lay`, called from `native_world_glue`): into the Halo 3 pack read from the data root, or into the pack lifted from a Halo 2 BSP's water shaders (an empty pack when the level has none). The renderer draws them as the level's own water ([water.md](../../engine/native-render/water.md), "Placed water"). Nothing in the simulation reads them.

Each edit sets Studio's reload outbox; the pump sends `water.reload` to the paired game (`play::water`), which asks for a swap reload of the active BSP's world (`native_map_work::reload_bsp_swap`): the old world keeps drawing until the new one is ready. With no game paired nothing is sent and the game's next load reads the package. The tool's `reload` says `idle`, `sending`, `done` or `refused`, with why.

## Interfaces

| Method | Does |
|---|---|
| `water.tool {on?, picker?, look?, select?, style?, new_style?, built_in_style?, shore?, level_shore?}` | the tool in hand or away, the list of looks opened, the look new water takes, the picked water (placed or built-in), its style and its shore; answers the state |
| `water.list {}` | the placement preference, the surfaces and built-in waters with their package and last loaded styles, the picked one and its source, the looks, the package and file, the reload line |
| `water.add {rect, height, look?, id?, style?}` | places a surface |
| `water.set {id, rect?, height?, look?}` | moves, resizes, raises or re-looks a surface |
| `water.remove {id}` | deletes a surface |
| `water.looks {}` | the looks the level offers and the one new water takes |
| `water.apply {}` | asks the game to load the world again now |

On the game, `water.state` (read) answers the looks its level has and what the last load laid, left out and could not read; `water.reload` (act) is the swap reload ([agent-api.md](../../extensions/agent/agent-api.md), "water"). Studio's methods are in [agent-api-extensions.md](agent-api/agent-api-extensions.md).

## Rules and limits

- Water is flat and axis-aligned: a rectangle at one height. A river's run downhill or a shaped lake is several rectangles.
- It adds no collision and no swim volume: the simulation's water is the level's own (`sim-core::water`). Placed water draws, refracts and reflects; a player does not swim in it.
- The renderer lights it with the level's mean light (Halo 3) or white (Halo 2), as a surface with no lightmap page.
- Open water, the sea drawn round the camera, is not in the list, with a game or without.
- Studio reads the level's own looks from its materials; a Halo 3 level's come from the game once it has loaded the BSP.

## Not verified

The look of placed water in a running game on a converted Halo 1 level, a retail Halo 2 level, a Halo 3 level and a block-out map; the reload under a drag's release on a large level. The list, the click and the styles of a level's own water with no game, on a retail level.
