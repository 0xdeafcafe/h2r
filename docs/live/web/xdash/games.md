# The 3D dashboard's Games screen

Status: Partly built. The Games screen behind the [3D dashboard](../xdash.md)'s GAMES item; the game picker and per-list screens are not built.
Code: `web/src/xdash/games.ts`, `filesLayout.ts` (`FILES_SCENE`), `filesParts.ts`, `filesMaterials.ts`, `filesMasks.ts` (`MASKS`); the site's model `web/src/dash/gamesModel.ts`. Tests: `web/test/xdash.test.ts`.
Switch: none.

| Retail | Games screen |
|---|---|
| The disk's name, and TOTAL and FREE | GAMES, and the hours played |
| The device row | Halo 2, its pod the box art's top middle: a line of badges (open an ISO or play, the editor, the stats site), then a line of the cloud's kinds or saves, read only |
| A title | None yet: the model has no lists |
| A saved game | One of the row's things, its icon its kind's glyph (or a save's own picture) |
| The meta panel | The selection's name and lines |

## The Games screen

`games.ts`, `filesLayout.ts`, `filesParts.ts`, `filesMaterials.ts`,
`filesMasks.ts`. The
retail Memory files screen (the `theFilesMenu` level of `x_memory3.xap` and
its `Memory_Files2` scene) with a game's things in place of a disk's saved
games. Its level is the retail files level: viewpoint `fileListView`
(position (34.53, 15.29, −212.3), field of view 1.287) and a shell of scale
2.4672 at (34.56, 15.22, −214.2). The scene's content sits in an Inline,
which fades in over two seconds the first time it shows.

`filesLayout.ts` `FILES_SCENE` is the scene as the file lays it out, in world
coordinates (its Inline has no transform): the B and A pods, the arms and
wires, the header plate with its word and line, and the meta panel with four
lines about the selection.

`filesParts.ts` holds the sizes of its meshes, measured into the part kinds
of [engine.md](engine.md), "The parts" (plates, lathes, tubes, shells,
balls, rings, discs and quads).

### The grid

The grid is drawn as Theseus's reconstruction of `CSavedGameGrid` draws it
(`FILES_GRID`, `FILES_GRID_PARTS`): each piece goes to (x, y, z) in the
grid's space under a frame turned a quarter turn about −x and scaled 0.05942.
A title is its pod (with its picture, and the ring when the title itself is
selected and the list has stopped), its header bar (lit when selected), its
name (grey when selected, green otherwise, at scale 0.06442), and up to
three rows of four icons 0.227 apart.

The list runs down from the scroll:
0.0092 under the header, 0.2455 after the first row, 0.24499 after each
later one and 0.09 between titles. It stops below −1.25, and rows above 0.75
aren't drawn; a view taller than the retail one (`tall`) stretches both
limits about their middle, so the rows reach the window's edges.
Unselected titles draw at half strength, easing as the selection moves.

A title draws in `RenderLoop`'s order: its pod, picture and ring, then its
header bar and name, then its first row and that row's icons. The row
panels are plain FlatSurfacesMemory, with no fade of their own; the disc
row's panel (`firstMURow`) sits where the retail node puts it (translation
2.8, 0.1, 0.18, no scale), its left end beside the pod's ring.

The disc row's header (`MUheader`, `MUhiliteHeader`, mesh
`MEM_L2_sc_panel_header01`) has a leg that drops 3.4 units below its bar
down the pod's right side. It draws after the pod and nothing drawn later
covers it: the first row's panel steps in round it, 0.2 units clear. When
the disc row is selected, the leg shows lit as part of the bar.

