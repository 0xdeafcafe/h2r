# Main menu editing in Studio

Status: Built, but for the 3D scene in the browser. Elements of `mainmenu.map`'s screens and of the in-game screens read and edit, and the 3D scene draws the menu's level and characters.
Code: `crates/apps/studio/src/app/ui_screens/menu.rs` (`Element`, `Extras`, `UiScreens::menu_elements`), `crates/apps/studio/src/app/ui_screens/scene.rs` (`SceneView`, `App::menu_scene_step`), `crates/apps/studio/src/app/ui_screens/scene_stage.rs` (`Stage`), `crates/extensions/game-core/src/ui_kit/preview/scene.rs` (`Disc::render_retail_scene`), `crates/apps/studio/src/app/ui_screens/ingame.rs` (`UiScreens::map_of`, `App::sync_ui_level`), `crates/apps/studio/src/api/menu.rs` (`menu.read`, `menu.set`, `menu.scene`), `crates/apps/studio/src/ui/screens/menus/about.rs` (the page's **3D scene**). Tests: the `tests` modules of these files.
Switch: **3D scene > Show it** in Properties of a screen on the page Menus and HUD, off when Studio opens.

The main menu's screens are `wgit` tags of the disc's `mainmenu.map`. The
page Menus and HUD shows them ([design/ui-screens.md](design/ui-screens.md)) and
edits them as tag writes of the open map
([design/hud-ui.md](design/hud-ui.md)), and `menu.read` lists a screen's
elements with their text, place and bitmap, and what the CPU-drawn picture
leaves out. Every edit is one of the tool's `EditAction`s, so the window, the
agent and undo agree.

## How it works

```mermaid
flowchart LR
  D[disc: mainmenu.map] --> P[UiScreens shot: picture + retail view]
  D --> X[Disc::retail_screen: panes, model scenes, preloads]
  P --> E[menu::Element per widget]
  X --> S[menu::Extras]
  E --> L[Pieces, menu.read]
  S --> L
  L -- menu.set / a press on a piece --> A[Action::UiEdit]
  A --> T[open map's tag document]
  T --> P
```

| Piece | Read from | Shown as |
|---|---|---|
| Elements | the edited view's widgets (`UiScreens::edit_view`) | the Design view's Pieces; `menu.read`: id, text, top left (UI units), bitmap tag and image |
| Bitmap of a picture | `Disc::art_bitmap` | tag path and image index |
| Model scenes | the pane's `wgit` model scene blocks (`Disc::retail_screen`, `tags::ui::ModelScene`) | listed by its objects, and by `menu.read` with camera, field of view and viewport; rendered with the 3D scene on |
| Shader bitmaps, preloads | the screen tag | listed in `menu.read` |
| Background | `game_shell_background`'s pane 0 bitmaps (`preview::BACKGROUND_TAG`) and the scenario `scenarios\ui\mainmenu\mainmenu` | listed; the picture draws the shell, over black or the 3D scene |

**Main menu** on the bar of the UI screens page picks
`ui\screens\game_shell\main_menu_screen\main_menu` (`menu::MAIN_MENU_TAG`). A
picture redraws after every edit.

## The 3D scene

The shell background is a few thin strips. Behind them the game shows its
menu scenario, and some screens show characters. **3D scene** in the page's
Properties draws both with the game's renderer, with no game running.

```text
 mainmenu.map --> worlds, sky, objects --+--> backdrop, 640 by 480 --> under the shell
              --> flythrough camera -----+
              --> a scene's named objects ---> viewport picture ----> among the bitmaps
                                               (clear around them)
```

| Part | Drawn from | Camera |
|---|---|---|
| Backdrop | the level (`pose_level::level_load`), its sky and every object the scenario places | the script `mainmenu_flythrough` at the tick **Camera** says (`cinematics::pose_at`) |
| Model scene | the scenario objects it names, first match of each name | the block's: at `camera`, facing +y, `fov` times pi / 360 radians, planes 1/64 and 1024 |

`Stage` loads the scenario on a thread and draws on a graphics device of
its own. `App::menu_scene_step` draws one frame a window frame until the
pipelines are made, then reads the picture back; the last backdrop stays
while the next is drawn. A model scene is drawn over black and over white,
and the difference is its alpha (`pose_background::matte`). A small
viewport is drawn at whole times its size and averaged down.
`Disc::render_retail_scene` lays the backdrop under the shell and each
model scene after the bitmaps of its render depth bias.

The menu keeps a Spartan and an Elite for each player in the same viewport
(`ui_player1c`, `ui_player1d`), and its code shows one. The first of such
a set shows (`scene::alternatives`). The switch of each model scene under
**3D scene** shows another.

The characters stand in their rest pose, in the portrait light Pose starts
with (`stage_light::Rig`). The game poses and lights them by script. The
light objects a scene names are not in the scenario, so `menu.scene` lists
them under `missing`.

Turning the switch off lets the level and its device go.

## In-game screens

The pause menus, the in-game settings and the notices are not in
`mainmenu.map`. Every level holds its own copy, and `shared.map` holds one
of each. The tree lists the ones the in-game map has and `mainmenu.map`
lacks, among the menu's.

| Open map | Screens come from | Edits |
|---|---|---|
| a level of the disc | that level | tag writes of the level, saved with it |
| `mainmenu`, none, or a map the disc lacks | `shared.map` | refused, asking for a level |

`App::sync_ui_level` follows the open map, and Properties names the level a
picture is from. An edit changes one level: the copies differ
(`mp_menu` is 460 bytes in `shared.map` and 484 in `coagulation.map`), and
each level holds its own.

| Screen | Levels with it |
|---|---|
| `mp_menu`, `change_teams`, `player_settings` | multiplayer |
| `dialog_pause` | campaign |
| the in-game controller, button and thumbstick settings, the player list and the notice | both |

They are drawn over black: the game shell and the 3D scene are the menu's.
A string the game's code fills in has no text until a retail sample gives
one ([ui-builder.md](../../extensions/game/ui-builder.md)).

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `menu.read` | `{screen?, render?}` | `{screen, map, screens, elements, extras, selected, dirty, render?}` |
| `menu.set` | `{screen?, id, position?, move?, rect?, string?, shows?, text?, image?, hidden?, render?}` | `{element, applied, findings, dirty, render?}` |
| `menu.scene` | `{screen?, on?, tick?, shown?, render?}` | `{screen, on, error, tick, ticks, drawing, camera, backdrop, models, gaps, render?}` |

`screen` is a retail screen tag, the menu's or an in-game one (`map` says
which map it is from); without it the retail screen shown is used, else
the main menu. `menu.set` applies its changes in the order of
its params above, each as one undo step: `position` (`[left, top]`, size
kept, `api::menu::placed`), `move` (`ui.move`), `rect` (`ui.set_rect`),
`string` and `shows` (`ui.set_string`), `text` (`ui.set_text`), `image`
(`ui.set_image`), `hidden` (`ui.hide`). Every param is read before the
first edit, so a bad one changes nothing. `render` writes the picture
after the call, as `ui.render` does. `ui.save` saves the edits with the
map.

