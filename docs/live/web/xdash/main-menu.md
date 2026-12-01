# The 3D dashboard's main menu

Status: Built. The main menu of the [3D dashboard](../xdash.md): its orb, layout, selection and attract.
Code: `web/src/xdash/menu.ts` (`createMainMenu`), `web/src/xdash/layout.ts`, `web/src/xdash/ball.ts`. Tests: `web/test/xdash.test.ts`, `web/test/xdash-notice-place.test.ts`.
Switch: none.

| Piece | File | Retail counterpart |
|---|---|---|
| [The orb](#the-orb) | `ball.ts` | `Main_pod_backing01`, MainMenuOrb |
| [The layout](#the-layout) | `layout.ts` | the main menu's scene file |
| [The main menu](#the-main-menu) | `menu.ts` | `Update4ButtonMainMenu`, `MainMenuAttract` |
| [The server's line](#the-servers-line) | `noticePlace.ts` | none |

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
the message of the day, as the page's own HTML (`.dx-xdash-below`, also
what screen readers read). `XdashMenu.tsx` places and sizes it each frame
from the replica's boxes (`noticePlace.ts`):

- its left edge at the orb's left edge (`orb()`) [derived];
- its middle at the A pod's middle (`pods()`), left-aligned, ending 0.03
  of the picture's width before the A pod [by-eye: the owner's pick];
- never above the lowest bar's bottom (`bars()`) [derived];
- the server's line wraps in that width, never cut;
- its size follows the scene, not the window: the page's `--u` for the
  block is its value at 1288 x 725 times the orb's height on screen over
  its height there (0.40617 of 725 px) [derived], so the words keep their
  share of the menu at every window shape. The sizes at 1288 x 725 are
  the page's own [by-eye].

It is hidden while the A pod is (the camera moving).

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
