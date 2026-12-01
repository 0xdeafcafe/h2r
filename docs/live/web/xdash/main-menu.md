# The 3D dashboard's main menu

Status: Built. The main menu of the [3D dashboard](../xdash.md): its orb, layout, selection and attract.
Code: `web/src/xdash/menu.ts` (`createMainMenu`), `web/src/xdash/layout.ts`, `web/src/xdash/ball.ts`. Tests: `web/test/xdash.test.ts`, `web/test/xdashNotice.test.ts`.
Switch: none.

| Piece | File | Retail counterpart |
|---|---|---|
| [The orb](#the-orb) | `ball.ts` | `Main_pod_backing01`, MainMenuOrb |
| [The layout](#the-layout) | `layout.ts` | the main menu's scene file |
| [The main menu](#the-main-menu) | `menu.ts` | `Update4ButtonMainMenu`, `MainMenuAttract` |
| [The server's line](#the-servers-line) | `notice.ts` | none: Live Today's `Text_DATE` and `message_Text_01` |

## The orb

`ball.ts`. In the retail scene the ball is a picture on a flat disc facing
the eye (`Main_pod_backing01`, MainMenuOrb). Here the picture is painted in
the fragment shader: a glass ball lit from the lower right, its colour
stepping from yellow at the hot spot to green at the rim, a rim and a
crescent reflection, the X raised on it as two strokes whose upward edges
catch the light, and a highlight dot. The disc's alpha is the retail
radial mask, `clamp((1 − |2·uv − 1|) · 3)`.

## The layout

`layout.ts`. The main menu's scene as the retail file lays it out: each
group's name, translation, rotation (axis and angle) and scale, its
spinners (all at 0 rpm at retail), and its shapes, each a part and a
material, with the material's script name where the script swaps it
(`matDef`). The order is the file's.

## The main menu

`menu.ts`. `createMainMenu` walks the layout. A group's matrix is the
original's: translation · rotation · scale. The scale orientation and the
centre are ignored, as the engine's `CalcMatrix` ignores them. It sets the
menu up the way the retail script does for four items:

- The Launcher item (`Main_memory_ringpin_4`), the orb's cell form
  (`Main_pod_backing02`) and the cell form's arms are hidden.
- The four ring pins are at the script's four item positions.

The selection follows the script's `Update4ButtonMainMenu`:

| Item | Script index | Ring turn (rad) | Glowing pod |
|---|---|---|---|
| Memory | 0 | −0.25 | `game_select_pod_inner02` |
| Music (default) | 1 | 0 | `game_select_pod_inner` |
| Xbox Live | 2 | 0.25 | `game_select_pod_inner04` |
| Settings | 4 | 0.5 | `game_select_pod_inner05` |

The turn goes to `theMenuItems` and `Rotating_Large_X` about z, and to each
item about its own y. The selected bar takes GameHilite (GameHilite_01) and
the others FlatSurfaces2sided: the script swaps the material
(`D.xap:1370-1475`). The selected word takes HilightedType and the others
NavType. Only the selected item's pod is shown.

A move is the engine's: a transform's `SetTranslation` and `SetRotation`
run over its fade (0.25 s for the ring, the large X and the items), lerping
and slerping at a constant rate from where it is.

`attract` is the script's `MainMenuAttract`. The level starts turned
(axis (−1, −5.1, 0), π) and 400 back. The large X starts at
(−900, 500, 20), the ring at (400, 0, −180) and the orb's pod at
(−400, 13.4, −300). Over 2 s all of them move to their places.

The A/SELECT pod stays hidden and input stays closed until the level
stops. `press` lights the select pod's glow.

## The server's line

Retail's main menu has no words besides its items, SELECT and A. Ours
shows the server's name, its live games and players online, and under it
the message of the day, drawn in the scene so they scale with the menu at
every window shape (`notice.ts`, placed by `setNotice` in
`src/xdash/scene.ts`). The page keeps its own copy of the words for screen
readers (`.dx-xdash-below`); `XdashMenu.tsx` (`noticeOf`) reads them into
the scene, an `<i>` dot as "•".

The two lines are drawn as Live Today draws its date and its message
(`x_LiveToday.xap`; livetoday.xip outline 646-650, 717-721) [data]:

| Value | Line | Source |
|---|---|---|
| Body face, NavType (190, 250, 94, 178) | both | [data] the nodes' `mat`, `materials_retail.inl` |
| 0.2579 world units per node unit | server | [data] `Text_DATE`: 2.579 × 0.1 |
| 0.2748 world units per node unit | message | [data] `message_Text_01`: 2.114 × 0.13 |
| wrap at 10.5 node units, 8 lines, "…" past them | message | [data] the node's width 10.5 and height 8.5 (`MESSAGE_LINES`) |
| 0.657 between the baselines | both | [derived] `Text_DATE` y 5.501, `message_Text_01` y 4.791 + 0.025 × 2.114 |
| the sizes' share of the picture | both | [derived] `matchScale`: Live Today's depth × tan(fov/2) to the menu's, at the A pod's depth |

The block lies in the plane through the A pod facing the menu's
viewpoint, placed once the menu is at rest (`noticeAnchor`):

- its left edge at the orb's left edge (`orb()`) [derived];
- its middle at the A pod's middle [by-eye: the owner's pick of sheet-1's
  option B];
- its lines end 0.03 of the picture's width before the A pod, where the
  server's line wraps (never cut) and the message wraps if that is under
  10.5 [by-eye];
- left-aligned [by-eye: Live Today's date is end-justified];
- a block too tall for that moves down until its top is at the lowest
  bar's bottom (`noticeDrop`) [derived].

## The selection's owner

The page holds the selection as an item, not an index (`menuId`,
`src/dash/Dashboard.tsx`); the replica's highlight follows it. When the
items change (signing in swaps the four for the five), the same item stays
selected while it is there, else the section's home, else the first
(`keptItem`, `src/dash/menu.ts`). `setItems(words, others, selected)`
rebuilds the menu on that item even while a layer owns the input (Wait over
a sign-in), and each frame `XdashMenu.tsx` gives the replica the page's
pick again if it refused one (a layer up, the attract). So the highlight
and the next up or down always agree.

## Related

- [engine.md](engine.md): the materials, GameHilite and the parts the menu
  is built from.
- [type.md](type.md): the menu's words.
- [games.md](games.md): the screen behind GAMES.
