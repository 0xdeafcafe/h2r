# A level's picture

Status: Built, not yet looked at. The picture, the name and the description
the game lists a level by, set in the World beside the game's own screens.
Code: `crates/apps/studio/src/app/map_picture.rs` (`MapPicture`), `crates/apps/studio/src/ui/screens/world/level_picture.rs` (`LevelPicture`), `crates/apps/studio/src/viewport/framing.rs` (`Framing`), `crates/apps/studio/src/api/level_picture.rs`, `crates/formats/content/src/map_list/picture.rs`, `crates/extensions/game-core/src/ui_kit/preview/level_preview.rs`.
Tests: `crates/apps/studio/src/app/map_picture_tests.rs`, `crates/apps/studio/src/api/tests/level_picture_tests.rs`, `crates/apps/studio/src/ui/screens/world/tests.rs`, and those in the files above.
Switch: none.

```text
+-- World ------------------------------------------+  +-- Picture --------- [x] -+
|###################################################|  | v Picture               |
|##########+-------------------------+##############|  | [Use this view] [From a]|
|##########|                         |##############|  | [Put it back]  [The dis]|
|##########|      what is kept       |##############|  | i The disc's own ...    |
|##########|                         |##############|  | v In the game           |
|##########|                         |##############|  | [4:3][Wide]             |
|##########+-------------------------+##############|  | +---------------------+ |
|###################################################|  | | Select Map          | |
|###################################################|  | +---------------------+ |
+---------------------------------------------------+  | | the lobby           | |
 Drag the frame to move it, a corner or the wheel to   | +---------------------+ |
 size it. Enter sets the picture, Escape puts the      | v Name and description  |
 frame away.                                           +-------------------------+
```

## The way in

**Level picture** (⌥⌘I) in the Level menu and the command pane, **Use it as the
level's picture** in the World's View menu, a press on the picture in Properties
with nothing selected, and **The open level's picture** in the menu of a
package's picture. Each brings the World in front with the frame up and the
Picture pane beside it.

## The frame

It has the shape of the game's picture, 220 by 207, whatever the shape of the
view. What is outside it is dark. While it is up the World shows the level
alone: no names, handles, layers or selection, and none of the marks Studio
has the running game draw. The light and the time of day stay as they are.
Thirds divide the crop for composition. **Guides** in the Camera bar or in
**Lens** switches them on and off. A chip above
the frame gives the size of the picture. Both are drawn over the view, outside
the image used for the picture. The chip at the foot of the view names the
camera that is looked through and says what Esc leaves. Starting from a level
camera keeps the camera controls at hand. Its lens affects only the view.

| Gesture | Does |
|---|---|
| Drag inside it | Moves it. It stops at the sides of the view |
| Drag a corner | Sizes it, and the corner across from it stays |
| Wheel over it | Sizes it around the pointer |
| Arrows, with Shift | Moves it a little, or ten times that |
| The camera's own drags and keys | Move the camera, as with any tool |
| Hover | The edge and the corner under the pointer light up |
| Enter | Sets the picture, and the frame goes |
| Escape | Puts the frame away. The pane stays |

The picture is the World's newest frame: the running game's, else Studio's own
renderer's. With neither, the level is drawn once at 1920 by 1080 for it. The
game's frame is taken once the frame has been up for 0.4 seconds, when its
marks have left.

## The pane

| Part | Does |
|---|---|
| Use this view, Frame the view | Sets it from what is in the frame. With the frame away, brings it back |
| From a file | The middle of a PNG or JPEG, cut to the shape |
| Put it back | The picture the level had before it was first changed here |
| The disc's own, No picture | Drops the edit of a level of the disc, or the picture of a package |
| 4:3, Wide | The shape of the window the screens below are drawn for |
| The list, the lobby | The game's screens with the level on them. Rest on one to see it large |
| Name | F2 edits the name field, Return keeps it, and Escape puts it back. A blank name or one longer than 31 characters stays in the field with the reason beside it |
| Description | Written when the field is left. Escape puts it back. Words longer than the list's 127 characters stay in the field with the reason under it |
| x | Puts the pane and the frame away |

Every change is one step of the [map's Undo](../click-to-edit.md#undo-save-and-live-apply).

## In the game

The two screens are the game's own, drawn off the open disc by the
[UI builder's renderer](../../../extensions/game/ui-builder.md#the-offline-render-path)
(`Disc::render_level`): Select Map, or Select Level for a level of the campaign,
and the lobby. They follow the frame a few times a second while the view moves,
and the words as they are typed. A level of the disc is among the disc's
levels, one Studio made is under **Custom Maps** with the others, and any other
package's is under **Mods**.

The lines under Select Map's description that name the game types a map
supports are not drawn. The loading screen has one picture for all levels, so
none is shown.

## What the game reads

| | Size | Form |
|---|---|---|
| A slot of the main menu's lists | 220 by 207 | `A8R8G8B8`, one level, no mips. The middle is see-through (`0xbf`), a corner is cut and the edge has the colour of the disc's others |
| The same on a large window | 880 by 828 | A package's picture only, which the game brings down itself ([maps-new-maps.md](../../../formats/content/maps-new-maps.md#the-records-fields)) |
| A package's file, and Live's | Any | PNG or JPEG of at most 512 KB |

A picture is brought down by averaging every pixel it covers, so it stays sharp
and does not shimmer at 220 by 207. No screen draws it smaller, so nothing has
mips.

| The level | Where it is kept |
|---|---|
| In a package of its own | `picture.png`, or `picture.jpg` when that is over 512 KB, at up to 880 by 828, and `[package]` `image`, `name` and `description` of `manifest.toml`. It is written at once, without a save |
| Of the disc | The package edits go to: `sources/level-pictures/<level>.png` at 220 by 207, put in the main menu's bitmap by a patch, and a patch of the two texts in its globals |

Studio's level cards show it: a package's at once, and a disc level's edit while
that level is open. A map shared to Live takes its package's picture with it
(`live_maps`).

## When there is none

| State | It says |
|---|---|
| No level is open | Open a level first |
| A converted level that is not saved | Save the level first: its picture goes in its package |
| The lists do not have the level | Save it in a package of its own and that has a picture |
| The disc has one picture for two levels | Save the level in a package of its own. Its words can be changed |
| The game is being played | Stop playing first |
| No disc image is open | The screens come from your Halo 2 disc. The picture can still be set |
| The file is no picture | It is not a PNG or JPEG Studio can read. Nothing changes |

## In the browser

The World's View menu opens the Picture pane. **Frame the view** puts up the same frame and **Use this view** takes it from the browser's World renderer. It uses an asynchronous WebGPU readback. The pane shows the kept picture and draws the flat menu previews from the disc where the screen renderer is available. The [browser editor guide](../../studio-web/web-editor.md#the-levels-picture) describes the available views and package requirements.

## Calls

`level.picture.get`, `.frame`, `.set`, `.words` and `.render`
([agent-api-extensions.md](../agent-api/agent-api-extensions.md#a-levels-picture)).

## Not verified

- The main menu with a patched picture and patched words, in the running game.
- That 0.4 seconds is enough for the marks to leave on a slow machine.
- How the wide screens compare with a capture of the game.
