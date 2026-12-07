# Main menu editing in Studio

Status: Partly built. Elements of `mainmenu.map`'s screens read and edit; model scenes and the 3D backdrop are listed and outlined, not rendered, and `shared.map`'s screens are not shown.
Code: `crates/apps/studio/src/app/ui_screens/menu.rs` (`Element`, `Extras`, `UiScreens::menu_elements`), `crates/apps/studio/src/api/menu.rs` (`menu.read`, `menu.set`), `crates/apps/studio/src/ui/ui_screens/edit.rs` (`widget_list`). Tests: the `tests` modules of both files.
Switch: none.

The main menu's screens are `wgit` tags of the disc's `mainmenu.map`. The
UI Screens tool already draws them (`Disc::render_retail_edited`) and edits
them as tag writes of the open map ([editor.md](editor.md#ui-screens)). The
Main menu lens lists a screen's elements with their text, place and bitmap,
and reports what the CPU-drawn picture leaves out. Every edit is one of the
tool's `EditAction`s, so the window, the agent and undo agree.

## How it works

```mermaid
flowchart LR
  D[disc: mainmenu.map] --> P[UiScreens shot: picture + retail view]
  D --> X[Disc::retail_screen: panes, model scenes, preloads]
  P --> E[menu::Element per widget]
  X --> S[menu::Extras]
  E --> L[Elements table, menu.read]
  S --> L
  L -- menu.set / table click --> A[Action::UiEdit]
  A --> T[open map's tag document]
  T --> P
```

| Piece | Read from | Shown as |
|---|---|---|
| Elements | the edited view's widgets (`UiScreens::edit_view`) | Elements table: id, text, top left (UI units), bitmap tag and image |
| Bitmap of a picture | `Disc::art_bitmap` | tag path and image index |
| Model scenes | the pane's `wgit` model scene blocks (`Disc::retail_screen`, `tags::ui::ModelScene`) | listed with objects, camera, field of view; viewport outlined on the picture |
| Shader bitmaps, preloads | the screen tag | listed in `menu.read` |
| Background | `game_shell_background`'s pane 0 bitmaps (`preview::BACKGROUND_TAG`) and the scenario `scenarios\ui\mainmenu\mainmenu` | listed; the picture draws the shell, the game draws the 3D scene |

The **Main menu** button at the top of the UI Screens inspector shows
`ui\screens\game_shell\main_menu_screen\main_menu` (`menu::MAIN_MENU_TAG`).
The Elements fold is the table; a click selects, a hover lights the widget
on the picture, and the Selected section above edits it. A picture
redraws after every edit.

Model scene viewports are outlined in amber, labelled "model scene", while
**Rects** is on.

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `menu.read` | `{screen?, render?}` | `{screen, screens, elements, extras, selected, dirty, render?}` |
| `menu.set` | `{screen?, id, position?, move?, rect?, string?, shows?, text?, image?, hidden?, render?}` | `{element, applied, findings, dirty, render?}` |

`screen` is a retail screen tag; without it the retail screen shown is
used, else the main menu. `menu.set` applies its changes in the order of
its params above, each as one undo step: `position` (`[left, top]`, size
kept, `api::menu::placed`), `move` (`ui.move`), `rect` (`ui.set_rect`),
`string` and `shows` (`ui.set_string`), `text` (`ui.set_text`), `image`
(`ui.set_image`), `hidden` (`ui.hide`). Every param is read before the
first edit, so a bad one changes nothing. `render` writes the picture
after the call, as `ui.render` does. `ui.save` saves the edits with the
map.

## Rules and limits

| Rule | What happens |
|---|---|
| No disc image open | both methods are `REFUSED`, naming the disc error when there is one |
| A screen `mainmenu.map` lacks | `INVALID_PARAMS` |
| A retail text's words | a retail text takes a string ID (`string`); `text` is refused by the tool with its owner |
| Model scenes | listed and outlined only: the picture is CPU drawn and has no 3D scene |
| Pane | the picture draws pane 0; scenes of other panes are listed, not outlined |
| `shared.map` screens | not shown: the tool's disc reader opens `mainmenu.map` only |

## Evidence

| Fact | Label | Source |
|---|---|---|
| Model scene block layout (`0x4c` bytes, objects at `+0xc`, camera at `+0x28`, fov `+0x34`, viewport `+0x38`) | **Code** | `tags::ui::ModelScene`, read from the constructor `0x002b0b5e` |
| The menu's 3D backdrop is the mainmenu scenario | **Code** | `game_core::level_boot` (`scenarios\ui\mainmenu\mainmenu`) |

## Not verified

- No retail main menu screen with a populated model scene has been read
  through `menu.read`: the scene fields are the decoder's, unconfirmed on
  the disc.
- The outlined viewport is the block's rect; where the game places the
  rendered scene inside it has not been compared with a capture.

## Related

- [editor.md](editor.md#ui-screens): the UI Screens tool.
- [docs/extensions/game/ui-builder.md](../../extensions/game/ui-builder.md): the screens, retail edits and their refusals.
