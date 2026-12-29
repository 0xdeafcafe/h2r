# Third-party media

Everything in this repository is either this project's own code and art
(the [WTFPL](LICENSE)), one crate under the LGPL (below), or third-party media, listed here with whose it is
and on what terms it ships. Nothing of the game itself ships: executables
and maps come from each visitor's own disc.

## Studio device marks

The Devices tab uses the Apple, Meta and Xbox marks from
[Simple Icons 11.15.0](https://github.com/simple-icons/simple-icons/tree/11.15.0/icons).
The [collection](https://github.com/simple-icons/simple-icons/blob/11.15.0/LICENSE.md)
is CC0. The brands and marks belong to Apple Inc., Meta Platforms, Inc.
and Microsoft Corporation respectively. Their use identifies supported
devices and implies no affiliation or endorsement.

`scripts/device-marks` (Go, standard library only) verifies the source
SVGs and converts their paths to the three glyphs in
`crates/apps/studio/assets/fonts/device-marks.ttf`:
`go run ./scripts/device-marks -icons DIR` (add `-verify` to check the
digests only).

## Photographs of devices

Studio shows a device by a picture of that exact model
(`crates/apps/studio/src/ui/kit/device.rs`). Apple's pictures come from the
Mac it runs on and are in neither this repository nor any build. These
three are photographs, embedded in the app and credited in its About
window:

| What | Where | Whose, and what was changed |
|---|---|---|
| Meta Quest 3 | `crates/apps/studio/assets/devices/quest-3.png` | ["Meta Quest 3 - 2.jpg"](https://commons.wikimedia.org/wiki/File:Meta_Quest_3_-_2.jpg) by Kyu3a, Wikimedia Commons, [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Changed: the background, the controller and the hook were removed, and it was scaled. The changed file is under CC BY-SA 4.0 too |
| Xbox Series X | `crates/apps/studio/assets/devices/xbox-series-x.png` | ["Xbox Series X 2 (transparent background).png"](https://commons.wikimedia.org/wiki/File:Xbox_Series_X_2_(transparent_background).png) by Der. Bellemer, Wikimedia Commons, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Changed: scaled |
| Original Xbox | `crates/apps/studio/assets/devices/xbox-original.png` | ["Xbox-Console-Set.png"](https://commons.wikimedia.org/wiki/File:Xbox-Console-Set.png) by Evan-Amos, Wikimedia Commons, public domain. Changed: scaled |

## The game's media, under the Game Content Usage Rules

| What | Where | Whose |
|---|---|---|
| The settings of Halo 3's water: the numbers, option names and bitmap paths of three waters and three ripples | `crates/games/h3-water/src/looks.rs` and `ripple.rs` | Bungie's Halo 3, read from the owner's disc. The pictures they name are not included: they come from each player's own disc |
| ick's app icon and splash portrait | `crates/apps/app-icon/assets/ick.png` and `crates/apps/studio/assets/about/cortana.png` (also on `splash.png` there) | Cortana from Bungie's Halo 2, rendered from the owner's disc in Studio and on Cairo Station. The character belongs to Microsoft. |
| The room's game case cover, the disc's face and the dashboard's orb | `web/public/halo2/room/cover.webp` | The retail Halo 2 box art: the owner's own picture, supplied with `room:cover` |
| The browser menu's score | `web/src/halo2/assets/menu-score.mp3` | The retail `mainmenu.map` cue, extracted from the owner's disc |
| The Games screen's badge pictures (controller, helmet, crowned skull, difficulty emblems, ladder, Xbox) | Not in the repo: the server's game art (`menu/*` keys), extracted from each owner's own disc by `h2 live assets extract` | The retail `mainmenu.map` menu screens' pictures |

## The console, a model under CC BY

| What | Where | Whose |
|---|---|---|
| The room's Xbox console (`xbox.glb`, its tray, eject, power, ring and jewel cut from it) | `web/public/halo2/room/xbox.glb` | "XBOX (first generation)" by Marsoft (https://sketchfab.com/bear59814), CC BY 4.0; imported with `xbox_import.py`, which writes the credit into `roomCredits.json` |

## The controller, a model under CC BY

| What | Where | Whose |
|---|---|---|
| The room's Duke controllers, one on the bench for each pad plugged in | `web/public/halo2/room/duke.glb` | "Xbox DUKE Controller" by focca (https://sketchfab.com/focca), CC BY 4.0, from https://sketchfab.com/3d-models/xbox-duke-controller-a2bef8cc6712479faac881110dcb9bcf; imported with `duke_import.mjs`, which writes the credit into `roomCredits.json` |

## The recreated console media, the owner's recordings

| What | Where |
|---|---|
| The console's boot animation, played on the room's TV as the page loads | `web/public/halo2/room/xbox-boot.mp4` |
| The console's sounds: three dashboard ambience beds played mixed, and the drive's buzz | `web/public/halo2/room/sound/` |

## Designs, type and marks, by permission and licence

| What | Whose | Terms |
|---|---|---|
| Michroma, the dashboard's type | Vernon Adams | SIL Open Font License 1.1 |
| Great Vibes, the plaque's script | the Great Vibes Pro Project Authors | SIL Open Font License 1.1; `web/scripts/halo2/fonts/GreatVibes-OFL.txt` |
| The editor's fonts | each font's own authors | their own licences, alongside them in `crates/apps/studio/assets/fonts` |
| JetBrains Mono, the editor's code and terminal type | the JetBrains Mono Project Authors | SIL Open Font License 1.1; `crates/apps/studio/assets/fonts/JetBrainsMono-LICENSE.txt` |
| Lucide, the Games screen's badge glyphs where the game's pictures are absent (the editor's own subset) | Lucide Icons and Contributors | ISC; `web/src/dash/fonts/Lucide-LICENSE.txt` |
| Monaco Editor 0.58.0 and its Codicons font in the Studio Rules spike | Microsoft and contributors | Editor code under MIT and unmodified font under CC BY 4.0. [Bundled notices](crates/apps/studio/web/rules/monaco-0.58.0/NOTICE.txt) |
| The GitHub mark, on the room's framed print | GitHub | GitHub's logo guidelines (https://github.com/logos): the mark may link to GitHub |

`web/src/halo2/roomCredits.json` mirrors the room's rows for the build
scripts to write into.

## Numbers read from the original Xbox dashboard

The 3D dashboard (`web/src/xdash/`, [xdash.md](docs/live/web/xdash.md))
ships no content of the original's: every mesh, shader, glyph and sound is
this project's own. What it takes from the original is numbers: sizes,
positions, colours, timings and formulas.

| What | Where from | In |
|---|---|---|
| The main menu's layout: each group's transform, part and material, in draw order; the four item pin positions, the selection turns and the attract's start positions | The retail dashboard's scene and script (`MainMenu5/default.xap`, `default.xap`), read from the owner's own console drive | `layout.ts`, `menu.ts` |
| The parts' sizes: outlines, holes, thicknesses, lathe profiles and tube centrelines, measured from the retail meshes | The retail `MainMenu5.xip`, from the owner's own drive | `parts.ts` |
| The materials' colours and formulas, the transform and draw rules, the projection, the camera drift and the wall's sizes | Theseus, the reverse-engineered documentation of the dashboard (`materials_retail.inl`, `SceneGroups.md`, `AnimationNodes.md`) | `falloff.ts`, `materials.ts`, `menu.ts`, `scene.ts`, `wall.ts` |
| The Games screen's layout and its meshes' sizes: the files level's viewpoint and shell, each group's transform, part and material, the grid's pieces | The retail Memory screen's script and scene (`x_memory3.xap`, `Memory_Files2.xip`'s `default.xap` and meshes), via Theseus's copy | `filesLayout.ts`, `filesParts.ts`, `games.ts` |
| The grid's drawing and selection (spacing, frame, fades, scroll) and the files materials' colours and masks | Theseus's reconstruction of `CSavedGameGrid` (`SavedGameGrid.md`, `savegame_grid.cpp`) and `materials_retail.inl` | `filesLayout.ts`, `filesMaterials.ts`, `games.ts` |

## Code linked into the game, under the GPL

Not in this repository: crates fetched at build time and linked into the
binaries. A binary that links them is distributed under their licence.

| What | Linked into | Terms |
|---|---|---|
| `infinitier_bik_decoder` and its `infinitier_datasource` (Francesco Cina, https://github.com/ufoscout/infinitier): the Bink 1 decoder that plays the disc's movies | `bink-hle` with `playback`: the native game, the apps and the browser's module | GPL-3.0-or-later; those binaries are GPL-3.0-or-later as distributed ([bink-hle.md](docs/platform/bink-hle/bink-hle.md#decoders)) |

## Code under another licence

| What | Whose | Terms |
|---|---|---|
| The `xma` crate (`crates/formats/xma`), the XMA2 decoder: its code tables (`src/tables.rs`) are WMA Pro format constants taken as data from FFmpeg's `libavcodec/wmaprodata.h` | the FFmpeg developers (tables); this project (the rest of the crate) | The whole crate is LGPL-2.1-or-later; `crates/formats/xma/COPYING.LGPL`. The rest of the repository stays WTFPL |

## What finds a person for motion capture in the browser

| What | Whose | Terms |
|---|---|---|
| `web/public/halo2/body/pose_landmarker_full.task`, the BlazePose GHUM 3D model, as Google serves it | Google | Apache License 2.0, as [its model card](https://storage.googleapis.com/mediapipe-assets/Model%20Card%20BlazePose%20GHUM%203D.pdf) says; `web/public/halo2/body/LICENSE.txt` |
| `@mediapipe/tasks-vision`, whose code the build puts beside the model with its notices (`NOTICE.txt`) | The MediaPipe Authors | Apache License 2.0 |
