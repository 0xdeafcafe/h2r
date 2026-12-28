# Expanded settings menu

Status: Built. Video, Voice, Player Settings and the extra Controls rows use native game screens driven by `settings::Def`s.
Code: `crates/extensions/game-core/src/video_screen.rs`, `crates/extensions/game-core/src/pause_menu.rs`, `crates/extensions/game-core/src/voice_settings.rs`, `crates/extensions/game-core/src/fov_row.rs`, `crates/extensions/game-core/src/setting_defs.rs`, `crates/formats/settings`, `crates/apps/cli/src/settings_cmd.rs`. Tests: in those files.
Switch: see [switches.md](../../runtime/switches.md).

The screens are the game's own list class with our rows, so they look native and
take pad navigation for free. They are not a host overlay. The rule that
holds: a setting is one `settings::Def`, and nothing on a screen writes guest
simulation memory except through a hook that says so (the clamp global in
"Field of view").

- **Video** on the main menu's Settings list opens a menu of two pages:
  **Display** (resolution, frame rate, field of view, HUD position, LOD
  distance and what a VR headset plugged in does) and **Graphics** (the rendering rows). See "Video screen" and
  "Field of view". **Voice**, the next row, opens the voice chat options
  ("Voice screen"). Every row of these screens has a description, shown
  under the list while the row has the focus.
- **Forge Body** opens a picker for Monitor, Sentinel and Prophet.
  The choice belongs to the first local player's profile. A choice made
  before sign-in supplies the default for profiles without one. The Forge
  lobby offers the same picker under **Game Setup**. **Current** marks
  the saved body while the highlight moves. Back leaves the preference
  unchanged. Game Setup names the chosen body after confirmation.
