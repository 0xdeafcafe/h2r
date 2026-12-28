# ick

{mark} from `crates/apps/studio/assets/guide/`. Do not edit it here. -->

ick is the editor for Halo 2: it opens the levels and everything in them from your own disc, changes them, and plays what you made. Your disc is never written to, and what you change is kept in packages of your own.

| | On a computer | In the browser |
|---|---|---|
| Start it | `h2 studio`, or `cargo h2 studio` in a clone ([Running it](editor.md#running-it)) | the Studio page of the site, in a browser with WebGPU ([web-editor.md](../studio-web/web-editor.md)) |
| It needs | your Halo 2 disc image, or a folder of its maps | the same. Nothing is uploaded |
| Good for | everything below | making and changing. It plays nothing and starts no program |

[Getting started](guide/start.md) has the first four steps. In ick, `F1` opens the same guide, `Cmd+K` finds anything by name, and `Shift+F1` asks Guilty Spark where something is.

## Every feature

{count} features, in this order: {editors}.

- **Where in ick** has menu items as **Menu > Item**. Anything else is on the page the row names.
- **Keys** are the ones ick starts with. `Cmd` is `Ctrl` outside a Mac. **Help > Keyboard shortcuts** changes them.
- **Browser** says what of it the page has. The page's own list is under **Help > What is not in the browser**.
- **Agents** has the methods of [the API](agent-api/agent-api.md) that do it. Empty: there is none.

What is started and not finished is in [unfinished.md](../../unfinished.md#studio), and not here.

{table}

## The guide

The same pages as inside ick.

{guide}

## How it is built

| Subject | Pages |
|---|---|
| The window | [Editor](editor.md) · [Frame](frame.md) · [Shell](design/shell.md) · [Screens](screens.md) · [Component kit](component-kit.md) · [Command pane](command-pane.md) · [Menus](native-menu.md) · [Notices](notices.md) · [Guilty Spark](spark.md) · [The guide](design/guide.md) |
| Home and games | [Home](home.md) · [Start](design/start.md) · [Games](design/games.md) · [Imports](imports.md) · [Other games](other-games.md) · [Loading](loading.md) · [Extract](extract.md) |
| Levels | [Scenario](editor-scenario.md) · [World](design/world.md) · [Level view](level-view.md) · [Palettes](level-palettes.md) · [Encounters](encounters.md) · [Events](events.md) · [Creatures](creatures.md) · [Level checks](level-checks.md) · [Weather](weather.md) |
| Land and buildings | [Ground](ground.md) · [Water](water.md) · [Water and sky](water-and-sky.md) · [Block-out](blockout.md) · [Geometry](bsp-editing.md) · [Surgery](bsp-surgery.md) · [Buildings](building-tool.md) · [Structure pack](structure-pack.md) · [Structure import](structure-import.md) |
| Sky and light | [Skybox](design/skybox.md) · [Sky library](sky-library.md) · [Sky and weather](sky-weather.md) · [Clouds](clouds-editor.md) · [Time of day](time-of-day.md) · [Fog](design/fog.md) · [Lights](level-lights.md) · [Lighting](lighting-editor.md) · [Background bake](light-bake-background.md) |
| Tags | [Tag browser](editor-tags.md) · [Editing](tag-editing.md) · [Fields](tag-fields.md) · [Link fields](link-fields.md) · [Field pictures](field-pictures.md) · [Bytes](bytes-lens.md) · [Globals and Limits](globals-editor.md) · [String IDs](string-ids.md) · [Click to edit](click-to-edit.md) |
| Models and motion | [Model](design/model.md) · [Model tab](model-tab.md) · [Mesh](model-editor.md) · [Wrap](design/wrap.md) · [Rig](design/rig.md) · [Animation](design/animation.md) · [Pose](pose-studio.md) · [Motion capture](mocap.md) · [Lips](lips.md) · [My face](face-page.md) |
| Looks | [Picture](design/picture.md) · [Pixels](pixels.md) · [Textures](texture-editor.md) · [Material](design/material.md) · [Effect](design/effect.md) · [Colour](design/colour.md) · [Upscale](design/upscale.md) · [New asset](new-asset-flow.md) · [Asset makers](asset-makers.md) |
| Sound and film | [Sound](design/sound.md) · [Voice](design/voice.md) · [Announcer](announcer.md) · [Cinematic](design/cinematic.md) · [Cinematics](cinematics.md) · [Camera tracks](camera-tracks.md) · [Short film](short-film.md) · [Captures](design/captures.md) |
| Menus and HUD | [Menus and HUD](design/hud-ui.md) · [Menu flow](design/menu-flow.md) · [Strings](design/strings.md) · [Fonts](fonts.md) · [Cursors and buttons](design/controls.md) |
| Rules of the game | [Game types](design/game-types.md) · [Rules editor](rules-editor.md) · [Level scripts](design/scripts.md) · [Scripts in VS Code and Zed](external-editors.md) · [Game setup](game-setup.md) · [Campaigns](game-campaigns.md) · [Playlists](design/playlists.md) |
| Playing | [Play](editor-play.md) · [Game view](game-view.md) · [Running game](design/running-game.md) · [Game errors](game-text.md) · [Playtest](playtest.md) · [Profiler](design/profiler.md) · [VR](design/vr.md) · [Devices](design/devices.md) · [Training](design/training.md) |
| Keeping and sharing | [Package](design/package.md) · [History](design/history.md) · [Project history](project-history.md) · [Shared recipes](shared-recipes.md) · [Original Xbox](xbox-export.md) · [Update](update.md) |
| Agents | [API](agent-api/agent-api.md) · [Methods](agent-api/agent-api-methods.md) · [Assistant](assistant.md) · [Studio agent](studio-agent.md) · [Proof walks](proof-walks.md) |
| The browser | [The editor in the browser](../studio-web/web-editor.md) · [Its crates](../studio-web/studio-crates.md) · [Its viewport](../studio-web/viewport-desk.md) |

[docs/README.md](../../README.md#studio) lists every page.
