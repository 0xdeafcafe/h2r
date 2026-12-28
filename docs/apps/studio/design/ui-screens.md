# The Screens view

Status: Built.
Code: `crates/apps/studio/src/ui/screens/menus/shelf.rs` (`Shelf`), `crates/apps/studio/src/ui/screens/menus/pictures.rs` (the small pictures), `crates/apps/studio/src/ui/screens/menus/tree.rs` (the list), `crates/apps/studio/src/ui/screens/menus/about.rs` (Properties), `crates/apps/studio/src/app/menus/seen.rs` (`App::menus_seen`, the large one), `crates/apps/studio/src/app/ui_screens.rs` (the state), `crates/apps/studio/src/app/ui_screens/gallery.rs` (the pictures' drawing).
Switch: none.

For Settings, the preview fills the two rows from the disc's player profile
and game variant strings. Text blocks with flag 3 set use font 1, the scale
from the shared interface settings and no shadow. The scale applies to
glyphs, advances and line fitting while the text box keeps its original size.

```text
 [Flow|Screens|Design] | New | Open | Main menu
+-------------------+  +------------------------------------------+  +----------------------+
| [Find a screen  ] |  | [16:9 720p v] [1 player v] [German v]    |  | [ Open ]             |
| v Main menu    38 |  |                          | Main menu 38  |  | v Screen             |
|   | Main menu     |  |                          | [pic]  Main    |  |   Tag     main_menu  |
|   | Settings      |  |      the one picked,     | [pic]  Start   |  |   Met     Main menu  |
|   | Credits       |  |      at that size and    | [pic]  Settings|  |   Pieces  14         |
| > Lobby        24 |  |      in those words      | [pic]  Credits |  | v States           3 |
| > Campaign     17 |  |                          |                |  | v Checks           2 |
| > Forge        12 |  |                          | Show all 38    |  | v 3D scene           |
| > HUD             |  +------------------------------------------+  | v Pictures it draws  |
+-------------------+  | Animation | Strings                      |  +----------------------+
                       +------------------------------------------+
```

The view of [Menus and HUD](hud-ui.md) that shows a screen as a player sees it. The
large picture follows the [preview bar](hud-ui.md#the-preview-bar) and moves with
the [timeline](hud-ui.md#moments). Fit keeps a 640 × 480 menu at its own size
when there is room. The bar names the place and screen. The other screens in
that place stand in a thumbnail strip to its right, or in a row below it
in a narrow window. A short strip uses named rows when there is too little
height for a thumbnail. The strip names the group and gives its count. What the
pictures are drawn with is in [editor.md](../editor.md#ui-screens).

| Part | Does |
|---|---|
| The large picture | A double press or **Return** opens it in Design, in the state it is picked in. Its right edge drags to another width |
| A thumbnail | A press shows it large, a double press opens it. Its menu has **Open** and **Copy its name** |
| Previous and Next, Page Up and Page Down | Step through the group without opening Design |
| **Show all** | Expands the thumbnail strip to scroll through the whole group. **Show fewer** returns to the screens around the one picked |
| **Find a screen or a HUD** | Keeps those with these words in their name, in every place |
| A mark on a row | It has changes that are not saved |

The thumbnails are drawn a few at a time, those in view first. **Drawing preview…**
holds a thumbnail's place while it is being drawn. With HUD picked and none of
its own to show, every HUD stands as a picture to open.

## Properties

| Part | Has |
|---|---|
| Screen, HUD | Its tag and the level it is read from, or its file and whether that was changed outside Studio; where a player meets it; how many pieces it has. Of a HUD, who it is drawn for |
| States, Samples | The states of one of ours; what the lists of one of the game's are filled with. A press shows it like that |
| Checks | What is wrong with it. A press opens it with the piece picked |
| 3D scene | On a screen of the main menu: its level behind it, where the camera is on its flight, and which characters stand there ([main-menu.md](../main-menu.md#the-3d-scene)) |
| Pictures it draws | The bitmaps it draws, each once. A press opens one. Its row menu has **Make a new one based on this...** and **Update this one...**, which open the [Make page](../asset-makers.md#the-make-page) at the image the screen uses |
| Export | Its picture, its pieces as JSON and a sheet of every screen, into a folder outside any Git checkout |

## The bar

| Tool | Does | Off when |
|---|---|---|
| New screen tag | Adds a screen to the main menu, in a package ([new-asset.md](../new-asset.md)) | |
| Open | Opens the one picked | None is |
| Main menu | Picks the first screen the game shows | No disc is open |

At the foot, **1 file changed** picks the first one that is not saved, **3 strings
not saved** lists them, and **Can't be saved** says why Save is off.

## In the browser

| Part | There |
|---|---|
| Open | As here. One of the game's needs its map to be the one that is open |
| New screen tag | Copies the game's screen that is picked to a name of its own, in the package saves go to ([New from this](../../../tools/workspace/tag-workspace.md#new-from-this-and-bring-into)). Its map is the one that is open. [Building the package](../../studio-web/web-editor.md#a-package-built) puts it in that map |
| 3D scene | Says why it is not drawn |
| Export | Downloads the picture, the pieces as JSON, and the file of a screen of ours that is changed |
| Make | Its menu says that picture sources need the desktop app |
| The game's screens | Need a map of the disc open. They say while they are read |

## With nothing to show

| When | The page |
|---|---|
| No disc is open | The list says so, and has ours |
| Nothing has the words searched for | Says so, with **Clear the search** |
| A HUD draws nothing | It is not opened on an empty picture: it says so, with **Show the other HUDs** |