A list's thing marked `newLine` starts a new icon row: `lineSlots` pads the
row before it with empty slots, which draw nothing, and the selection
steps over them (`GridSelection`'s `gap`: up and down land on the nearest
thing to the left, right stops at the row's last thing).

### The selection

`GridSelection` is the grid's selection: `selectTitle` scrolls the new title
to the top over a quarter second and lands on the remembered column (in the
first row going down, the last going up); up, down, left and right are the
retail `selectUp`, `selectDown`, `selectLeft` and `selectRight`. The scroll
eases by `(1 − t) · scroll + t · target` each frame.

When the model changes (`setModel`), the selection is found again by key
(`gridPlace`): the same title and item wherever they moved, the title alone
when its item is gone, the disc when the title is gone. It never keeps an
old index that now points at another list or thing.

The model (`GamesModel`) fills it, as the table at the top maps it. The
site's model is `web/src/dash/gamesModel.ts` (`gamesModelFrom`).

The selected title's bar is MemoryHeaderHilite while the title itself is
selected and MemoryHeader once one of its things is, and the meta panel's
lines follow the selection, as the script's `OnSelChange` sets them: with a
thing selected, the list's name, then the thing's name and its lines.

`act(input)` answers `pick` with the list's key (`disc` for the top row) and
the item's, for the caller to act on. `picture(key, texture)` sets the disc's,
a list's or a thing's picture (`list/item`), cropped to `crop` where the
model gives one; without one, its badge stands in: its word under its
kind's picture, on a lit glass.

#### The badges

A badge's picture is its kind's picture from Halo 2's own menus
(`GamesItem.art`, set from `GLYPH_ART` in `web/src/dash/gamesModel.ts`): the
line drawings the main menu map's screens show beside their lists. The
server's game art carries them, extracted from the owner's own disc by `h2
live assets extract` (`MENU_PICTURES` in `crates/apps/cmd-live/src/live_art.rs`,
the keys in [live-api-details.md](../../live-server/api/live-api-details.md#optional-game-art));
none is in the repo, and the dashboard reads them with `gameImage`.

| Badge | Kind | Picture | From the game's screen |
|---|---|---|---|
| PLAY, OPEN ISO | `disc` | `menu/profile/controller` | the profile editor's controller settings |
| H2 LIVE | `stats` | `menu/live_menu/standings` | the online menu's matchmaking ladder |
| PROFILES | `profile` | `menu/profile/appearance` | the profile editor's appearance (the helmet) |
| VARIANTS, VARIANT | `variant` | `menu/live/variants` | the online menu's game variants (the crowned skull and flags, the settings screen's Variants picture) |
| CAMPAIGN | `campaign` | `menu/difficulty/heroic` | the difficulty screen's Heroic emblem |
| SKULLS | `settings` | `menu/difficulty/legendary` | the difficulty screen's Legendary emblem (a skull) |
| SAVE | `save` | `menu/live_menu/download` | the online menu's download (an Xbox, an arrow into it) |
| EDITOR | `editor` | none: the game's menus have no editor | Lucide's glyph |

The pairing of kind and picture is by eye, from what each picture shows. A
picture is cut to its drawing (its alpha's bounds) and inked in the badge's
`BADGE_INK`, dark where the picture is dark, its alpha raised 1.8 times so
its thin lines read at the badge's size (`inked` in `games.ts`; the gain
and the lightness range are by eye). It fills 0.66 of the badge's width, its
middle at 0.4 of its height, the word below.

Without the server's art, while a picture loads (nothing drawn there yet)
and when it can't be read, the kind's glyph stands in: Studio's Lucide icons
(`LUCIDE`, the editor's subset in `web/src/dash/fonts`, loaded on first use,
every badge repainted when it arrives); stats, which the subset lacks, is
drawn. A model whose pictures change repaints its badges in place
(`setModel`).

The A and B pods have buttons of the page's over them (`pods()`, their
shells' boxes on the picture), on the main menu (A) and the Games screen
(A and B): the pointer on one holds its EggGlow at `HOVER` (0.45, this
project's own, as the retail has no pointer), and a click is that button. A
list with nothing in it shows one `emptySlot`, "None yet", that A does
nothing on.

### The files materials

The files materials (`filesMaterials.ts`) add to the table in
[engine.md](engine.md), "Materials":

| Name | Kind | Colours (RGBA) |
|---|---|---|
| FlatSurfacesMemory | falloff | 243,255,107,192 / 30,160,0,128 (also on the rows' plates) |
| MetaFlatSurfaces, SavedGameEgg, GameMenuEgg | falloff | 243,255,107,192 / 20,192,0,0 |
| MemoryHeader | falloff | 60,198,67,122 / 7,104,0,37 |
| Black80 | solid | 0,0,0,204 |
| PanelBacking_01 | backing | 4,20,0,255 under the shape's mask (`MASKS`) |
| DarkenBacking | backing | 4,50,0,255, mask factor 10, at most 0.8 |
| MemoryHeaderHilite | falloff | 199,232,0,240 / 97,114,0,130 |
| TitleIcon, SavedGameIcon | icon | the picture, mask factor 3, at most 1 |

A round mask (DarkenBacking, the icons) is `clamp((1 − d) · factor, 0,
most)`, with `d` the distance from its middle on −1..1.

PanelBacking_01 takes its shape from a mask texture on the mesh's UVs: the
material's alpha times the texture's (`materials.cpp`
`CBackingMatInfo::Setup`). The textures don't ship, so `filesMasks.ts`
`MASKS` carries each one as numbers, keyed by the mesh it lies on:

- the 50% contour, as a polygon in the mesh's own x and z;
- a feather per edge, the width over which the alpha runs from 90% to 10%
  of its peak across that edge;
- the peak.

The shader takes the least distance to an edge, in units of that edge's
feather, signs it by whether the point is inside, and puts it through a
smoothstep spanning the feather / 0.6084, so 10% to 90% falls over the
feather. `maskAlpha` is the same sum for the tests.

The header's
NamePanel_Backing (peak 255) feathers over 1.0 to 1.8 units round most of
its edge and 4.2 to 5.6 down its open end. The meta panel's
MemMetaBacking2 is flat at 238 over the panel and fades only at a notch at
its bottom right. The measurement is in
[notes/2026-11-30-games-backing-masks.md](../notes/2026-11-30-games-backing-masks.md).

The screen's data words (the TOTAL line, the meta panel's lines and the
grid's names) are Body Text nodes at `BODY_CAP` ([type.md](type.md)).

## Related

- [xdash.md](../xdash.md): the overview and the screen's limits.
- [engine.md](engine.md): levels, materials and parts.
- [dash-concepts.md](../dash-concepts.md): the dashboard as the site has it.