`menu.scene` turns the 3D scene on or off, moves the flythrough (`tick`,
30 a second, held to the script's length) and picks the model scenes shown
by index (`shown`). It waits up to six seconds for the load and
the pictures (`App::menu_scene_settle`), as ick stands still meanwhile:
`drawing` true says there is more to come, and the next call goes on with
it. `menu.read` waits as long. `ui.render` writes no picture before the
scene is whole: it is refused as still being read, to be asked again.

## Rules and limits

| Rule | What happens |
|---|---|
| No disc image open | every method is `REFUSED`, naming the disc error when there is one |
| A screen neither `mainmenu.map` nor the in-game map has | `INVALID_PARAMS` |
| `menu.scene` on an in-game screen | `REFUSED` |
| An in-game screen with no level open | read and drawn from `shared.map`; an edit is refused |
| A screen in `mainmenu.map` and in the levels (dialogs, progress) | shown and edited as `mainmenu.map` has it; the levels' copies are edited in the Tags tool |
| A retail text's words | a retail text takes a string ID (`string`); `text` is refused by the tool with its owner |
| Model scenes | edited by no method: they are listed and drawn |
| The 3D scene and edits | it reads the disc's `mainmenu.map`, not the open map's unsaved placements |
| A part that does not draw | the picture leaves it out; **3D scene** says why, and `menu.scene` answers it as `why` |
| A dialog over a screen | the backdrop is under both; the screen under the dialog draws no characters |
| Fog, scripted effects, animation | not drawn; what else a load leaves out is under `gaps` |
| Pane | the picture draws pane 0; scenes of other panes are in `menu.read`, not drawn |

## Evidence

| Fact | Label | Source |
|---|---|---|
| Model scene block layout (`0x4c` bytes, objects at `+0xc`, camera at `+0x28`, fov `+0x34`, viewport `+0x38`) | **E**, **V** | `tags::ui::ModelScene`, read from the constructor `0x002b0b5e`; five retail screens hold populated scenes whose names and viewports read whole |
| A scene's view: facing +y, up +z, fov clamped to 1 to 359 and times pi / 360, near 1/64, far 1024 | **E** | the draw `0x002b0baa`; constants `0x0045dbc0`, `0x0045e5b0`, `0x0045e5ac`, `0x00467014`, `0x00467018` |
| `multiplayer_appearance_settings` names `ui_player1c` and `ui_player1d`, `4way_signin_main` `ui_player1` to `ui_player4` and their `b` pairs, `task_progress_dialog` `halo_ring2` | **V** | `h2-tools map` on the `wgit` tags of `mainmenu.map`; `disc_the_main_menu_draws_its_scene_and_characters` |
| The scenario places ten characters, bipeds at `scnr +0x60` (stride `0x54`, palette `+0x68`): five Spartans and five Elites 10 units apart at z -50.2 | **V** | the scenario's object names and biped block |
| No object is named `ui_basic9` or like it, and the light block (`+0xe8`) is empty | **V** | the same scenario |
| `shared.map` has 43 screens, 9 of them not in `mainmenu.map`; `coagulation.map` has 8 of those and `05a_deltaapproach.map` 6 | **V** | `h2-tools tags MAP wgit`; `disc_the_ingame_screens_draw_from_shared_and_a_level` |
| The menu's 3D backdrop is the mainmenu scenario | **Code** | `game_core::level_boot` (`scenarios\ui\mainmenu\mainmenu`) |

## Not verified

- The 3D scene has not been compared with a capture of the game's menu:
  the backdrop's framing, its light, and a character's place in its
  viewport.
- `camera_set` moves are drawn as straight lines; the game eases them.
- That a level shows its own copy of an in-game screen, not
  `shared.map`'s, follows from where the tags are. An edited level has not
  been run to see it.

## Related

- [design/ui-screens.md](design/ui-screens.md): the screens as pictures.
- [editor.md](editor.md#ui-screens): how the pictures are drawn.
- [docs/extensions/game/ui-builder.md](../../extensions/game/ui-builder.md): the screens, retail edits and their refusals.