- The Controls screen has rows for the controller speaker, the Steam
  Controller (speaker, trackpad aim, left trackpad) and, on iOS, the touch
  controls and Aim Assist ([playstation-audio.md](../../platform/audio/playstation-audio.md)
  "In-game setting", [ios.md](../../apps/h2host/ios.md#controls)), and last the
  superbounce **Fall Assist**, Off until a press turns it on
  ([superbounce.md](../../live/superbounce/superbounce.md#hold-x-the-fall-assist)). On macOS,
  **Lightbar** sits next to **Controller Speaker**.
- **Player Settings** in the campaign and multiplayer pause menus opens the
  native settings list, which includes **Video** and **Voice**
  ("Pause menu").
- The button layouts are rows on the Button Layout screen
  ([controller-layouts.md](../../platform/input/controller-layouts.md)).
- Every setting is a `settings::Def` in `boot::setting_defs`, and
  `h2 settings` lists, gets and sets them ("Settings as a schema").
- Halo 1 options are not in Settings. They are chosen per game on the Halo 1
  options screens (`boot::h1_options`; [multiplayer.md](../../games/h1/multiplayer/multiplayer.md) "Halo 1 options").

No game data is in this document. Screen layouts below were read with our own
`h2 ui`, `h2 tags` and `h2 strings` commands and are described in words. Guest
addresses are named only as hook points.

## Evidence labels

- **Local**: found by reading the retail XBE or the disc with this repo's tools
  (for example `h2 ui`), or already recorded in another doc here.
- **Community**: stated by a public source. It may describe Halo 2 for Windows
  Vista (H2V), a different build with different addresses and structures. Used
  as a comparison only, never as a layout we depend on.
- **Speculation**: my reasoning. It needs a test or a trace before use.


## How Halo 2's own settings screens work

### Screens, panes, lists (Local)

[ui.md](../tags/ui.md) has the full data model. What matters here:

- A screen is a `wgit` tag. A screen's widgets are built from its panes, and a
  pane holds buttons, one list, text blocks, bitmaps and so on.
- A **list** widget is declared in the tag with an anchor, a skin index, a
  visible-item count and an animation. The rows are not in the tag. A row is
  drawn from the list's skin (a `skin` tag: item text, item background, end
  cap), and what goes in each row is filled by code that belongs to that
  screen.
- The root settings screen has a list of six visible items in each of two
  panes (one for the player profile and one for game variants), with flavour
  text blocks that fade in per selection. Controller-style option screens use
  a different skin with two text blocks per row: a label on the left and a
  right-justified value on the right. Such a screen has a fixed visible-item
  count in its tag (six, eight and so on). Confirm/choice screens such as
  "invert look" are small dialog screens with a two-row list.
- The tag only supplies geometry, string IDs (resolved through the screen's own
  `unic`, see [localization.md](../tags/localization.md)) and animation indices. It
  does not say what pressing a row does. `0x00148098` finds a screen by its
  `i16` screen ID, but nothing in the tag names a constructor. The widget
  classes and their event handlers are code. A new screen therefore cannot be
  made from tags alone.

### Where option values live (Local, partly traced)

[engine-map.md](../../retail/engine-map/README.md) records two persistence roles that matter:

- a **preferences** path (`0x00121350`): an async file read, signature
  calculation, version and size checks, and defaults when the data is missing
  or invalid;
- a **profile and configuration cache** (`0x0007fa40`, `0x0007fb50`), with
  profile and variant type naming at `0x00216b60`.

Saves go through XAPI's save-game calls and are signed with the game's own
`XCalculateSignature` ([xapi.md](../../platform/xapi/xapi.md), [checkpoints.md](../../runtime/checkpoints.md)),
which our runtime provides. A profile the game writes is therefore a normal
game save from the game's point of view.

Not traced: which individual option (look sensitivity, invert look, vibration,
subtitles, brightness, audio levels) lives in the profile and which in the
preferences, and the field layout of either. Per-player screens in the settings
tree cover controller options, thumbstick, button layout and vibration, so
those are probably profile fields. That is a guess from screen grouping.
Mapping each option to a field is a prerequisite for reading or writing the
retail values; our settings do neither.

### What Cartographer did on Windows (Community)

Project Cartographer, the H2V online project, is the closest prior art. Its
public source (not Xbox) adds native screens: it declares C++ classes for the
settings, video, audio, controller, brightness, gamma, LOD, vsync and
virtual-keyboard screens, and adds its own list item and pane to the settings
screen by tag injection plus function hooks. See
[`screen_settings.cpp`](https://github.com/pnill/cartographer/blob/master/xlive/Blam/Engine/interface/screens/screen_settings.cpp)
and the [`screens/`
directory](https://github.com/pnill/cartographer/tree/master/xlive/Blam/Engine/interface/screens).

Adding even one row needed a larger list-data allocation, a new pane and code
for the press handler. It also has an ImGui overlay for "Advanced Settings".
We use only the first technique, in our own code: native screens by function
hooks on the retail UI code, with no tag edited.

## How our screens get in

Our runtime replaces guest functions through dispatch overrides (the mechanism
that replaces D3D, DirectSound and XAPI). A row needs a press handler and a
value renderer, and those are code, so each screen is a hook on the retail
list's row text and row chosen functions, registered by `boot::layout_glue::install`.

The tables under "Video screen" and "Pause menu" give the addresses. Rows,
labels and values come from the Rust model `boot::ui`; strings take ids in our
own private range (English).
Guest code that runs in the tick can change game state, so a hook keeps to UI
state and to the one camera global named under "Field of view".

## Where settings persist

A host-side file, not the guest profile.

- Path: `settings.toml` in the data root the run uses (`h2 play --data`,
  default `~/Library/Application Support/h2recomp/data`;
  [storage.md](../../runtime/vfs/storage.md)). It is not under `disk/`, which is the
  guest's. One writer, `settings::Store`, writes it and keeps other keys
  (`crates/formats/settings/src/file.rs`).
- The guest profile is signed and sized by the game, and writes to it go
  through retail code. Our settings are per install, not per gamertag, and
  do not travel with a save someone else loads.
- Format: TOML. An unknown key is reported and names the key. A file value
  the build does not know (out of range, not one of a choice's names, the
  wrong type) runs and shows as the setting's default: the load reports it
  once by key ("runs as the default, ...; kept in the file") and never
  writes over it, since another build (newer, older, another worktree's or
  the lab's) may know it. The player's next set of that setting replaces
  it, a set of the default included (`Store::set`, `Entry::kept`). A
  device the host lists (`settings::HOST_LISTED`: the voice microphone and
  output) that is not plugged in is the same case, reported as "shown as
  the default". A bad variable runs the default and does not lock the
  setting, and a `Store::set` of an unknown value sets the default
  (`Outcome::reset` carries the log line). A choice's known values are the
  ones the game offers; a renamed value keeps its old name as an alias
  (`Def::aliases`: the Lighting row's `evolved` and `vibey` are Dynamic). A file that is not
  TOML is reported and never overwritten.
- Writes are atomic: a temporary file, then a rename (`settings::file`).
- Precedence, highest first: flag, environment variable, settings file,
  default. Flags and variables win so scripts, benchmarks and `--follow` runs
  stay reproducible. A locked row shows the value and does nothing.
- Per-profile values are kept apart ("Settings as a schema").
- A host with no files holds the file as text: `Store::load_text` loads the
  same TOML from memory, each save edits that text as it would the file
  (`file::set_value`, `file::set_profile_toml`), `Store::text` gives it
  and `Store::revision` counts the saves. Text that is not TOML is reported
  and replaced by the first save. The browser keeps the text in the page
  and hands it back at the next visit
  ([web-runtime.md](../../apps/web-runtime/web-runtime.md#kept-between-visits)).

## Settings and switches

A setting has a `Def` in `boot::setting_defs` with its file key and any
variable or flag overrides. See [switches.md](../../runtime/switches.md).
Developer-only variables (`H2_BOOT_*`, `H2_PERF*`, `H2_PROFILE*`,
`H2_FAULT*`, scripted input and the like) are
not settings and have no file key. Build-time switches change the generated
C and its cache key ([BUILD-CACHE.md](../../recompiler/emit/build-cache.md)), so they are
not offered as rows.

Settings that have no row of ours: `live.visibility` (the title's own party
privacy screen sets it; [live-custom-games.md](../../live/live-custom-games.md)),
`coop.max_players`, `coop.join_in_progress` and `coop.look_prediction`
([live-coop.md](../../live/coop/live-coop.md)), and `lighting.bake_memory`
(the memory profile of a lightmap bake, which the game never runs;
[gpu-paths.md](../../engine/native-render/lighting/gpu-paths.md#memory-profiles)).

## Placement and naming

Video and Voice follow one scheme (`setting_defs.rs`, `voice_settings.rs`).

| What | Rule | Video | Voice |
|---|---|---|---|
| Screen | a setting's row is on the screen its file table belongs to | `[graphics]` | `[voice]` |
| Row order | the device or display, then how it behaves, then levels, then On/Off rows | Resolution, Frame Rate, then the view rows | Microphone, Voice Output, Talk rows, volumes, mutes |
| Label | Title Case, the retail screens' wording | Field of View | Talk Mode |
| File key | the label in lower case with underscores, without the screen's name; `fov` and `fps` are the two short forms | `hud_position` | `microphone_volume` |
| Value name | the value's label in lower case with underscores | `pinned`, `uncapped` | `open_mic`, `push_to_talk` |

One row breaks the screen rule: VR Headset (`[vr] on_headset`) is on
Display, as `[vr]` has no screen of its own.

The only other key the file reads is the saved integer
`graphics.render_scale` ("Video screen"). Variables keep their own names
([switches.md](../../runtime/switches.md)).

Video has no widescreen, vsync or brightness row. The picture follows the
window's shape ([high-resolution.md](../../engine/native-render/post/high-resolution.md#widescreen-projection)),
Frame Rate paces the display, and brightness stays the game's own.

## Video screen

The top-level Settings list reads Player Profiles, Game Variants, **Video**,
**Voice** and, when Forge is enabled, **Forge Body**. Selecting Video
opens a menu of its pages.

```
Settings            Video               Display
  Player Profiles     Display     -->     Resolution
  Game Variants       Graphics -+         Frame Rate
  Video        -->              |         Field of View
  Voice                         |         HUD Position
  Forge Body                    |         LOD Distance
                                |         VR Headset
                                |         Rebuild Lighting in the Background
                                |         Soften Flashes
                                |
                                |       Graphics
                                +-->      Graphics (the preset)
                                          Lighting
                                          Reflections
                                          Anti-Aliasing
                                          Texture Filtering
                                          Glamour ... VR Resolution
```

| Screen | Id | Class | Rows | Layout |
|---|---|---|---|---|
| Video | `video` (`video_screen::SCREEN`) | `video-screen` | Display, Graphics | the Settings screen's Game Variants pane: list on the left, picture on the right, description under the list (`video_screen::menu_class`) |
| Display | `video.display` (`DISPLAY_SCREEN`) | `video-display` | the table below | the Controls page: two columns, description under the list (`video_screen::page_class`) |
| Graphics | `video.graphics` (`GRAPHICS_SCREEN`) | `video-graphics` | the rows of `content/ui/settings/graphics.yaml` ([graphics-options.md](../../engine/native-render/post/graphics-options.md)) | as Display |
| Voice | `voice` (`VOICE_SCREEN`) | `voice-screen` | [the screens](settings-menu-screens.md#voice-screen) | as Display |

**Rows and scroll arrows.** A page (Display, Graphics, Voice) lays out
`video_screen::PAGE_ROWS` (nine) rows of 26 from the Controls list's anchor, so
Voice's nine rows and Graphics' seven do not scroll, and puts its description
under the ninth (`video_screen::PAGE_LAYOUT`, `PAGE_DESCRIPTION`). The extra
item widgets past the six the Controls handler embeds are the ones every class
of ours gets (`list_class::ListLayout::extra_items`). The list draws its scroll
arrows only while a row lies past the first or last visible one; they sit at
the right end of the first and ninth rows, on a copy of the Controls list's
skin (`content/ui/skins/page-list.yaml`, `video_screen::PAGE_SKIN`, found by its
tag name in the main menu map's skins, `list_class::resolve_skin`). A map that
does not carry the skin gets the Controls skin it copies, logged once; a map
with neither (the list build resolves a missing skin to null and `0x2bacbc`
reads `[0 + 0x24]`) leaves the list on skin 2 and six rows, logged once
(`list_class::skin_in_map`).

**Resolution value.** The value's string is a 32-space placeholder in our
table; its current label (`Native (WxH)` or the fixed size) is answered by the
string lookup hook from the model (`layout_glue::served_text`,
`ui::Model::live_text`), as every other string of ours is. The in-memory write
(`Model::resolution_write`) stays for the locale source.

Each screen is the whole retail page: the header with its title (VIDEO,
DISPLAY, GRAPHICS, VOICE), the list
and the button bar of the tag it is built on, placed by the menu's own
centred layout, so nothing leaves the window at any size
([widescreen projection](../../engine/native-render/post/high-resolution.md#widescreen-projection)).

**Descriptions.** A row has its own description (`ui::Row::describe`,
`ui::Screen::describe` by setting key; `video_screen::DISPLAY_HELP`,
`video_screen::GRAPHICS_HELP`, `voice_settings::ROW_HELP`), and a setting's
row without one says its
`Def::help`. `ui::Model::description(list, row)` gives the text's id. The
class's description widget is a text block added to the served copy of the
tag (`ListClass::description`); `list_class::row_text` sets it when the
focus moves to another row, and writes the text into the widget's buffer as
it does a label's. Tests: `video_screen::tests::every_row_of_our_screens_has_its_own_description`,
`list_class::tests::a_display_rows_description_follows_the_focus`.

**Picture.** Video shows `picture-video` beside its list
(`ui::Screen::picture`, `video_screen::MENU_PICTURE`: the Settings tag's
own picture widget, frame and corner bitmaps copied to the served tag).
The widget is the pane's own, which shows image 1; `list_class::set_image`
gives it the screen's image (`Rows::picture_image`), image 3.
Display, Graphics and Voice have no picture: the Controls layout's list is
the page's whole width.

| `settings` image | What |
|---|---|
| 0, 1 | retail: Player Profiles' picture and Game Variants', 256 by 512 |
| 2 | retail: blank, 4 by 4 |
| 3 | `picture-video` |
| 4 | `picture-voice` |

`ui_art::SETTINGS_RETAIL_IMAGES` is the count the indices start from;
`ui_kit::preview::retail_tests::the_art_tables_count_the_retail_images`
reads it from the disc.

**In a game.** The pause menus open Video, Display, Graphics and Voice as plain lists,
one line a row, with no description block or picture: the layout and its art
are the main menu map's (`ListClass::menu_pane`,
`list_class::tests::a_main_menu_layout_and_pane_are_not_served_in_a_game`).
A row that opens another screen of ours (Video's Display and Graphics) pushes it over
the pressing screen on that screen's window and slot (`list_class::opens_by_push`,
`list_class::push`), not on the main menu's window 5 (`list_class::open`), so B
closes it back to the screen beneath
(`list_class::tests::in_a_game_an_open_row_pushes_so_back_closes_it`).

Display's rows:

| Row | Values | Saved as | Applies | Locked by |
|---|---|---|---|---|
| Resolution | Native (render width x height), then fixed sizes at the viewport aspect | `[graphics] resolution` (`"native"` or `"WxH"`) | next frame | `H2_RESOLUTION`, legacy `H2_RENDER_SCALE` |
| Frame Rate | 30, 60, 120, Uncapped | `[graphics] fps` | at once | `--fps`, `H2_FPS` |
| Field of View | 70 to 120 in steps of 5 | `[graphics] fov` | at once | `H2_FOV` |
| HUD Position | Pinned (default), Centred (drawn as `Centered`) | `[graphics] hud_position` (`"pinned"`, `"centered"`) | live | `H2_HUD_POSITION` |
| LOD Distance | Retail, 0.5x, 1x, 1.5x, 2x, 3x, 4x, Highest (default) | `[graphics] lod_distance` (number, `"retail"` or `"highest"`); also sets the reach of [object and decorator distances](../../engine/engine/occlusion-culling.md#reach) | next view | `H2_LOD_DISTANCE` |
| VR Headset | Ask (default), Always Switch, Never | `[vr] on_headset` (`"ask"`, `"always"`, `"never"`) | next headset plugged in ([vr-head-look.md, "Switching from `h2 play`"](../../extensions/game/vr-head-look.md#switching-from-h2-play)); the "Switch to VR?" dialog sets Always and Never too | none: a player choice, no variable |
| Rebuild Lighting in the Background | On, Off (default) | `[lighting] background_rebuild` | live | `H2_LIGHTING_BACKGROUND_REBUILD` |
| Soften Flashes | On, Off (default) | `[graphics] soften_flashes` (`"on"`, `"off"`); lightning swells once, a quarter as bright ([weather.md](../../engine/native-render/post/weather.md#soften-flashes)) | live | none: a player choice, no variable |

A on any Display row opens a select dialog, as a Graphics row with three or more values does; the two On and Off rows switch. No row steps with arrows. A confirms the
highlighted option and saves it to `<data>/settings.toml`. B cancels.

Native follows the physical viewport on each frame, including the backing pixels
on Retina. Choosing a numbered size fixes the render target at that size.
At 5120x2880 the select dialog offers Native, 1280x720, 1920x1080, 2560x1440, 3840x2160 and
5120x2880.

The saved integer `graphics.render_scale` and its launch override
select the corresponding fixed multiple of 640x480. In 5K fullscreen, the
4K pixel budget gives **Native (3840x2160)**. The explicit **5120x2880**
option uses the full panel raster.

**Highest** requests the finest model section at any distance. At **1x**, the
model distance multiplier follows the active render height. Higher
multipliers keep detail farther away. **Retail** uses the original
480-line distances at any resolution.

Choose Profile and Appearance sample the same setting as a world view.
The setting changes only what is drawn: the guest walk, its pose
evaluation and the lockstep and film digests stay retail whatever the
choice, so no mode forces retail for it. The native renderer applies the
choice to supported display draws; menu model widgets and every readback
keep the retail records.
[Projected size and level of detail](../../engine/engine/occlusion-culling.md#projected-size-and-level-of-detail).

Pinned keeps corner-anchored HUD groups near the edges of each player's
viewport. Centred keeps those groups inside a centred 4:3 safe area.

HUD Position does not change menus. Menu widgets stay centred and keep
their proportions. Full-width menu background art and the scene backdrop
fill the viewport. See
[widescreen projection](../../engine/native-render/post/high-resolution.md#widescreen-projection).

Focusing Video or Voice on the Settings list shows Game Variants' pane with
the row's own title, description and picture (`Row::help`,
`video_screen::settings_pane`; the pane hook calls
`tweakers::settings_pane`). The pictures are `picture-video` and
`picture-voice`, images 3 and 4 of the `settings` bitmap
(`ui_art::SETTINGS`, [adding-ui.md](../../extensions/game/adding-ui.md#7-art-for-a-new-screen)),
each the size and format of Game Variants' picture, image 1. Forge Body
uses the Player Profiles picture, image 0.

The Settings screen's string lookup does not answer our ids, so the texts of
these rows are written straight into the text widgets' buffers
(`list_class::write_literal`: the row labels in `retail_rows`, the pane texts
in `settings_pane`). The rows inside the Video, Display, Graphics and Voice screens get the same: after
`list_class::row_text` has set a row's texts through the lookup, it writes the
text of each id the class owns (`Rows::text`, the model's texts, but not the
Resolution value, which is rewritten in memory) into the item's text widget
(`list_class::draw_literals`). The native text draw reads that widget buffer
(`ui_overlay` `text::string`), so a label shows whether or not the lookup
answered. `list_class::tests::a_video_rows_label_is_in_the_text_widgets_buffer`
runs `row_text` for a Video row with the lookup answering nothing and reads
the buffer the draw reads.

The header gets the screen's title the same way,
in capitals as the game's own headers are written: the class's pane set-up
writes `Rows::title_text` into the header widget after the retail set-up and
`TEXT_SET` have run (`list_class::tests::a_display_rows_description_follows_the_focus`
holds the four titles).
The pane's text block 0 is its description; the screen
has no title block, so the title goes over block 1, the first decorative
flavour text. The panel picture is the widget whose block shows image 1 of
the `settings` bitmap; `list_class::set_image` gives it the row's image of
the same bitmap, and image 1 again for Game Variants. A map whose `settings`
bitmap lacks the image keeps Game Variants' picture and says so once.

The frame rate applies at the window's next turn (`app::fps::FpsControl`).
The render thread applies resolution at a frame boundary
(`ScaledBackend::follow_resolution`).
See [high resolution](../../engine/native-render/post/high-resolution.md).

A locked row shows the variable's value and A
does nothing. A bad variable is reported and the setting resets to its default. Above 30, the frame rate redraws the newest game frame more often
([high-framerate.md](../../extensions/game/high-framerate.md)). Headless runs (`h2 run`) have none of it.

Video's **Graphics** row opens the Graphics page
([graphics-options.md](../../engine/native-render/post/graphics-options.md)), a screen of ours
laid out as Display. Its rows are the settings
`content/ui/settings/graphics.yaml` lists, in that order
(`graphics_options::page`): the preset, Lighting (which sets the
lightmaps, lights, shadows and contact shade together), Reflections,
Anti-Aliasing, Texture Filtering, Glamour, Clouds, Sun Glare, Lightmap
Filtering, Sharpen and VR Resolution, each with its
label, its value and its description under the list
(`video_screen::GRAPHICS_HELP`). B returns to Video.

A row offers only the values the file lists, those whose stage is built
(`ui::Screen::offer`): A steps round them, and a row with more than two
(Texture Filtering) opens a select dialog. A value the file does not list,
set by a variable or `h2 settings set`, is still shown, and a press leaves
it for the first offered value. Tests:
`ui::tests::a_row_steps_round_the_values_it_offers`,
`graphics_options::tests::the_page_lists_every_setting_with_the_values_it_offers`,
`video_screen::tests::rows_follow_the_settings_and_switches`.

Code: the rows are `Def`s in `crates/extensions/game-core/src/setting_defs.rs` with a `menu` naming
the screen; `game::video_screen::model` builds Video as two rows
(`ui::Row::open(DISPLAY_SCREEN)`, `ui::Row::open(GRAPHICS_SCREEN)`), Display as
`ui::Screen::new("video.display").rows_from_menu(.., "video")`, Graphics as
a row per `graphics_options::page` entry, the Video, Voice and Forge Body rows as
`ui::extend(List::Settings, 2)` and the speaker row as
`ui::extend(List::Controls, 6)` ([Settings as a schema](#settings-as-a-schema));
the hooks registered by `layout_glue::install` ask that model for counts,
texts and presses. `h2 play` reads the saved frame rate, resolution, HUD position,
LOD distance and mute button when no flag or variable sets them. Tests:
`video_screen`'s tests for the Video and Display rows, their exact
labels and values, and saving live changes;
`pause_menu::tests::video_walks_into_display_and_back` for the way in and
out of Display and Graphics.

### How the screen is made (Local, static reading of the retail XBE)

The Video screen is our own list class (docs/hooking/hooks/feature-engine.md "UI step
b", `boot::list_class`): a screen built by the Controls constructor (screen
39, so the Controls tag's layout) whose screen and list handler point at our
copies of the Controls vtables. No tag is added and no retail function is
patched for it.

| Address | Role | Evidence and what we do |
|---|---|---|
| `0x2b1cca` | the top-level Settings list's handler constructor (screen 19, `ui\screens\game_shell\settings_screen\settings`, loader `0x230691`; vtable `0x45b060`, at `screen + 0x614`) | clears byte `+0x220`, makes the datum array "settings list" (`0x45b128`) with 2 rows, and leaves room for 3 item widgets of 0x80 at `+0x88`. The list hook grows the list to five rows with Forge enabled and sets `+0x220` |
| `0x2b1d60` | its slot 19, the item widget count | `2 + (byte [this+0x220] != 0)`: 3 once the hook has set the byte |
| `0x2b1d6e` | its row text (thiscall, item at `[esp+4]`, `ret 8`; one text, index 0) | row 0 `0x17000196` Player Profiles, row 1 `0x10000197` Game Variants; row 2 shows "Video", row 3 "Voice", row 4 "Forge Body" |
| `0x2b1da9` | its row chosen (thiscall, `ret 8`) | row 0 opens `0x2b19dc` (Player Profiles), row 1 `0x2b1b01` (Game Variants), through `0x149f1e`. The extension opens Video, Voice and the Forge Body picker through `list_class::open` |
| `0x230427` | the pane for a row (thiscall, the row, `ret 4`; no bounds check) | the tag has one pane per retail row. Rows 2 and up reuse the Game Variants pane with their own text and picture |
| `0x2b79f9` | the per-profile Settings list's row chosen (thiscall, `ret 8`) | row 0 calls `0x149f1e(1 << player, 0x2b7714)`: this is how Controls opens |
| `0x149f1e` | open a screen: build a 0x20-byte request (`0x149f49`) and call its loader with it (stdcall, `ret 8`) | request `+0` 0, `+2` the player mask, `+4` 5, `+8` 4, `+0xc` 0, `+0x10..+0x1b` -1, `+0x1c` the loader. Controls' own dialogs (`0x2c8719`) build the same request. Our Video row calls it with our class's loader, an entry at a feature-arena address |
| `0x2b7714` | Controls loader (stdcall, the request, `ret 4`) | allocates 0x9b4 bytes (`0x1a47fd`), constructs, sets `+0x6c = 1`, pushes the screen (`0x147f6d`). Our loader does the same steps and, between construct and push, adopts the screen: vtables, the press record's function, the rows trimmed to the model's |
| `0x2b7752` | Controls screen constructor (EDI = screen; request `+4`, `+8` and the `+2` word) | base screen `0x230451(39, ...)` with its list handler at `screen + 0x614`, vtable `0x45be30`, then the list handler constructor `0x2c84b8` |
| `0x1a480d` | datum array constructor | the Controls list hook may grow the array (the speaker row); adopting deletes the rows past ours. |
| `0x2c8548`, `0x2c8719` | Controls row text and row chosen | never reached for a Video screen: list slot 20 and the press record point at our entries. The row text is ported (`boot::controls_text`) |
| `0x24bb60` | "add items" | the speaker hook skips any handler whose vtable is not the Controls one, so ours keeps its six item widgets |
| `0x22fda6` | build a screen's header | runs as retail; our screen slot 18 then sets our title on the header text widget (`screen + 0x80`, `0x253b1a`). |

**B returns to Settings.** The Video screen is opened by the same call,
with the same request, that the Settings list uses for Player Profiles
and a profile uses for Controls, so it is pushed on the same screen stack
and closes the same way. The Controls class itself never touches the
Controls edit buffer on close: only the profile screen's back handler
(`0x2b7abe` → `0x148bff`) and the generic `0x230b32` commit and clear it,
and no profile is being edited from the Settings list.

**Settings root as the entry.** The Settings list adds Video, Voice and
Forge Body to Player Profiles and Game Variants through
`ui::extend(List::Settings, 2)`. The handler embeds room for three items.
The list hook sets the byte that enables the third and the "add items"
hook links the remaining widgets (`video_screen::settings_extra_items`).

The list already shows up to six items. The wrappers on the list's row
text and row chosen leave rows 0 and 1 to the originals.

`retail_rows::row_chosen` reads local slot 0 before opening Forge Body.
`ui_kit::forge_body::pick` focuses that profile's choice and saves a selection
through `forge::body::save`. Back leaves the setting alone. Map-specific
availability is checked in the Forge session when the kit is loaded.

The Voice settings are the install's (`Scope::Host`), not a profile's, so
Voice is here and not on Edit Profile ("Edit Profile").

## Pages

| Page | What |
|---|---|
| [Settings menu: the screens](settings-menu-screens.md) | The pause menu, voice, profile and field-of-view screens, and settings as a schema. |

Each heading below stays here so that sections cited from code and other pages resolve. The text is on the page named under it.

## Pause menu

See [Settings menu: the screens](settings-menu-screens.md#pause-menu).

### What pausing means (Local, static)

See [Settings menu: the screens](settings-menu-screens.md#what-pausing-means-local-static).

### Game Setup from the pause menu

See [Settings menu: the screens](settings-menu-screens.md#game-setup-from-the-pause-menu).

## Voice screen

See [Settings menu: the screens](settings-menu-screens.md#voice-screen).

## Edit Profile

See [Settings menu: the screens](settings-menu-screens.md#edit-profile).

## Field of view

See [Settings menu: the screens](settings-menu-screens.md#field-of-view).

## Settings as a schema

See [Settings menu: the screens](settings-menu-screens.md#settings-as-a-schema).

## Not verified

See [Settings menu: the screens](settings-menu-screens.md#not-verified).

## Sources

See [Settings menu: the screens](settings-menu-screens.md#sources).
