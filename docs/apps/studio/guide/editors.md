# Find a Studio editor

Status: Guide. The available tools depend on the open map, the selected tag and the connection to the game.

Use **World** for a place, **Tags** for an asset, **Scripts** for a level's logic
and **Cinematics** for a scene. If you know a name, press **Cmd+K** on Mac or
**Ctrl+K** elsewhere. Check the full path and map in the preview before opening
a result. Two tags can have the same short name.

## Six editors to try

| I want to… | Open | Try this first |
|---|---|---|
| Time a cutscene | **Cinematics** on the workspace strip | Pick a scene, select a camera shot and scrub the ruler. Compare the shot with the dialogue and script tracks. [Cinematics](../cinematics.md#the-screen) |
| Pose a model | **Tags → Animation graphs** (`jmad`) → **Motion** | Pick a clip and a bone. Drag the playhead and watch the pose inspector. Use **K** to key a channel or **Shift+K** to key the node. [Animation](../animation-editor.md) |
| Match a mouth to a line | Open a dialogue sound (`snd!`) → **Wave** and pick a take with mouth data | Find the mouth track under the waveform. Choose an actor for a face preview, then adjust a key at a syllable. [Lip sync](../rich-editors.md#lipsync) |
| Hear a sound change | **Tags → Sounds** (`snd!`) → **Wave** | Select a take, drag across the waveform and loop the region. Use **Play draft** in a package source to hear edits. [Sound](../rich-editors.md#sounds-and-facial-animation) |
| Reshape a level | **World → Geometry → BSP areas** | Expand the structure that contains the area. Select a face in the World and check the collision setting before moving it. [BSP editing](../bsp-editing.md) |
| Inspect a contact | **Playtest → Physics → Simulation** on the open level | Follow a body in the paired game. In Edit, step one tick and inspect its velocity and contacts. Use **Shapes** to change its physics model. [Physics](../physics-lab.md) |

**Three different clocks.** Scrubbing Cinematics moves the scene playhead.
Motion works in clip frames. Physics **Step** advances the game, while
**Previous** and **Next** browse captured samples without rewinding the game.
Keep Simulation open to retain the sample history.

### Follow a scene from picture to sound

1. Open **Outskirts** (`03a_oldmombasa`) from the Halo 2 maps. In **Cinematics**,
   look for `c03_intro_scene_01`. Select a shot in the left outline. The
   centre stage shows the paired game and the inspector describes the selection.
2. To inspect an example dialogue take from this map, search for
   `c03_1030_jon` in the command pane. Open the sound and line up the waveform,
   mouth curve and keys. Only takes with mouth ticks show the actor and face.
   Choose the speaker by name or path in **Actor**. Drag to orbit, scroll
   to zoom and double-click the portrait to return to the front.
3. Click a mouth key to select it, double-click empty space to add one,
   or drag a key and release to apply the move. Escape cancels a drag.
   For a schematic jaw preview, open `jackal\dth_mjr` and choose **jackal** as the actor.
4. For a rig on the same map, search for `pelican` and choose the
   **animation graph**. Open its 120-frame clip in **Motion** and look at
   the timeline keys. The model tag opens a different editor.

## Build and light a map

| Task | Where to work |
|---|---|
| Start or open a level | **File → New map** or **Level → Scenarios**. See the [map guide](editor-guide-maps.md) and [block-out tools](../blockout.md). |
| Place objects or change starts | **World → Outliner**. Select a placement in the tree or the picture. [Scenario](../editor-scenario.md) |
| Edit a mesh or its UVs | Expand **Modeling** in the Outliner inspector for a model section or level cluster. Use **Geometry** for a whole structure. [Modeling](../../../tools/mesh-edit/modeling.md) |
| Arrange squads and starting locations | The **Squad** tool in the World. [Squads](../encounters.md) |
| Adjust sunlight, sky, night or exposure | **World → Environment**. Compare Retail and Evolve in the game. See [time of day](../time-of-day.md), [local lighting](../cluster-light.md) and [clouds](../clouds-editor.md). |
| Edit the sky or a water surface | The level's **Environment** tool: its **Sky** section, or **Place water** in its **World** section. Pick water to choose Original or a Halo 1, 2 or 3 style. [Water](../water.md) |
| Inspect or bake lighting | **Level → Lightmaps**. Offline baking is for custom maps. Shipped levels use their original lightmaps. [Baking](../light-bake-background.md) |
| Check the map before a long test | **Playtest → Map Review** on the open level. Inspect reported starts, geometry, navigation and dark areas. Check what the scan skipped. [Map Review](../playtest.md#map-review) |

## Edit assets

The tag library (Cmd+L) searches the current level under the level's name. **Tag → Tag library**
browses the wider collection. Use **By folder** to find a folder, **Related** for
direct references and **Similar** to compare candidates. A tag document can
offer a specialised editor alongside **Tag data**, **Bytes**, **Live** and **Changes**.

| Task | Where to work |
|---|---|
| Change values or copy a group of fields | [Tag data](../editor-tags.md). Select rows, copy, then review the changes on a tag of the same type. Use the block toolbar to insert or move list items. |
| Find an ID or edit displayed text | Use [String ID suggestions](../string-ids.md) in a field. Use **Tag → Strings** for player-facing text and **Tag → Fonts** for [glyphs](../fonts.md). |
| Inspect a model or change its mesh | Open a model or render model. Use the [Model tab](../model-tab.md) for a preview and the [mesh editor](../model-editor.md) for geometry. |
| Paint a texture or check a material | Open a bitmap (`bitm`) for [Pixels](../pixels.md), or a shader (`shad`) to see its [material on a model](../rich-editors.md#shaders). |
| Inspect a burst or sprite | Open an effect (`effe`) or particle (`prt3`). Play it, drag its bars, and press a curve to open it. [Effect](../design/effect.md) |
| Edit looping audio or voice lines | Open a looping sound (`lsnd`) for [music](../rich-editors.md#music-looping-sounds). Search for a character or `announcer` for **Setup** and **Lines**. [Voices](editor-guide-content.md#announcer-lines) |
| Edit menus and in-game graphics | **Tag → UI screens** for [screens](editor-guide-content.md), **Tag → HUD** for [meters and text](../../../tools/hud-edit/hud-editor.md). |
| Find reference material | **Tag → Tag library → Art bible** when [references](../visual-bible.md) are available. Open a [concept board](../concepts.md) or material proposal from **Review**. |
| Bring in a level from another game | **File → Imports…** shows conversion status and logs for Halo 1 and Halo 3. [Imports](../imports.md) |

## Script, play and publish

| Task | Where to work |
|---|---|
| Write level logic | **Scripts** lists the open map's [HaloScript definitions and globals](../rich-editors.md#scripts). |
| Write multiplayer rules | **Game → Game types → Rules script** opens the [`.rules` editor](../rules-editor.md). A game type's **Presets** lens sets named values of it without changing its rules, each exported as a `.h2variant` for a playlist or Live. |
| Make waves or plan an assault | **Game → Game types → Game types** lists [Firefight and Siege](../game-setup.md#game-content) with their **Map setup**; **Game → Game types → Firefight** and **Siege** open their editors. **Test my waves** opens Forge, where **Test waves** starts the run. **Walk phases** checks Siege logic without playing the map. |
| Place objects in a map variant | **Level → Forge**. Check the active variant before saving or playing. [Forge](../studio-flow.md) |
| Organise games | **Game → Game types → Skulls** or **Campaigns** for modifiers or mission order; a Live admin has **Game → Game types → Playlists** for rotations. [Variants and playlists](editor-guide-variants.md) |
| Run a map or compare setups | Use [Play setup](../editor-play.md) for sandbox and multiplayer loadout. The level's **Playtest** tab offers [readiness and runs](../playtest.md). |
| Investigate a live problem | Under **Game → Inspect**, use **Session** for the game link, **Objects** for live entities and **Rendering** for passes; **Game → Pending edits** lists edits awaiting the game. [Real-time edits](../realtime-edits.md) |
| Inspect a headset or a recording | **Game → Inspect → VR** for [the headset, holds, buttons and late frames](../design/vr.md). **Animate → Captures** for [recorded games](../films.md). |
| Branch, stage or commit project files | In a tag inspector, expand **History → Open project history**. Save the drafts you want included before staging. [Project history](../project-history.md) |

Before saving, check the destination in the document header. A draft preview,
a change sent to the running game and a file saved to a package are separate
steps. See [what saves where](../tag-editing.md) and the [editor guide](editor-guide.md).

## Code

[Menus](../../../../crates/apps/studio/src/app/commands/menu_bar.rs) ·
[Level tools](../../../../crates/apps/studio/src/app/level_tab.rs) ·
[Tag editors](../../../../crates/apps/studio/src/ui/frame.rs) ·
[Search](../../../../crates/apps/studio/src/app/commands.rs)
