# UI screens

Status: Built. In the browser a screen's pieces are not moved ([In the browser](#in-the-browser)).
Code: `crates/apps/studio/src/ui/screens/ui_screens/mod.rs` (`UiScreens`), `crates/apps/studio/src/ui/screens/ui_screens/grid.rs` (the pictures), `crates/apps/studio/src/ui/screens/ui_screens/list.rs` (the list), `crates/apps/studio/src/ui/screens/ui_screens/about.rs` (Properties), `crates/apps/studio/src/ui/screens/ui_screens/play.rs` (how one moves), `crates/apps/studio/src/app/ui_screens.rs` (the state), `crates/apps/studio/src/app/ui_screens/gallery.rs` (the pictures' drawing).
Switch: none.

```text
 New | Open Main menu | Every state                      [Small|Large]  [ Find a screen    ]
+-------------------+  +------------------------------------------+  +----------------------+
| v Ours        142 |  | v Forge                                4 |  | +------------------+ |
|   > Design     12 |  | +--------+ +--------+ +--------+         |  | |                  | |
|   v Forge       4 |  | |        | |        | |        |         |  | |   the picture    | |
|     | menu        |  | |        | |        | |        |         |  | |                  | |
|     | objects   * |  | +--------+ +--------+ +--------+         |  | +------------------+ |
|   account         |  |  menu       objects !2  rules            |  | > Opening|Closing  1x|
| v The game's  208 |  | v Skulls                               2 |  | [ Open ] [ Export ] |
|   > game_shell    |  | +--------+ +--------+                    |  | v Screen             |
|                   |  | |        | |        |                    |  | v States           3 |
+-------------------+  +------------------------------------------+  | v Checks           2 |
                                                                     +----------------------+
 Press Return or double click to open objects                1 screen changed
```

Every menu there is, as a picture: the ones h2recomp adds, and the ones on the
disc. **Tag > UI screens** opens it. Opening one shows it on the
[HUD and menu screen](hud-ui.md) in the same tab, which moves and changes its
pieces. A press on the tab, or on a folder, comes back to all of them. The tab
is called **UI screens** until one is open in it.

What the pictures are drawn with is in [editor.md](../editor.md#ui-screens).

## The list

| Row | A press |
|---|---|
| **Ours**, **The game's**, a folder | Shows everything in it. The arrow folds it |
| A screen | Picks it. A double press opens it |
| A mark on a row | It has changes that are not saved |

Ours are in folders by the start of their names, the game's by their tags' path
([editor.md](../editor.md#ui-screens)). Picking a screen anywhere opens its
folder here and goes to it.

## The pictures

One a screen, as it stands when it opens, under a band for each folder. They are
drawn a few at a time, those in view first.

| Part | Does |
|---|---|
| A picture | A press picks it, a double press or **Return** opens it in the state it is picked in. Its menu has **Open** and **Copy its name** |
| A number by its name | What the checks found on it. The tooltip says what. The game's screens are not checked |
| **Every state** | One picture for each state of a screen of ours |
| **Small**, **Large** | How wide they are |
| **Find a screen** | Keeps those with these words in their name or folder, in the list as well |

## Properties

| Part | Has |
|---|---|
| The picture | The screen with its edits. A press opens it |
| Play | A screen of ours opening or closing: play, hold, again and again, how fast, and its **Moment** to go through by hand. Another pick is at rest |
| Export | Its picture, its pieces as JSON and a sheet of every screen, into a folder outside any Git checkout |
| Screen | Ours: its title, its rows and its file, and whether that was changed outside Studio. The game's: its tag and the level it is read from |
| States, Samples | The states of one of ours; what the lists of one of the game's are filled with. A press shows it like that |
| Checks | What is wrong with a screen of ours. A press opens it with the piece picked |
| 3D scene | On a screen of the main menu: its level behind it, where the camera is on its flight, and which characters stand there ([main-menu.md](../main-menu.md#the-3d-scene)) |
| Pictures it draws | The bitmaps it draws, each once. A press opens one. **Add one like it** adds an image of the same size and format to that bitmap, and goes to make it |

## The bar

| Tool | Does | Off when |
|---|---|---|
| New screen tag | Adds a screen to the main menu, in a package ([new-asset.md](../new-asset.md)) | |
| Open | Opens the one picked | None is |
| Main menu | Picks the first screen the game shows | No disc is open |
| Every state | As above | The game's screens are shown |

At the foot, **1 screen changed** picks the first one that is not saved, and
**Can't be saved** says why Save is off.

## In the browser

**Tools > UI Screens** opens it ([web-editor.md](../../studio-web/web-editor.md#ui-screens)). It is this page, with these differences:

| Part | There |
|---|---|
| Open | On the [HUD page](hud-ui.md), as here. One of the game's needs its map to be the one that is open |
| New screen tag | Copies the game's screen that is picked to a name of its own, in the package saves go to ([New from this](../../../tools/workspace/tag-workspace.md#new-from-this-and-bring-into)). Its map is the one that is open. [Building the package](../../studio-web/web-editor.md#a-package-built) puts it in that map |
| 3D scene | Says why it is not drawn |
| Export | Downloads the picture, the pieces as JSON, and the file of a screen of ours that is changed |
| Add one like it | Not there |
| The game's screens | Need a map of the disc open. They say while they are read |

## With nothing to show

| When | The page |
|---|---|
| No disc is open | The game's folder says so, with **Show ours** |
| Nothing has the words searched for | Says so. When the other half has some it offers them, else **Clear the search** |
| The folder is empty | Says so, with **Show all of ours** |
